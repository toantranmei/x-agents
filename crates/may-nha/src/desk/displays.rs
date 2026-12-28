//! Các màn hình của máy, và đổi vị trí chuột sang toạ độ thật.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use x_agents_meet::Display;

/// Một màn hình trên mặt bàn chung. Màn hình bên trái hay bên trên màn hình chính có toạ độ âm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Tên của Windows cho màn hình này, dạng `\\\\.\\DISPLAY1`.
    pub device: [u16; 32],
}

unsafe extern "system" fn note(screen: HMONITOR, _: HDC, at: *mut RECT, all: LPARAM) -> i32 {
    // SAFETY: `all` là danh sách của `list`, còn sống suốt lần duyệt; `at` do hệ thống đưa.
    unsafe {
        let at = &*at;
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(screen, (&raw mut info).cast());
        let device = info.szDevice;
        (*(all as *mut Vec<Area>)).push(Area { left: at.left, top: at.top, width, height, device });
    }
    1
}

/// Từ trái sang phải, rồi từ trên xuống.
pub fn list() -> Vec<Area> {
    let mut all: Vec<Area> = Vec::new();
    // SAFETY: `note` chỉ được gọi trong lúc hàm này chạy.
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(note), &raw mut all as LPARAM) };
    all.sort_by_key(|a| (a.left, a.top));
    all
}

impl Area {
    /// Màn hình chính luôn nằm ở gốc toạ độ.
    pub fn is_main(&self) -> bool {
        (self.left, self.top) == (0, 0)
    }

    pub fn describe(&self) -> Display {
        let sizes = super::modes::sizes(&self.device);
        Display { width: self.width as u32, height: self.height as u32, main: self.is_main(), sizes }
    }

    /// Vị trí trên màn hình này, từ 0 tới 65535 mỗi chiều, thành vị trí trên cả mặt bàn chung theo cách
    /// `SendInput` muốn.
    pub fn locate(&self, (x, y): (u16, u16)) -> (i32, i32) {
        // SAFETY: chỉ hỏi bốn con số.
        let all = unsafe {
            Area {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                device: [0; 32],
            }
        };
        self.within(&all, (x, y))
    }

    fn within(&self, all: &Area, (x, y): (u16, u16)) -> (i32, i32) {
        let part = |at: u16, from: i32, long: i32, whole_from: i32, whole: i32| {
            let pixel = i64::from(at) * i64::from(long - 1) / 65535 + i64::from(from - whole_from);
            // Nhắm vào giữa điểm ảnh, để Windows làm tròn xuống vẫn ra đúng điểm đó.
            ((pixel * 2 + 1) * 65536 / (2 * i64::from(whole.max(1)))) as i32
        };
        (
            part(x, self.left, self.width, all.left, all.width),
            part(y, self.top, self.height, all.top, all.height),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_stays_on_its_own_screen() {
        let area = |left, width, height| Area { left, width, height, ..Area::default() };
        let (left, main) = (area(-1920, 1920, 1080), area(0, 2560, 1440));
        let all = area(-1920, 4480, 1440);
        // Windows đổi ngược lại như thế này.
        let back = |(x, y): (i32, i32)| {
            ((i64::from(x) * 4480 / 65536) as i32 - 1920, (i64::from(y) * 1440 / 65536) as i32)
        };
        assert_eq!(back(left.within(&all, (0, 0))), (-1920, 0));
        assert_eq!(back(left.within(&all, (65535, 65535))), (-1, 1079));
        assert_eq!(back(main.within(&all, (0, 0))), (0, 0));
        assert_eq!(back(main.within(&all, (65535, 65535))), (2559, 1439));
    }
}
