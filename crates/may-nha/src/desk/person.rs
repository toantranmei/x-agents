//! Chạy như dịch vụ thì có quyền hệ thống. Đọc và ghi file của người dùng phải làm bằng quyền của chính họ, kẻo
//! một lối tắt đặt sẵn khiến quyền hệ thống ghi vào chỗ không nên.

use super::Res;
use crate::place::why;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{ImpersonateLoggedOnUser, RevertToSelf};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::core::GUID;
use x_agents_lang::t;

struct Person(HANDLE);

impl Drop for Person {
    fn drop(&mut self) {
        // SAFETY: tay nắm có đúng một chủ. Luôn trở về quyền cũ, kể cả khi việc bên trong hỏng.
        unsafe {
            RevertToSelf();
            CloseHandle(self.0);
        }
    }
}

/// Làm `work` với quyền của người đang ngồi máy. Nó nhận tay nắm quyền đó (chỉ có khi chạy trong dịch vụ) và thư
/// mục riêng của x-agents trong hồ sơ của họ.
pub fn with<T>(work: impl FnOnce(Option<HANDLE>, &Path) -> Res<T>) -> Res<T> {
    borrow(&FOLDERID_Profile, |token, folder| work(token, &crate::office::home_of(folder)))
}

/// Như `with` nhưng vẫn giữ quyền của mình: mở tiến trình thay người khác là việc chỉ hệ thống làm được.
pub fn beside<T>(work: impl FnOnce(Option<HANDLE>, &Path) -> Res<T>) -> Res<T> {
    borrow(&FOLDERID_Profile, |token, folder| {
        // SAFETY: chỉ bỏ quyền đang mượn của luồng này, sớm hơn một chút.
        unsafe { RevertToSelf() };
        work(token, &crate::office::home_of(folder))
    })
}

/// Như `with`, nhưng nhận thư mục tạm của x-agents.
pub fn as_user<T>(work: impl FnOnce(PathBuf) -> Res<T>) -> Res<T> {
    borrow(&FOLDERID_LocalAppData, |_, folder| work(folder.join("Temp").join("x-agents")))
}

fn borrow<T>(which: &GUID, work: impl FnOnce(Option<HANDLE>, PathBuf) -> Res<T>) -> Res<T> {
    let mut token = null_mut();
    let mut _person = None;
    // SAFETY: tay nắm nhận được có chủ ngay; quyền mượn chỉ áp cho luồng này.
    unsafe {
        if crate::service::is_hand() {
            if WTSQueryUserToken(WTSGetActiveConsoleSessionId(), &mut token) == 0 {
                return Err(t!("Nobody is signed in on the other machine.").into());
            }
            let person = Person(token);
            if ImpersonateLoggedOnUser(token) == 0 {
                return Err(why(t!("Could not act as the user")));
            }
            _person = Some(person);
        }
        let mut text = null_mut();
        let found = SHGetKnownFolderPath(which, 0, token, &mut text);
        if found < 0 {
            return Err(t!("The user's folder was not found.").into());
        }
        let long = (0..).take_while(|i| *text.add(*i) != 0).count();
        let folder = String::from_utf16_lossy(std::slice::from_raw_parts(text, long));
        CoTaskMemFree(text.cast());
        work((!token.is_null()).then_some(token), PathBuf::from(folder))
    }
}
