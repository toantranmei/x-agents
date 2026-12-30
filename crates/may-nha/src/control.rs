//! Cho app đầy đủ xem và chỉnh dịch vụ. App không có quyền quản trị, nên việc cần quyền thì nhờ `may-nha.exe`
//! nằm cạnh nó xin.

use crate::pipe::{self, Ask};
use crate::{desk, place, service};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use x_agents_lang::t;
use x_agents_meet::View;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Có `may-nha.exe` để bật.
    pub able: bool,
    pub on: bool,
    /// Dịch vụ chạy bản khác với file nằm cạnh app.
    pub old: bool,
    /// Đã cài màn hình ảo.
    pub spare: bool,
    /// Cho gỡ app mà không hỏi quyền quản trị.
    pub silent: bool,
    pub view: View,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    /// Bật, hoặc đưa dịch vụ lên bản nằm cạnh app.
    TurnOn,
    TurnOff,
    AddSpare,
    DropSpare,
    /// Cho, hoặc thôi cho, gỡ app mà không hỏi.
    Silent(bool),
}

fn helper() -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name("may-nha.exe")
}

fn state(ask: &Ask) -> State {
    let exe = helper();
    let mut state = State {
        able: exe.is_file(),
        on: service::exists(),
        spare: desk::spare::is_installed(&service::spare_folder()),
        ..State::default()
    };
    if state.on {
        match pipe::ask(ask) {
            Ok(seen) => {
                state.silent = pipe::may_go();
                state.old = state.able && seen.build != place::build_of(&exe);
                state.view = seen.view();
            }
            Err(e) => state.view.error = Some(e),
        }
    }
    state
}

pub fn look() -> State {
    state(&Ask::Look)
}

pub fn renew() -> State {
    state(&Ask::Renew)
}

pub fn forget(id: &str) -> State {
    state(&Ask::Forget(id.to_owned()))
}

/// Ghi lại số phiên bản vào danh sách ứng dụng của Windows, sau khi vừa lên bản mới.
pub fn register() {
    let _ = std::process::Command::new(helper())
        .arg(crate::setup::REGISTER)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Windows sẽ hỏi quyền quản trị; chờ tới khi người dùng trả lời và việc xong.
pub fn change(deed: Deed) -> Result<(), String> {
    let word = match deed {
        Deed::TurnOn => service::TURN_ON,
        Deed::TurnOff => service::TURN_OFF,
        Deed::AddSpare => service::ADD_SPARE,
        Deed::DropSpare => service::DROP_SPARE,
        Deed::Silent(true) => service::GO_ON,
        Deed::Silent(false) => service::GO_OFF,
    };
    let mut command = std::process::Command::new(helper());
    let out = command.args([service::ASK, word]).creation_flags(CREATE_NO_WINDOW).output();
    let out = out.map_err(|e| t!("Could not run may-nha.exe: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    match out.status.success() {
        true => Ok(()),
        false if said.is_empty() => Err(t!("Could not do it.").into()),
        false => Err(said),
    }
}
