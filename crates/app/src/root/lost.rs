//! Mất kết nối tới một máy: giữ nguyên mọi thứ trên màn hình, báo đang làm gì, và nối lại.

use super::*;
use crate::ui::atoms::floating;
use crate::ui::atoms::{button, glyph, icon, note, strong};
use x_agents_lang::t;

/// Nghỉ bao lâu giữa hai lần thử, tính bằng mili giây. Phần lớn lần rớt chỉ thoáng qua nên lần đầu thử gần như ngay.
const PAUSES: [u64; 8] = [250, 500, 1000, 2000, 4000, 8000, 15_000, 30_000];

/// Rớt rồi nối lại trong chừng này thì không cần nói gì, đỡ nháy.
const CALM: Duration = Duration::from_millis(900);

/// Máy kia im chừng này sau lúc báo nghẽn thì bỏ đường cũ, mở đường mới.
pub(super) const SILENT: Duration = Duration::from_secs(9);

pub(super) fn pause(failed: u32) -> Duration {
    Duration::from_millis(PAUSES[(failed as usize).min(PAUSES.len() - 1)])
}

/// Một lần mất kết nối, từ lúc rớt tới lúc nối lại được.
pub(crate) struct Down {
    pub since: Instant,
    /// Đã thử mấy lần.
    pub tries: u32,
    /// Lần thử sau; `None` là đang thử.
    pub next: Option<Instant>,
    /// Đã hiện thẻ báo.
    pub told: bool,
}

/// `5 s`, `1:05`.
fn long(d: Duration) -> String {
    let all = d.as_secs();
    if all < 60 { t!("{all} s") } else { format!("{}:{:02}", all / 60, all % 60) }
}

impl Down {
    fn new() -> Self {
        Self { since: Instant::now(), tries: 0, next: None, told: false }
    }

    /// Đang làm gì: đếm ngược, hoặc đang nối.
    pub fn doing(&self) -> String {
        match self.next.map(|at| at.saturating_duration_since(Instant::now())) {
            // Làm tròn lên: còn chưa hết một giây thì vẫn là 1.
            Some(left) if left > Duration::from_millis(400) => {
                t!("Trying again in {}", long(left + Duration::from_millis(600)))
            }
            _ => t!("Reconnecting…").into(),
        }
    }
}

impl Root {
    /// Vừa rớt, hoặc nối lần đầu mà chưa được.
    pub(super) fn went_down(&mut self, machine: u16, cx: &mut Context<Self>) {
        let Some(host) = self.host_mut(machine) else { return };
        if host.down.is_some() {
            return;
        }
        host.down = Some(Down::new());
        // Đồng hồ đếm ngược. Chỉ chạy trong lúc mất kết nối.
        host._clock = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CALM).await;
            loop {
                let going = this.update(cx, |this, cx| {
                    let Some(down) = this.host_mut(machine).and_then(|h| h.down.as_mut()) else {
                        return false;
                    };
                    down.told = true;
                    cx.notify();
                    true
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(500)).await;
            }
        }));
    }

    /// Đã nối lại được.
    pub(super) fn came_back(&mut self, machine: u16, cx: &mut Context<Self>) {
        let Some(host) = self.host_mut(machine) else { return };
        host._clock = None;
        let Some(down) = host.down.take().filter(|d| d.told && machine != 0) else { return };
        let (name, gone) = (host.name.clone(), long(down.since.elapsed()));
        self.say(t!("Connected to {name} again after {gone}."), cx);
    }

    /// Bấm nối lại: không chờ hết lượt hẹn. Đường đang nghẽn thì bỏ luôn, mở đường mới.
    pub(crate) fn retry(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.host_mut(machine) else { return };
        host.failed = 0;
        if matches!(host.link, Link::Ready(_)) {
            return self.drop_line(machine);
        }
        if let Some(down) = &mut host.down {
            down.next = None;
        }
        self.connect(machine, window, cx);
        cx.notify();
    }

    /// Bỏ đường nối tới máy này. Vòng nối tự thấy và mở đường khác.
    pub(super) fn drop_line(&mut self, machine: u16) {
        let Some(host) = self.host(machine) else { return };
        if let Some(key) = host.remote.as_ref().and_then(Machine::key) {
            x_agents_meet::hang_up(key);
        }
        if let Some(client) = host.client() {
            client.cut();
        }
    }

    /// Vừa quay lại app, thường là sau khi mở máy hoặc đổi mạng: thử ngay, đừng để người dùng ngồi chờ.
    pub(super) fn hurry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let soon = Instant::now() + Duration::from_secs(1);
        let waiting = |h: &&Host| h.down.as_ref().and_then(|d| d.next).is_some_and(|at| at > soon);
        for id in self.hosts.iter().filter(waiting).map(|h| h.id).collect::<Vec<_>>() {
            self.retry(id, window, cx);
        }
    }

    /// Thẻ nổi ở giữa phía trên chỗ làm việc. Không đẩy gì đi chỗ khác, để terminal bên dưới giữ nguyên cỡ.
    pub(crate) fn render_lost(&self, cx: &mut Context<Self>) -> Option<Div> {
        // Đang ở trang Ổ đĩa, Cài đặt hay Plugins thì tấm này chỉ che mất chỗ bấm; cột trái vẫn báo.
        if self.clean.is_some() || self.settings.is_some() || self.plugins.is_some() {
            return None;
        }
        let machine = machine_of_path(self.layout.selected.as_ref()?);
        let host = self.host(machine).filter(|h| h.id != 0)?;
        let stalled = host.client().is_some() && host.signal.stuck;
        let down = host.down.as_ref().filter(|d| d.told);
        if !stalled && down.is_none() {
            return None;
        }
        let name = &host.name;
        let (title, doing) = match down {
            Some(down) => {
                let mut said = vec![down.doing()];
                if down.tries > 1 {
                    said.push(t!("attempt {}", down.tries));
                }
                if down.since.elapsed() > Duration::from_secs(5) {
                    said.push(t!("away for {}", long(down.since.elapsed())));
                }
                let title = match host.kept {
                    Some(_) => t!("Lost the connection to {name}"),
                    None => t!("Cannot reach {name}"),
                };
                (title, said.join(" · "))
            }
            None => (t!("{name} is not answering"), t!("The network is stalling").into()),
        };
        let kept = match down {
            Some(_) => {
                t!("Terminals and agents keep running over there. You can type again once it is back.")
            }
            None => t!("Waiting for it. A new connection opens by itself if it stays silent."),
        };
        // Lý do chỉ đáng đọc khi đã thử vài lần mà vẫn hỏng.
        let why = match &host.link {
            Link::Lost(why) if down.is_some_and(|d| d.tries > 1) => Some(why.clone()),
            _ => None,
        };
        let tint = if down.is_some() { tokens::danger() } else { tokens::accent() };
        let card = div()
            .id("mat-ket-noi")
            .occlude()
            .max_w(tokens::px(560.))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .map(floating)
            .child(glyph(icon::SCREEN, tint).size(tokens::px(18.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(strong(title))
                    .child(div().text_xs().child(doing))
                    .child(note(kept).text_xs())
                    .children(why.map(|why| note(why).text_xs())),
            )
            .child(button("noi-lai-ngay", t!("Reconnect now"), Some(tokens::accent())).flex_none().on_click(
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.retry(machine, window, cx);
                }),
            ));
        Some(
            div()
                .absolute()
                .top(tokens::bar() + tokens::px(8.))
                .left_0()
                .right_0()
                .px_3()
                .flex()
                .justify_center()
                .child(card),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Down, Duration, Instant, long, pause};

    #[test]
    fn waits_longer_each_time_but_never_too_long() {
        let all: Vec<u64> = (0..12).map(|n| pause(n).as_millis() as u64).collect();
        assert!(all.is_sorted());
        assert!(all[0] <= 250 && all[11] == 30_000);
    }

    #[test]
    fn says_when_the_next_try_is() {
        let mut down = Down::new();
        assert_eq!(down.doing(), "Reconnecting…");
        down.next = Some(Instant::now() + Duration::from_millis(3900));
        assert_eq!(down.doing(), "Trying again in 4 s");
        assert_eq!(long(Duration::from_secs(65)), "1:05");
    }
}
