//! Plugin Office: nhận một file Word, PowerPoint hay bảng tính ở đầu vào, trả PDF hoặc JSON ở đầu ra.
//!
//! Là chương trình riêng nên app không phải mang theo phần nặng này, và một file hỏng không kéo app xuống theo.
//! Không bao giờ chạy macro, không gọi ra mạng.

mod sheets;

use office2pdf::config::{ConvertOptions, Format};
use office2pdf::error::ConvertError;
use std::io::{Cursor, Read, Write};
use std::process::ExitCode;

/// App nhận ra "có mật khẩu" qua số này; lỗi khác thì đọc chữ ở đầu lỗi.
const LOCKED: u8 = 3;

/// Hộp chứa cũ của Office. File đời mới (zip) mà nằm trong hộp này là file đã khoá bằng mật khẩu.
const OLD_BOX: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

#[derive(Debug, PartialEq)]
enum Trouble {
    Locked,
    Other(String),
}

fn turn(end: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Trouble> {
    if !matches!(end, "xls" | "ods") && bytes.starts_with(&OLD_BOX) {
        return Err(Trouble::Locked);
    }
    let format = match end {
        "docx" | "docm" | "dotx" => Format::Docx,
        "pptx" | "pptm" | "ppsx" | "potx" => Format::Pptx,
        "xlsx" | "xlsm" | "xltx" | "xlsb" | "xls" | "ods" => return sheets::read(end, bytes),
        _ => return Err(Trouble::Other(format!("cannot read .{end} files"))),
    };
    // Thư viện quay mãi khi được đưa thứ không phải file Office, nên phải nhìn trước.
    let heart = if matches!(format, Format::Docx) { "word/document.xml" } else { "ppt/presentation.xml" };
    let inside = zip::ZipArchive::new(Cursor::new(&bytes)).map_err(|e| Trouble::Other(e.to_string()))?;
    if inside.index_for_name(heart).is_none() {
        return Err(Trouble::Other(format!("this is not a .{end} file")));
    }
    let how = ConvertOptions { include_hidden_slides: true, ..Default::default() };
    match office2pdf::convert_bytes(&bytes, format, &how) {
        Ok(made) => Ok(made.pdf),
        Err(ConvertError::UnsupportedEncryption) => Err(Trouble::Locked),
        Err(why) => Err(Trouble::Other(why.to_string())),
    }
}

fn main() -> ExitCode {
    let end = std::env::args().nth(1).unwrap_or_default();
    if end == "--version" {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut bytes = Vec::new();
    let done = std::io::stdin()
        .lock()
        .read_to_end(&mut bytes)
        .map_err(|e| Trouble::Other(e.to_string()))
        .and_then(|_| turn(&end.to_lowercase(), bytes))
        .and_then(|out| std::io::stdout().lock().write_all(&out).map_err(|e| Trouble::Other(e.to_string())));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Trouble::Locked) => ExitCode::from(LOCKED),
        Err(Trouble::Other(why)) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &[u8] = include_bytes!("../samples/a.docx");
    const SLIDES: &[u8] = include_bytes!("../samples/a.pptx");

    #[test]
    fn words_and_slides_become_pdf() {
        for (end, bytes) in [("docx", WORD), ("pptx", SLIDES)] {
            assert!(turn(end, bytes.to_vec()).unwrap().starts_with(b"%PDF-"), "{end}");
        }
    }

    #[test]
    fn says_why_a_file_does_not_open() {
        assert_eq!(turn("docx", OLD_BOX.to_vec()), Err(Trouble::Locked));
        assert!(matches!(turn("docx", b"not a zip".to_vec()), Err(Trouble::Other(_))));
        assert!(matches!(turn("docx", SLIDES.to_vec()), Err(Trouble::Other(_))));
        assert!(matches!(turn("doc", OLD_BOX.to_vec()), Err(Trouble::Locked | Trouble::Other(_))));
    }
}
