//! Agent đang lái trang nào, và đang trỏ vào đâu. App dựa vào đó để vẽ viền sáng và con trỏ, cho người xem biết ai
//! đang bấm. Chỉ là chuyện nhìn: không có app nào xem thì agent không phải chờ gì.

use super::*;
use std::collections::HashMap;

/// Ngần này không ra lệnh nữa thì coi như đã lái xong. Giữa hai lệnh, agent hay nghĩ cả chục giây.
const REST: Duration = Duration::from_secs(20);
/// Con trỏ bay tới nơi mất chừng này; app vẽ theo đúng số này.
pub const FLIGHT: Duration = Duration::from_millis(240);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drive {
    /// Tăng mỗi lần con trỏ dời chỗ hay bấm. 0 là đang lái mà chưa trỏ vào đâu.
    pub n: u64,
    /// Theo phần của trang đang thấy, 0..1.
    pub x: f32,
    pub y: f32,
    pub press: bool,
}

#[derive(Default)]
struct One {
    drive: Drive,
    running: u32,
    last: Option<Instant>,
    /// Có app đang hiện trang này đã báo là vẽ lần trỏ vừa rồi.
    seen: bool,
}

#[derive(Default)]
pub(super) struct Drives {
    all: HashMap<String, One>,
    next: u64,
    sweeping: bool,
}

/// Một lệnh đang chạy trên trang này; bỏ đi là lệnh xong.
pub(super) struct Lease {
    browser: Arc<Browser>,
    tab: String,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(one) = lock(&self.browser.drives).all.get_mut(&self.tab) {
            one.running = one.running.saturating_sub(1);
            one.last = Some(Instant::now());
        }
    }
}

impl Browser {
    /// Agent bắt đầu một lệnh trên trang này.
    pub(super) fn drive(self: &Arc<Self>, tab: &str) -> Lease {
        let (fresh, sweep) = {
            let mut drives = lock(&self.drives);
            let fresh = !drives.all.contains_key(tab);
            let one = drives.all.entry(tab.to_owned()).or_default();
            one.running += 1;
            one.last = Some(Instant::now());
            (fresh, !std::mem::replace(&mut drives.sweeping, true))
        };
        if fresh {
            self.tell();
        }
        if sweep {
            let browser = Arc::downgrade(self);
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    let Some(browser) = browser.upgrade() else { return };
                    if browser.rest_drives() {
                        return;
                    }
                }
            });
        }
        Lease { browser: self.clone(), tab: tab.to_owned() }
    }

    /// Bỏ những trang agent đã thôi lái. Trả về `true` khi không còn trang nào.
    fn rest_drives(&self) -> bool {
        let (gone, none) = {
            let mut drives = lock(&self.drives);
            let before = drives.all.len();
            drives.all.retain(|_, o| o.running > 0 || o.last.is_some_and(|at| at.elapsed() < REST));
            let none = drives.all.is_empty();
            drives.sweeping = !none;
            (drives.all.len() < before, none)
        };
        if gone {
            self.tell();
        }
        none
    }

    pub(super) fn drive_of(&self, tab: &str) -> Option<Drive> {
        lock(&self.drives).all.get(tab).map(|o| o.drive.clone())
    }

    /// Cho người xem thấy con trỏ tới nơi trước, rồi agent mới bấm. Không ai xem thì bấm ngay.
    pub(super) fn show_pointer(&self, tab: &str, (x, y): (f32, f32), press: bool) {
        let watched = {
            let drives = &mut *lock(&self.drives);
            let Some(one) = drives.all.get_mut(tab) else { return };
            let still = one.drive.n > 0 && (one.drive.x - x).abs() + (one.drive.y - y).abs() < 0.001;
            if still && !press {
                return;
            }
            // Lần trước có người nhìn thì lần này chắc cũng còn. Hỏi lại từng lần thì mất thêm một vòng đi về.
            let watched = std::mem::take(&mut one.seen);
            drives.next += 1;
            one.drive = Drive { n: drives.next, x, y, press };
            watched && !still
        };
        self.tell();
        if watched {
            std::thread::sleep(FLIGHT);
        }
    }

    /// App đang hiện trang và vừa vẽ lần trỏ thứ `n`.
    pub fn saw_pointer(&self, n: u64) {
        let mut drives = lock(&self.drives);
        if let Some(one) = drives.all.values_mut().find(|o| o.drive.n == n) {
            one.seen = true;
        }
    }
}

impl Page {
    /// Agent sắp trỏ chuột vào `at` (px của trang).
    pub(super) fn show(&self, at: (f64, f64), press: bool) {
        let Some(browser) = &self.driver else { return };
        // Hỏi không được thì thôi: đây chỉ là hình vẽ, không được làm hỏng lệnh.
        let Ok(size) = self.eval("[innerWidth, innerHeight]", None) else { return };
        let part = |v: f64, i: usize| match size[i].as_f64() {
            Some(whole) if whole > 0. => Some((v / whole) as f32),
            _ => None,
        };
        if let (Some(x), Some(y)) = (part(at.0, 0), part(at.1, 1)) {
            browser.show_pointer(&self.target, (x.clamp(0., 1.), y.clamp(0., 1.)), press);
        }
    }
}
