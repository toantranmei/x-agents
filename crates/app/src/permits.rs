//! Quyền riêng tư của macOS: app đang có gì, và xin thêm thế nào.
//!
//! Terminal và agent chạy trong x-agents thì macOS tính mọi việc chúng làm là của x-agents. Nên quyền phải cấp cho
//! app này, và thiếu quyền thì lệnh bên trong chỉ báo "Operation not permitted" mà không ai hiểu vì sao.

use objc2::msg_send;
use objc2::runtime::{AnyClass, Bool};
use objc2_foundation::{NSBundle, NSString};
use std::io::Read;
use std::net::UdpSocket;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permit {
    Disk,
    Hands,
    Screen,
    Mic,
    Camera,
    Network,
    Apps,
    Robot,
    Tools,
    Notices,
}

pub const ALL: [Permit; 10] = [
    Permit::Disk,
    Permit::Notices,
    Permit::Network,
    Permit::Hands,
    Permit::Screen,
    Permit::Mic,
    Permit::Camera,
    Permit::Apps,
    Permit::Robot,
    Permit::Tools,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    /// Chưa hỏi lần nào: bấm là macOS hiện hộp hỏi.
    Fresh,
    /// macOS không cho app nào biết.
    Hidden,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// Đọc thử một file mà chỉ app có toàn quyền ổ đĩa mới đọc được. Không dùng gì trong đó.
pub fn reads_everything() -> State {
    let own = x_agents_core::os::home().map(|h| h.join("Library/Application Support/com.apple.TCC/TCC.db"));
    let shared = std::path::PathBuf::from("/Library/Application Support/com.apple.TCC/TCC.db");
    for file in own.into_iter().chain([shared]) {
        match std::fs::File::open(&file).and_then(|mut f| f.read(&mut [0u8; 1])) {
            Ok(_) => return State::On,
            Err(e) if e.raw_os_error() == Some(1) => return State::Off,
            Err(_) => {}
        }
    }
    State::Hidden
}

fn media(kind: Permit) -> &'static str {
    if kind == Permit::Mic { "soun" } else { "vide" }
}

/// Xin micro hay camera mà app không khai lý do trong Info.plist thì macOS tắt luôn app.
fn is_declared(kind: Permit) -> bool {
    let key = if kind == Permit::Mic { "NSMicrophoneUsageDescription" } else { "NSCameraUsageDescription" };
    NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str(key)).is_some()
}

fn devices() -> Option<&'static AnyClass> {
    AnyClass::get(c"AVCaptureDevice")
}

pub fn state(kind: Permit) -> State {
    match kind {
        Permit::Disk => reads_everything(),
        Permit::Hands => {
            if crate::desk::grab::allowed() {
                State::On
            } else {
                State::Off
            }
        }
        // SAFETY: hàm chỉ hỏi.
        Permit::Screen => {
            if unsafe { CGPreflightScreenCaptureAccess() } {
                State::On
            } else {
                State::Off
            }
        }
        Permit::Mic | Permit::Camera => {
            let Some(devices) = devices().filter(|_| is_declared(kind)) else { return State::Hidden };
            let what = NSString::from_str(media(kind));
            // SAFETY: phương thức của lớp, nhận một chuỗi, trả về một số nguyên.
            let said: isize = unsafe { msg_send![devices, authorizationStatusForMediaType: &*what] };
            match said {
                0 => State::Fresh,
                3 => State::On,
                _ => State::Off,
            }
        }
        Permit::Notices if crate::bell::is_blocked() => State::Off,
        Permit::Notices => State::On,
        Permit::Network | Permit::Apps | Permit::Robot | Permit::Tools => State::Hidden,
    }
}

/// Xin nếu xin được, rồi mở đúng trang trong Cài đặt hệ thống. Quyền đã bị từ chối thì chỉ người dùng bật lại được.
pub fn ask(kind: Permit) {
    match (kind, state(kind)) {
        (Permit::Mic | Permit::Camera, State::Fresh) => {
            let Some(devices) = devices() else { return };
            let what = NSString::from_str(media(kind));
            let done = block2::RcBlock::new(|_: Bool| {});
            // SAFETY: phương thức của lớp, nhận một chuỗi và một khối; hệ thống tự giữ khối tới khi gọi xong.
            let () =
                unsafe { msg_send![devices, requestAccessForMediaType: &*what, completionHandler: &*done] };
        }
        (Permit::Hands, State::Off) => {
            crate::desk::grab::ask();
            open(kind);
        }
        (Permit::Screen, State::Off) => {
            // SAFETY: hàm chỉ hiện hộp hỏi, lần đầu mỗi bản cài.
            unsafe { CGRequestScreenCaptureAccess() };
            open(kind);
        }
        (Permit::Network, _) => {
            knock();
            open(kind);
        }
        _ => open(kind),
    }
}

/// Gửi một gói nhỏ trong mạng nhà: đó là lúc macOS hỏi về quyền mạng nội bộ.
fn knock() {
    let sent = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(&[0; 12], "224.0.0.251:5353"));
    if let Err(e) = sent {
        eprintln!("local network: {e}");
    }
}

pub fn open(kind: Permit) {
    let page = match kind {
        Permit::Disk => "Privacy_AllFiles",
        Permit::Hands => "Privacy_Accessibility",
        Permit::Screen => "Privacy_ScreenCapture",
        Permit::Mic => "Privacy_Microphone",
        Permit::Camera => "Privacy_Camera",
        Permit::Network => "Privacy_LocalNetwork",
        Permit::Apps => "Privacy_AppBundles",
        Permit::Robot => "Privacy_Automation",
        Permit::Tools => "Privacy_DevTools",
        Permit::Notices => "",
    };
    let page = match page {
        "" => {
            let id = NSBundle::mainBundle().bundleIdentifier().map(|i| i.to_string()).unwrap_or_default();
            format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}")
        }
        page => format!("x-apple.systempreferences:com.apple.preference.security?{page}"),
    };
    let _ = std::process::Command::new("/usr/bin/open").arg(page).spawn().map(|mut c| {
        std::thread::spawn(move || c.wait());
    });
}
