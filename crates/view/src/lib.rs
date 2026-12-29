//! Biến những loại file người dùng muốn xem thành thứ app vẽ được: bảng, sổ tay Jupyter, sơ đồ Mermaid, trang PDF,
//! ảnh AVIF. Tất cả chạy trong app, không cần mạng hay trình duyệt.

pub mod notebook;
pub mod pdf;
pub mod table;
pub mod text;

use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// File hỏng có thể làm thư viện đọc nó sập. Chỉ file đó không xem được, app vẫn chạy tiếp.
fn safely<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("the file is damaged".into()))
}

/// Sơ đồ Mermaid thành SVG.
pub fn diagram(text: &str) -> Result<String, String> {
    safely(|| mermaid_rs_renderer::render(text).map_err(|e| e.to_string()))
}

/// Ảnh AVIF thành PNG.
pub fn avif(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use avif_decode::Image;
    safely(|| {
        let decoder = avif_decode::Decoder::from_avif(bytes).map_err(|e| e.to_string())?;
        // Màn hình thường chỉ hiện 8 bit, phần dư bỏ đi.
        let short = |v: u16| (v >> 8) as u8;
        fn size<T>(i: &imgref::ImgVec<T>) -> (u32, u32) {
            (i.width() as u32, i.height() as u32)
        }
        let picture = match decoder.to_image().map_err(|e| e.to_string())? {
            Image::Rgb8(i) => rgb(size(&i), i.pixels().flat_map(|p| [p.r, p.g, p.b]).collect()),
            Image::Rgb16(i) => rgb(size(&i), i.pixels().flat_map(|p| [p.r, p.g, p.b].map(short)).collect()),
            Image::Rgba8(i) => rgba(size(&i), i.pixels().flat_map(|p| [p.r, p.g, p.b, p.a]).collect()),
            Image::Rgba16(i) => {
                rgba(size(&i), i.pixels().flat_map(|p| [p.r, p.g, p.b, p.a].map(short)).collect())
            }
            Image::Gray8(i) => rgb(size(&i), i.pixels().flat_map(|p| [p.value(); 3]).collect()),
            Image::Gray16(i) => rgb(size(&i), i.pixels().flat_map(|p| [short(p.value()); 3]).collect()),
        };
        let mut out = std::io::Cursor::new(Vec::new());
        let picture = picture.ok_or("the picture is empty")?;
        picture.write_to(&mut out, ImageFormat::Png).map_err(|e| e.to_string())?;
        Ok(out.into_inner())
    })
}

fn rgb((w, h): (u32, u32), bytes: Vec<u8>) -> Option<DynamicImage> {
    RgbImage::from_raw(w, h, bytes).map(Into::into)
}

fn rgba((w, h): (u32, u32), bytes: Vec<u8>) -> Option<DynamicImage> {
    RgbaImage::from_raw(w, h, bytes).map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_diagram_and_says_when_it_cannot() {
        let svg = diagram("flowchart TD\n A[Bắt đầu] --> B{Xong?}").unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("Bắt đầu"));
        assert!(diagram("flowchart LR\n a -->\n {{{").is_err());
        assert!(diagram("").is_err());
    }

    #[test]
    fn opens_an_avif_picture() {
        let png = avif(include_bytes!("../tests/mau.avif")).unwrap();
        let picture = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (40, 24));
        let [r, g, b] = picture.get_pixel(20, 12).0;
        assert!(r > 200 && g < 60 && b < 60, "{r} {g} {b}");
        assert!(avif(b"khong phai anh").is_err());
    }
}
