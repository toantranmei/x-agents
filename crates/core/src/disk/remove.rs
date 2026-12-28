//! Xoá nhanh: đổi tên cho biến khỏi mắt ngay, rồi nhiều luồng xoá thật ở phía sau.

use crate::os;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Vào Thùng rác của máy, lấy lại được. Ổ đĩa chỉ trống ra khi bạn dọn Thùng rác.
    Trash,
    /// Xoá hẳn, trả chỗ ngay.
    Forever,
    /// Dọn rác: mỗi thứ theo cách của nó, đồ của bạn vào Thùng rác, còn lại xoá hẳn.
    Clean,
}

const LEAVING: &str = "dang-xoa";

pub fn run(path: &Path, how: How, home: &Path) -> Result<(), String> {
    if how == How::Trash {
        return os::to_trash(path);
    }
    if cfg!(windows) && path.ends_with("$Recycle.Bin") {
        return os::empty_trash();
    }
    let aside = home.join(LEAVING);
    let _ = std::fs::create_dir_all(&aside);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let to = aside.join(now.to_string());
    // Khác ổ đĩa thì không đổi tên sang được: xoá tại chỗ.
    let target = if std::fs::rename(path, &to).is_ok() { to } else { path.to_owned() };
    if target != path {
        std::thread::spawn(move || raze(&target));
        return Ok(());
    }
    raze(&target).map_err(|e| t!("not fully deleted: {e}"))
}

/// Xoá nốt những gì dang dở khi daemon bị tắt giữa chừng.
pub fn sweep(home: &Path) {
    for entry in std::fs::read_dir(home.join(LEAVING)).into_iter().flatten().flatten() {
        let _ = raze(&entry.path());
    }
}

/// Hệ điều hành bắt các lệnh xoá trong cùng một thư mục xếp hàng, nên chia việc theo thư mục mới nhanh.
pub fn raze(path: &Path) -> std::io::Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return std::fs::remove_file(path);
    }
    let mut dirs: Vec<PathBuf> = vec![path.to_owned()];
    // Mở dần từng tầng cho tới khi đủ việc cho mọi luồng.
    let mut leaves = Vec::new();
    while !dirs.is_empty() && dirs.len() + leaves.len() < 128 {
        let mut next = Vec::new();
        for dir in dirs {
            let inside: Vec<PathBuf> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect();
            if inside.is_empty() { leaves.push(dir) } else { next.extend(inside) }
        }
        dirs = next;
    }
    leaves.extend(dirs);
    let work = std::sync::Mutex::new(leaves);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let next = work.lock().unwrap_or_else(|e| e.into_inner()).pop();
                    let Some(dir) = next else { return };
                    let _ = std::fs::remove_dir_all(dir);
                }
            });
        }
    });
    unlock(path);
    // Còn lại các thư mục mẹ và file lẻ. Trên Windows file đang bị giữ thì thử lại vài lần.
    let mut last = Ok(());
    for wait in [0, 200, 1000, 3000] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        last = std::fs::remove_dir_all(path);
        if last.is_ok() || !path.exists() {
            return Ok(());
        }
    }
    last
}

/// Kho thư viện của Go để thư mục ở chế độ chỉ đọc, không mở khoá thì không xoá được gì bên trong.
#[cfg(unix)]
fn unlock(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut open = vec![path.to_owned()];
    while let Some(dir) = open.pop() {
        let Ok(meta) = dir.symlink_metadata() else { continue };
        if meta.permissions().mode() & 0o700 != 0o700 {
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let inside = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        open.extend(inside.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
    }
}

#[cfg(not(unix))]
fn unlock(_: &Path) {}
