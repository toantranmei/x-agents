//! Giải nén bằng CPU.

use gpui::{DevicePixels, RenderImage, Size};
use openh264::decoder::Decoder as Inner;
use openh264::formats::YUVSource;
use std::sync::Arc;

#[derive(Clone)]
pub struct Frame(pub Arc<RenderImage>);

impl Frame {
    pub fn size(&self) -> Size<DevicePixels> {
        self.0.size(0)
    }
}

#[derive(Default)]
pub struct Decoder(Option<Inner>);

impl Decoder {
    /// `Ok(None)` là chưa đủ để ra hình.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Option<Frame>, String> {
        let inner = match &mut self.0 {
            Some(inner) => inner,
            none => none.insert(Inner::new().map_err(|e| e.to_string())?),
        };
        let done = inner.decode(bytes).map_err(|e| e.to_string())?;
        Ok(done.and_then(|yuv| {
            let (width, height) = yuv.dimensions();
            let mut pixels = vec![0; width * height * 4];
            yuv.write_rgba8(&mut pixels);
            // Card đồ hoạ nhận thứ tự xanh, lục, đỏ.
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
            let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
            Some(Frame(Arc::new(RenderImage::new(vec![image::Frame::new(image)]))))
        }))
    }
}
