//! Màn hình khoá và hộp hỏi quyền quản trị là những mặt bàn riêng. Luồng nào chụp hay bấm phím thì phải tự
//! chuyển sang mặt bàn đang hiện, nếu có quyền.

use std::cell::{Cell, RefCell};
use windows_sys::Win32::System::StationsAndDesktops::*;
use x_agents_lang::t;

struct Desktop(HDESK);

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: mỗi tay nắm chỉ có một chủ.
        unsafe { CloseDesktop(self.0) };
    }
}

thread_local! {
    /// Mặt bàn luồng này đang ở, và tên của nó.
    static HERE: RefCell<Option<(Desktop, Vec<u16>)>> = const { RefCell::new(None) };
    static TOLD: Cell<bool> = const { Cell::new(false) };
}

fn name(desktop: HDESK) -> Vec<u16> {
    let mut text = vec![0u16; 64];
    let mut length = 0;
    // SAFETY: vùng nhớ đúng cỡ đã khai.
    let done = unsafe {
        GetUserObjectInformationW(desktop.cast(), UOI_NAME, text.as_mut_ptr().cast(), 128, &mut length)
    };
    text.truncate(if done == 0 { 0 } else { length as usize / 2 });
    text
}

/// Máy đang khoá hay đang hỏi quyền, mà chương trình này không được phép nhìn vào đó.
pub fn is_blind() -> bool {
    // SAFETY: tay nắm trả về có chủ ngay.
    let shown = unsafe { OpenInputDesktop(0, 0, 0x1000_0000) };
    if shown.is_null() {
        return true;
    }
    drop(Desktop(shown));
    false
}

/// `true` nếu vừa chuyển sang mặt bàn khác. Không có quyền thì ở yên chỗ cũ.
pub fn follow() -> bool {
    // 0x10000000 là mọi quyền trên mặt bàn đó.
    // SAFETY: tay nắm trả về có chủ ngay.
    let shown = unsafe { OpenInputDesktop(0, 0, 0x1000_0000) };
    if shown.is_null() {
        // Đang ở màn hình khoá mà không có quyền hệ thống thì rơi vào đây.
        return false;
    }
    let shown = Desktop(shown);
    let title = name(shown.0);
    HERE.with(|here| {
        let mut here = here.borrow_mut();
        if here.as_ref().is_some_and(|h| h.1 == title) {
            return false;
        }
        // SAFETY: luồng gọi hàm này không có cửa sổ nào. Mặt bàn cũ chỉ đóng sau khi đã rời đi.
        if unsafe { SetThreadDesktop(shown.0) } == 0 {
            // Hỏi lại mười lần mỗi giây, nên chỉ kể một lần.
            if !TOLD.replace(true) {
                crate::log(&crate::place::why(t!("could not switch to the current desktop")));
            }
            return false;
        }
        TOLD.set(false);
        crate::log(&format!("on desktop {}", String::from_utf16_lossy(&title).trim_end_matches('\0')));
        let first = here.replace((shown, title)).is_none();
        !first
    })
}
