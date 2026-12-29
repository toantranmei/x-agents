//! Nơi cất ảnh trên đĩa. Chương trình chỉ gửi ảnh một lần, còn người dùng thì mở lại app, nối lại máy, cuộn ngược.

use super::MOST_BYTES;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Nhiều hơn mức này thì bỏ ảnh cũ nhất.
const ROOM: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Shelf {
    dir: PathBuf,
}

/// Một ảnh đã cất.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// Ảnh lấy ra từ terminal, tên là một dãy mã nên không đáng cho người đọc.
pub fn is_kept(path: &Path) -> bool {
    let coded = |s: &str| s.len() >= 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
    path.parent().is_some_and(|p| p.ends_with("pictures"))
        && path.file_stem().and_then(|s| s.to_str()).is_some_and(coded)
}

impl Shelf {
    pub fn new(home: &Path) -> Self {
        Self { dir: home.join("pictures") }
    }

    /// Cất ảnh, tên file là mã băm nên cùng một ảnh chỉ nằm một chỗ. `None` khi đây không phải ảnh đọc được.
    pub fn keep(&self, bytes: &[u8]) -> Option<Kept> {
        let (end, width, height) = kind(bytes)?;
        if bytes.len() > MOST_BYTES
            || width == 0
            || height == 0
            || u64::from(width) * u64::from(height) > 1 << 27
        {
            return None;
        }
        let hash = Sha256::digest(bytes);
        let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        let file = self.dir.join(format!("{name}.{end}"));
        match std::fs::File::options().append(true).open(&file) {
            // Vừa dùng lại thì coi như mới.
            Ok(known) => drop(known.set_modified(SystemTime::now())),
            Err(_) => {
                std::fs::create_dir_all(&self.dir).ok()?;
                let new = self.dir.join(format!("{name}.moi"));
                std::fs::write(&new, bytes).ok()?;
                std::fs::rename(new, &file).ok()?;
            }
        }
        Some(Kept { file, width, height })
    }

    /// Bỏ bớt ảnh cũ nhất khi đã quá nhiều.
    pub fn tidy(&self) {
        self.tidy_to(ROOM);
    }

    fn tidy_to(&self, room: u64) {
        let all = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        let mut all: Vec<_> = all
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), e.path()))
            })
            .collect();
        all.sort();
        let mut total: u64 = all.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in all {
            if total <= room {
                return;
            }
            if std::fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

/// Loại ảnh và kích thước, đọc từ phần đầu file.
pub fn kind(b: &[u8]) -> Option<(&'static str, u32, u32)> {
    let be = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let be2 = |at: usize| Some(u32::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)));
    let le2 = |at: usize| Some(u32::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)));
    let le3 = |at: usize| Some(le2(at)? | u32::from(*b.get(at + 2)?) << 16);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("png", be(16)?, be(20)?));
    }
    if b.starts_with(b"GIF8") {
        return Some(("gif", le2(6)?, le2(8)?));
    }
    if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" {
        return match b.get(12..16)? {
            b"VP8X" => Some(("webp", le3(24)? + 1, le3(27)? + 1)),
            b"VP8L" => {
                let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                Some(("webp", (bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
            }
            _ => Some(("webp", le2(26)? & 0x3fff, le2(28)? & 0x3fff)),
        };
    }
    if b.starts_with(b"\xff\xd8") {
        let mut at = 2;
        while *b.get(at)? == 0xff {
            let mark = *b.get(at + 1)?;
            // Khối cho biết kích thước; C4, C8, CC là việc khác.
            if (0xc0..=0xcf).contains(&mark) && ![0xc4, 0xc8, 0xcc].contains(&mark) {
                return Some(("jpg", be2(at + 7)?, be2(at + 5)?));
            }
            at += if mark == 0xff { 1 } else { 2 + be2(at + 2)? as usize };
        }
    }
    None
}

/// Đóng điểm ảnh thô thành PNG. `alpha`: bốn byte một điểm, không thì ba.
pub fn png(width: u32, height: u32, pixels: &[u8], alpha: bool) -> Option<Vec<u8>> {
    let line = width as usize * if alpha { 4 } else { 3 };
    if line == 0 || pixels.len() < line * height as usize {
        return None;
    }
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
    for row in pixels.chunks_exact(line).take(height as usize) {
        packed.write_all(&[0]).and_then(|()| packed.write_all(row)).ok()?;
    }
    let packed = packed.finish().ok()?;
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let mut sum = flate2::Crc::new();
        for part in [&name[..], body] {
            sum.update(part);
            out.extend_from_slice(part);
        }
        out.extend(sum.sum().to_be_bytes());
    };
    let mut head = [width.to_be_bytes(), height.to_be_bytes()].concat();
    head.extend([8, if alpha { 6 } else { 2 }, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &packed);
    chunk(b"IEND", b"");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_each_picture_once_and_drops_the_oldest() {
        let home = std::env::temp_dir().join(format!("x-agents-anh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let shelf = Shelf::new(&home);
        let red = png(2, 1, &[255, 0, 0, 255, 0, 0, 0, 0], true).unwrap();
        let blue = png(1, 1, &[0, 0, 255], false).unwrap();
        let kept = shelf.keep(&red).unwrap();
        assert_eq!((kept.width, kept.height), (2, 1));
        assert_eq!(shelf.keep(&red).unwrap(), kept);
        assert!(shelf.keep(b"khong phai anh").is_none());
        let old = std::fs::File::options().append(true).open(&kept.file).unwrap();
        old.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        let other = shelf.keep(&blue).unwrap();
        shelf.tidy_to(blue.len() as u64);
        assert!(!kept.file.exists() && other.file.exists());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn reads_the_size_of_each_kind() {
        assert_eq!(kind(b"GIF89a\x05\0\x07\0"), Some(("gif", 5, 7)));
        assert_eq!(kind(b"\xff\xd8\xff\xe0\0\x04ab\xff\xc0\0\x11\x08\0\x09\0\x0b"), Some(("jpg", 11, 9)));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x09\0\0\x04\0\0"), Some(("webp", 10, 5)));
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n"), None);
    }
}
