//! Vào thẳng một terminal từ cửa sổ dòng lệnh đang có.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;
use x_agents_core::client::Incoming;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Event, Request, TermId};
use x_agents_lang::t;

/// Ctrl+\
const LEAVE: u8 = 0x1c;

#[allow(clippy::large_enum_variant)]
enum Input {
    Remote(Incoming),
    Keys(Vec<u8>),
}

/// Cửa sổ dòng lệnh ở chế độ thô: phím đi thẳng, không bị xử lý trước.
struct RawMode(tty::Mode);

impl RawMode {
    fn enter() -> Result<Self, String> {
        tty::raw().map(Self).ok_or_else(|| t!("The attach command must run in a terminal").into())
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        // Tắt mọi chế độ chương trình bên trong có thể đã bật, để shell của bạn không bị ảnh hưởng.
        let _ = std::io::stdout().write_all(
            b"\x1b[=0u\x1b[?1l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[?1049l\x1b[0m\x1b[0 q\x1b[?25h\r\n",
        );
        let _ = std::io::stdout().flush();
        tty::back(&self.0);
    }
}

#[cfg(unix)]
mod tty {
    pub type Mode = libc::termios;

    pub fn raw() -> Option<Mode> {
        // SAFETY: termios là dữ liệu thuần, `tcgetattr` điền đầy trước khi ta đọc.
        unsafe {
            let mut old: libc::termios = std::mem::zeroed();
            if libc::isatty(1) == 0 || libc::tcgetattr(0, &mut old) != 0 {
                return None;
            }
            let mut raw = old;
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(0, libc::TCSANOW, &raw);
            Some(old)
        }
    }

    pub fn back(old: &Mode) {
        // SAFETY: trả lại đúng cấu hình đã đọc lúc vào.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, old) };
    }

    pub fn size() -> (u16, u16) {
        // SAFETY: ioctl chỉ ghi vào `ws`.
        unsafe {
            let mut ws: libc::winsize = std::mem::zeroed();
            let known = libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0;
            if known { (ws.ws_col, ws.ws_row) } else { (80, 24) }
        }
    }
}

#[cfg(windows)]
mod tty {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::*;

    /// Chế độ cũ của đầu vào và đầu ra.
    pub type Mode = (u32, u32);

    fn ends() -> (HANDLE, HANDLE) {
        // SAFETY: chỉ hỏi tay nắm có sẵn của tiến trình.
        unsafe { (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE)) }
    }

    pub fn raw() -> Option<Mode> {
        let (input, output) = ends();
        let (mut old_in, mut old_out) = (0, 0);
        // SAFETY: hai số sống qua lời gọi; tay nắm không phải dòng lệnh thì hàm báo lỗi.
        unsafe {
            if GetConsoleMode(input, &mut old_in) == 0 || GetConsoleMode(output, &mut old_out) == 0 {
                return None;
            }
            SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT);
            let draw =
                ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN;
            SetConsoleMode(output, draw | ENABLE_WRAP_AT_EOL_OUTPUT);
            SetConsoleCP(65001);
            SetConsoleOutputCP(65001);
        }
        Some((old_in, old_out))
    }

    pub fn back(old: &Mode) {
        let (input, output) = ends();
        // SAFETY: trả lại đúng chế độ đã đọc lúc vào.
        unsafe {
            SetConsoleMode(input, old.0);
            SetConsoleMode(output, old.1);
        }
    }

    pub fn size() -> (u16, u16) {
        // SAFETY: `info` là dữ liệu thuần, hàm tự điền.
        unsafe {
            let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
            if GetConsoleScreenBufferInfo(ends().1, &mut info) == 0 {
                return (80, 24);
            }
            let w = info.srWindow;
            ((w.Right - w.Left + 1).max(1) as u16, (w.Bottom - w.Top + 1).max(1) as u16)
        }
    }
}

pub fn attach(paths: &Paths, term: TermId) -> Result<(), String> {
    let (tx, rx) = channel();
    let remote = tx.clone();
    let client = super::connect_with(paths, move |m| drop(remote.send(Input::Remote(m))))?;
    client.call(Request::TermText { term, lines: 1 })?;
    let raw = RawMode::enter()?;
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = std::io::stdin().read(&mut buf) {
            if tx.send(Input::Keys(buf[..n].to_vec())).is_err() {
                return;
            }
        }
    });
    let resize = |(cols, rows)| {
        client.call_then(Request::TermResize { term, cols, rows, cell: None, claim: true }, |_| {});
    };
    client.call(Request::TermAttach { term })?;
    // Xem trước rồi mới xin cỡ, để lúc thoát ra terminal trở về vừa khung của app.
    resize(tty::size());
    let end = pump(&rx, term, resize, |keys| client.input(term, keys).is_ok());
    drop(raw);
    println!("{end}");
    Ok(())
}

fn pump(
    rx: &Receiver<Input>,
    term: TermId,
    resize: impl Fn((u16, u16)),
    send: impl Fn(Vec<u8>) -> bool,
) -> String {
    let mut out = std::io::stdout().lock();
    let mut size = tty::size();
    loop {
        // Hỏi cỡ cửa sổ mỗi nhịp thì rẻ, và chạy được trên mọi hệ.
        let now = tty::size();
        if std::mem::replace(&mut size, now) != now {
            resize(now);
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Input::Keys(keys)) => {
                if let Some(at) = keys.iter().position(|&b| b == LEAVE) {
                    send(keys[..at].to_vec());
                    return t!("Left terminal {term}, it is still running.");
                }
                if !send(keys) {
                    return t!("Lost the connection to the daemon.").into();
                }
            }
            Ok(Input::Remote(Incoming::Data(id, bytes))) if id == term => {
                let _ = out.write_all(&bytes).and_then(|()| out.flush());
            }
            Ok(Input::Remote(Incoming::Picture(_))) => {}
            Ok(Input::Remote(Incoming::Event(event))) => match event {
                Event::TermReset { term: id, .. } if id == term => {
                    let _ = out.write_all(b"\x1b[?1049l\x1b[0m\x1b[2J\x1b[3J\x1b[H");
                }
                Event::TermExited { term: id, code, .. } if id == term => {
                    return t!("Terminal {term} has ended (code {code}).");
                }
                Event::TermClosed { term: id } if id == term => {
                    return t!("Terminal {term} was closed.");
                }
                _ => {}
            },
            Ok(Input::Remote(Incoming::Closed)) | Err(RecvTimeoutError::Disconnected) => {
                return t!("Lost the connection to the daemon.").into();
            }
            Ok(Input::Remote(_)) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
