//! Cho máy đã ghép làm việc với phần chạy nền của x-agents trên máy này: dự án, terminal, git.
//!
//! Phần chạy nền thuộc về người đang ngồi máy và chạy bằng quyền của họ, không bao giờ bằng quyền hệ thống.

use crate::desk::person;
use crate::place::{log, why, wide};
use crate::service;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::Threading::*;
use x_agents_core::os::Stream;
use x_agents_core::paths::Paths;
use x_agents_lang::t;

type Res<T> = Result<T, String>;

fn not_there() -> &'static str {
    t!("The other machine only has remote control so far. Install the full x-agents app there \
 to see its projects and terminals.")
}

pub struct Office;

impl x_agents_meet::Office for Office {
    fn open(&self) -> Res<Stream> {
        // Đọc mã vào cửa bằng quyền của chính chủ nó.
        let there = |home: &Path| Stream::connect(Paths::at(home).socket());
        let (home, near) = person::with(|_, home| Ok((home.to_owned(), there(home).ok())))?;
        if let Some(near) = near {
            return Ok(near);
        }
        let exe = tool(&home).ok_or(not_there())?;
        person::beside(|token, _| start(token, &exe, "daemon", &home))?;
        let since = Instant::now();
        loop {
            if let Ok(near) = person::with(|_, home| there(home).map_err(|e| e.to_string())) {
                return Ok(near);
            }
            if since.elapsed() > Duration::from_secs(10) {
                return Err(t!("The background process on the other machine could not start.").into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Lệnh `x-agents` của người có thư mục `home`: bản cài đầy đủ, hoặc bản do máy khác chép sang.
pub fn tool(home: &Path) -> Option<PathBuf> {
    let installed = home.parent().map(|user| user.join(r"AppData\Local\Programs\x-agents\bin\x-agents.exe"));
    installed.into_iter().chain([Paths::at(home).tool()]).find(|exe| exe.is_file())
}

/// Chạy `x-agents <word>` ở phía sau, cho người có `token`; không có thì cho chính người đang chạy chương trình này.
pub fn start(token: Option<HANDLE>, exe: &Path, word: &str, home: &Path) -> Res<()> {
    let line = format!("\"{}\" {word}", exe.display());
    let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
    // Dịch vụ dừng thì kéo theo mọi tiến trình trong nhóm của nó, mà terminal thì phải sống tiếp.
    let flags = if service::is_hand() { flags | CREATE_BREAKAWAY_FROM_JOB } else { flags };
    let (mut line, folder) = (wide(&line), wide(&home.to_string_lossy()));
    let mut desktop = wide(r"winsta0\default");
    // SAFETY: mọi chuỗi và cấu trúc sống qua lời gọi; bảng biến môi trường được trả lại.
    unsafe {
        let mut look: STARTUPINFOW = std::mem::zeroed();
        look.cb = size_of::<STARTUPINFOW>() as u32;
        look.lpDesktop = desktop.as_mut_ptr();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let done = match token {
            Some(token) => {
                let mut own = null_mut();
                if CreateEnvironmentBlock(&mut own, token, 0) == 0 {
                    return Err(why(t!("Could not get the user's environment")));
                }
                let (line, folder) = (line.as_mut_ptr(), folder.as_ptr());
                let (a, b) = (null(), null());
                let done =
                    CreateProcessAsUserW(token, a, line, null(), b, 0, flags, own, folder, &look, &mut made);
                DestroyEnvironmentBlock(own);
                done
            }
            None => {
                let (line, folder) = (line.as_mut_ptr(), folder.as_ptr());
                CreateProcessW(null(), line, null(), null(), 0, flags, null(), folder, &look, &mut made)
            }
        };
        if done == 0 {
            return Err(why(t!("Could not run the x-agents command")));
        }
        CloseHandle(made.hProcess);
        CloseHandle(made.hThread);
    }
    log(&format!("run x-agents {word} for the user"));
    Ok(())
}

/// Thư mục `.x-agents` của người có `token`.
pub fn home_of(user: PathBuf) -> PathBuf {
    x_agents_core::paths::home_in(&user)
}
