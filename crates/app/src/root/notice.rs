//! Tin báo cho người dùng: hiện ra rồi tự đi, trừ khi đang rê chuột vào để đọc.

use super::*;

pub(crate) struct Notice {
    pub text: String,
    until: Instant,
    pub held: bool,
    /// Đang tải: đã về bao nhiêu trên cả thảy bao nhiêu byte.
    pub far: Option<(u64, u64)>,
    _going: Task<()>,
}

/// Đủ để đọc hết: tin dài thì ở lại lâu hơn.
fn time_to_read(text: &str) -> Duration {
    Duration::from_millis((3000 + 55 * text.chars().count() as u64).clamp(4000, 12_000))
}

impl Root {
    pub(crate) fn say(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        let until = Instant::now() + time_to_read(&text);
        let going = cx.spawn(async move |this, cx| {
            loop {
                let left = this.update(cx, |this, cx| {
                    let Some(notice) = &mut this.notice else { return None };
                    let now = Instant::now();
                    if notice.held {
                        // Rời chuột ra rồi vẫn còn một lúc.
                        notice.until = notice.until.max(now + Duration::from_secs(2));
                    }
                    if notice.until <= now {
                        this.notice = None;
                        cx.notify();
                        return None;
                    }
                    Some(notice.until.duration_since(now).min(Duration::from_secs(1)))
                });
                let Ok(Some(left)) = left else { return };
                cx.background_executor().timer(left).await;
            }
        });
        let held = self.notice.as_ref().is_some_and(|n| n.held);
        self.notice = Some(Notice { text, until, held, far: None, _going: going });
        cx.notify();
    }

    /// Báo tiến độ trong cùng một thẻ tin. Có tin khác đang hiện thì nhường nó; đã đóng thẻ thì thôi.
    pub(crate) fn say_far(&mut self, text: &str, far: (u64, u64), cx: &mut Context<Self>) {
        if let Some(notice) = self.notice.as_mut().filter(|n| n.text == text) {
            notice.until = Instant::now() + Duration::from_secs(8);
            notice.far = Some(far);
            cx.notify();
        }
    }
}
