//! Gỡ app thay cho người đang ở xa, khi chủ máy đã cho phép từ trước.
//!
//! Windows đòi quyền quản trị để gỡ app cài cho cả máy, và hỏi ngay trên màn hình máy đó. Ở đây dịch vụ mở một tiến
//! trình bằng đúng quyền quản trị mà người ngồi máy vốn có, không hơn: họ không phải quản trị viên thì thôi. Tiến
//! trình đó chỉ biết gỡ một app có tên trong danh sách của Windows, bằng dòng lệnh mà app đó khai lúc cài, và chỉ
//! khi trình gỡ nằm ở nơi người dùng thường không sửa được.

use crate::desk::person;
use crate::pipe::Going;
use crate::place::{log, why, wide};
use crate::service::{self, Handle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::Threading::*;
use x_agents_lang::t;

type Res<T> = Result<T, String>;

pub const GO: &str = "--go-app";

/// Nằm trong thư mục chỉ quản trị viên ghi được, nên chương trình thường không tự bật được.
fn mark() -> PathBuf {
    service::data().join("cho-go-app")
}

pub fn allow(on: bool) -> Res<()> {
    let done = if on { std::fs::write(mark(), "") } else { std::fs::remove_file(mark()) };
    match done {
        Err(e) if on || e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Đang gỡ app nào; `None` là còn đang chạy.
static JOBS: Mutex<Vec<(String, Option<Res<()>>)>> = Mutex::new(Vec::new());

fn jobs() -> std::sync::MutexGuard<'static, Vec<(String, Option<Res<()>>)>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

fn said(state: &str) -> Going {
    Going { state: state.into(), why: String::new() }
}

pub fn may() -> Going {
    said(if service::is_hand() && mark().is_file() { "co" } else { "tat" })
}

pub fn how(key: &str) -> Going {
    match jobs().iter().find(|(k, _)| k == key) {
        None => said("tat"),
        Some((_, None)) => said("dang-go"),
        Some((_, Some(Ok(())))) => said("xong"),
        Some((_, Some(Err(why)))) if why == MUST_ASK => said("tat"),
        Some((_, Some(Err(why)))) => Going { state: "hong".into(), why: why.clone() },
    }
}

pub fn start(key: &str) -> Going {
    // Chỉ app cài cho cả máy; app của riêng người dùng thì họ tự gỡ được. Tên đi vào dòng lệnh nên không được có nháy.
    if may().state != "co" || key.starts_with("u:") || key.contains('"') || key.len() > 300 {
        return said("tat");
    }
    {
        let mut jobs = jobs();
        if jobs.iter().any(|(k, done)| k == key && done.is_none()) {
            return said("dang-go");
        }
        jobs.retain(|(k, _)| k != key);
        jobs.push((key.to_owned(), None));
    }
    let key = key.to_owned();
    std::thread::spawn(move || {
        log(&format!("uninstall {key}: started for the user"));
        let done = person::beside(|token, _| match token {
            Some(token) => run(token, &key),
            None => Err(t!("nobody is signed in").into()),
        });
        log(&format!("uninstall {key}: {}", done.as_ref().err().map_or("done", |e| e)));
        if let Some(job) = jobs().iter_mut().find(|(k, _)| *k == key) {
            job.1 = Some(done);
        }
    });
    said("dang-go")
}

/// Quyền quản trị của người này. Đăng nhập bằng tài khoản quản trị thì Windows giữ sẵn hai bản quyền: bản thường để
/// dùng hằng ngày, và bản này.
fn full(token: HANDLE) -> Res<Handle> {
    // SAFETY: các vùng nhớ đúng cỡ đã khai; tay nắm nhận được có chủ ngay.
    unsafe {
        let mut other: TOKEN_LINKED_TOKEN = std::mem::zeroed();
        let mut long = 0;
        let place = (&raw mut other).cast();
        let size = size_of::<TOKEN_LINKED_TOKEN>() as u32;
        if GetTokenInformation(token, TokenLinkedToken, place, size, &mut long) == 0 {
            return Err(t!("the person at that machine is not an administrator").into());
        }
        let other = Handle(other.LinkedToken);
        let mut up: TOKEN_ELEVATION = std::mem::zeroed();
        let (place, size) = ((&raw mut up).cast(), size_of::<TOKEN_ELEVATION>() as u32);
        if GetTokenInformation(other.0, TokenElevation, place, size, &mut long) == 0
            || up.TokenIsElevated == 0
        {
            return Err(t!("the person at that machine is not an administrator").into());
        }
        let mut own = null_mut();
        if DuplicateTokenEx(other.0, TOKEN_ALL_ACCESS, null(), SecurityImpersonation, TokenPrimary, &mut own)
            == 0
        {
            return Err(why(t!("could not duplicate the rights")));
        }
        Ok(Handle(own))
    }
}

fn run(token: HANDLE, key: &str) -> Res<()> {
    let token = full(token)?;
    let exe = service::program();
    let mut line = wide(&format!("\"{}\" {GO} \"{key}\"", exe.display()));
    let folder = wide(&exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    let mut desktop = wide(r"winsta0\default");
    // SAFETY: mọi chuỗi và cấu trúc sống qua lời gọi; bảng biến môi trường được trả lại; tay nắm có chủ.
    unsafe {
        let mut look: STARTUPINFOW = std::mem::zeroed();
        look.cb = size_of::<STARTUPINFOW>() as u32;
        look.lpDesktop = desktop.as_mut_ptr();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let mut own = null_mut();
        if CreateEnvironmentBlock(&mut own, token.0, 0) == 0 {
            return Err(why(t!("Could not get the user's environment")));
        }
        let flags = CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | CREATE_BREAKAWAY_FROM_JOB;
        let (line, folder) = (line.as_mut_ptr(), folder.as_ptr());
        let (a, b) = (null(), null());
        let done = CreateProcessAsUserW(token.0, a, line, null(), b, 0, flags, own, folder, &look, &mut made);
        DestroyEnvironmentBlock(own);
        if done == 0 {
            return Err(why(t!("could not start the process")));
        }
        let (process, _thread) = (Handle(made.hProcess), Handle(made.hThread));
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &mut code);
        match code {
            0 => Ok(()),
            GUARDED => Err(MUST_ASK.into()),
            code => Err(t!("its uninstaller stopped with code {code}")),
        }
    }
}

const GUARDED: u32 = 3;
/// Trình gỡ nằm ở chỗ ai cũng sửa được: trả lời như chưa được phép, để app quay về cách hỏi của Windows.
const MUST_ASK: &str = "must ask";

/// Phần chạy với quyền quản trị của người dùng.
pub fn go(words: &[String]) -> i32 {
    let Some(key) = words.first() else { return 2 };
    match x_agents_core::os::uninstall::quietly(key, true) {
        Ok(()) => 0,
        Err(why) => {
            let guarded = why == t!("its uninstaller is in a folder anyone can change");
            if guarded { GUARDED as i32 } else { 1 }
        }
    }
}
