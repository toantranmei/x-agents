//! Cửa sổ hỏi chuyện dịch vụ qua một đường ống chỉ mở cho người đã bật dịch vụ.

use crate::place::{self, why, wide};
use serde::{Deserialize, Serialize};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Pipes::*;
use x_agents_meet::{Host, Peer, View};

const NAME: &str = r"\\.\pipe\x-agents-may-nha";
const LONGEST: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
pub enum Ask {
    Look,
    Renew,
    Forget(String),
}

/// Như `View`, nhưng gửi được sang tiến trình khác.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Seen {
    online: bool,
    /// Mã và số giây còn lại.
    code: Option<(String, u64)>,
    peers: Vec<Peer>,
    guest: Option<String>,
    driven: bool,
    error: Option<String>,
    pub build: String,
}

impl Seen {
    fn of(view: View) -> Self {
        let left = |until: Instant| until.saturating_duration_since(Instant::now()).as_secs();
        Self {
            online: view.online,
            code: view.code.map(|(code, until)| (code, left(until))),
            peers: view.peers,
            guest: view.guest,
            driven: view.driven,
            error: view.error,
            build: place::build().to_owned(),
        }
    }

    pub fn view(self) -> View {
        View {
            online: self.online,
            code: self.code.map(|(code, left)| (code, Instant::now() + Duration::from_secs(left))),
            peers: self.peers,
            guest: self.guest,
            driven: self.driven,
            error: self.error,
        }
    }
}

pub fn ask(ask: &Ask) -> Result<Seen, String> {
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
        return Err(why("Dịch vụ chưa trả lời"));
    }
    serde_json::from_slice(&answer[..length as usize]).map_err(|e| e.to_string())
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
        return why("Không khoá được đường ống");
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
            return why("Không mở được đường ống");
        }
        let mut said = vec![0u8; LONGEST];
        loop {
            if ConnectNamedPipe(pipe, null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let mut length = 0;
            if ReadFile(pipe, said.as_mut_ptr(), LONGEST as u32, &mut length, null_mut()) != 0 {
                let seen = match host {
                    Ok(host) => {
                        match serde_json::from_slice(&said[..length as usize]) {
                            Ok(Ask::Renew) => host.new_code(),
                            Ok(Ask::Forget(id)) => host.forget(&id),
                            _ => {}
                        }
                        Seen::of(host.view())
                    }
                    Err(e) => {
                        Seen { error: Some(e.clone()), build: place::build().into(), ..Seen::default() }
                    }
                };
                let answer = serde_json::to_vec(&seen).unwrap_or_default();
                WriteFile(pipe, answer.as_ptr(), answer.len() as u32, null_mut(), null_mut());
                FlushFileBuffers(pipe);
            }
            DisconnectNamedPipe(pipe);
        }
    }
}
