//! Chuột và phím.

use super::displays::Area;
use super::follow::follow;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use x_agents_lang::t;
use x_agents_meet::{Button, Cursor, Input};

fn mouse(at: Option<(i32, i32)>, flags: u32, data: i32) -> INPUT {
    let (dx, dy) = at.unwrap_or_default();
    let spot =
        if at.is_some() { MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK } else { 0 };
    let mi = MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags | spot, time: 0, dwExtraInfo: 0 };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

/// Những phím bàn phím thật gửi kèm dấu "mở rộng"; thiếu dấu đó, mũi tên bị hiểu là phím số.
fn extended(code: u16) -> bool {
    matches!(code, 0x21..=0x28 | 0x2c..=0x2e | 0x5b..=0x5d | 0x6f | 0x90 | 0xa3 | 0xa5 | 0xad..=0xb7)
}

fn key(code: u16, down: bool) -> INPUT {
    // SAFETY: hàm tra bảng, chỉ nhận số.
    let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
    let flags =
        if down { 0 } else { KEYEVENTF_KEYUP } | if extended(code) { KEYEVENTF_EXTENDEDKEY } else { 0 };
    let ki = KEYBDINPUT { wVk: code, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

/// `false` là Windows không nhận, thường vì mặt bàn đang hiện không phải mặt bàn của luồng này.
fn send(one: INPUT) -> bool {
    // SAFETY: đúng một phần tử.
    unsafe { SendInput(1, &one, size_of::<INPUT>() as i32) == 1 }
}

/// Luồng riêng cho chuột và phím: phải đứng cùng mặt bàn với thứ đang hiện, nên không dùng chung với ai.
pub fn work(inputs: &Receiver<Input>, area: &Arc<Mutex<Area>>) {
    // SAFETY: chỉ đổi thứ tự ưu tiên của chính luồng này.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    follow();
    let mut checked = Instant::now();
    let mut refused = false;
    loop {
        let input = match inputs.recv_timeout(Duration::from_secs(1)) {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Đang gửi vào mặt bàn đã khuất thì Windows không phải lúc nào cũng báo, nên cứ nhìn lại đều đều.
        if checked.elapsed() > Duration::from_millis(100) {
            follow();
            checked = Instant::now();
        }
        let area = *area.lock().unwrap_or_else(|e| e.into_inner());
        let done = play(input, &area) || (follow() && play(input, &area));
        if !done && !refused {
            crate::log(&crate::place::why(t!("mouse and keyboard: Windows did not accept them")));
        }
        refused = !done;
    }
}

fn play(input: Input, area: &Area) -> bool {
    match input {
        Input::Move(at) => send(mouse(Some(area.locate(at)), 0, 0)),
        Input::Button { which, down, at } => {
            let (flags, data) = match (which, down) {
                (Button::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                (Button::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
                (Button::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                (Button::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
                (Button::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                (Button::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                (Button::Back, true) => (MOUSEEVENTF_XDOWN, 1),
                (Button::Back, false) => (MOUSEEVENTF_XUP, 1),
                (Button::Forward, true) => (MOUSEEVENTF_XDOWN, 2),
                (Button::Forward, false) => (MOUSEEVENTF_XUP, 2),
            };
            send(mouse(Some(area.locate(at)), flags, data))
        }
        Input::Wheel { x, y } => {
            (y == 0 || send(mouse(None, MOUSEEVENTF_WHEEL, y.into())))
                && (x == 0 || send(mouse(None, MOUSEEVENTF_HWHEEL, x.into())))
        }
        Input::Key { code, down } => send(key(code, down)),
    }
}

/// Màn hình đang tắt thì chỉ chuột nhúc nhích mới bật lên.
pub fn wake() {
    let mut small = mouse(None, MOUSEEVENTF_MOVE, 0);
    for step in [1, -1] {
        small.Anonymous.mi.dx = step;
        send(small);
    }
}

/// Nhận ra kiểu con trỏ đang hiện, để máy kia vẽ con trỏ của nó cho giống.
pub struct Pointer {
    known: Vec<(isize, Cursor)>,
    last: Cursor,
}

impl Pointer {
    pub fn new() -> Self {
        let all = [
            (IDC_ARROW, Cursor::Arrow),
            (IDC_IBEAM, Cursor::Text),
            (IDC_HAND, Cursor::Hand),
            (IDC_CROSS, Cursor::Cross),
            (IDC_SIZEWE, Cursor::LeftRight),
            (IDC_SIZENS, Cursor::UpDown),
            (IDC_SIZENWSE, Cursor::Falling),
            (IDC_SIZENESW, Cursor::Rising),
            (IDC_SIZEALL, Cursor::All),
            (IDC_NO, Cursor::No),
        ];
        // SAFETY: con trỏ có sẵn của hệ thống, không cần trả lại.
        let load = |name| unsafe { LoadCursorW(null_mut(), name) } as isize;
        Self { known: all.map(|(name, cursor)| (load(name), cursor)).to_vec(), last: Cursor::Arrow }
    }

    pub fn now(&mut self) -> Cursor {
        // SAFETY: cấu trúc đúng cỡ, sống qua lời gọi.
        let info = unsafe {
            let mut info: CURSORINFO = zeroed();
            info.cbSize = size_of::<CURSORINFO>() as u32;
            (GetCursorInfo(&mut info) != 0).then_some(info)
        };
        if let Some(info) = info.filter(|i| i.flags & CURSOR_SHOWING != 0) {
            let shape = info.hCursor as isize;
            self.last = self.known.iter().find(|k| k.0 == shape).map_or(Cursor::Arrow, |k| k.1);
        }
        self.last
    }
}
