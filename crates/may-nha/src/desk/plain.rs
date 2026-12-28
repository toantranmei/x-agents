//! Đường dự phòng: chụp bằng GDI, nén bằng CPU.

use super::displays::{self, Area};
use super::{Source, Stop, fit};
use openh264::encoder::*;
use openh264::formats::{BgraSliceU8, YUVBuffer};
use openh264::{OpenH264API, Timestamp};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Gdi::*;
use x_agents_lang::t;
use x_agents_meet::Picture;

pub struct Plain {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    pixels: *mut u8,
    from: Area,
    size: (u32, u32),
    before: Vec<u8>,
    yuv: YUVBuffer,
    encoder: Encoder,
    rate: u32,
    start: Instant,
    shot: Option<Instant>,
}

fn encoder(rate: u32) -> Result<Encoder, openh264::Error> {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(rate))
        .max_frame_rate(FrameRate::from_hz(30.))
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .complexity(Complexity::Low)
        .skip_frames(false)
        .num_threads(0);
    Encoder::with_api_config(OpenH264API::from_source(), config)
}

impl Plain {
    pub fn open(from: Area, widest: u32) -> Result<Self, Stop> {
        let size = fit(from.width as u32, from.height as u32, widest.min(2560));
        if size.0 == 0 || size.1 == 0 {
            return Err(Stop::Again);
        }
        let rate = 6_000_000;
        let encoder = encoder(rate)?;
        // SAFETY: mọi thứ tạo ra ở đây được trả lại trong `drop`; `pixels` sống cùng `bitmap`.
        unsafe {
            let screen = GetDC(null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = size.0 as i32;
            // Số âm là dòng đầu nằm trên cùng.
            info.bmiHeader.biHeight = -(size.1 as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() || pixels.is_null() {
                DeleteDC(memory);
                ReleaseDC(null_mut(), screen);
                return Err(Stop::Failed(t!("not enough memory for the picture").into()));
            }
            SelectObject(memory, bitmap);
            SetStretchBltMode(memory, HALFTONE);
            let yuv = YUVBuffer::new(size.0 as usize, size.1 as usize);
            let start = Instant::now();
            let (pixels, before) = (pixels.cast(), Vec::new());
            Ok(Self {
                screen,
                memory,
                bitmap,
                pixels,
                from,
                size,
                before,
                yuv,
                encoder,
                rate,
                start,
                shot: None,
            })
        }
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: vùng nhớ của `bitmap`, đúng cỡ này; GDI đã vẽ xong trước khi đọc.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.pixels, self.size.0 as usize * self.size.1 as usize * 4)
        }
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        // SAFETY: tạo trong `open`, trả lại đúng một lần.
        unsafe {
            DeleteDC(self.memory);
            DeleteObject(self.bitmap);
            ReleaseDC(null_mut(), self.screen);
        }
    }
}

impl Source for Plain {
    /// CPU không kham nổi 60 hình một giây ở màn hình lớn.
    const GAP: Duration = Duration::from_millis(33);

    fn next(&mut self, wait: Duration) -> Result<bool, Stop> {
        let due = self.shot.map_or(Duration::ZERO, |at| Self::GAP.saturating_sub(at.elapsed()));
        std::thread::sleep(wait.min(due));
        if wait < due {
            return Ok(false);
        }
        self.shot = Some(Instant::now());
        if !displays::list().contains(&self.from) {
            return Err(Stop::Again);
        }
        let (w, h) = self.size;
        let Area { left, top, width: fw, height: fh, .. } = self.from;
        // SAFETY: hai mặt vẽ còn sống.
        let done = unsafe {
            if (w as i32, h as i32) == (fw, fh) {
                BitBlt(self.memory, 0, 0, fw, fh, self.screen, left, top, SRCCOPY)
            } else {
                StretchBlt(self.memory, 0, 0, w as i32, h as i32, self.screen, left, top, fw, fh, SRCCOPY)
            }
        };
        if done == 0 {
            return Err(Stop::Again);
        }
        if self.pixels() == self.before {
            return Ok(false);
        }
        self.before = self.pixels().to_vec();
        Ok(true)
    }

    fn encode(&mut self, rate: u32, whole: bool) -> Result<Vec<Picture>, Stop> {
        if self.before.is_empty() {
            return Ok(Vec::new());
        }
        // Đổi mức nén phải tạo lại bộ nén, nên chỉ làm khi lệch nhiều.
        if rate < self.rate / 4 * 3 || rate > self.rate / 2 * 3 {
            (self.encoder, self.rate) = (encoder(rate)?, rate);
        }
        if whole {
            self.encoder.force_intra_frame();
        }
        let size = (self.size.0 as usize, self.size.1 as usize);
        self.yuv.read_bgra8(BgraSliceU8::new(&self.before, size));
        let at = Timestamp::from_millis(self.start.elapsed().as_millis() as u64);
        let bytes = self.encoder.encode_at(&self.yuv, at)?.to_vec();
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![Picture { whole: super::has_unit(&bytes, 5), bytes: bytes.into(), took: Duration::ZERO }])
    }
}
