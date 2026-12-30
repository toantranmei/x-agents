//! Thư mục, nhật ký và vài việc vặt dùng chung.

use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use x_agents_lang::t;

pub const TITLE: &str = "X Agents · Host";

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Chạy như dịch vụ thì dữ liệu nằm ở chỗ khác. Phải gọi trước mọi thứ khác.
pub fn live_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

pub fn folder() -> &'static Path {
    FOLDER.get_or_init(|| {
        let base = std::env::var_os("X_AGENTS_HOME").map(PathBuf::from);
        base.or_else(|| std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("x-agents")))
            .unwrap_or_else(|| std::env::temp_dir().join("x-agents"))
    })
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| t!("Home PC").into())
}

pub fn alarm(text: &str) {
    // SAFETY: hai chuỗi đều kết thúc bằng 0 và sống qua lời gọi.
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide(TITLE).as_ptr(), MB_OK | MB_ICONERROR) };
}

/// Ghi vài dòng để biết máy này chụp và nén bằng gì, khi cần tìm lỗi từ xa.
pub fn log(line: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(folder());
    let file = folder().join("nhat-ky.txt");
    let big = std::fs::metadata(&file).is_ok_and(|m| m.len() > 200_000);
    let opened = std::fs::OpenOptions::new().create(true).append(!big).write(true).truncate(big).open(file);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let _ = opened.and_then(|mut f| writeln!(f, "{at} {line}"));
}

/// Chương trình không có màn hình lệnh, nên lỗi phải hiện thành hộp thoại và ghi ra file. Dịch vụ chạy ngầm
/// thì không có ai để xem hộp thoại.
pub fn speak_up_on_crash(aloud: bool) {
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(folder());
        let file = folder().join("loi.txt");
        let _ = std::fs::write(&file, format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        if aloud {
            alarm(&t!(
                "X Agents ran into an error and has to stop.\n\n{info}\n\nDetails: {}",
                file.display()
            ));
        }
    }));
}

/// Dấu của bản đang chạy, để biết dịch vụ có đang dùng bản cũ không.
pub fn build() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| std::env::current_exe().map(|exe| build_of(&exe)).unwrap_or_default())
}

pub fn build_of(exe: &Path) -> String {
    let bytes = std::fs::read(exe).unwrap_or_default();
    let hash =
        bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

/// Lỗi gần nhất của hệ thống, bằng chữ.
pub fn why(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}
