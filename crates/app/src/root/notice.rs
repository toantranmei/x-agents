//! Tin báo cho người dùng: hiện ra rồi tự đi, trừ khi đang rê chuột vào để đọc.

use super::*;

pub(crate) struct Notice {
    pub text: String,
    until: Instant,
    pub held: bool,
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
        self.notice = Some(Notice { text, until, held, _going: going });
        cx.notify();
    }
}
