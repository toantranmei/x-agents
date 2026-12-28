//! Cài đặt thuộc về máy chạy code: terminal mở ở máy nào thì theo cài đặt của máy đó.

use crate::disk::Tidy;
use crate::os;
use crate::paths::write_atomic;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Shell riêng: tên (`bash`) hoặc đường dẫn. Trống là shell của hệ thống.
    pub shell: String,
    /// Giữ máy không ngủ khi agent đang làm.
    pub awake: bool,
    /// Lịch tự dọn ổ đĩa.
    pub tidy: Tidy,
}

impl Default for Settings {
    fn default() -> Self {
        Self { shell: String::new(), awake: true, tidy: Tidy::default() }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self).map_err(io::Error::other)?)
    }
}

/// Đường dẫn đầy đủ của một shell, tìm theo `PATH` nếu chỉ có tên.
pub fn find_shell(name: &str, path: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    let missing = || t!("The shell \"{name}\" was not found on this machine");
    if Path::new(name).is_absolute() {
        return Some(PathBuf::from(name)).filter(|p| os::is_runnable(p)).ok_or_else(missing);
    }
    if name.is_empty() || name.contains(['/', '\\']) {
        return Err(if cfg!(windows) {
            t!("Enter a shell such as pwsh, cmd or wsl, or a full path").into()
        } else {
            t!("Enter a shell such as bash, or a full path such as /bin/bash").into()
        });
    }
    os::find_program(name, path).ok_or_else(missing)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn finds_shells_by_name_or_path() {
        assert_eq!(find_shell(" sh ", "/khong/co:/bin").unwrap(), Path::new("/bin/sh"));
        assert_eq!(find_shell("/bin/sh", "").unwrap(), Path::new("/bin/sh"));
        for bad in ["", "sh -l", "khong-co", "/bin", "/etc/passwd", "bin/sh"] {
            assert!(find_shell(bad, "/bin").is_err(), "{bad}");
        }
    }
}
