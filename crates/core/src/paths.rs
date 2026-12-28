//! Nơi x-agents để dữ liệu. `X_AGENTS_HOME` đổi được chỗ này (dùng cho test).

use std::io;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
}

impl Paths {
    pub fn from_env() -> io::Result<Self> {
        if let Some(dir) = std::env::var_os("X_AGENTS_HOME").filter(|d| !d.is_empty()) {
            return Ok(Self::at(dir));
        }
        let user = crate::os::home().ok_or_else(|| io::Error::other(t!("The user folder was not found")))?;
        settle(&user);
        Ok(Self::at(home_in(&user)))
    }

    pub fn at(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn socket(&self) -> PathBuf {
        self.home.join("daemon.sock")
    }

    pub fn lock(&self) -> PathBuf {
        self.home.join("daemon.lock")
    }

    pub fn log(&self) -> PathBuf {
        self.home.join("daemon.log")
    }

    pub fn projects(&self) -> PathBuf {
        self.home.join("projects.json")
    }

    pub fn layout(&self) -> PathBuf {
        self.home.join("layout.json")
    }

    pub fn settings(&self) -> PathBuf {
        self.home.join("settings.json")
    }

    /// Lệnh `x-agents` ở chỗ cố định, cho hook, agent và máy khác gọi vào.
    pub fn tool(&self) -> PathBuf {
        self.home.join("bin").join(crate::os::tool_name())
    }

    pub fn machines(&self) -> PathBuf {
        self.home.join("machines.json")
    }

    pub fn quick(&self) -> PathBuf {
        self.home.join("commands.json")
    }

    pub fn agents(&self) -> PathBuf {
        self.home.join("agents.json")
    }

    /// Phím tắt người dùng đã đổi.
    pub fn keys(&self) -> PathBuf {
        self.home.join("keys.json")
    }

    /// Hạn mức Claude báo về lần gần nhất.
    pub fn usage(&self) -> PathBuf {
        self.home.join("usage.json")
    }

    pub fn claude_settings(&self) -> PathBuf {
        self.home.join("claude.json")
    }

    /// Thay đổi đã bỏ, giữ 30 ngày để còn lấy lại.
    pub fn discarded(&self) -> PathBuf {
        self.home.join("discarded")
    }

    pub fn worktrees(&self) -> PathBuf {
        self.home.join("worktrees")
    }

    /// Tạo thư mục chính, chỉ chủ máy vào được: ai mở được socket là chạy được lệnh.
    pub fn ensure(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.home)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.home, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
}

/// Tên thư mục hồi app còn tên cũ.
pub(crate) const OLD_HOME: &str = ".xuong";

/// Chỗ để dữ liệu của người có thư mục `user`.
pub fn home_in(user: &Path) -> PathBuf {
    let (new, old) = (user.join(".x-agents"), user.join(OLD_HOME));
    if !new.exists() && old.is_dir() { old } else { new }
}

/// App từng có tên khác: mang dữ liệu sang chỗ mới. Có worktree nằm trong đó thì ở yên, vì git nhớ đường tuyệt đối tới
/// chúng. Trên Unix để lại đường tắt ở chỗ cũ, cho phần chạy nền và terminal đang mở. Windows đang có chương trình giữ
/// thư mục thì lần sau dời.
fn settle(user: &Path) {
    let (new, old) = (user.join(".x-agents"), user.join(OLD_HOME));
    let real = old.symlink_metadata().is_ok_and(|m| m.is_dir());
    if new.symlink_metadata().is_ok() || !real {
        return;
    }
    let pinned = std::fs::read_dir(old.join("worktrees")).is_ok_and(|mut all| {
        all.any(|dir| dir.is_ok_and(|d| std::fs::read_dir(d.path()).is_ok_and(|mut d| d.next().is_some())))
    });
    let moved = !pinned && std::fs::rename(&old, &new).is_ok();
    #[cfg(unix)]
    if moved {
        let _ = crate::os::symlink(&new, &old);
    }
    #[cfg(windows)]
    let _ = moved;
}

/// Ghi nguyên khối: mất điện giữa chừng thì còn bản cũ, không bao giờ có file nửa vời.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}", std::process::id()));
    let tmp = path.with_file_name(name);
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn data_from_the_old_name_moves_once() {
        let user = std::env::temp_dir().join(format!("x-agents-ten-cu-{}", std::process::id()));
        std::fs::create_dir_all(user.join(".xuong/worktrees/du-an/nhanh")).unwrap();
        std::fs::write(user.join(".xuong/projects.json"), "1").unwrap();
        settle(&user);
        assert_eq!(home_in(&user), user.join(".xuong"), "stays while there are worktrees");
        std::fs::remove_dir(user.join(".xuong/worktrees/du-an/nhanh")).unwrap();
        settle(&user);
        settle(&user);
        assert_eq!(home_in(&user), user.join(".x-agents"));
        assert_eq!(std::fs::read(user.join(".x-agents/projects.json")).unwrap(), b"1");
        // Đường cũ vẫn dùng được, và trỏ đúng chỗ mới.
        assert!(user.join(".xuong/worktrees/du-an").is_dir());
        assert_eq!(std::fs::read_link(user.join(".xuong")).unwrap(), user.join(".x-agents"));
        std::fs::remove_dir_all(&user).unwrap();
    }
}
