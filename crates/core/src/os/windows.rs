use super::Foreground;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, OpenProcess, POWER_REQUEST_CONTEXT_SIMPLE_STRING,
    PROCESS_QUERY_LIMITED_INFORMATION, REASON_CONTEXT, REASON_CONTEXT_0,
};
use x_agents_lang::t;
use x_agents_pty::PtySession;

/// Đưa cho tokio dùng tiếp.
pub fn into_std(stream: Stream) -> TcpStream {
    stream.0
}

pub fn tool_name() -> &'static str {
    "x-agents.exe"
}

/// Có dòng lệnh nhưng không có cửa sổ. Những lệnh nó gọi tiếp dùng chung dòng lệnh ẩn đó, nên cũng không
/// nháy cửa sổ đen.
pub fn detach(command: &mut Command) {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    // Không thì tiến trình nền giữ luôn đường ra của lệnh đã gọi nó, và ai đang chờ đọc hết sẽ chờ mãi.
    for end in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: tay nắm của chính tiến trình; không có thì hàm chỉ báo lỗi.
        unsafe { SetHandleInformation(GetStdHandle(end), HANDLE_FLAG_INHERIT, 0) };
    }
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
}

pub fn quiet(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Cần bật chế độ nhà phát triển, hoặc quyền quản trị.
pub fn symlink(from: &Path, to: &Path) -> io::Result<()> {
    let target = to.parent().map(|p| p.join(from)).unwrap_or_else(|| from.to_owned());
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(from, to)
    } else {
        std::os::windows::fs::symlink_file(from, to)
    }
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    a.canonicalize().is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

pub(crate) fn hidden_id(_: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// Windows không cho biết khi chỉ liệt kê thư mục; mở từng file ra hỏi thì quá chậm.
pub(crate) fn names_of(_: &std::fs::Metadata) -> u64 {
    1
}

pub(crate) fn own_bytes(_: &Path, bytes: u64) -> u64 {
    bytes
}

/// Mở ra là OneDrive phải tải về.
const ONLINE: u32 = 0x0040_0000 | 0x0004_0000 | 0x1000;

pub(crate) fn is_online_only(entry: &std::fs::DirEntry) -> bool {
    entry.metadata().is_ok_and(|m| m.file_attributes() & 0x0004_0000 != 0)
}

pub fn volume(path: &Path) -> Option<crate::disk::Volume> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: chuỗi kết thúc bằng 0 và hai con số sống qua lời gọi.
    let done = unsafe {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut())
    };
    (done != 0).then_some(crate::disk::Volume { total, free })
}

pub(crate) fn to_trash(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::*;
    // Hàm này chỉ hiểu `\`, và cần hai số 0 ở cuối danh sách.
    let name = path.to_string_lossy().replace('/', "\\");
    let name: Vec<u16> = name.encode_utf16().chain([0, 0]).collect();
    // SAFETY: cấu trúc và chuỗi sống qua lời gọi.
    let (done, given_up) = unsafe {
        let mut job: SHFILEOPSTRUCTW = std::mem::zeroed();
        job.wFunc = FO_DELETE;
        job.pFrom = name.as_ptr();
        // File to hơn Thùng rác thì Windows hỏi, thay vì lẳng lặng xoá hẳn.
        let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING;
        job.fFlags = flags as u16;
        (SHFileOperationW(&mut job), job.fAnyOperationsAborted)
    };
    match (done, given_up) {
        (0, 0) => Ok(()),
        (0, _) => Err(t!("canceled, not deleted").into()),
        (32 | 1224, _) => Err(t!("the file is in use by another program").into()),
        (code, _) => Err(t!("Windows did not accept it into the Recycle Bin (error {code})")),
    }
}

/// Mỗi ổ có một Thùng rác riêng, nên hỏi hệ thống thay vì tự đếm.
pub fn trash(_: &Path) -> Option<(PathBuf, Vec<PathBuf>, u64)> {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    // SAFETY: cấu trúc toàn số, `cbSize` đúng cỡ như hàm đòi.
    let said = unsafe {
        let mut said: SHQUERYRBINFO = std::mem::zeroed();
        said.cbSize = size_of::<SHQUERYRBINFO>() as u32;
        (SHQueryRecycleBinW(std::ptr::null(), &mut said) == 0).then_some(said)?
    };
    let path = PathBuf::from("C:/$Recycle.Bin");
    Some((path.clone(), vec![path], said.i64Size.max(0) as u64))
}

pub fn empty_trash() -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::*;
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: không truyền con trỏ nào; để trống là mọi ổ.
    let code = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) };
    if code == 0 { Ok(()) } else { Err(t!("Windows could not empty the Recycle Bin (error {code:#x})")) }
}

pub fn is_alive(id: i32) -> bool {
    use windows_sys::Win32::System::Threading::GetExitCodeProcess;
    let Some(process) = open(id as u32) else { return false };
    let mut code = 0;
    // SAFETY: tay nắm còn sống, `code` sống qua lời gọi. 259 nghĩa là chưa dừng.
    unsafe { GetExitCodeProcess(process.0, &mut code) != 0 && code == 259 }
}

/// Mã và file chạy của mọi tiến trình mà mình xem được.
pub fn programs() -> Vec<(u32, PathBuf)> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut ids = Vec::new();
    // SAFETY: cấu trúc khai đúng cỡ; tay nắm tự đóng khi ra khỏi khối.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all.is_null() || all == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let all = Open(all);
        let mut one: PROCESSENTRY32W = std::mem::zeroed();
        one.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(all.0, &mut one);
        while more != 0 {
            ids.push(one.th32ProcessID);
            more = Process32NextW(all.0, &mut one);
        }
    }
    ids.into_iter().filter_map(|id| Some((id, crate::os::slashed(Path::new(&program_path(id)?))))).collect()
}

/// Như bấm dấu X ở từng cửa sổ: app còn việc chưa lưu thì nó tự hỏi.
pub fn ask_to_quit(ids: &[u32]) {
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn each(window: windows_sys::Win32::Foundation::HWND, ids: LPARAM) -> i32 {
        // SAFETY: `ids` trỏ tới lát còn sống suốt lời gọi `EnumWindows` bên dưới.
        unsafe {
            let ids = &*(ids as *const &[u32]);
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if ids.contains(&owner) && IsWindowVisible(window) != 0 {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    // SAFETY: hàm chạy xong mới trả về, nên con trỏ luôn còn sống.
    unsafe { EnumWindows(Some(each), (&raw const ids) as LPARAM) };
}

pub fn open_app(path: &Path) {
    let null = std::process::Stdio::null;
    let _ = Command::new(path).stdin(null()).stdout(null()).stderr(null()).spawn();
}

/// Những chỗ của hệ thống mà quản trị mới dọn được. Chỉ gửi tên, không gửi đường dẫn: tiến trình có quyền cao tự biết
/// mỗi tên là chỗ nào, nên không ai lợi dụng nó để xoá thứ khác được.
pub const SYSTEM: &[(&str, &[&str])] = &[
    ("tam", &["Temp"]),
    ("cap-nhat", &["SoftwareDistribution/Download"]),
    ("bao-loi", &["MEMORY.DMP", "Minidump", "LiveKernelReports"]),
    ("nhat-ky", &["Logs/CBS", "Logs/DISM"]),
];
/// Bản Windows trước, để lại sau một lần nâng cấp lớn. Dọn bằng công cụ của chính Windows.
pub const OLD_WINDOWS: &str = "windows-cu";

pub fn delete_as_admin(paths: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    let names: Vec<String> = paths
        .iter()
        .filter_map(|p| Some(p.to_string_lossy().strip_prefix("/x-agents:win-")?.to_owned()))
        .collect();
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, exe) = (wide("runas"), wide(&exe.to_string_lossy()));
    let args = wide(&format!("don-he-thong {}", names.join(" ")));
    // SAFETY: mọi chuỗi kết thúc bằng 0 và sống qua lời gọi.
    let code = unsafe {
        let mut ask: SHELLEXECUTEINFOW = std::mem::zeroed();
        ask.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        ask.fMask = SEE_MASK_NOCLOSEPROCESS;
        (ask.lpVerb, ask.lpFile, ask.lpParameters) = (verb.as_ptr(), exe.as_ptr(), args.as_ptr());
        if ShellExecuteExW(&mut ask) == 0 || ask.hProcess.is_null() {
            return Err(t!("you did not grant administrator rights").into());
        }
        let process = Open(ask.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &mut code);
        code
    };
    if code == 0 { Ok(()) } else { Err(t!("part of it is in use by Windows and was not deleted").into()) }
}

/// Phần chạy bằng quyền quản trị.
pub fn clean_system(names: &[&str]) -> io::Result<()> {
    let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    let service = |verb: &str| {
        for name in ["wuauserv", "bits"] {
            let mut net = Command::new(root.join("System32").join("net.exe"));
            quiet(&mut net);
            let _ = net.args([verb, name]).output();
        }
    };
    let update = names.contains(&"cap-nhat");
    if update {
        service("stop");
    }
    let mut last = Ok(());
    if names.contains(&OLD_WINDOWS) {
        last = drop_old_windows(&root);
    }
    for (_, places) in SYSTEM.iter().filter(|(n, _)| names.contains(n)) {
        for place in places.iter().map(|p| root.join(p)) {
            if place.is_file() {
                last = std::fs::remove_file(&place).and(last);
            }
            // Giữ thư mục mẹ, và bỏ qua file đang được dùng.
            for entry in std::fs::read_dir(&place).into_iter().flatten().flatten() {
                let _ = crate::disk::raze(&entry.path());
            }
        }
    }
    if update {
        service("start");
    }
    last
}

/// Nhờ Disk Cleanup, chỉ đúng một mục. Tự xoá thì phải đổi chủ cả cây thư mục, mà trong đó có những lối tắt trỏ ra
/// thư mục thật của máy: đổi nhầm quyền ở đó là hỏng Windows.
fn drop_old_windows(root: &Path) -> io::Result<()> {
    const KEY: &str =
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VolumeCaches\Previous Installations";
    // Số riêng của x-agents, để không đụng lựa chọn bạn đã lưu cho Disk Cleanup.
    const SLOT: u16 = 4417;
    let run = |program: &str, args: &[&str]| {
        let mut command = Command::new(root.join("System32").join(program));
        quiet(&mut command);
        command.args(args).output()
    };
    let old = root.parent().unwrap_or(root).join("Windows.old");
    let flag = format!("StateFlags{SLOT:04}");
    let set = run("reg.exe", &["add", KEY, "/v", &flag, "/t", "REG_DWORD", "/d", "2", "/f"])?;
    if !set.status.success() {
        return Err(io::Error::other(t!("this Windows has no such item in Disk Cleanup")));
    }
    let done = run("cleanmgr.exe", &[&format!("/sagerun:{SLOT}")]);
    let _ = run("reg.exe", &["delete", KEY, "/v", &flag, "/f"]);
    done?;
    // Disk Cleanup có thể giao việc cho một tiến trình khác rồi thoát trước.
    for _ in 0..600 {
        if !old.exists() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Err(io::Error::other(t!("Disk Cleanup did not delete all of Windows.old")))
}

/// Một app trong danh sách của Windows.
pub(crate) struct Installed {
    pub key: String,
    pub name: String,
    pub maker: Option<String>,
    pub version: String,
    pub bytes: u64,
    pub folder: Option<PathBuf>,
    pub icon: Option<PathBuf>,
    command: String,
}

pub(crate) fn installed() -> Vec<Installed> {
    use windows_sys::Win32::System::Registry::*;
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = |root: HKEY, key: &str, name: &str| -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut room = vec![0u16; 2048];
        let mut size = (room.len() * 2) as u32;
        // SAFETY: vùng nhớ và cỡ khớp nhau, chuỗi kết thúc bằng 0.
        let code = unsafe {
            // Loại này gồm cả chuỗi có `%TEN%`, hệ thống tự thay giúp.
            let kind = RRF_RT_REG_SZ;
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                std::ptr::null_mut(),
                room.as_mut_ptr().cast(),
                &mut size,
            )
        };
        let text =
            (code == 0).then(|| String::from_utf16_lossy(&room[..(size as usize / 2).saturating_sub(1)]))?;
        let text = text.trim().trim_matches('"').to_owned();
        (!text.is_empty()).then_some(text)
    };
    let number = |root: HKEY, key: &str, name: &str| -> u32 {
        let (key, name) = (wide(key), wide(name));
        let (mut out, mut size) = (0u32, 4u32);
        // SAFETY: như trên, vùng nhớ đúng 4 byte.
        let code = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut out).cast(),
                &mut size,
            )
        };
        if code == 0 { out } else { 0 }
    };
    const LIST: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const OLD: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut out = Vec::new();
    for (root, letter, list) in
        [(HKEY_CURRENT_USER, "u", LIST), (HKEY_LOCAL_MACHINE, "m", LIST), (HKEY_LOCAL_MACHINE, "o", OLD)]
    {
        for name in subkeys(root, list) {
            let key = format!(r"{list}\{name}");
            // Bản vá và phần đi kèm không phải là app.
            if number(root, &key, "SystemComponent") == 1 || text(root, &key, "ParentKeyName").is_some() {
                continue;
            }
            let (Some(title), Some(command)) =
                (text(root, &key, "DisplayName"), text(root, &key, "UninstallString"))
            else {
                continue;
            };
            let icon = text(root, &key, "DisplayIcon")
                .map(|i| i.rsplit_once(',').map_or(i.clone(), |(p, _)| p.trim_matches('"').to_owned()))
                .filter(|i| i.to_lowercase().ends_with(".exe"));
            out.push(Installed {
                key: format!("{letter}:{name}"),
                name: title,
                maker: text(root, &key, "Publisher"),
                version: text(root, &key, "DisplayVersion").unwrap_or_default(),
                bytes: u64::from(number(root, &key, "EstimatedSize")) * 1024,
                folder: text(root, &key, "InstallLocation").map(PathBuf::from),
                icon: icon.map(PathBuf::from),
                command,
            });
        }
    }
    out
}

fn subkeys(root: windows_sys::Win32::System::Registry::HKEY, path: &str) -> Vec<String> {
    use windows_sys::Win32::System::Registry::*;
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut out = Vec::new();
    // SAFETY: tay nắm được đóng ở cuối, vùng nhớ khai đúng cỡ.
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return out;
        }
        for i in 0.. {
            let (mut name, mut len) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(
                key,
                i,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) != 0
            {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        RegCloseKey(key);
    }
    out
}

/// Mở trình gỡ của chính app và chờ tới khi nó biến mất khỏi danh sách. Trình gỡ có thể tự hỏi thêm vài câu.
pub(crate) fn uninstall(key: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if let Some(full) = key.strip_prefix("s:") {
        return super::store::remove(full);
    }
    let find = || installed().into_iter().find(|i| i.key == key);
    let app = find().ok_or(t!("no longer in the list"))?;
    let shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    // Chuỗi này viết cho dòng lệnh của Windows, tách ra là sai dấu nháy.
    let line = if app.command.to_lowercase().ends_with(".exe") && Path::new(&app.command).is_file() {
        format!("\"{}\"", app.command)
    } else {
        // `/I` là sửa bản cài, `/X` mới là gỡ.
        app.command.replace("MsiExec.exe /I", "MsiExec.exe /X")
    };
    let mut child = Command::new(shell)
        .raw_arg(format!("/s /c \"{line}\""))
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    let mut ended = None;
    while start.elapsed().as_secs() < 900 {
        if find().is_none() {
            return Ok(());
        }
        // Nhiều trình gỡ tự chép mình ra chỗ khác rồi thoát ngay, nên còn phải chờ thêm.
        if ended.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
            ended = Some(std::time::Instant::now());
        }
        if ended.is_some_and(|at| at.elapsed().as_secs() > 120) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Err(t!("the app's uninstaller did not finish, or you canceled it").into())
}

pub fn weigh_file(meta: &std::fs::Metadata) -> u64 {
    if meta.file_attributes() & ONLINE != 0 {
        return 0;
    }
    // Mỗi file chiếm trọn các ô 4 KB.
    meta.file_size().next_multiple_of(4096)
}

pub fn is_runnable(path: &Path) -> bool {
    path.is_file()
}

pub fn find_program(name: &str, path: &str) -> Option<PathBuf> {
    let known = [".exe", ".cmd", ".bat", ".com"].iter().any(|e| name.to_lowercase().ends_with(e));
    let names: Vec<String> =
        if known { vec![name.into()] } else { [".exe", ".cmd", ".bat"].map(|e| format!("{name}{e}")).into() };
    std::env::split_paths(path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>())
        .find(|p| is_runnable(p))
}

fn system(rest: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    root.join("System32").join(rest)
}

/// PowerShell mới nếu có cài, không thì bản đi kèm Windows.
pub fn login_shell() -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    let new = find_program("pwsh", &path);
    let shell = new.unwrap_or_else(|| system(r"WindowsPowerShell\v1.0\powershell.exe"));
    super::slashed(&shell).to_string_lossy().into_owned()
}

fn kind(shell: &str) -> String {
    let name = shell.rsplit(['/', '\\']).next().unwrap_or(shell).to_lowercase();
    name.trim_end_matches(".exe").to_owned()
}

/// Lệnh để nói chuyện với agent qua đường ống. Đi qua `cmd` vì npm cài agent dưới dạng `.cmd`.
/// `TEN=gia-tri lenh` là cách viết của Unix; ở đây tách ra thành biến môi trường.
fn variables(command: &str) -> (Vec<(String, String)>, &str) {
    let mut command = command.trim();
    let mut set = Vec::new();
    while let Some((name, rest)) = command.split_once('=')
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        let (value, after) = match rest.strip_prefix('\'') {
            Some(inner) => inner.split_once('\'').unwrap_or((inner, "")),
            None => rest.split_once(' ').unwrap_or((rest, "")),
        };
        set.push((name.to_owned(), value.to_owned()));
        command = after.trim_start();
    }
    (set, command)
}

pub fn talk_to(command: &str, args: &[String], env: Vec<(String, String)>) -> Command {
    let (set, command) = variables(command);
    let mut run = Command::new("cmd");
    let args: Vec<String> = args
        .iter()
        .map(|a| if a.contains([' ', '&', '|', '^']) { format!("\"{a}\"") } else { a.clone() })
        .collect();
    run.raw_arg(format!("/d /s /c \"{command} {}\"", args.join(" ")));
    run.env_clear().envs(env).envs(set);
    quiet(&mut run);
    run
}

pub fn shell_line(line: &str) -> String {
    // Không có dòng đầu thì chữ tiếng Việt ra thành ký tự lạ.
    format!("chcp 65001>nul & ({line}) 2>&1")
}

pub(crate) fn end_group(id: u32) {
    let mut kill = Command::new("taskkill");
    quiet(&mut kill);
    let _ = kill.args(["/T", "/F", "/PID", &id.to_string()]).output();
}

pub fn shell_args(shell: &str, run: Option<&str>, cwd: &Path) -> Vec<String> {
    let all = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    let kind = kind(shell);
    // Lệnh mở lại phiên của một tài khoản có thể viết theo kiểu Unix; PowerShell và cmd không hiểu kiểu đó.
    let run = run.map(|run| match (kind.as_str(), variables(run)) {
        ("pwsh" | "powershell", (set, rest)) if !set.is_empty() => {
            let set = set.iter().map(|(k, v)| format!("$env:{k}='{}'; ", v.replace('\'', "''")));
            set.collect::<String>() + rest
        }
        ("cmd", (set, rest)) if !set.is_empty() => {
            set.iter().map(|(k, v)| format!("set \"{k}={v}\"&")).collect::<String>() + rest
        }
        _ => run.to_owned(),
    });
    match (kind.as_str(), run.as_deref()) {
        ("pwsh" | "powershell", None) => all(&["-NoLogo"]),
        ("pwsh" | "powershell", Some(run)) => all(&["-NoLogo", "-NoExit", "-Command", run]),
        ("cmd", None) => Vec::new(),
        ("cmd", Some(run)) => all(&["/K", run]),
        ("wsl", run) => {
            let mut args = all(&["--cd", &cwd.to_string_lossy()]);
            if let Some(run) = run {
                let line = format!("trap : INT\n{run}\nexec \"$SHELL\" -l");
                args.extend(all(&["--", "bash", "-lic", &line]));
            }
            args
        }
        // Git Bash và họ hàng.
        (_, None) => all(&["-l", "-i"]),
        (_, Some(run)) => all(&["-l", "-i", "-c", &format!("trap : INT\n{run}\nexec bash -l -i")]),
    }
}

pub fn tool_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        ".local/bin",
        ".claude/local",
        ".bun/bin",
        ".cargo/bin",
        ".volta/bin",
        ".deno/bin",
        "scoop/shims",
        "AppData/Roaming/npm",
        "AppData/Local/pnpm",
        "AppData/Local/Microsoft/WindowsApps",
        "AppData/Local/Programs/Git/cmd",
    ]
    .map(|d| home.join(d))
    .into();
    for (name, rest) in [("ProgramFiles", r"Git\cmd"), ("ProgramFiles", "nodejs"), ("SystemRoot", "System32")]
    {
        dirs.extend(std::env::var_os(name).map(|root| PathBuf::from(root).join(rest)));
    }
    dirs
}

/// Thư mục mà chương trình này đang đứng. Windows không có hàm nào để hỏi, nhưng mỗi chương trình ghi nó ở một chỗ cố
/// định trong bộ nhớ của mình, và chương trình của cùng người dùng thì đọc được.
pub fn cwd_of(id: u32) -> Option<PathBuf> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::PROCESS_VM_READ;
    // SAFETY: chỉ xin quyền đọc; không được thì trả về rỗng.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, id) };
    if process.is_null() {
        return None;
    }
    let process = Open(process);
    let read = |at: u64, to: &mut [u8]| {
        let mut got = 0;
        // SAFETY: địa chỉ thuộc tiến trình kia, sai thì hàm báo lỗi; vùng nhận khai đúng cỡ.
        let done = unsafe {
            ReadProcessMemory(process.0, at as *const _, to.as_mut_ptr().cast(), to.len(), &mut got)
        };
        (at != 0 && done != 0 && got == to.len()).then_some(())
    };
    let pointer = |at: u64| {
        let mut bytes = [0u8; 8];
        read(at, &mut bytes).map(|()| u64::from_le_bytes(bytes))
    };
    let mut basic = [0u64; 6];
    // SAFETY: vùng nhận 48 byte, đúng cỡ của câu hỏi số 0.
    let bad = unsafe { NtQueryInformationProcess(process.0, 0, basic.as_mut_ptr().cast(), 48, &mut 0) };
    if bad < 0 {
        return None;
    }
    // Ô thứ hai là địa chỉ PEB; trong đó, +0x20 là các tham số khởi động; trong đó nữa, +0x38 là thư mục.
    let parameters = pointer(basic[1].checked_add(0x20)?)?;
    let mut length = [0u8; 2];
    read(parameters.checked_add(0x38)?, &mut length)?;
    let mut text = vec![0u8; usize::from(u16::from_le_bytes(length))];
    read(pointer(parameters.checked_add(0x40)?)?, &mut text)?;
    let wide: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let path = String::from_utf16_lossy(&wide);
    let path = path.trim_end_matches('\\');
    // `C:` không có gạch là "thư mục hiện tại của ổ C", không phải gốc của ổ.
    let path = if path.ends_with(':') { format!("{path}/") } else { path.to_owned() };
    (!path.is_empty()).then(|| super::slashed(Path::new(&path)))
}

/// Windows không có cách xin một chương trình không cửa sổ tự dừng, nên lần xin đầu cũng là dừng luôn.
pub fn end(id: u32, _: bool) {
    use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: chỉ dừng đúng tiến trình này; không có quyền thì thôi.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, id);
        if !process.is_null() {
            let process = Open(process);
            TerminateProcess(process.0, 1);
        }
    }
}

pub fn programs_seen() -> Vec<super::Seen> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let mut out = Vec::new();
    // SAFETY: mọi cấu trúc khai đúng cỡ, tay nắm được đóng khi ra khỏi hàm.
    unsafe {
        let shot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if shot.is_null() || shot as isize == -1 {
            return out;
        }
        let shot = Open(shot);
        let mut one: PROCESSENTRY32W = std::mem::zeroed();
        one.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(shot.0, &mut one);
        while more != 0 {
            let pid = one.th32ProcessID;
            // Không mở được nghĩa là của hệ thống hoặc của người khác.
            if let Some(process) = open(pid).filter(|_| pid > 4) {
                let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                let (mut born, mut gone, mut kernel, mut user) = (zero, zero, zero, zero);
                GetProcessTimes(process.0, &mut born, &mut gone, &mut kernel, &mut user);
                let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                K32GetProcessMemoryInfo(process.0, &mut memory, size);
                let len = one.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&one.szExeFile[..len]);
                // Không đọc được thư mục nghĩa là chạy bằng quyền cao hơn: không phải việc của dự án nào.
                if let Some(cwd) = cwd_of(pid) {
                    out.push(super::Seen {
                        pid,
                        parent: one.th32ParentProcessID,
                        started: ticks(born),
                        name: name.trim_end_matches(".exe").to_owned(),
                        line: command_line(pid).unwrap_or_default(),
                        cpu: (ticks(kernel) + ticks(user)) / 10,
                        memory: memory.WorkingSetSize as u64,
                        cwd: Some(cwd),
                    });
                }
            }
            more = Process32NextW(shot.0, &mut one);
        }
    }
    out
}

pub fn memory() -> (u64, Option<u64>) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: cỡ được khai trước khi gọi như hàm này đòi.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut all);
        (all.ullTotalPhys, Some(all.ullTotalPhys - all.ullAvailPhys))
    }
}

/// Mọi chương trình mở từ một terminal nằm chung một nhóm (job). Chỉ còn mỗi shell là đang rảnh.
pub fn foreground(session: &PtySession) -> Option<Foreground> {
    let look = session.inspect();
    let shell = look.pid?;
    let mut others: Vec<u32> = look.job_pids?.into_iter().filter(|p| *p != shell).collect();
    others.sort_unstable();
    // PowerShell và cmd nuôi kèm một conhost, không tính.
    others.retain(|p| program(*p).is_some_and(|n| !n.eq_ignore_ascii_case("conhost.exe")));
    let id = others.iter().fold(shell, |all, p| all.rotate_left(5) ^ p) as i32;
    Some(Foreground { id, at_shell: others.is_empty(), name: others.last().and_then(|p| program(*p)) })
}

struct Open(HANDLE);

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: mỗi tay nắm chỉ có một chủ.
        unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32) -> Option<Open> {
    // SAFETY: chỉ hỏi thông tin; không mở được thì trả về rỗng.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then_some(Open(handle))
}

/// Tên file của chương trình đang chạy.
pub(crate) fn program(pid: u32) -> Option<String> {
    program_path(pid)?.rsplit('\\').next().map(str::to_owned)
}

fn program_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::QueryFullProcessImageNameW;
    let process = open(pid)?;
    let mut text = [0u16; 1024];
    let mut len = text.len() as u32;
    // SAFETY: `text` và `len` khớp nhau, sống qua lời gọi.
    let done = unsafe { QueryFullProcessImageNameW(process.0, 0, text.as_mut_ptr(), &mut len) };
    (done != 0).then(|| String::from_utf16_lossy(&text[..len as usize]))
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: i32,
        out: *mut core::ffi::c_void,
        size: u32,
        used: *mut u32,
    ) -> i32;
}

/// Cả dòng lệnh: agent cài qua npm chỉ hiện tên là `node.exe`.
fn command_line(pid: u32) -> Option<String> {
    const COMMAND_LINE: i32 = 60;
    let process = open(pid)?;
    // Đầu tiên là một cấu trúc chuỗi (độ dài, sức chứa, con trỏ), rồi tới chữ.
    let mut room = vec![0u64; 8 * 1024];
    let mut used = 0;
    // SAFETY: `room` canh theo 8 byte, đủ cho con trỏ bên trong, và cỡ khai đúng.
    let done = unsafe {
        let size = (room.len() * 8) as u32;
        NtQueryInformationProcess(process.0, COMMAND_LINE, room.as_mut_ptr().cast(), size, &mut used)
    };
    if done < 0 || used < 16 {
        return None;
    }
    // SAFETY: vùng nhớ vừa được điền `used` byte, và chữ được cắt trong phạm vi đó.
    let text = unsafe {
        let start = room.as_ptr().cast::<u16>();
        let len = usize::from(*start) / 2;
        std::slice::from_raw_parts(start.add(8), len.min(used as usize / 2 - 8))
    };
    Some(String::from_utf16_lossy(text).replace('\\', "/"))
}

#[derive(Default)]
pub struct Running(HashMap<u32, String>);

impl Running {
    pub fn lines(&mut self, session: &PtySession, _: i32) -> Vec<String> {
        let look = session.inspect();
        let ids = look.job_pids.unwrap_or_default().into_iter().filter(|p| Some(*p) != look.pid);
        ids.map(|id| self.0.entry(id).or_insert_with(|| command_line(id).unwrap_or_default()).clone())
            .collect()
    }
}

/// Giữ máy không ngủ chừng nào còn sống.
pub struct Asleep(Open);

// SAFETY: tay nắm dùng được từ mọi luồng.
unsafe impl Send for Asleep {}

impl Asleep {
    pub fn hold() -> Option<Self> {
        let mut why: Vec<u16> = t!("An agent is working").encode_utf16().chain([0]).collect();
        let reason = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: why.as_mut_ptr() },
        };
        // SAFETY: `reason` và `why` sống qua lời gọi.
        unsafe {
            let handle = PowerCreateRequest(&reason);
            if handle.is_null() || handle as isize == -1 {
                return None;
            }
            let held = Self(Open(handle));
            (PowerSetRequest(handle, PowerRequestSystemRequired) != 0).then_some(held)
        }
    }

    pub fn is_held(&mut self) -> bool {
        true
    }
}

impl Drop for Asleep {
    fn drop(&mut self) {
        // SAFETY: tay nắm còn mở.
        unsafe { PowerClearRequest(self.0.0, PowerRequestSystemRequired) };
    }
}

// Windows không có socket dạng file dùng được ở mọi bản, nên dùng cổng chỉ nghe trong máy. Số cổng và mã bí mật
// nằm trong file ở thư mục riêng của người dùng: đọc được file đó thì mới nối được, y như socket bên Unix.

const SECRET: usize = 32;
const LATE: Duration = Duration::from_secs(5);

pub(crate) fn secret() -> io::Result<[u8; SECRET]> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut out = [0; SECRET];
    // SAFETY: vùng nhớ đúng cỡ đã khai.
    let bad = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            out.as_mut_ptr(),
            SECRET as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if bad == 0 { Ok(out) } else { Err(io::Error::other(t!("Could not create a secret"))) }
}

#[derive(Debug)]
pub struct Stream(TcpStream);

impl Stream {
    pub fn connect(place: impl AsRef<Path>) -> io::Result<Self> {
        let told = std::fs::read(place)?;
        let (port, secret) = told.split_first_chunk::<2>().ok_or(io::ErrorKind::InvalidData)?;
        let near = (Ipv4Addr::LOCALHOST, u16::from_le_bytes(*port)).into();
        let mut stream = TcpStream::connect_timeout(&near, Duration::from_secs(1))?;
        stream.set_nodelay(true)?;
        // Cổng cũ có thể đã thuộc về chương trình khác: nghe được đúng tiếng đáp mới là daemon.
        stream.write_all(secret)?;
        stream.set_read_timeout(Some(LATE))?;
        let mut yes = [0; 1];
        stream.read_exact(&mut yes)?;
        stream.set_read_timeout(None)?;
        if yes == *b"x" { Ok(Self(stream)) } else { Err(io::ErrorKind::ConnectionRefused.into()) }
    }

    /// Hai đầu nối với nhau trong cùng chương trình.
    pub fn pair() -> io::Result<(Self, Self)> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let one = TcpStream::connect(listener.local_addr()?)?;
        loop {
            let (two, from) = listener.accept()?;
            if from == one.local_addr()? {
                one.set_nodelay(true)?;
                two.set_nodelay(true)?;
                return Ok((Self(one), Self(two)));
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.0.shutdown(how)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub struct Listener {
    listener: TcpListener,
    secret: [u8; SECRET],
}

impl Listener {
    pub fn bind(place: impl AsRef<Path>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let secret = secret()?;
        let mut told = listener.local_addr()?.port().to_le_bytes().to_vec();
        told.extend(secret);
        crate::paths::write_atomic(place.as_ref(), &told)?;
        Ok(Self { listener, secret })
    }

    pub fn incoming(&self) -> impl Iterator<Item = io::Result<Stream>> + '_ {
        std::iter::from_fn(|| Some(self.accept()))
    }

    fn accept(&self) -> io::Result<Stream> {
        loop {
            let (mut stream, _) = self.listener.accept()?;
            if greet(&mut stream, &self.secret).is_ok() {
                return Ok(Stream(stream));
            }
        }
    }
}

fn greet(stream: &mut TcpStream, secret: &[u8; SECRET]) -> io::Result<()> {
    stream.set_nodelay(true)?;
    // Chương trình của ta gửi mã ngay; ai nối vào mà im lặng thì không được giữ chỗ người khác.
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut told = [0; SECRET];
    stream.read_exact(&mut told)?;
    // So hết mọi byte, để thời gian trả lời không lộ ra đúng tới đâu.
    if told.iter().zip(secret).fold(0, |all, (a, b)| all | (a ^ b)) != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.set_read_timeout(None)?;
    stream.write_all(b"x")
}

/// Bộ cửa sổ lệnh của Microsoft (microsoft/terminal, MIT), bung ra khi cần lần đầu. Bản nằm sẵn trong Windows cũ
/// nuốt mất mã vẽ ảnh của agent. Không bung được thì dùng bản của Windows.
pub fn console_host(home: &Path) -> Option<String> {
    const VERSION: &str = "1.23.251008001";
    const FILES: [(&str, &[u8]); 2] = [
        ("OpenConsole.exe", include_bytes!("../../../../vendor/conpty/OpenConsole.exe.gz")),
        // Đứng sau: có nó nghĩa là đã bung đủ.
        ("conpty.dll", include_bytes!("../../../../vendor/conpty/conpty.dll.gz")),
    ];
    static READY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let unpack = || {
        let dir = home.join("conpty").join(VERSION);
        for (name, packed) in FILES {
            let to = dir.join(name);
            if to.is_file() {
                continue;
            }
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(packed), &mut bytes).ok()?;
            std::fs::create_dir_all(&dir).ok()?;
            crate::paths::write_atomic(&to, &bytes).ok()?;
        }
        Some(std::path::absolute(dir.join("conpty.dll")).ok()?.display().to_string())
    };
    READY.get_or_init(unpack).clone()
}

/// Chrome nào đang giữ thư mục hồ sơ này. Chính Chrome cũng tìm nhau bằng cửa sổ ẩn mang tên thư mục đó.
pub fn holder_of(profile: &Path) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowTextW, GetWindowThreadProcessId, HWND_MESSAGE,
    };
    let plain = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let wanted = plain(&std::path::absolute(profile).ok()?.display().to_string());
    let class: Vec<u16> = "Chrome_MessageWindow\0".encode_utf16().collect();
    let mut last = std::ptr::null_mut();
    // SAFETY: tên lớp kết thúc bằng 0; vùng chữ khai đúng cỡ; cửa sổ mất giữa chừng thì các hàm báo lỗi.
    unsafe {
        loop {
            last = FindWindowExW(HWND_MESSAGE, last, class.as_ptr(), std::ptr::null());
            if last.is_null() {
                return None;
            }
            let mut name = [0u16; 1024];
            let size = GetWindowTextW(last, name.as_mut_ptr(), name.len() as i32);
            if plain(&String::from_utf16_lossy(&name[..size.max(0) as usize])) == wanted {
                let mut id = 0;
                GetWindowThreadProcessId(last, &mut id);
                return (id != 0).then_some(id);
            }
        }
    }
}
