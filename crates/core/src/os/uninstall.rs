//! Gỡ app trên Windows. Cách gỡ nào cho app nào thì `disk::silent` quyết định; ở đây lo việc chạy, chờ, và quyền.

use super::windows::{Installed, Open, installed, slashed_known, wide};
use crate::disk::silent::{self, Way};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use x_agents_lang::t;

type Res<T> = Result<T, String>;

/// Lời gọi để chạy phần cần quyền quản trị.
pub const WORD: &str = "go-app";
/// Đường ống của dịch vụ X Agents trên máy này.
const PIPE: &str = r"\\.\pipe\x-agents-may-nha";
const LONGEST: Duration = Duration::from_secs(900);

/// App đã một lần không gỡ êm được: lần sau mở cửa sổ của chính nó.
static STUBBORN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn stubborn() -> std::sync::MutexGuard<'static, Vec<String>> {
    STUBBORN.lock().unwrap_or_else(|e| e.into_inner())
}

fn find(key: &str) -> Option<Installed> {
    installed().into_iter().find(|i| i.key == key)
}

fn head(exe: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    let _ = std::fs::File::open(exe).map(|f| f.take(1_500_000).read_to_end(&mut out));
    out
}

fn plan(app: &Installed) -> Way {
    silent::way(&app.key, &app.command, app.quiet.as_deref(), &|p| p.is_file(), &head)
}

/// Gỡ được mà không hỏi gì trên màn hình máy này, trừ hộp hỏi quyền quản trị của Windows.
pub(crate) fn is_silent(app: &Installed) -> bool {
    !stubborn().contains(&app.key) && plan(app) != Way::Ask
}

/// Cài cho cả máy thì gỡ phải có quyền quản trị.
pub fn needs_admin(key: &str) -> bool {
    !key.starts_with("u:") && !key.contains(":Steam App ")
}

pub fn uninstall(key: &str) -> Res<()> {
    let app = find(key).ok_or(t!("no longer in the list"))?;
    let way = if stubborn().contains(&app.key) { Way::Ask } else { plan(&app) };
    let done = match way {
        Way::Ask => return in_the_open(&app),
        Way::Steam(id) => return steam(&app, id),
        Way::Quiet { .. } if !needs_admin(key) || is_admin() => quietly(key, false),
        Way::Quiet { .. } => match by_service(key) {
            Some(done) => done,
            None => as_admin(key),
        },
    };
    if let Err(why) = &done
        && find(key).is_some()
        && *why != refused()
    {
        stubborn().push(key.to_owned());
        return Err(t!("{why}. Uninstall it again to open its own uninstaller"));
    }
    done
}

fn refused() -> String {
    t!("nobody allowed it in the Windows permission prompt").into()
}

/// Chạy im lặng và chờ tới khi app biến mất khỏi danh sách. `strict` là đang chạy thay người khác với quyền quản trị:
/// chỉ chịu chạy file nằm ở nơi mà người dùng thường không sửa được, kẻo ai tráo file là chiếm được máy.
pub fn quietly(key: &str, strict: bool) -> Res<()> {
    let app = find(key).ok_or(t!("no longer in the list"))?;
    let Way::Quiet { exe, args } = plan(&app) else {
        return Err(t!("this app cannot be removed without its own window").into());
    };
    let system = slashed_known(&windows_sys::Win32::UI::Shell::FOLDERID_System).unwrap_or_default();
    let msi = exe.as_os_str().eq_ignore_ascii_case("msiexec.exe");
    let exe = if msi { system.join("msiexec.exe") } else { exe };
    if strict && (key.starts_with("u:") || !(msi || is_guarded(&exe))) {
        return Err(t!("its uninstaller is in a folder anyone can change").into());
    }
    let nsis = args.contains(" _?=") || args.starts_with("_?=");
    let mut run = Command::new(&exe);
    run.raw_arg(&args).current_dir(&system).creation_flags(CREATE_NO_WINDOW);
    let mut child = run.spawn().map_err(|e| match e.raw_os_error() {
        // 740: chương trình đòi quyền quản trị.
        Some(740) => t!("its uninstaller needs administrator rights").to_owned(),
        _ => e.to_string(),
    })?;
    let since = Instant::now();
    let mut ended: Option<(Instant, i32)> = None;
    while since.elapsed() < LONGEST {
        if find(key).is_none() {
            // Chạy tại chỗ thì bản NSIS không tự xoá được chính mình.
            if nsis {
                let _ = child.wait();
                let _ = std::fs::remove_file(&exe);
                let _ = exe.parent().map(std::fs::remove_dir);
            }
            return Ok(());
        }
        if ended.is_none()
            && let Ok(Some(status)) = child.try_wait()
        {
            ended = Some((Instant::now(), status.code().unwrap_or(-1)));
        }
        if let Some((at, code)) = ended {
            // 3010 và 1641: xong, chỉ cần khởi động lại máy.
            let fine = matches!(code, 0 | 3010 | 1641 | 1605);
            if at.elapsed() > Duration::from_secs(if fine { 60 } else { 3 }) {
                return Err(t!("its uninstaller stopped with code {code}"));
            }
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    let _ = child.kill();
    Err(t!("its uninstaller did not finish in 15 minutes").into())
}

/// Dưới Program Files hay kho gói cài của Windows: chỉ quản trị viên ghi được. Thư mục Windows thì không tính: `cmd`
/// và `rundll32` nằm ở đó, mà thứ chúng chạy có khi lại nằm ở chỗ ai cũng sửa được.
fn is_guarded(exe: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let Ok(real) = super::real(exe) else { return false };
    let real = real.to_string_lossy().to_lowercase();
    let known = [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_ProgramFilesX64];
    let mut roots: Vec<PathBuf> = known.iter().filter_map(slashed_known).collect();
    roots.extend(slashed_known(&FOLDERID_ProgramData).map(|d| d.join("Package Cache")));
    roots.iter().any(|r| {
        let root = super::slashed(r).to_string_lossy().to_lowercase();
        real.strip_prefix(&*root).is_some_and(|rest| rest.starts_with('/'))
    })
}

fn is_admin() -> bool {
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: vùng nhớ đúng cỡ đã khai; tay nắm có chủ ngay.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = Open(token);
        let mut up: TOKEN_ELEVATION = std::mem::zeroed();
        let mut size = 0;
        let place = (&raw mut up).cast();
        let asked = size_of::<TOKEN_ELEVATION>() as u32;
        GetTokenInformation(token.0, TokenElevation, place, asked, &mut size) != 0 && up.TokenIsElevated != 0
    }
}

/// Nhờ Windows hỏi quyền quản trị rồi chạy chính chương trình này.
fn as_admin(key: &str) -> Res<()> {
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    if key.contains('"') {
        return Err(t!("no longer in the list").into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, exe) = (wide("runas"), wide(&exe.to_string_lossy()));
    let args = wide(&format!("{WORD} \"{key}\""));
    // SAFETY: mọi chuỗi kết thúc bằng 0 và sống qua lời gọi; tay nắm nhận được có chủ.
    let code = unsafe {
        let mut ask: SHELLEXECUTEINFOW = std::mem::zeroed();
        ask.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        ask.fMask = SEE_MASK_NOCLOSEPROCESS;
        (ask.lpVerb, ask.lpFile, ask.lpParameters) = (verb.as_ptr(), exe.as_ptr(), args.as_ptr());
        if ShellExecuteExW(&mut ask) == 0 || ask.hProcess.is_null() {
            return Err(match GetLastError() {
                ERROR_CANCELLED => refused(),
                _ => std::io::Error::last_os_error().to_string(),
            });
        }
        let process = Open(ask.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &mut code);
        code
    };
    if code == 0 || find(key).is_none() { Ok(()) } else { Err(t!("its uninstaller did not finish").into()) }
}

#[derive(serde::Deserialize)]
struct Said {
    /// "tat", "dang-go", "xong", "hong".
    state: String,
    #[serde(default)]
    why: String,
}

/// Dịch vụ X Agents trên máy này gỡ giúp, không ai phải bấm gì. `None` là không có dịch vụ, hoặc chủ máy chưa cho.
fn by_service(key: &str) -> Option<Res<()>> {
    let ask = |what: &str| -> Option<Said> {
        use std::io::{Read, Write};
        let said = serde_json::json!({ what: key }).to_string();
        // Đường ống chỉ tiếp một người mỗi lúc.
        let mut pipe = (0..20).find_map(|_| {
            let open = std::fs::OpenOptions::new().read(true).write(true).open(PIPE);
            // 231: đang bận với người khác.
            if open.as_ref().is_err_and(|e| e.raw_os_error() == Some(231)) {
                std::thread::sleep(Duration::from_millis(100));
                return None;
            }
            Some(open.ok())
        })??;
        pipe.write_all(said.as_bytes()).ok()?;
        let mut answer = vec![0; 64 * 1024];
        let long = pipe.read(&mut answer).ok()?;
        serde_json::from_slice(&answer[..long]).ok()
    };
    let mut said = ask("GoApp")?;
    let since = Instant::now();
    loop {
        match &*said.state {
            "xong" => return Some(Ok(())),
            "hong" => return Some(Err(said.why)),
            "dang-go" if since.elapsed() < LONGEST + Duration::from_secs(60) => {}
            "dang-go" => return Some(Err(t!("its uninstaller did not finish in 15 minutes").into())),
            _ => return None,
        }
        std::thread::sleep(Duration::from_millis(700));
        said = ask("GoAppSao")?;
    }
}

/// Mở trình gỡ của chính app và chờ tới khi nó biến mất khỏi danh sách. Nó sẽ hỏi trên màn hình máy này.
fn in_the_open(app: &Installed) -> Res<()> {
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
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut ended = None;
    while start.elapsed() < LONGEST {
        if find(&app.key).is_none() {
            return Ok(());
        }
        // Nhiều trình gỡ tự chép mình ra chỗ khác rồi thoát ngay, nên còn phải chờ thêm.
        if ended.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
            ended = Some(Instant::now());
        }
        if ended.is_some_and(|at| at.elapsed().as_secs() > 120) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(t!("the app's uninstaller did not finish, or you canceled it").into())
}

/// Steam đang mở thì giữ danh sách game trong bộ nhớ và sẽ ghi đè lại, nên phải đóng nó trước rồi mở lại sau.
fn steam(app: &Installed, id: u32) -> Res<()> {
    let folder = app.folder.as_ref().ok_or(t!("Steam does not say where the game is"))?;
    let read = |p: &Path| std::fs::read_to_string(p).ok();
    let parts = silent::steam_parts(&super::slashed(folder), id, &read)
        .ok_or(t!("Steam's own record of this game does not match, uninstall it from Steam"))?;
    let running = || super::programs().into_iter().any(|(_, exe)| is_steam(&exe));
    let exe = super::programs().into_iter().map(|(_, exe)| exe).find(|exe| is_steam(exe));
    if let Some(exe) = &exe {
        let mut stop = Command::new(exe);
        super::quiet(&mut stop);
        stop.arg("-shutdown").spawn().map_err(|e| e.to_string())?;
        let since = Instant::now();
        while running() {
            if since.elapsed() > Duration::from_secs(45) {
                return Err(t!("Steam would not close, a game or a download may be running").into());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    let mut trouble = None;
    for part in parts.iter().filter(|p| p.symlink_metadata().is_ok()) {
        if let Err(e) = crate::disk::raze(part) {
            trouble = Some(t!("not fully deleted: {e}"));
        }
    }
    if let Some(exe) = exe {
        let mut again = Command::new(exe);
        super::quiet(&mut again);
        let _ = again.arg("-silent").spawn();
    }
    trouble.map_or(Ok(()), Err)
}

fn is_steam(exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("steam.exe"))
}
