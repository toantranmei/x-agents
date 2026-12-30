//! Dịch vụ Windows, để vào được cả khi máy đang khoá, đang hỏi quyền quản trị, hay vừa khởi động lại.
//!
//! Màn hình khoá và hộp hỏi quyền nằm ở một mặt bàn riêng, chỉ chương trình của hệ thống mới thấy. Dịch vụ thì
//! không có màn hình nào cả, nên nó chỉ làm một việc: giữ cho một tiến trình có quyền hệ thống luôn chạy trong
//! phiên đang hiện trên màn hình. Tiến trình đó mới là bên chụp, bấm và nhận kết nối.
//!
//! File chạy của dịch vụ được chép vào Program Files: để ở chỗ ai cũng sửa được thì ai cũng chiếm được máy.

use crate::office::Office;
use crate::place::{self, alarm, why, wide};
use crate::{desk, pipe};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use x_agents_lang::t;
use x_agents_meet::{Book, Host};

type Res<T> = Result<T, String>;

const NAME: &str = "XAgentsMayNha";
const SHOWN: &str = "X Agents · Host";
fn about() -> &'static str {
    t!("Lets paired machines view and control this machine, even while the screen is locked.")
}

pub const RUN: &str = "--dich-vu";
pub const HAND: &str = "--tay-may";
pub const TURN_ON: &str = "--bat-dich-vu";
pub const TURN_OFF: &str = "--tat-dich-vu";
pub const ADD_SPARE: &str = "--cai-man-hinh-ao";
pub const DROP_SPARE: &str = "--go-man-hinh-ao";
/// Cho hoặc thôi cho gỡ app mà không hỏi quyền quản trị.
pub const GO_ON: &str = "--cho-go-app";
pub const GO_OFF: &str = "--thoi-cho-go-app";
/// App nhờ xin quyền quản trị rồi làm việc đi sau lời này.
pub const ASK: &str = "--xin";

/// Hỏi thẳng Windows chứ không đọc biến môi trường: biến đó người dùng thường cũng đặt được.
fn home() -> PathBuf {
    let mut text = null_mut();
    // SAFETY: hệ thống cấp chuỗi kết thúc bằng 0; đọc xong thì trả lại.
    unsafe {
        let found = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut text);
        let files = if found >= 0 { read_wide(text) } else { r"C:\Program Files".into() };
        CoTaskMemFree(text.cast());
        PathBuf::from(files).join("x-agents")
    }
}

/// # Safety
/// `text` phải trỏ tới chuỗi kết thúc bằng 0.
unsafe fn read_wide(text: *const u16) -> String {
    // SAFETY: người gọi đã hứa.
    unsafe {
        let long = (0..).take_while(|i| *text.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, long))
    }
}

pub fn program() -> PathBuf {
    home().join("x-agents-may-nha.exe")
}

/// Nằm dưới Program Files nên người dùng thường không dựng sẵn thư mục giả ở đây được.
pub fn data() -> PathBuf {
    home().join("du-lieu")
}

/// Driver màn hình ảo và cài đặt của nó. Ai cũng đọc được, chỉ quản trị viên sửa được.
pub fn spare_folder() -> PathBuf {
    home().join("man-hinh-ao")
}

/// Tay nắm của hệ thống, tự đóng.
pub struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: mỗi tay nắm chỉ có một chủ.
        unsafe { CloseHandle(self.0) };
    }
}

struct Entry(SC_HANDLE);

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: như trên.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn entry(manager: u32, service: u32) -> Res<Entry> {
    entry_of(NAME, manager, service)
}

fn entry_of(name: &str, manager: u32, service: u32) -> Res<Entry> {
    // SAFETY: tên sống qua lời gọi.
    unsafe {
        let all = OpenSCManagerW(null(), null(), manager);
        if all.is_null() {
            return Err(why(t!("Could not open the service list")));
        }
        let all = Entry(all);
        let one = OpenServiceW(all.0, wide(name).as_ptr(), service);
        if one.is_null() { Err(why(t!("Could not open the service"))) } else { Ok(Entry(one)) }
    }
}

pub fn exists() -> bool {
    entry(SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS).is_ok()
}

/// Mã của người đang dùng máy, dạng `S-1-5-…`.
pub fn me() -> Res<String> {
    // SAFETY: vùng nhớ đủ chỗ cho mã người dùng dài nhất; chuỗi hệ thống cấp được trả lại.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(why(t!("Could not tell who is using this machine")));
        }
        let token = Handle(token);
        let mut room = [0u64; 64];
        let mut length = 0;
        let (place, size) = (room.as_mut_ptr().cast(), size_of_val(&room) as u32);
        if GetTokenInformation(token.0, TokenUser, place, size, &mut length) == 0 {
            return Err(why(t!("Could not tell who is using this machine")));
        }
        let user = &*room.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(why(t!("Could not tell who is using this machine")));
        }
        let said = read_wide(text);
        LocalFree(text.cast());
        Ok(said)
    }
}

/// Chạy lại chính chương trình này với quyền quản trị, Windows sẽ hỏi người dùng. Chờ tới khi xong.
pub fn as_admin(what: &str) -> Res<()> {
    let me = me()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (file, verb) = (wide(&exe.to_string_lossy()), wide("runas"));
    let words = wide(&format!("{what} {me} \"{}\"", place::folder().display()));
    // SAFETY: cấu trúc và các chuỗi sống qua lời gọi; tay nắm trả về được đóng.
    unsafe {
        let mut job: SHELLEXECUTEINFOW = std::mem::zeroed();
        job.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        job.fMask = SEE_MASK_NOCLOSEPROCESS;
        job.lpVerb = verb.as_ptr();
        job.lpFile = file.as_ptr();
        job.lpParameters = words.as_ptr();
        // Tiến trình kia không có cửa sổ riêng, nhưng hộp hỏi của Windows mở từ nó thì phải hiện ra.
        job.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut job) == 0 {
            return match GetLastError() {
                ERROR_CANCELLED => Err(t!("You refused administrator rights.").into()),
                _ => Err(why(t!("Could not get administrator rights"))),
            };
        }
        let process = Handle(job.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &mut code);
        // Lý do đã hiện thành hộp thoại ở tiến trình kia.
        if code == 0 { Ok(()) } else { Err(t!("Could not do it.").into()) }
    }
}

fn copy_file(from: &Path, to: &Path) -> Res<()> {
    let mut last = String::new();
    // Dịch vụ cũ vừa dừng có thể còn giữ file thêm một lát.
    for _ in 0..30 {
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(t!("Could not copy to {}: {last}", to.display()))
}

/// Thư mục chỉ hệ thống và quản trị viên đọc được, vì có khoá riêng của máy.
fn make_vault(dir: &Path) -> Res<()> {
    if dir.is_dir() {
        return Ok(());
    }
    // SAFETY: các con trỏ sống qua lời gọi; bộ khoá được trả lại.
    unsafe {
        let mut lock = null_mut();
        let rule = wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), 1, &mut lock, null_mut()) == 0
        {
            return Err(why(t!("Could not secure the data folder")));
        }
        let safe = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: lock,
            bInheritHandle: 0,
        };
        let made = CreateDirectoryW(wide(&dir.to_string_lossy()).as_ptr(), &safe);
        let result = if made == 0 { Err(why(t!("Could not create the data folder"))) } else { Ok(()) };
        LocalFree(lock);
        result
    }
}

/// `owner` đi vào luật khoá của đường ống nên phải đúng dạng.
fn is_user(owner: &str) -> bool {
    owner.starts_with("S-1-") && owner.chars().skip(4).all(|c| c.is_ascii_digit() || c == '-')
}

/// Cho riêng chương trình này nhận gói UDP từ ngoài vào. Windows chỉ hỏi người dùng khi chương trình có cửa sổ;
/// dịch vụ thì nó chặn luôn không nói gì, và hai máy chỉ còn cách đi vòng qua trạm.
fn open_wall(open: bool) {
    let name = format!("name={SHOWN}");
    wall(&["delete", "rule", &name]);
    // Tên cũ của luật này, tới bản 0.1.3 và 0.1.8.
    for old in ["name=x-agents · Máy nhà", "name=x-agents · Host"] {
        wall(&["delete", "rule", old]);
    }
    if open {
        let program = format!("program={}", program().display());
        if !wall(&["add", "rule", &name, "dir=in", "action=allow", "protocol=udp", &program]) {
            place::log("could not open the Windows firewall for x-agents");
        }
    }
}

fn wall(words: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    let mut netsh = std::process::Command::new(system_folder().join("netsh.exe"));
    let done = netsh.args(["advfirewall", "firewall"]).args(words).creation_flags(CREATE_NO_WINDOW).output();
    done.is_ok_and(|out| out.status.success())
}

fn system_folder() -> PathBuf {
    let mut room = [0u16; 260];
    // SAFETY: vùng nhớ đúng cỡ đã khai.
    let long = unsafe { GetSystemDirectoryW(room.as_mut_ptr(), room.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&room[..long.min(room.len())]))
}

fn turn_on(owner: &str, from: &Path) -> Res<()> {
    if !is_user(owner) {
        return Err(t!("Could not tell who is turning on the service.").into());
    }
    stop()?;
    std::fs::create_dir_all(home()).map_err(|e| t!("Could not create {}: {e}", home().display()))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    copy_file(&exe, &program())?;
    make_vault(&data())?;
    inherit()?;
    // Giữ nguyên khoá và các máy đã ghép, khỏi phải ghép lại.
    for name in ["khoa-rieng", "may-da-ghep.json"] {
        let (old, new) = (from.join(name), data().join(name));
        if old.is_file() && !new.is_file() {
            copy_file(&old, &new)?;
        }
    }
    std::fs::write(data().join("chu.txt"), owner).map_err(|e| e.to_string())?;
    open_wall(true);

    // SAFETY: các chuỗi sống qua lời gọi; tay nắm tự đóng.
    unsafe {
        let all = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE);
        if all.is_null() {
            return Err(why(t!("Could not open the service list")));
        }
        let all = Entry(all);
        let command = wide(&format!("\"{}\" {RUN}", program().display()));
        let mut made = CreateServiceW(
            all.0,
            wide(NAME).as_ptr(),
            wide(SHOWN).as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        );
        if made.is_null() && GetLastError() == ERROR_SERVICE_EXISTS {
            made = OpenServiceW(all.0, wide(NAME).as_ptr(), SERVICE_ALL_ACCESS);
        }
        if made.is_null() {
            return Err(why(t!("Could not create the service")));
        }
        let made = Entry(made);
        let mut about = wide(about());
        let about = SERVICE_DESCRIPTIONW { lpDescription: about.as_mut_ptr() };
        ChangeServiceConfig2W(made.0, SERVICE_CONFIG_DESCRIPTION, (&raw const about).cast());
        // Hỏng thì tự chạy lại: người dùng có thể đang ở xa.
        let mut again = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 2000 }; 3];
        let retry = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 3600,
            lpRebootMsg: null_mut(),
            lpCommand: null_mut(),
            cActions: 3,
            lpsaActions: again.as_mut_ptr(),
        };
        ChangeServiceConfig2W(made.0, SERVICE_CONFIG_FAILURE_ACTIONS, (&raw const retry).cast());
        if StartServiceW(made.0, 0, null()) == 0 && GetLastError() != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(why(t!("Could not start the service")));
        }
    }
    Ok(())
}

fn before() -> PathBuf {
    program().with_extension("cu")
}

fn refused() -> PathBuf {
    home().join("ban-hong.txt")
}

/// Bản đã thử mà không trụ nổi.
pub fn is_refused(version: &str) -> bool {
    std::fs::read_to_string(refused()).is_ok_and(|v| v.trim() == version)
}

/// Thay chương trình của dịch vụ. File đang chạy không ghi đè được nhưng đổi tên được.
pub fn replace(bytes: &[u8], version: &str) -> Res<()> {
    let (now, old, new) = (program(), before(), program().with_extension("moi.exe"));
    std::fs::write(&new, bytes).map_err(|e| t!("Could not write {}: {e}", new.display()))?;
    if !crate::renew::runs(&new) {
        let _ = std::fs::write(refused(), version);
        return Err(t!("version {version} does not run on this machine"));
    }
    // Bản cũ hơn nữa có thể còn đang chạy ở tiến trình giữ cửa của dịch vụ: đẩy nó sang tên khác.
    if std::fs::remove_file(&old).is_err() && old.exists() {
        let aside = (1..).map(|n| program().with_extension(format!("cu{n}")));
        let aside = aside.into_iter().find(|p| std::fs::remove_file(p).is_ok() || !p.exists());
        let _ = aside.map(|to| std::fs::rename(&old, to));
    }
    std::fs::rename(&now, &old).map_err(|e| t!("Could not move the old version: {e}"))?;
    if let Err(e) = std::fs::rename(&new, &now) {
        let _ = std::fs::rename(&old, &now);
        return Err(t!("Could not put the new version in place: {e}"));
    }
    let _ = std::fs::write(home().join("ban-dang-thu.txt"), version);
    Ok(())
}

/// Bản vừa thay cứ mở là tắt: trả bản cũ về chỗ.
fn put_back() {
    let trial = home().join("ban-dang-thu.txt");
    let Ok(version) = std::fs::read_to_string(&trial) else { return };
    let _ = std::fs::write(refused(), &version);
    let _ = std::fs::remove_file(&trial);
    let _ = std::fs::rename(program(), program().with_extension("hong"));
    let _ = std::fs::rename(before(), program());
    place::log(&format!("update: version {version} did not hold up, went back to the old one"));
}

/// Dừng hẳn rồi mới trả về. Chưa có dịch vụ thì thôi.
fn stop() -> Res<()> {
    stop_of(NAME)
}

fn stop_of(name: &str) -> Res<()> {
    let Ok(service) = entry_of(name, SC_MANAGER_CONNECT, SERVICE_STOP | SERVICE_QUERY_STATUS) else {
        return Ok(());
    };
    // SAFETY: `status` sống qua lời gọi.
    unsafe {
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        ControlService(service.0, SERVICE_CONTROL_STOP, &mut status);
        for _ in 0..100 {
            if QueryServiceStatus(service.0, &mut status) == 0 || status.dwCurrentState == SERVICE_STOPPED {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Err(t!("The service would not stop.").into())
}

/// App từng có tên khác. Gỡ dịch vụ tên cũ và mang khoá cùng danh sách máy đã ghép sang, để không phải ghép lại.
fn inherit() -> Res<()> {
    const OLD: &str = "XuongMayNha";
    let Ok(service) = entry_of(OLD, SC_MANAGER_CONNECT, 0x10000) else { return Ok(()) };
    stop_of(OLD)?;
    let old = home().with_file_name("Xuong");
    for name in ["khoa-rieng", "may-da-ghep.json"] {
        let (from, to) = (old.join("du-lieu").join(name), data().join(name));
        if from.is_file() && !to.is_file() {
            copy_file(&from, &to)?;
        }
    }
    // SAFETY: tay nắm còn mở.
    if unsafe { DeleteService(service.0) } == 0 {
        return Err(why(t!("Could not remove the service with the old name")));
    }
    wall(&["delete", "rule", "name=Xuong · Máy nhà"]);
    // Màn hình ảo đang đọc cài đặt ở thư mục cũ thì để yên.
    if !old.join("man-hinh-ao").exists() {
        let _ = std::fs::remove_dir_all(old);
    }
    Ok(())
}

fn turn_off() -> Res<()> {
    stop()?;
    desk::spare::remove(&spare_folder())?;
    open_wall(false);
    // 0x10000 là quyền xoá.
    let service = entry(SC_MANAGER_CONNECT, 0x10000)?;
    // SAFETY: tay nắm còn mở.
    if unsafe { DeleteService(service.0) } == 0 {
        return Err(why(t!("Could not remove the service")));
    }
    drop(service);
    for _ in 0..20 {
        if std::fs::remove_dir_all(home()).is_ok() || !home().exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// App không tự xin quyền được, vì phần cần quyền nằm trong chương trình này.
pub fn forward(words: &[String]) -> i32 {
    let Some(what) = words.first() else { return 2 };
    // Lý do hỏng do app đọc từ đường ra.
    match as_admin(what) {
        Ok(()) => 0,
        Err(e) => {
            println!("{e}");
            1
        }
    }
}

/// Phần chạy với quyền quản trị, rồi thoát.
pub fn admin(words: &[String]) -> i32 {
    let word = |i: usize| words.get(i).map_or("", String::as_str);
    let done = match word(0) {
        TURN_ON => turn_on(word(1), Path::new(word(2))),
        ADD_SPARE => desk::spare::install(&spare_folder()),
        DROP_SPARE => desk::spare::remove(&spare_folder()),
        GO_ON => crate::errand::allow(true),
        GO_OFF => crate::errand::allow(false),
        _ => turn_off(),
    };
    match done {
        Ok(()) => 0,
        Err(e) => {
            alarm(&e);
            1
        }
    }
}

// ---- Phần chạy trong dịch vụ ----

static STATUS: AtomicIsize = AtomicIsize::new(0);
static STOP: AtomicIsize = AtomicIsize::new(0);
static MOVED: AtomicIsize = AtomicIsize::new(0);
static SECURE: AtomicIsize = AtomicIsize::new(0);
/// Tiến trình này là tay máy của dịch vụ, có quyền hệ thống.
static IS_HAND: AtomicBool = AtomicBool::new(false);

const SECURE_BELL: &str = r"Global\XAgentsCtrlAltDel";
const POLICY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const POLICY_NAME: &str = "SoftwareSASGeneration";

pub fn run() {
    place::live_in(data());
    place::speak_up_on_crash(false);
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    // SAFETY: bảng sống tới khi hàm trả về, tức là khi dịch vụ dừng.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        place::log(&why(t!("service: could not reach Windows")));
    }
}

fn report(state: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE
        } else {
            0
        },
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 10_000,
    };
    // SAFETY: tay nắm trạng thái sống tới hết chương trình.
    unsafe { SetServiceStatus(STATUS.load(Relaxed) as SERVICE_STATUS_HANDLE, &status) };
}

unsafe extern "system" fn on_control(
    control: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    let ring = |bell: &AtomicIsize| {
        // SAFETY: hai chuông được tạo trước khi hàm này được gọi và không bao giờ đóng.
        unsafe { SetEvent(bell.load(Relaxed) as HANDLE) };
    };
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING);
            ring(&STOP);
        }
        SERVICE_CONTROL_SESSIONCHANGE => ring(&MOVED),
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED,
    }
    NO_ERROR
}

unsafe extern "system" fn service_main(_: u32, _: *mut *mut u16) {
    // SAFETY: các chuông sống tới hết chương trình; tên sống qua lời gọi.
    unsafe {
        STOP.store(CreateEventW(null(), 1, 0, null()) as isize, Relaxed);
        MOVED.store(CreateEventW(null(), 0, 0, null()) as isize, Relaxed);
        // Không khai luật khoá thì chỉ hệ thống được bấm chuông này.
        SECURE.store(CreateEventW(null(), 0, 0, wide(SECURE_BELL).as_ptr()) as isize, Relaxed);
        let status = RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(on_control), null());
        STATUS.store(status as isize, Relaxed);
    }
    report(SERVICE_RUNNING);
    watch_over();
    report(SERVICE_STOPPED);
}

fn wait(on: &[HANDLE], ms: u32) -> Option<usize> {
    // SAFETY: các tay nắm còn mở.
    let which = unsafe { WaitForMultipleObjects(on.len() as u32, on.as_ptr(), 0, ms) };
    Some((which.checked_sub(WAIT_OBJECT_0)?) as usize).filter(|i| *i < on.len())
}

/// Giữ cho luôn có đúng một tiến trình trong phiên đang hiện trên màn hình.
fn watch_over() {
    let [stop, moved, secure] = [&STOP, &MOVED, &SECURE].map(|bell| bell.load(Relaxed) as HANDLE);
    let mut quick = 0;
    loop {
        let born = std::time::Instant::now();
        // SAFETY: hàm chỉ trả về một số.
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        let started = if session == u32::MAX { Err(t!("no session yet").into()) } else { start_in(session) };
        match started {
            Ok((process, _job)) => loop {
                match wait(&[stop, process.0, moved, secure], INFINITE) {
                    Some(1) => {
                        place::log("service: the process just exited, starting it again");
                        quick = if born.elapsed() < Duration::from_secs(20) { quick + 1 } else { 0 };
                        if quick == 3 {
                            put_back();
                        }
                        break;
                    }
                    // Đổi người dùng hay đăng nhập từ xa: phiên khác lên màn hình thì chuyển theo.
                    // SAFETY: như trên.
                    Some(2) if unsafe { WTSGetActiveConsoleSessionId() } == session => {}
                    Some(2) => break,
                    Some(3) => press_secure(),
                    // `_job` đóng lại là tiến trình bị dừng theo.
                    _ => return,
                }
            },
            Err(e) => place::log(&format!("service: {e}")),
        }
        if wait(&[stop], 1500) == Some(0) {
            return;
        }
    }
}

/// Luật của máy về việc chương trình tự bấm Ctrl+Alt+Del; `None` là chưa ai đặt.
fn policy() -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: các chuỗi và vùng nhớ sống qua lời gọi.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(POLICY).as_ptr(),
            wide(POLICY_NAME).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (read == ERROR_SUCCESS).then_some(value)
}

/// Nhờ dịch vụ bấm Ctrl+Alt+Del, vì Windows chỉ nhận từ dịch vụ.
pub fn secure() -> Res<()> {
    if !is_hand() {
        return Err(t!("To send Ctrl+Alt+Del, turn on \"Use while locked\" in X Agents on the \
             other machine.")
        .into());
    }
    // Bit đầu là cho phép dịch vụ. Người quản trị đã cấm thì thôi.
    if policy().is_some_and(|p| p & 1 == 0) {
        return Err(t!(
            "The administrator of the other machine does not allow Ctrl+Alt+Del from a distance."
        )
        .into());
    }
    // SAFETY: tay nắm có chủ ngay.
    unsafe {
        let bell = OpenEventW(EVENT_MODIFY_STATE, 0, wide(SECURE_BELL).as_ptr());
        if bell.is_null() {
            return Err(why(t!("Could not call the service")));
        }
        SetEvent(Handle(bell).0);
    }
    Ok(())
}

pub fn is_hand() -> bool {
    IS_HAND.load(Relaxed)
}

/// Chạy trong dịch vụ. Chưa ai đặt luật thì mở luật đúng trong lúc bấm rồi trả lại như cũ.
fn press_secure() {
    let ours = match policy() {
        None => true,
        Some(p) if p & 1 == 1 => false,
        Some(_) => return,
    };
    // SAFETY: các chuỗi sống qua lời gọi; `SendSAS` đúng kiểu như tài liệu của Windows.
    unsafe {
        let library = LoadLibraryExW(wide("sas.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        let Some(send) =
            (!library.is_null()).then(|| GetProcAddress(library, c"SendSAS".as_ptr().cast())).flatten()
        else {
            return place::log(&why(t!("service: this machine has no SendSAS")));
        };
        let send: unsafe extern "system" fn(i32) = std::mem::transmute(send);
        let (key, name) = (wide(POLICY), wide(POLICY_NAME));
        if ours {
            let yes = 1u32;
            let value = (&raw const yes).cast();
            RegSetKeyValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), REG_DWORD, value, 4);
        }
        send(0);
        if ours {
            std::thread::sleep(Duration::from_millis(500));
            RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr());
        }
    }
}

fn start_in(session: u32) -> Res<(Handle, Handle)> {
    // SAFETY: mọi cấu trúc sống qua lời gọi; tay nắm nào nhận được cũng có chủ.
    unsafe {
        let mut mine = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut mine) == 0 {
            return Err(why(t!("could not open the rights of the service")));
        }
        let mine = Handle(mine);
        let mut token = null_mut();
        if DuplicateTokenEx(mine.0, TOKEN_ALL_ACCESS, null(), SecurityImpersonation, TokenPrimary, &mut token)
            == 0
        {
            return Err(why(t!("could not duplicate the rights")));
        }
        let token = Handle(token);
        if SetTokenInformation(token.0, TokenSessionId, (&raw const session).cast(), 4) == 0 {
            return Err(why(t!("could not switch to the current session")));
        }
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(why(t!("could not create the process group")));
        }
        let job = Handle(job);
        let mut limit: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limit.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = size_of_val(&limit) as u32;
        SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limit).cast(), size);

        // Theo tên chứ không theo file đang chạy: dịch vụ vừa lên bản mới thì mở bản mới.
        let mut command = wide(&format!("\"{}\" {HAND}", program().display()));
        let mut desktop = wide(r"winsta0\default");
        let mut look: STARTUPINFOW = std::mem::zeroed();
        look.cb = size_of::<STARTUPINFOW>() as u32;
        look.lpDesktop = desktop.as_mut_ptr();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let done = CreateProcessAsUserW(
            token.0,
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW | CREATE_SUSPENDED,
            null(),
            null(),
            &look,
            &mut made,
        );
        if done == 0 {
            return Err(why(t!("could not start the process")));
        }
        let (process, thread) = (Handle(made.hProcess), Handle(made.hThread));
        // Vào nhóm rồi mới cho chạy, để dịch vụ dừng là nó dừng theo.
        AssignProcessToJobObject(job.0, process.0);
        ResumeThread(thread.0);
        Ok((process, job))
    }
}

/// Tiến trình có quyền hệ thống, chạy trong phiên đang hiện trên màn hình. Không có cửa sổ nào.
pub fn hand() {
    IS_HAND.store(true, Relaxed);
    place::live_in(data());
    place::speak_up_on_crash(false);
    crate::stay_awake();
    let owner = std::fs::read_to_string(data().join("chu.txt")).unwrap_or_default();
    let host = Host::start(
        Book::at(data()),
        place::computer(),
        Some(Arc::new(desk::Screen::default())),
        Some(Arc::new(Office)),
        || {},
    );
    if let Err(e) = &host {
        place::log(&format!("service: {e}"));
    }
    let host = Arc::new(host);
    let watched = host.clone();
    std::thread::spawn(move || {
        if let Ok(host) = &*watched {
            crate::renew::keep(host);
        }
    });
    let owner = if is_user(owner.trim()) { owner.trim() } else { "BA" };
    let end = pipe::serve(&host, owner);
    // Không có đường ống thì cửa sổ không xem được mã, nhưng máy đã ghép vẫn vào được.
    place::log(&format!("service: {end}"));
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
