//! Mở chat, và chuyển một cuộc trò chuyện qua lại giữa chat với terminal.

use super::*;
use crate::ui::atoms::icon;
use crate::ui::organisms::chat::{ChatEvent, ChatPane};
use x_agents_core::agents::Kind as Agent;
use x_agents_core::chat::{Act, ItemId, Mode};
use x_agents_core::sessions::Session;
use x_agents_lang::t;

pub(crate) type Chats = HashMap<TermId, (Entity<ChatPane>, [Subscription; 2])>;

/// Mở một cuộc chat với những gì.
#[derive(Clone, Debug)]
pub(crate) struct Opening {
    pub kind: Agent,
    pub command: String,
    pub session: Option<String>,
    pub title: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Câu gửi ngay khi mở.
    pub prompt: String,
}

impl Opening {
    pub fn new(kind: Agent, command: &str) -> Self {
        Self {
            kind,
            command: command.into(),
            session: None,
            title: String::new(),
            model: None,
            effort: None,
            prompt: String::new(),
        }
    }

    pub fn resume(session: &Session) -> Self {
        Self {
            session: Some(session.id.clone()),
            title: session.title.clone(),
            ..Self::new(session.kind, base(&session.resume, &session.id))
        }
    }
}

/// Máy giữ cuộc chat này còn chạy bản chưa biết trả lời các câu hỏi về hạn mức, ngữ cảnh.
pub(crate) fn is_old(id: TermId, client: &Client) -> bool {
    machine_of_term(id) != 0 && machines::is_older(&client.release(), "0.1.9")
}

/// Phần lệnh gọi agent trong lệnh mở lại phiên.
fn base<'a>(resume: &'a str, id: &str) -> &'a str {
    let rest = resume.strip_suffix(id).map(str::trim_end).unwrap_or(resume);
    rest.strip_suffix("--resume").or(rest.strip_suffix("resume")).unwrap_or(rest).trim_end()
}

/// Phiên của agent này đi qua đi lại được giữa chat và terminal không. Cursor giữ hai loại phiên ở hai kho riêng, và
/// không có lệnh nào mở phiên của kho này bằng cách kia.
pub(crate) fn can_swap(kind: Agent) -> bool {
    kind != Agent::Cursor
}

impl Root {
    pub(crate) fn ensure_chat(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client_on(machine_of_term(id)).cloned();
        let (Some(client), Some(info)) = (client, self.terms.get(&id)) else { return };
        if self.chats.contains_key(&id) {
            return;
        }
        let place = self.place_for(info);
        let pane = cx.new(|cx| ChatPane::new(id, place, client, cx));
        let focus = pane.read(cx).focus(cx);
        let kept = [
            cx.on_focus(&focus, window, move |this, window, cx| {
                this.calling.remove(&id);
                if this.layout.focused() != Some(id) {
                    this.layout.reveal(id);
                    this.changed(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&pane, window, move |this, _, event, window, cx| match event {
                ChatEvent::Say(text) => this.say(text.clone(), cx),
                ChatEvent::Link { target, how } => {
                    this.follow(id, window.mouse_position(), target.clone(), *how, window, cx);
                }
                ChatEvent::ToTerminal => this.move_to_terminal(id, window, cx),
                ChatEvent::SignIn => this.sign_in(id, window, cx),
                ChatEvent::OpenAgent(line) => this.open(Slot::Tab, Some(line.clone()), window, cx),
                ChatEvent::Changes => this.show_extra(Extra::Changes, window, cx),
                ChatEvent::History => {
                    if !(this.layout.tree && this.layout.past) {
                        this.toggle_column(true, window, cx);
                    }
                }
                ChatEvent::Menu { at, picked, whole, back } => {
                    this.chat_menu((id, *at), picked.clone(), whole.clone(), *back, window, cx);
                }
                ChatEvent::More { at } => this.more_menu(id, *at, window, cx),
                ChatEvent::Back { at, back } => {
                    // Chọn bằng phím thì chuột có thể ở tận đâu: hiện gần ô gõ.
                    let size = window.viewport_size();
                    let at = at.unwrap_or_else(|| point(size.width * 0.4, size.height - gpui::px(190.)));
                    let menu = back_items(ContextMenu::new(at, cx), id, *back);
                    this.show_context(menu, window, cx);
                }
            }),
        ];
        self.chats.insert(id, (pane, kept));
    }

    /// Mở agent theo cách bạn đã chọn trong Cài đặt.
    pub(crate) fn open_agent(&mut self, kind: Agent, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.commands.get(kind).to_owned();
        if self.layout.chat {
            self.open_chat(Slot::Tab, Opening::new(kind, &command), window, cx);
        } else {
            self.open(Slot::Tab, Some(command), window, cx);
        }
    }

    pub(crate) fn open_session(
        &mut self,
        slot: Slot,
        session: &Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Đang mở sẵn thì tới đó, đừng chạy hai agent trên một cuộc trò chuyện.
        let running = |t: &&TermInfo| {
            t.alive && t.agent.as_ref().is_some_and(|a| a.session.as_ref() == Some(&session.id))
        };
        if let Some(id) = self.terms.values().find(running).map(|t| t.id) {
            return self.go_to(id, window, cx);
        }
        if self.layout.chat && can_swap(session.kind) {
            self.open_chat(slot, Opening::resume(session), window, cx);
        } else {
            self.open(slot, Some(session.resume.clone()), window, cx);
        }
    }

    pub(crate) fn open_chat(
        &mut self,
        slot: Slot,
        opening: Opening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cwd) = self.layout.selected.clone() else {
            return self.say(t!("Add a project first."), cx);
        };
        self.settings = None;
        windows::set_opening(windows::opening() + 1);
        let Opening { kind, command, session, title, model, effort, prompt } = opening;
        let request =
            Request::ChatOpen { cwd, kind, command, session, title, model, effort, mode: Mode::Own };
        self.ask(request, window, cx, move |this, result, window, cx| {
            windows::set_opening(windows::opening().saturating_sub(1));
            match result {
                Ok(Reply::Term { term }) => {
                    let (place, id) = (this.place_for(&term), term.id);
                    this.terms.entry(id).or_insert(term);
                    // Phiên này có thể đã mở sẵn ở một tab.
                    if this.layout.everywhere().any(|(_, p)| p.find(id).is_some()) {
                        this.layout.reveal(id);
                    } else {
                        this.put(slot, &place, id, None);
                    }
                    if !prompt.trim().is_empty() {
                        let act = Act::Send { text: prompt, images: Vec::new() };
                        this.send(Request::Chat { term: id, act });
                    }
                }
                Ok(_) => {}
                Err(e) => this.say(e, cx),
            }
            this.settle(window, cx);
        });
    }

    /// Đóng cuộc chat rồi mở tiếp đúng phiên đó trong terminal.
    pub(crate) fn move_to_terminal(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.terms.get(&id) else { return };
        let session = info.agent.as_ref().and_then(|a| a.session.clone());
        let kind = info.chat.unwrap_or(Agent::Claude);
        let release = Request::Chat { term: id, act: Act::Release };
        self.ask(release, window, cx, move |this, result, window, cx| {
            if let Err(why) = result {
                return this.say(why, cx);
            }
            this.ask_sessions(window, cx, move |this, all, window, cx| {
                let found = all.into_iter().find(|s| Some(&s.id) == session.as_ref());
                // Chưa nói câu nào thì chưa có phiên để mở lại: mở mới.
                let line = found.map_or_else(|| this.commands.get(kind).to_owned(), |s| s.resume);
                this.send(Request::TermClose { term: id });
                this.open(Slot::Tab, Some(line), window, cx);
            });
        });
    }

    /// Đóng agent trong terminal rồi mở tiếp đúng phiên đó bằng chat.
    pub(crate) fn move_to_chat(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        use x_agents_core::status::State;
        let Some(agent) = self.terms.get(&id).and_then(|t| t.agent.clone()) else { return };
        if matches!(agent.state, State::Running | State::Waiting) {
            return self
                .say(t!("The agent is still working. Wait for it or stop it, then switch to chat."), cx);
        }
        let Some(session) = agent.session else {
            return self
                .say(t!("This agent's session is not known yet. Send it a message and try again."), cx);
        };
        self.ask_sessions(window, cx, move |this, all, window, cx| {
            let Some(found) = all.into_iter().find(|s| s.id == session) else {
                return this.say(t!("This session has no messages to open in chat yet."), cx);
            };
            this.send(Request::TermClose { term: id });
            this.open_chat(Slot::Tab, Opening::resume(&found), window, cx);
        });
    }

    fn sign_in(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.terms.get(&id).and_then(|t| t.chat).unwrap_or(Agent::Claude);
        // Đúng tài khoản của cuộc chat này, chứ không phải tài khoản mặc định.
        let command = match self.chats.get(&id) {
            Some((pane, _)) => pane.read(cx).command_line(None),
            None => self.commands.get(kind).to_owned(),
        };
        let line = match kind {
            Agent::Codex | Agent::Cursor => format!("{command} login"),
            Agent::Claude => format!("{command} /login"),
        };
        self.open(Slot::Tab, Some(line), window, cx);
        self.say(t!("Once you are signed in, come back to the chat tab and choose Try again."), cx);
    }

    fn more_menu(&mut self, id: TermId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let swap = self.terms.get(&id).and_then(|t| t.chat).is_some_and(can_swap);
        // Làm đúng như gõ lệnh ấy, để hai lối luôn cho cùng một kết quả.
        let run = move |slash: &'static str| {
            move |this: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
                if let Some((pane, _)) = this.chats.get(&id) {
                    pane.clone().update(cx, |p, cx| p.run(slash, cx));
                }
            }
        };
        let menu = ContextMenu::new(at, cx)
            .item(icon::PULSE, t!("Usage"), run("/usage"))
            .item(icon::DIFF, t!("All changes"), run("/diff"))
            .item(icon::COPY, t!("Copy whole chat"), run("/export"))
            .line()
            .item(icon::PLUS, t!("Start over"), run("/clear"))
            .item(icon::PAST, t!("Open an earlier chat"), run("/resume"))
            .when(swap, |m| m.item(icon::TERMINAL, t!("Continue in terminal"), run("/terminal")));
        self.show_context(menu, window, cx);
    }

    fn chat_menu(
        &mut self,
        (id, at): (TermId, Point<Pixels>),
        picked: Option<String>,
        whole: String,
        back: Option<(ItemId, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let some = picked.is_some();
        let quoted = picked.clone().unwrap_or_else(|| whole.clone());
        let swap = self.terms.get(&id).and_then(|t| t.chat).is_some_and(can_swap);
        let menu = ContextMenu::new(at, cx);
        let menu = match back {
            Some(back) => back_items(menu, id, back).line(),
            None => menu,
        };
        let menu = menu
            .item(icon::COPY, t!("Copy selection"), {
                let text = picked.unwrap_or_default();
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
            })
            .enabled(some)
            .item(icon::COPY, t!("Copy whole message"), move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
            })
            .line()
            .item(
                icon::UNDO,
                if some { t!("Quote selection in reply") } else { t!("Quote message in reply") },
                move |this, window, cx| {
                    if let Some((pane, _)) = this.chats.get(&id) {
                        pane.clone().update(cx, |p, cx| p.quote(&quoted, window, cx));
                    }
                },
            )
            .line()
            .item(icon::COPY, t!("Copy whole chat"), move |this, _, cx| {
                if let Some((pane, _)) = this.chats.get(&id) {
                    pane.clone().update(cx, |p, cx| p.copy_everything(cx));
                }
            })
            .when(swap, |m| {
                m.item(icon::TERMINAL, t!("Continue in terminal"), move |this, w, cx| {
                    this.move_to_terminal(id, w, cx)
                })
            });
        self.show_context(menu, window, cx);
    }
}

/// Quay lại trước một câu đã gửi; `files`: agent này trả được cả file nó đã sửa.
fn back_items(menu: ContextMenu, id: TermId, (item, files): (ItemId, bool)) -> ContextMenu {
    let go = move |files: bool| {
        move |this: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
            if let Some((pane, _)) = this.chats.get(&id) {
                pane.clone().update(cx, |p, cx| p.rewind(item, files, cx));
            }
        }
    };
    menu.item(icon::UNDO, t!("Go back here and ask differently"), go(false))
        .when(files, |m| m.item(icon::UNDO, t!("Go back and restore files to that point"), go(true)).danger())
}

#[cfg(test)]
mod tests {
    use super::base;

    #[test]
    fn finds_the_command_inside_a_resume_line() {
        assert_eq!(base("claude --resume abc", "abc"), "claude");
        assert_eq!(base("codex resume abc", "abc"), "codex");
        let own = "CLAUDE_CONFIG_DIR='/a b/.claude-x' claude --resume abc";
        assert_eq!(base(own, "abc"), "CLAUDE_CONFIG_DIR='/a b/.claude-x' claude");
    }
}
