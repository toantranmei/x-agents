//! Cửa sổ hỏi chuyện dịch vụ qua một đường ống chỉ mở cho người đã bật dịch vụ.

use crate::place::{self, why, wide};
use serde::{Deserialize, Serialize};
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Pipes::*;
use x_agents_lang::t;
use x_agents_meet::{Host, Seen, View};

const NAME: &str = r"\\.\pipe\x-agents-may-nha";
const LONGEST: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
pub enum Ask {
    Look,
    Renew,
    Forget(String),
    /// Chủ máy có cho gỡ app mà không hỏi không.
    MayGo,
    /// Bắt đầu gỡ app này, và: tới đâu rồi.
    GoApp(String),
    GoAppSao(String),
}

/// Câu trả lời cho ba câu hỏi cuối. `core::os::uninstall` đọc đúng dạng này.
#[derive(Default, Serialize, Deserialize)]
pub struct Going {
    /// "tat", "co", "dang-go", "xong", "hong".
    pub state: String,
    pub why: String,
}

/// Hỏi về việc gỡ app. Dịch vụ bản cũ không hiểu thì coi như chưa cho.
pub fn may_go() -> bool {
    call(&Ask::MayGo)
        .ok()
        .and_then(|a| serde_json::from_slice::<Going>(&a).ok())
        .is_some_and(|g| g.state == "co")
}

pub fn ask(ask: &Ask) -> Result<Seen, String> {
    serde_json::from_slice(&call(ask)?).map_err(|e| e.to_string())
}

fn call(ask: &Ask) -> Result<Vec<u8>, String> {
    let said = serde_json::to_vec(ask).map_err(|e| e.to_string())?;
    let mut answer = vec![0u8; LONGEST];
    let mut length = 0;
    // SAFETY: các vùng nhớ đúng cỡ đã khai và sống qua lời gọi.
    let done = unsafe {
        CallNamedPipeW(
            wide(NAME).as_ptr(),
            said.as_ptr().cast(),
            said.len() as u32,
            answer.as_mut_ptr().cast(),
            LONGEST as u32,
            &mut length,
            500,
        )
    };
    if done == 0 {
        return Err(why(t!("The service does not answer yet")));
    }
    answer.truncate(length as usize);
    Ok(answer)
}

/// Trả lời mãi mãi. `owner` là mã của người dùng đã bật dịch vụ; người khác trên máy không hỏi được, vì ai xem
/// được mã ghép thì cũng điều khiển được máy này.
pub fn serve(host: &Result<Host, String>, owner: &str) -> String {
    let rule = wide(&format!("D:P(A;;GA;;;SY)(A;;GRGW;;;{owner})"));
    let mut lock = null_mut();
    // SAFETY: bộ khoá do hệ thống cấp, sống tới hết chương trình.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), 1, &mut lock, null_mut())
    };
    if made == 0 {
        return why(t!("Could not secure the pipe"));
    }
    let safe = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: lock,
        bInheritHandle: 0,
    };
    // SAFETY: đường ống là của riêng hàm này; các vùng nhớ sống qua từng lời gọi.
    unsafe {
        let pipe = CreateNamedPipeW(
            wide(NAME).as_ptr(),
            // Có ai mở sẵn đường ống trùng tên để giả làm dịch vụ thì không chạy.
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            LONGEST as u32,
            LONGEST as u32,
            0,
            &safe,
        );
        if pipe == INVALID_HANDLE_VALUE {
            return why(t!("Could not open the pipe"));
        }
        let mut said = vec![0u8; LONGEST];
        loop {
            if ConnectNamedPipe(pipe, null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let mut length = 0;
            if ReadFile(pipe, said.as_mut_ptr(), LONGEST as u32, &mut length, null_mut()) != 0 {
                let asked = serde_json::from_slice(&said[..length as usize]);
                let going = match &asked {
                    Ok(Ask::MayGo) => Some(crate::errand::may()),
                    Ok(Ask::GoApp(key)) => Some(crate::errand::start(key)),
                    Ok(Ask::GoAppSao(key)) => Some(crate::errand::how(key)),
                    _ => None,
                };
                let seen = match host {
                    Ok(host) => {
                        match asked {
                            Ok(Ask::Renew) => host.new_code(),
                            Ok(Ask::Forget(id)) => host.forget(&id),
                            _ => {}
                        }
                        Seen::of(host.view(), place::build())
                    }
                    Err(e) => Seen::of(View { error: Some(e.clone()), ..View::default() }, place::build()),
                };
                let answer = match going {
                    Some(going) => serde_json::to_vec(&going),
                    None => serde_json::to_vec(&seen),
                };
                let answer = answer.unwrap_or_default();
                WriteFile(pipe, answer.as_ptr(), answer.len() as u32, null_mut(), null_mut());
                FlushFileBuffers(pipe);
            }
            DisconnectNamedPipe(pipe);
        }
    }
}
