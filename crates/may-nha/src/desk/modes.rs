//! Đổi độ phân giải của màn hình trong lúc có người điều khiển.
//!
//! Chỉ đổi tạm: Windows vẫn nhớ cỡ người dùng đã đặt, và tự về cỡ đó nếu chương trình này bị tắt ngang.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::POINTL;
use windows_sys::Win32::Graphics::Gdi::*;

type Size = (u32, u32);
pub type Device = [u16; 32];

fn read(device: &Device, which: u32) -> Option<DEVMODEW> {
    // SAFETY: `mode` khai đúng cỡ của nó và sống qua lời gọi; tên kết thúc bằng 0.
    unsafe {
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        (EnumDisplaySettingsExW(device.as_ptr(), which, &mut mode, 0) != 0).then_some(mode)
    }
}

fn all(device: &Device) -> impl Iterator<Item = DEVMODEW> {
    (0..).map_while(|i| read(device, i)).filter(|m| m.dmBitsPerPel >= 32)
}

fn size(mode: &DEVMODEW) -> Size {
    (mode.dmPelsWidth, mode.dmPelsHeight)
}

/// Những cỡ đáng dùng, lớn trước.
pub fn sizes(device: &Device) -> Vec<Size> {
    let mut found: Vec<Size> =
        all(device).map(|m| size(&m)).filter(|(w, h)| *w.max(h) >= 1024 && *w.min(h) >= 720).collect();
    found.sort_by_key(|(w, h)| std::cmp::Reverse((u64::from(*w) * u64::from(*h), *w)));
    found.dedup();
    found
}

/// Một cỡ hợp với cỡ đang muốn tới đâu, cao nhất là 1: vừa khung (ít viền đen), rồi tới số điểm ảnh.
fn match_of((w, h): Size, want: Size) -> f64 {
    let part = |a: f64, b: f64| if a < b { a / b } else { b / a };
    let shape = part(f64::from(w) / f64::from(h), f64::from(want.0) / f64::from(want.1.max(1)));
    let pixels = part(f64::from(w) * f64::from(h), f64::from(want.0) * f64::from(want.1));
    shape * pixels.sqrt()
}

/// `own` là cỡ người dùng đặt sẵn. Cỡ khác phải hơn hẳn mới đáng làm xô lệch các cửa sổ.
fn choose(sizes: &[Size], own: Size, want: Size) -> Size {
    let score = |s: Size| match_of(s, want) * if s == own { 1.05 } else { 1. };
    sizes.iter().copied().max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(own)
}

/// Đưa màn hình này về gốc toạ độ, tức là làm màn hình chính, và dời những màn hình khác theo.
pub fn make_main(device: &Device) {
    let place = |m: &DEVMODEW| {
        // SAFETY: với màn hình thì phần này luôn là vị trí.
        unsafe { m.Anonymous1.Anonymous2.dmPosition }
    };
    let Some(own) = read(device, ENUM_CURRENT_SETTINGS) else { return };
    let from = place(&own);
    if (from.x, from.y) == (0, 0) {
        return;
    }
    for area in super::displays::list() {
        let Some(mut mode) = read(&area.device, ENUM_CURRENT_SETTINGS) else { continue };
        let at = place(&mode);
        mode.dmFields = DM_POSITION;
        mode.Anonymous1.Anonymous2.dmPosition = POINTL { x: at.x - from.x, y: at.y - from.y };
        let main = if area.device == *device { CDS_SET_PRIMARY } else { 0 };
        // Mới ghi lại, chưa đổi gì.
        let how = CDS_UPDATEREGISTRY | CDS_NORESET | main;
        // SAFETY: tên và `mode` sống qua lời gọi.
        unsafe { ChangeDisplaySettingsExW(area.device.as_ptr(), &mode, null_mut(), how, null()) };
    }
    // SAFETY: gọi trống là áp dụng những gì vừa ghi.
    let done = unsafe { ChangeDisplaySettingsExW(null(), null(), null_mut(), 0, null()) };
    crate::log(&format!("virtual display: make primary: {done}"));
}

#[derive(Default)]
pub struct Modes {
    /// Màn hình đang bị đổi cỡ.
    changed: Option<Device>,
    /// Lần đổi gần nhất, để không thử mãi một cỡ mà màn hình không chịu.
    tried: Option<(Device, Option<Size>)>,
}

impl Modes {
    /// `true` là vừa đổi thật.
    pub fn fit(&mut self, device: &Device, want: Option<Size>) -> bool {
        if self.tried == Some((*device, want)) {
            return false;
        }
        self.tried = Some((*device, want));
        let mut moved = false;
        if self.changed.is_some_and(|c| c != *device) || want.is_none() {
            moved = self.restore();
            // `restore` quên luôn lần thử.
            self.tried = Some((*device, want));
        }
        let Some(want) = want.filter(|w| w.0 > 0 && w.1 > 0) else { return moved };
        let Some(now) = read(device, ENUM_CURRENT_SETTINGS) else { return moved };
        let own = read(device, ENUM_REGISTRY_SETTINGS).map_or(size(&now), |m| size(&m));
        let to = choose(&sizes(device), own, want);
        if to == size(&now) {
            return moved;
        }
        // Giữ tần số quét nếu được, không thì lấy cao nhất.
        let mode = all(device)
            .filter(|m| size(m) == to)
            .max_by_key(|m| (m.dmDisplayFrequency == now.dmDisplayFrequency, m.dmDisplayFrequency));
        let Some(mode) = mode else { return moved };
        // SAFETY: `mode` do Windows đưa cho đúng màn hình này.
        let done =
            unsafe { ChangeDisplaySettingsExW(device.as_ptr(), &mode, null_mut(), CDS_FULLSCREEN, null()) };
        crate::log(&format!("screen: change to {} × {}: {done}", to.0, to.1));
        if done == DISP_CHANGE_SUCCESSFUL {
            self.changed = Some(*device);
        }
        moved || done == DISP_CHANGE_SUCCESSFUL
    }

    /// Về cỡ người dùng đặt sẵn.
    pub fn restore(&mut self) -> bool {
        self.tried = None;
        let Some(device) = self.changed.take() else { return false };
        // SAFETY: không đưa cỡ nào là lấy lại cỡ Windows đang nhớ.
        let done = unsafe { ChangeDisplaySettingsExW(device.as_ptr(), null(), null_mut(), 0, null()) };
        crate::log(&format!("screen: back to the old size: {done}"));
        done == DISP_CHANGE_SUCCESSFUL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_size_that_fits_the_viewer() {
        let mac = (2560, 1664);
        let full_hd = [(1920, 1080), (1680, 1050), (1600, 900), (1440, 900), (1280, 1024), (1280, 720)];
        // Hơn kém chút đỉnh thì để yên.
        assert_eq!(choose(&full_hd, (1920, 1080), mac), (1920, 1080));
        let wide = [(3440, 1440), (2560, 1440), (1920, 1200), (1920, 1080)];
        assert_eq!(choose(&wide, (3440, 1440), mac), (2560, 1440));
        // Chọn đúng một cỡ có sẵn thì luôn được cỡ đó.
        for size in wide {
            assert_eq!(choose(&wide, (3440, 1440), size), size);
        }
        assert_eq!(choose(&[], (800, 600), mac), (800, 600));
    }
}
