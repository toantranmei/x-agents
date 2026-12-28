//! Giữ máy không ngủ khi có agent đang làm việc. Màn hình vẫn tắt như thường.

use crate::os::Asleep;

#[derive(Default)]
pub struct Awake {
    holder: Option<Asleep>,
    /// Máy không có cách nào để giữ: đừng thử mãi.
    hopeless: bool,
}

impl Awake {
    pub fn set(&mut self, wanted: bool) {
        if self.holder.as_mut().is_some_and(|h| !h.is_held()) {
            self.holder = None;
        }
        if !wanted {
            self.holder = None;
        } else if self.holder.is_none() && !self.hopeless {
            self.holder = Asleep::hold();
            self.hopeless = self.holder.is_none();
        }
    }
}
