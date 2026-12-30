//! Những chỗ mỗi hệ điều hành làm một kiểu. Phần còn lại của lõi không cần biết đang chạy ở đâu.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as own;
#[cfg(any(windows, test))]
pub(crate) mod store;
#[cfg(windows)]
pub mod uninstall;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as own;

pub use own::{
    Asleep, Listener, Running, Stream, console_host, cwd_of, detach, end, find_program, foreground, into_std,
    is_runnable, login_shell, memory, programs_seen, quiet, shell_args, shell_line, symlink, talk_to,
    tool_dirs, tool_name, weigh_file,
};
#[cfg(windows)]
pub(crate) use own::{OLD_WINDOWS, SYSTEM, clean_system, installed, program};
pub(crate) use own::{
    ask_to_quit, delete_as_admin, empty_trash, end_group, hidden_id, holder_of, is_alive, is_online_only,
    names_of, open_app, own_bytes, programs, same_file, to_trash, trash,
};
#[cfg(target_os = "macos")]
pub(crate) use own::{last_used, trash_as_admin};

#[cfg(windows)]
pub(crate) use own::secret;
/// Cỡ và chỗ trống của ổ chứa `path`.
pub use own::volume;

/// Thư mục riêng của người dùng.
pub fn home() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) { set("USERPROFILE").or_else(|| set("HOME")).map(|p| slashed(&p)) } else { set("HOME") }
}

/// Đường dẫn thật, đã theo hết liên kết. Trên Windows luôn viết bằng `/`, để app ở máy Mac cũng hiểu.
pub fn real(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize().map(|p| slashed(&p))
}

/// Windows viết đường dẫn thật là `\\?\C:\…`, mà git và phần lớn chương trình không nhận kiểu đó.
pub fn slashed(path: &Path) -> PathBuf {
    if !cfg!(windows) {
        return path.to_owned();
    }
    let text = path.to_string_lossy();
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    };
    PathBuf::from(text.replace('\\', "/"))
}

/// Nối thêm thư mục vào biến `PATH` theo cách viết của hệ.
pub fn join_dirs(dirs: impl IntoIterator<Item = PathBuf>) -> String {
    let dirs = dirs.into_iter().filter(|d| std::env::join_paths([d]).is_ok());
    std::env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Một chương trình đang chạy của chính người dùng này.
#[derive(Clone, Debug)]
pub struct Seen {
    pub pid: u32,
    pub parent: u32,
    pub started: u64,
    pub name: String,
    pub line: String,
    /// Tổng thời gian CPU đã dùng, tính bằng phần triệu giây.
    pub cpu: u64,
    pub memory: u64,
    pub cwd: Option<PathBuf>,
}

/// Chương trình đang chạy trong một terminal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foreground {
    /// Số đại diện, đổi khi chương trình đổi.
    pub id: i32,
    /// Chỉ có mỗi shell, không chạy gì.
    pub at_shell: bool,
    pub name: Option<String>,
}
