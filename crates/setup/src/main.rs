//! `x-agents-setup.exe`: mở lên là cài rồi chạy app, không hỏi gì. Cài đè lên bản đang có cũng được, kể cả khi nó
//! đang chạy: terminal không mất.

#![cfg_attr(windows, windows_subsystem = "windows")]

include!(concat!(env!("OUT_DIR"), "/goi.rs"));

#[cfg(windows)]
fn main() {
    if let Err(why) = windows::install() {
        // Cài bằng dòng lệnh thì ghi lý do ra file để `scripts/install.ps1` in lại, thay vì mở hộp thoại.
        let told = std::env::var_os("X_AGENTS_SETUP_LOG").is_some_and(|to| std::fs::write(to, &why).is_ok());
        if !told {
            windows::alarm(&format!("Chưa cài được x-agents.\n\n{why}"));
        }
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    println!("Bộ cài này chỉ dành cho Windows, đang mang {} file.", FILES.len());
}

#[cfg(windows)]
mod windows {
    use super::FILES;
    use std::path::PathBuf;
    use std::process::Command;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use x_agents_update::{LATEST, News, Place};

    pub fn alarm(text: &str) {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: hai chuỗi kết thúc bằng 0 và sống qua lời gọi.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide(text).as_ptr(),
                wide("x-agents").as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }

    fn folder(name: &str) -> Result<PathBuf, String> {
        std::env::var_os(name).map(PathBuf::from).ok_or_else(|| format!("Windows không cho biết {name}."))
    }

    fn carried(name: &str) -> Option<&'static [u8]> {
        FILES.iter().find(|(n, _)| *n == name).map(|(_, bytes)| *bytes)
    }

    pub fn install() -> Result<(), String> {
        let sealed = carried(LATEST).ok_or("File cài này rỗng.")?;
        let news =
            News::open(sealed, &x_agents_update::key().ok_or("File cài này không có khoá phát hành.")?)?;
        let place = Place { root: folder("LOCALAPPDATA")?.join(r"Programs\x-agents") };
        let user = folder("USERPROFILE")?;
        // App từng tên khác, và dữ liệu có thể chưa dời sang chỗ mới.
        let home = [".x-agents", ".xuong"].map(|n| user.join(n)).into_iter().find(|h| h.is_dir());
        let home = home.unwrap_or_else(|| user.join(".x-agents"));
        std::fs::create_dir_all(&place.root).map_err(|e| format!("{}: {e}", place.root.display()))?;
        let pieces = news.pieces()?.to_vec();
        x_agents_update::install(&place, &home, &news, sealed, |sum| {
            let piece = pieces.iter().find(|p| p.sha256 == sum).ok_or("Tờ khai thiếu file.")?;
            let packed = carried(&piece.whole.name).ok_or("File cài bị thiếu ruột.")?;
            x_agents_update::unpack(packed, piece.size, sum)
        })?;
        let run = |file: &str, words: &[&str]| {
            let mut command = Command::new(place.root.join(file));
            command.args(words).current_dir(&place.root);
            command
        };
        let done = run("may-nha.exe", &["--dang-ky"]).status().map_err(|e| e.to_string())?;
        if !done.success() {
            return Err("Đã chép xong nhưng chưa ghi được vào Windows.".into());
        }
        // Phần chạy nền đang chạy thì đổi bản luôn, terminal vẫn sống. Không đổi được thì app sẽ lo.
        run("x-agents.exe", &[]).spawn().map(drop).map_err(|e| e.to_string())
    }
}
