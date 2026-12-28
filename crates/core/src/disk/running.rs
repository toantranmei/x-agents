//! App nào đang mở, đóng nó tử tế, rồi mở lại. Xoá kho tạm của một app đang chạy thì nó ghi lại ngay, có khi hỏng.

use crate::os;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use x_agents_lang::t;

/// Chờ chừng này cho app tự đóng. Lâu hơn thường là nó đang hỏi "có lưu không?".
const PATIENCE: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub name: String,
    /// Thứ để mở lại: gói `.app` trên Mac, file chạy ở nơi khác.
    pub path: PathBuf,
    pub pids: Vec<u32>,
    /// Mọi tên mà thư mục dữ liệu của app có thể mang, viết thường.
    known_as: Vec<String>,
}

impl Open {
    /// Thư mục mang tên này có phải của app không.
    pub fn owns(&self, folder: &str) -> bool {
        let folder = folder.to_lowercase();
        self.known_as.iter().any(|k| {
            // "com.a.b.ShipIt" là của "com.a.b", còn "Code Helper" thì không chắc là của "Code".
            folder == *k || (k.matches('.').count() >= 2 && folder.starts_with(&format!("{k}.")))
        })
    }
}

/// Các app có cửa sổ đang mở, trừ chính x-agents.
pub fn list() -> Vec<Open> {
    let mut out: Vec<Open> = Vec::new();
    for (pid, exe) in os::programs() {
        let Some((path, name, mut known_as)) = describe(&exe) else { continue };
        if name.to_lowercase().starts_with("x-agents") || name == "Xuong" || pid == std::process::id() {
            continue;
        }
        if let Some(same) = out.iter_mut().find(|o| o.path == path) {
            same.pids.push(pid);
            continue;
        }
        known_as.push(name.clone());
        known_as.iter_mut().for_each(|k| *k = k.to_lowercase());
        out.push(Open { name, path, pids: vec![pid], known_as });
    }
    out
}

#[cfg(target_os = "macos")]
fn describe(exe: &Path) -> Option<(PathBuf, String, Vec<String>)> {
    // Các tiến trình phụ nằm trong gói con bên trong gói lớn: tính cho gói ngoài cùng.
    let bundle = exe.ancestors().filter(|p| p.extension().is_some_and(|e| e == "app")).last()?;
    if bundle.starts_with("/System") {
        return None;
    }
    let about = super::apps::about(bundle)?;
    Some((bundle.to_owned(), about.name, vec![about.id, about.short]))
}

#[cfg(not(target_os = "macos"))]
fn describe(exe: &Path) -> Option<(PathBuf, String, Vec<String>)> {
    let name = exe.file_stem()?.to_string_lossy().into_owned();
    // Windows: `…/Programs/slack/app-4.1/slack.exe`, Chrome: `…/Google/Chrome/Application/chrome.exe`.
    let system = ["/usr/lib/systemd", "/usr/libexec", "/usr/sbin", "C:/Windows", "C:/windows"];
    if system.iter().any(|s| exe.starts_with(s)) {
        return None;
    }
    let line: Vec<String> = exe.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let maker = line.windows(2).find(|w| w[0].eq_ignore_ascii_case("google")).map(|w| w.join(" "));
    Some((os::slashed(exe), name, maker.into_iter().collect()))
}

/// Nhờ app tự đóng và chờ. Không bao giờ ép: có thể còn việc chưa lưu.
pub fn close(app: &Open) -> Result<(), String> {
    os::ask_to_quit(&app.pids);
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if !app.pids.iter().any(|p| os::is_alive(*p as i32)) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(t!("{} would not close, it may have unsaved work", app.name))
}

pub fn reopen(app: &Open) {
    os::open_app(&app.path);
}
