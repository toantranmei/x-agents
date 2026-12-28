//! Chỗ nào không được xoá từ x-agents. Nghi ngờ thì chặn: người dùng luôn còn Finder hay Explorer.

use std::ffi::OsStr;
use std::path::{Component, Path};
use x_agents_lang::t;

/// App tự quản những gói này, moi file bên trong ra là hỏng cả thư viện.
const PACKED: &[&str] = &[
    "photoslibrary",
    "musiclibrary",
    "tvlibrary",
    "aplibrary",
    "imovielibrary",
    "fcpbundle",
    "logicx",
    "band",
    "app",
    "xcodeproj",
    "xcarchive",
    "vmwarevm",
    "pvm",
    "utm",
    "sparsebundle",
    "framework",
];
/// Trong số đó, những gói mà mất là mất ảnh, nhạc, phim của bạn.
const PRECIOUS: &[&str] = &["photoslibrary", "musiclibrary", "tvlibrary", "aplibrary", "imovielibrary"];

fn is_one_of(name: &OsStr, list: &[&str]) -> bool {
    Path::new(name).extension().is_some_and(|e| list.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Thư mục mà người dùng thấy như một file.
pub fn is_package(name: &OsStr) -> bool {
    cfg!(any(target_os = "macos", test)) && is_one_of(name, PACKED)
}

/// `None` là được phép; có chữ là vì sao không.
pub fn locked(path: &Path, home: &Path) -> Option<&'static str> {
    fn not_ours() -> &'static str {
        t!("belongs to the system or another app")
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) || !path.is_absolute()
    {
        return Some(t!("unusual path"));
    }
    if home.starts_with(path) {
        return Some(t!("is the home folder"));
    }
    let parts: Vec<&OsStr> = path.iter().collect();
    if parts.iter().any(|p| *p == ".git") {
        return Some(t!("is inside a git repository"));
    }
    if parts.iter().rev().skip(1).any(|p| is_package(p)) {
        return Some(t!("is inside an app package"));
    }
    if is_package(parts.last()?) && is_one_of(parts.last()?, PRECIOUS) {
        return Some(t!("is a photo, music or movie library"));
    }
    let Ok(rel) = path.strip_prefix(home) else {
        // Ngoài thư mục nhà chỉ cho đụng vào ổ cắm thêm, từ bên trong ổ đó trở đi.
        let outside = if cfg!(windows) {
            let system = std::env::var_os("SystemDrive").unwrap_or_else(|| "C:".into());
            let own = path.components().next().is_some_and(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .eq_ignore_ascii_case(&system.to_string_lossy())
            });
            // Trên ổ hệ thống, `C:/Du an` là của bạn, còn mấy thư mục này và file nằm ngay ở gốc thì không.
            const SYSTEM: &[&str] =
                &["windows", "users", "programdata", "recovery", "perflogs", "boot", "efi", "msocache"];
            let top = parts.get(2).map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
            let system = SYSTEM.contains(&&*top)
                || ["program files", "$", "windows.old", "system volume"].iter().any(|s| top.starts_with(s));
            parts.len() >= if own { 4 } else { 3 } && !(own && system) && !top.starts_with('$')
        } else {
            // App do bạn cài: như kéo vào Thùng rác trong Finder. App của Apple nằm ở `/System`.
            (path.starts_with("/Applications") && parts.len() == 3 && is_package(path.file_name()?))
                || ["/Volumes", "/media", "/mnt"].iter().any(|m| path.starts_with(m)) && parts.len() >= 4
        };
        return (!outside).then_some(not_ours());
    };
    let rel: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let rel: Vec<&str> = rel.iter().map(String::as_str).collect();
    match rel[..] {
        // Thư mục cấu hình, khoá và lịch sử: mở đầu bằng dấu chấm.
        [first, ..] if first.starts_with('.') && first != ".Trash" => {
            Some(t!("holds a program's settings or keys"))
        }
        [".Trash", ..] => Some(t!("is in the Trash")),
        ["Library", "Caches" | "Logs", _, ..] if cfg!(not(windows)) => None,
        ["Library", "Developer", _, _, ..] if cfg!(not(windows)) => None,
        ["Library", "Application Support", "MobileSync", "Backup", _] if cfg!(not(windows)) => None,
        ["Library", ..] if cfg!(not(windows)) => Some(not_ours()),
        ["AppData", "Local", "Temp", _, ..] if cfg!(windows) => None,
        ["AppData", ..] if cfg!(windows) => Some(not_ours()),
        [one] if BASE.iter().any(|b| b.eq_ignore_ascii_case(one)) => {
            Some(t!("is a main folder, open it and choose inside"))
        }
        _ => None,
    }
}

const BASE: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Movies",
    "Music",
    "Pictures",
    "Public",
    "Videos",
    "Applications",
    "OneDrive",
    "Favorites",
    "Contacts",
    "Links",
    "Saved Games",
    "Searches",
    "3D Objects",
];

#[cfg(all(test, unix))]
mod tests {
    use super::locked;
    use std::path::Path;

    #[test]
    fn only_your_own_files_can_go() {
        let at = |p: &str| locked(Path::new(p), Path::new("/Users/toan"));
        for free in [
            "/Users/toan/Downloads/phim.mp4",
            "/Users/toan/Codes/cu",
            "/Users/toan/Library/Caches/Homebrew",
            "/Users/toan/Library/Developer/Xcode/DerivedData",
            "/Users/toan/May ao.utm",
            "/Volumes/USB/anh",
            "/Applications/A.app",
        ] {
            assert_eq!(at(free), None, "{free}");
        }
        for kept in [
            "/",
            "/Users",
            "/Users/toan",
            "/Users/toan/Downloads",
            "/Users/toan/Library",
            "/Users/toan/.ssh/id",
            "/Users/toan/.claude/projects",
            "/Users/toan/.x-agents-khoa/khoa",
            "/Users/toan/Library/Keychains/x",
            "/Users/toan/Library/Caches",
            "/Users/toan/Pictures/A.photoslibrary",
            "/Users/toan/Pictures/A.photoslibrary/originals/1.heic",
            "/Users/toan/May ao.utm/Data/o.qcow2",
            "/Users/toan/Codes/web/.git/objects",
            "/Users/khac/a",
            "/Applications",
            "/Applications/A.app/Contents",
            "/System",
            "/Volumes/USB",
            "/Users/toan/../khac/a",
            "Downloads/a",
        ] {
            assert!(at(kept).is_some(), "{kept}");
        }
    }
}
