//! Trang PDF thành hình.

use crate::safely;
use crate::text::{Reader, Text};
use hayro::hayro_interpret::{Context, InterpreterCache, InterpreterSettings, TransformExt, interpret_page};
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Rect;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub struct Book {
    pdf: Pdf,
    /// Cỡ từng trang, tính bằng điểm (72 điểm là một inch).
    pub sizes: Vec<(f32, f32)>,
}

pub struct Page {
    pub width: u32,
    pub height: u32,
    /// Mỗi điểm bốn byte: đỏ, lục, lam, đục.
    pub pixels: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// Cần mật khẩu, hoặc mật khẩu vừa đưa không đúng.
    Locked,
    Broken,
}

/// Cạnh dài nhất của một trang vẽ ra, để trang khổ lớn không ăn hết RAM.
const BIGGEST: f32 = 6000.;

impl Book {
    pub fn open(bytes: Vec<u8>, password: &str) -> Result<Self, Trouble> {
        let opened = safely(|| {
            Ok(Pdf::new_with_password(bytes, password).map(|pdf| {
                let sizes = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
                Self { pdf, sizes }
            }))
        });
        match opened {
            Ok(Ok(book)) if !book.sizes.is_empty() => Ok(book),
            Ok(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) => Err(Trouble::Locked),
            _ => Err(Trouble::Broken),
        }
    }

    /// Vẽ trang thứ `at` rộng chừng `width` điểm ảnh.
    pub fn draw(&self, at: usize, width: f32) -> Result<Page, String> {
        safely(|| {
            let page = self.pdf.pages().get(at).ok_or("no such page")?;
            let (w, h) = self.sizes[at];
            let scale = (width / w.max(1.)).min(BIGGEST / w.max(h).max(1.)).max(0.01);
            let look = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
            let (cache, how) = (RenderCache::new(), RenderSettings::default());
            let drawn = hayro::render(page, &cache, &InterpreterSettings::default(), &how, &look);
            Ok(Page {
                width: drawn.width().into(),
                height: drawn.height().into(),
                pixels: drawn.data_as_u8_slice().to_vec(),
            })
        })
    }

    /// Chữ trên trang thứ `at`. Trang chỉ có ảnh quét thì trống.
    pub fn text(&self, at: usize) -> Result<Text, String> {
        safely(|| {
            let page = self.pdf.pages().get(at).ok_or("no such page")?;
            let (w, h) = page.render_dimensions();
            let (cache, how) = (InterpreterCache::new(), InterpreterSettings::default());
            let area = Rect::new(0., 0., w.into(), h.into());
            let turn = page.initial_transform(true).to_kurbo();
            let mut state = Context::new(turn, area, &cache, page.xref(), how);
            let mut reader = Reader::default();
            interpret_page(page, &mut state, &mut reader);
            Ok(reader.finish())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::whole;

    #[test]
    fn draws_the_pages() {
        let book = Book::open(include_bytes!("../tests/mau.pdf").to_vec(), "").unwrap();
        assert_eq!(book.sizes.len(), 2);
        let page = book.draw(0, 300.).unwrap();
        assert!((299..=301).contains(&page.width));
        assert_eq!(page.pixels.len() as u32, page.width * page.height * 4);
        // Có giấy trắng, và có chữ trên đó.
        assert!(page.pixels.chunks(4).any(|p| p == [255; 4]));
        assert!(page.pixels.chunks(4).any(|p| p[0] < 80));
        assert!(book.draw(9, 300.).is_err());
        assert_eq!(Book::open(b"khong phai pdf".to_vec(), "").err(), Some(Trouble::Broken));
    }

    #[test]
    fn asks_for_the_password() {
        let open = |password| Book::open(include_bytes!("../tests/khoa.pdf").to_vec(), password);
        assert_eq!(open("").err(), Some(Trouble::Locked));
        assert_eq!(open("sai").err(), Some(Trouble::Locked));
        assert_eq!(open("matkhau").unwrap().sizes.len(), 2);
    }

    #[test]
    fn reads_the_words() {
        let book = Book::open(include_bytes!("../tests/chu.pdf").to_vec(), "").unwrap();
        let text = book.text(0).unwrap();
        let lines: Vec<_> = text.lines.iter().map(|l| whole(&l.text)).collect();
        let wanted = [
            "Báo cáo doanh thu",
            "Công ty tăng trưởng mạnh trong",
            "quý bốn nhờ khách hàng mới.",
            "Tiếng Việt dấu rời",
            "Net income 2026",
        ];
        assert_eq!(lines, wanted);
        // Câu bị ngắt dòng, khác hoa thường và khác cách ghi dấu đều tìm ra.
        assert_eq!(text.find("TRONG quý bốn").len(), 1);
        assert_eq!(text.find("TRONG quý bốn")[0].len(), 2);
        assert_eq!(text.find("việt dấu").len(), 1);
        assert_eq!(text.find("khong co").len(), 0);
        // Chữ nằm đúng chỗ đã in: trang cao 300, dòng đầu ở 250 tính từ dưới lên.
        let [left, top, _, bottom] = text.lines[0].area;
        assert!((left - 40.).abs() < 2. && top < 50. && bottom > 50.);
        assert_eq!(text.spot(41., 48.), Some((0, 0)));
        assert_eq!(text.spot(400., 48.), Some((0, text.lines[0].text.len())));
        let word = text.lines[0].span(&(0.."Báo".len())).unwrap();
        assert!(word[2] - word[0] > 20. && word[2] - word[0] < 45.);
        assert!(book.text(1).unwrap().find("tháng 1").len() == 1);
    }
}
