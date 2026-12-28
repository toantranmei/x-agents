//! Bảng hạn mức: mỗi tài khoản một dòng thời gian, và lượt nạp lại nếu có.

use super::*;
use crate::ui::molecules::Span;
use chrono::{DateTime, Datelike, Local, TimeZone};
use x_agents_core::usage::{Account, Window as Quota};
use x_agents_lang::t;

pub(crate) struct QuotaPanel {
    pub machine: u16,
    pub focus: FocusHandle,
    pub scroll: ScrollHandle,
    /// Nút nạp lại vừa bấm lần đầu, của tài khoản nào.
    pub arming: Option<(String, Option<PathBuf>)>,
    /// Đang chờ Codex trả lời.
    pub busy: bool,
    /// Giữ nguyên tới khi nạp xong: gửi lại thì không tốn thêm lượt.
    key: String,
    _clock: Task<()>,
}

fn new_key() -> String {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("x-agents-{:x}-{}", at.as_nanos(), std::process::id())
}

fn clock(at: DateTime<Local>, days: bool) -> String {
    let names = [t!("Mon"), t!("Tue"), t!("Wed"), t!("Thu"), t!("Fri"), t!("Sat"), t!("Sun")];
    let time = at.format("%H:%M").to_string();
    match days {
        true => format!("{} {time}", names[at.weekday().num_days_from_monday() as usize]),
        false => time,
    }
}

/// `2:05:09`, hay `5 ngày 3:05:09`.
fn countdown(left: u64) -> String {
    let (d, h, m, s) = (left / 86400, left / 3600 % 24, left / 60 % 60, left % 60);
    match d {
        0 => format!("{h}:{m:02}:{s:02}"),
        _ => t!("{d}d {h}:{m:02}:{s:02}"),
    }
}

pub(crate) fn span(quota: &Quota, now: u64) -> Span {
    let whole = u64::from(quota.minutes) * 60;
    let left = quota.resets.saturating_sub(now);
    let gone = whole.saturating_sub(left);
    let used = (quota.used / 100.).clamp(0., 1.);
    let passed = if whole == 0 { 0. } else { gone as f32 / whole as f32 };
    let long = quota.minutes >= 1440;
    let at = |t: u64| Local.timestamp_opt(t as i64, 0).single().map_or(String::new(), |t| clock(t, long));
    let pace = if used >= 0.995 {
        Some((t!("used up").to_owned(), true))
    } else if passed < 0.05 || used < 0.01 {
        // Mới bắt đầu thì chưa đoán được gì.
        None
    } else if used > passed {
        let more = (gone as f32 * (1. - used) / used) as u64;
        Some((t!("at this pace, runs out at {}", at(now + more)), true))
    } else {
        Some((t!("at this pace, {:.0}% will be left", (1. - used / passed) * 100.), false))
    };
    Span {
        name: if long { t!("week") } else { t!("5 hours") },
        used,
        passed,
        from: at(quota.resets.saturating_sub(whole)),
        to: at(quota.resets),
        left: countdown(left),
        pace,
        parts: if long { 7 } else { 5 },
    }
}

impl Root {
    pub(crate) fn toggle_quota(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        if self.quota_panel.is_some() {
            return self.close_quota(window, cx);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Đồng hồ chỉ chạy khi bảng đang mở.
        let _clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        self.quota_panel = Some(QuotaPanel {
            machine,
            focus,
            scroll: ScrollHandle::new(),
            arming: None,
            busy: false,
            key: new_key(),
            _clock,
        });
        self.ask_usage(machine, window, cx);
        self.ask_codex(machine, false, window, cx);
        cx.notify();
    }

    pub(crate) fn close_quota(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quota_panel.take().is_some() {
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    /// Hỏi thẳng Codex. Tự hỏi thì lỗi cũng im lặng: người chưa đăng nhập Codex không cần nghe về nó.
    pub(crate) fn ask_codex(
        &mut self,
        machine: u16,
        loud: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = self.usage.get(&machine).into_iter().flatten().filter(|a| a.kind == "codex");
        let homes: Vec<_> = all.map(|a| a.home.clone()).collect();
        for home in homes {
            let own = self.commands.get(agents::Kind::Codex).to_owned();
            self.quota_wait(machine, Request::UsageAsk { home, own }, loud, window, cx);
        }
    }

    fn quota_wait(
        &mut self,
        machine: u16,
        ask: Request,
        loud: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = &mut self.quota_panel {
            panel.busy = true;
        }
        self.ask_on(machine, ask, window, cx, move |this, result, _, cx| {
            if let Some(panel) = &mut this.quota_panel {
                panel.busy = false;
                if result.is_ok() {
                    panel.key = new_key();
                }
            }
            match result {
                Ok(Reply::Usage { accounts }) => drop(this.usage.insert(machine, accounts)),
                Err(e) if loud => this.say(e, cx),
                _ => {}
            }
            cx.notify();
        });
    }

    /// Bấm lần đầu là hỏi lại, lần hai mới dùng: mỗi lượt chỉ có một lần.
    pub(crate) fn refill(&mut self, account: &Account, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.quota_panel else { return };
        cx.notify();
        let who = (account.kind.clone(), account.home.clone());
        if panel.arming.replace(who.clone()) != Some(who) {
            return;
        }
        panel.arming = None;
        let (machine, key) = (panel.machine, panel.key.clone());
        if account.kind == "codex" {
            let own = self.commands.get(agents::Kind::Codex).to_owned();
            let ask = Request::UsageRefill { home: account.home.clone(), own, key };
            return self.quota_wait(machine, ask, true, window, cx);
        }
        // Claude tự lo việc này bằng lệnh của nó, x-agents không đụng tới đăng nhập.
        let line = self.account_command(machine, account);
        self.close_quota(window, cx);
        self.open(Slot::Tab, Some(format!("{line} '/limit-reset'")), window, cx);
    }

    fn account_command(&self, machine: u16, account: &Account) -> String {
        let known = self.found.get(&machine).map(|f| &f.accounts).into_iter().flatten();
        let own = known.into_iter().find(|a| a.kind.name() == account.kind && a.home == account.home);
        match (own, &account.home) {
            (Some(own), Some(_)) => own.command.clone(),
            _ => self.commands.get(agents::Kind::Claude).to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Quota, countdown, span};

    #[test]
    fn tells_where_the_pace_leads() {
        let at = |used, left: u64| span(&Quota { used, minutes: 300, resets: 100_000 + left }, 100_000);
        // Nửa khung giờ đã qua, dùng 80%: hết sau 37 phút rưỡi nữa.
        let fast = at(80., 9000);
        assert!((fast.passed - 0.5).abs() < 0.001 && fast.pace.as_ref().is_some_and(|p| p.1));
        assert_eq!(fast.left, "2:30:00");
        let slow = at(10., 9000).pace.unwrap();
        assert_eq!(slow, ("at this pace, 80% will be left".to_owned(), false));
        assert!(at(5., 17_900).pace.is_none());
        assert_eq!(at(100., 60).pace.unwrap().0, "used up");
        assert_eq!(countdown(5 * 86400 + 3 * 3600 + 65), "5d 3:01:05");
    }
}
