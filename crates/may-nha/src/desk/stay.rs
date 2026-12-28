//! Những gì đổi tạm trên máy này trong lúc có người điều khiển, và trả lại khi họ thôi.

use super::{modes, mute, spare};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use x_agents_lang::t;

/// Rớt mạng (biết sau chừng 10 giây) thì chờ thêm chừng này xem người xem có quay lại không, kẻo màn hình đổi cỡ qua lại liên tục.
const GRACE: Duration = Duration::from_secs(20);

pub struct Stay {
    /// Lượt điều khiển thứ mấy.
    turn: AtomicU32,
    modes: Mutex<modes::Modes>,
    mute: Mutex<mute::Mute>,
    pub spare: Mutex<spare::Spare>,
}

impl Stay {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            turn: AtomicU32::new(0),
            modes: Mutex::default(),
            mute: Mutex::new(mute::Mute::new()),
            spare: Mutex::new(spare::Spare::new()),
        })
    }

    pub fn enter(&self) -> u32 {
        self.turn.fetch_add(1, Relaxed) + 1
    }

    pub fn fit(&self, device: &modes::Device, want: Option<(u32, u32)>) -> bool {
        self.modes.lock().unwrap_or_else(|e| e.into_inner()).fit(device, want)
    }

    pub fn hush(&self, quiet: bool) {
        self.mute.lock().unwrap_or_else(|e| e.into_inner()).set(quiet);
    }

    /// `goodbye` là người xem tự đóng cửa sổ, không phải rớt mạng.
    pub fn leave(self: &Arc<Self>, turn: u32, lock: bool, goodbye: bool) {
        let own = self.clone();
        std::thread::spawn(move || {
            if !goodbye {
                std::thread::sleep(GRACE);
            }
            // Đã có người khác vào, hoặc người cũ quay lại: mọi thứ là của họ.
            if own.turn.load(Relaxed) != turn {
                return;
            }
            super::follow::follow();
            own.hush(false);
            own.modes.lock().unwrap_or_else(|e| e.into_inner()).restore();
            own.spare.lock().unwrap_or_else(|e| e.into_inner()).unplug();
            // SAFETY: hàm không nhận gì.
            if lock && unsafe { LockWorkStation() } == 0 {
                crate::log(&crate::place::why(t!("could not lock the machine")));
            }
        });
    }
}
