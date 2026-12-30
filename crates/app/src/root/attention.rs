//! Terminal nào đang cần bạn để ý, và khi nào thì gọi.

use super::*;
use x_agents_core::bots::Role;
use x_agents_core::status::{AgentInfo, State};
use x_agents_lang::t;

/// Xếp theo mức gấp tăng dần.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum News {
    Monitoring,
    Running,
    Done,
    Failed,
    Waiting,
}

pub(crate) fn news_tint(news: News) -> Hsla {
    match news {
        News::Monitoring | News::Running => tokens::busy(),
        News::Done => tokens::good(),
        News::Failed => tokens::danger(),
        News::Waiting => tokens::calling(),
    }
}

impl Root {
    /// Nhảy tới đúng ô của terminal này, ở worktree nào cũng được.
    pub(crate) fn go_to(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        self.settings = None;
        (self.clean, self.plugins) = (None, None);
        self.close_tab_menu(window, cx);
        self.calling.remove(&id);
        window.focus(&self.focus, cx);
        self.peek = false;
        // Cuộc chat bot tự mở thì chưa có tab nào.
        if let Some(term) = self.terms.get(&id)
            && !self.layout.everywhere().any(|(_, p)| p.find(id).is_some())
        {
            let place = self.place_for(term);
            self.layout.add_tab(&place, id);
        }
        self.layout.reveal(id);
        self.changed(window, cx);
    }

    pub(crate) fn attention(&self, id: TermId) -> Option<News> {
        let unseen = self.calling.contains(&id);
        match self.terms.get(&id)?.agent.as_ref().map(|a| a.state) {
            Some(State::Running) => Some(News::Running),
            Some(State::Waiting) => Some(News::Waiting),
            // Xem rồi thì thôi báo.
            Some(State::Done) => unseen.then_some(News::Done),
            Some(State::Failed) => unseen.then_some(News::Failed),
            // Việc nền còn chạy thì chưa xong, dù bạn đã xem câu trả lời hay chưa.
            Some(State::Monitoring) => Some(News::Monitoring),
            Some(State::Interrupted) => None,
            Some(State::Ready) | None => unseen.then_some(News::Waiting),
        }
    }

    pub(crate) fn agent_moved(
        &mut self,
        old: Option<AgentInfo>,
        term: &TermInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(agent) = &term.agent else {
            // Agent đã thoát thì không còn gì để xem.
            if old.is_some() {
                self.calling.remove(&term.id);
            }
            return;
        };
        let before = old.map(|a| a.state);
        if before == Some(agent.state) {
            return;
        }
        if agent.state == State::Running {
            self.calling.remove(&term.id);
            if self.layout.notify {
                crate::bell::ask();
            }
            return;
        }
        let worth = match agent.state {
            State::Waiting | State::Failed => true,
            // Tiêu đề đổi trước tin của hook nên có thể ghé qua "bị dừng" một nhịp.
            State::Done => {
                matches!(before, Some(State::Running | State::Interrupted | State::Monitoring))
            }
            // Chính bạn vừa bấm dừng.
            // Còn việc nền: đợi hết hẳn mới gọi.
            State::Ready | State::Interrupted | State::Running | State::Monitoring => false,
        };
        if !worth {
            return;
        }
        // Bot tự báo khi có gì cần bạn; từng lần chạy xong thì đừng gọi, trừ khi nó kẹt.
        if term.role.is_some()
            && agent.state == State::Done
            && !matches!(term.role, Some(Role::Home(_) | Role::Side(_)))
        {
            return;
        }
        let first = windows::is_first(window.window_handle().window_id());
        if before != Some(State::Monitoring) {
            return self.call_out(term, first, cx);
        }
        // Việc nền cuối vừa xong thì Claude thường tự làm tiếp ngay. Đợi một nhịp, vẫn yên mới là xong thật.
        let id = term.id;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                let still = |t: &&TermInfo| t.agent.as_ref().is_some_and(|a| a.state == State::Done);
                if let Some(term) = this.terms.get(&id).filter(still).cloned() {
                    this.call_out(&term, first, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Đánh dấu là chưa xem, và báo qua hệ điều hành.
    fn call_out(&mut self, term: &TermInfo, first: bool, cx: &mut Context<Self>) {
        let Some(agent) = &term.agent else { return };
        if windows::watched(term.id, cx) {
            return;
        }
        self.calling.insert(term.id);
        if self.layout.notify && first {
            let place = self.place_for(term);
            let tree = self.projects.iter().flat_map(|p| &p.worktrees).find(|w| w.path == place);
            let place = tree.map_or_else(|| folder_name(&place), branch_name);
            let what = match agent.state {
                State::Waiting => t!("needs you"),
                State::Failed => t!("stopped by an error"),
                _ => t!("is done"),
            };
            let who = self.agent_in(term.id).map_or("Agent", |k| k.label());
            let (title, body) = (format!("{who} {what} · {place}"), agent.note.clone());
            let body = if body.is_empty() { self.term_name(term.id) } else { body };
            crate::bell::ring(term.id.to_string(), title, body, cx);
        }
    }
}
