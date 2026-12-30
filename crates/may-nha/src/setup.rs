//! Ghi tên x-agents vào Windows: lối tắt, danh sách ứng dụng đã cài, lệnh `x-agents` trong terminal; và gỡ sạch chúng.
//! Mọi thứ nằm trong phần riêng của người dùng nên không cần quyền quản trị.

use crate::place::{alarm, why, wide};
use crate::service;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::GUID;
use x_agents_lang::t;

type Res<T> = Result<T, String>;

pub const REGISTER: &str = "--dang-ky";
pub const REMOVE: &str = "--go-cai-dat";

const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\x-agents";
const TOAST: &str = r"Software\Classes\AppUserModelId\x-agents";
const ENVIRONMENT: &str = "Environment";

fn known(which: &GUID) -> Option<PathBuf> {
    let mut text = null_mut();
    // SAFETY: hệ thống cấp chuỗi kết thúc bằng 0; đọc xong thì trả lại.
    unsafe {
        if SHGetKnownFolderPath(which, 0, null_mut(), &mut text) < 0 {
            return None;
        }
        let long = (0..).take_while(|i| *text.add(*i) != 0).count();
        let folder = String::from_utf16_lossy(std::slice::from_raw_parts(text, long));
        CoTaskMemFree(text.cast());
        Some(folder.into())
    }
}

fn root() -> Res<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = exe.parent().filter(|r| r.join("x-agents.exe").is_file());
    root.map(Path::to_owned).ok_or_else(|| t!("x-agents.exe is not next to this program.").into())
}

/// Tên lối tắt trước bản 0.1.9.
const OLD_LINK: &str = "x-agents.lnk";

fn links() -> Vec<PathBuf> {
    [&FOLDERID_Programs, &FOLDERID_Desktop]
        .into_iter()
        .filter_map(known)
        .map(|d| d.join("X Agents.lnk"))
        .collect()
}

fn link(at: &Path, exe: &Path) -> windows::core::Result<()> {
    // SAFETY: các chuỗi sống qua lời gọi; đối tượng tự trả lại khi hết dùng.
    unsafe {
        let made: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        made.SetPath(&HSTRING::from(exe.as_os_str()))?;
        made.SetDescription(&HSTRING::from(t!("Projects, worktrees, terminals and remote machines")))?;
        made.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

fn write(key: &str, name: &str, value: &str, kind: u32) -> Res<()> {
    let value = wide(value);
    // SAFETY: các chuỗi sống qua lời gọi, độ dài tính theo byte.
    let done = unsafe {
        let (key, name) = (wide(key), wide(name));
        let long = (value.len() * 2) as u32;
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, value.as_ptr().cast(), long)
    };
    if done == ERROR_SUCCESS { Ok(()) } else { Err(t!("Could not write the registry {key}: error {done}")) }
}

fn number(key: &str, name: &str, value: u32) {
    // SAFETY: như trên.
    unsafe {
        let (key, name) = (wide(key), wide(name));
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_DWORD,
            (&raw const value).cast(),
            4,
        );
    }
}

/// Giá trị và kiểu của nó. Không mở rộng `%BIẾN%`, để ghi lại y nguyên.
fn read(key: &str, name: &str) -> Option<(String, u32)> {
    let mut text = vec![0u16; 32 * 1024];
    let (mut long, mut kind) = ((text.len() * 2) as u32, 0);
    // SAFETY: vùng nhớ đúng cỡ đã khai.
    let done = unsafe {
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let (key, name) = (wide(key), wide(name));
        let into = text.as_mut_ptr().cast();
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, &mut kind, into, &mut long)
    };
    let end = text.iter().position(|c| *c == 0).unwrap_or(0);
    (done == ERROR_SUCCESS).then(|| (String::from_utf16_lossy(&text[..end]), kind))
}

/// Thêm hoặc bỏ thư mục lệnh trong `PATH` của người dùng, không đụng tới những mục khác.
fn put_on_path(bin: &Path, on: bool) -> Res<()> {
    let bin = bin.to_string_lossy();
    // Đọc không ra thì thôi: ghi đè lên một `PATH` mình không đọc được là xoá sạch nó.
    let (now, kind) = match read(ENVIRONMENT, "Path") {
        Some(found) => found,
        None if has(ENVIRONMENT, "Path") => return Err(t!("Could not read PATH.").into()),
        None => (String::new(), REG_EXPAND_SZ),
    };
    let mut all: Vec<&str> =
        now.split(';').filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case(&bin)).collect();
    if on {
        all.push(&bin);
    }
    let next = all.join(";");
    if next != now.trim_end_matches(';') {
        write(ENVIRONMENT, "Path", &next, kind)?;
        let what = wide(ENVIRONMENT);
        // SAFETY: chuỗi sống qua lời gọi; chờ tối đa một giây mỗi cửa sổ.
        unsafe {
            let (all, note) = (HWND_BROADCAST, WM_SETTINGCHANGE);
            SendMessageTimeoutW(all, note, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 1000, null_mut());
        }
    }
    Ok(())
}

fn has(key: &str, name: &str) -> bool {
    // SAFETY: chỉ hỏi có hay không.
    unsafe {
        let (key, name) = (wide(key), wide(name));
        let (none, zero) = (null_mut(), null_mut());
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_ANY, null_mut(), none, zero)
            == ERROR_SUCCESS
    }
}

/// Gọi lại bao nhiêu lần cũng được: sau mỗi lần cập nhật app gọi để số phiên bản trong Windows đúng theo.
pub fn register() -> Res<()> {
    let root = root()?;
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let first = read(LISTED, "DisplayVersion").is_none();
    let app = root.join("x-agents.exe");
    let version = x_agents_update::Place { root: root.clone() }.version();
    let version = version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
    let size = ["x-agents.exe", "may-nha.exe", "bin/x-agents.exe"]
        .map(|f| root.join(f).metadata().map_or(0, |m| m.len()));
    write(LISTED, "DisplayName", "X Agents", REG_SZ)?;
    write(LISTED, "DisplayVersion", &version, REG_SZ)?;
    write(LISTED, "Publisher", "Toan Tran", REG_SZ)?;
    write(LISTED, "DisplayIcon", &app.to_string_lossy(), REG_SZ)?;
    write(LISTED, "InstallLocation", &root.to_string_lossy(), REG_SZ)?;
    write(LISTED, "UninstallString", &format!("\"{}\" {REMOVE}", own.display()), REG_SZ)?;
    number(LISTED, "EstimatedSize", (size.iter().sum::<u64>() / 1024) as u32);
    number(LISTED, "NoModify", 1);
    number(LISTED, "NoRepair", 1);
    // Lối tắt tên cũ còn đó thì đổi tên, không tạo thêm cái thứ hai.
    for at in links().into_iter().filter(|at| !at.exists()) {
        let _ = std::fs::rename(at.with_file_name(OLD_LINK), &at);
    }
    // Người dùng đã xoá lối tắt thì cập nhật không được mọc lại.
    if first {
        // SAFETY: luồng này chưa mở COM kiểu khác.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for at in links() {
            link(&at, &app).map_err(|e| t!("Could not create the shortcut: {e}"))?;
        }
        put_on_path(&root.join("bin"), true)?;
    }
    Ok(())
}

fn quiet(program: &str, words: &[&str]) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(program).args(words).creation_flags(CREATE_NO_WINDOW).output();
}

/// Gỡ sạch, trừ danh sách dự án và cài đặt trong `.x-agents`.
pub fn remove() -> Res<()> {
    let root = root()?;
    let ask = t!("Uninstall X Agents from this machine?\n\nEvery terminal open in X Agents will \
     stop. Projects, worktrees and settings are kept.");
    // SAFETY: hai chuỗi sống qua lời gọi.
    let said = unsafe {
        MessageBoxW(null_mut(), wide(ask).as_ptr(), wide("X Agents").as_ptr(), MB_YESNO | MB_ICONQUESTION)
    };
    if said != IDYES {
        return Ok(());
    }
    if service::exists() {
        service::as_admin(service::TURN_OFF)?;
    }
    quiet("taskkill", &["/IM", "x-agents.exe", "/F"]);
    quiet(&root.join("bin/x-agents.exe").to_string_lossy(), &["stop", "--force"]);
    for at in links() {
        let _ = std::fs::remove_file(at.with_file_name(OLD_LINK));
        let _ = std::fs::remove_file(at);
    }
    put_on_path(&root.join("bin"), false)?;
    for key in [LISTED, TOAST] {
        // SAFETY: chuỗi sống qua lời gọi.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
    }
    // Chương trình này nằm trong chính thư mục phải xoá: nhờ một lệnh khác xoá sau khi nó thoát.
    let line = format!("/d /c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", root.display());
    let (file, words, folder) = (wide("cmd.exe"), wide(&line), wide(r"C:\"));
    // SAFETY: các chuỗi sống qua lời gọi.
    let done = unsafe {
        ShellExecuteW(null_mut(), null(), file.as_ptr(), words.as_ptr(), folder.as_ptr(), SW_HIDE) as isize
    };
    if done <= 32 { Err(why(t!("Could not delete the install folder"))) } else { Ok(()) }
}

pub fn finish(done: Res<()>) -> i32 {
    match done {
        Ok(()) => 0,
        Err(e) => {
            alarm(&e);
            1
        }
    }
}
