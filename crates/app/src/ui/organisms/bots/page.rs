//! Trang riêng của một bot.

use super::*;
use crate::ui::molecules::{bot_face, pill, segmented};
use x_agents_core::bots::when::stamp;
use x_agents_core::bots::{Bot, Item, Role, Status};

pub(super) fn role_look(role: &Role) -> (&'static str, &'static str) {
    match role {
        Role::Home(_) => (t!("Main chat"), icon::HOME),
        Role::Side(_) => (t!("Separate chat"), icon::CHAT),
        Role::Run { .. } => (t!("Automation run"), icon::CLOCK),
        Role::Seat { .. } => (t!("In a group"), icon::PEOPLE),
        Role::Far { .. } => ("Telegram", icon::PHONE),
        Role::Look(_) | Role::Tidy(_) => (t!("Background"), icon::EYE),
        Role::Worker(_) => (t!("Worker"), icon::WORKTREE),
    }
}

impl BotsPane {
    pub(super) fn render_bot(&mut self, id: BotId, cx: &mut Context<Self>) -> Div {
        let Some(bot) = self.view.bot(id).cloned() else {
            return div().child(note(t!("This bot no longer exists")));
        };
        let parts = [
            (Part::Work, t!("Work")),
            (Part::Automations, t!("Automations")),
            (Part::Settings, t!("Settings")),
        ];
        let tabs = segmented().children(parts.into_iter().map(|(part, name)| {
            chip(SharedString::from(name), name, self.part == part).on_click(cx.listener(
                move |this, _, _, cx| {
                    (this.part, this.form, this.setup) = (part, None, None);
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                },
            ))
        }));
        let paused = bot.paused;
        let turned = Bot { paused: !paused, ..bot.clone() };
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(bot_face(&bot, 44.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(strong(bot.name.clone()).text_size(px(18.)))
                            .child(agent_mark(bot.agent, 15.))
                            .when(paused, |d| d.child(pill(t!("Paused"), tokens::dim()))),
                    )
                    .child(note(bot.purpose.lines().next().unwrap_or_default().to_owned()).text_xs()),
            )
            .child(
                icon_button(
                    "tam-dung",
                    if paused { icon::PLAY } else { icon::PAUSE },
                    if paused { t!("Resume") } else { t!("Pause: automations and messages wait") },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.act(Act::Set { bot: Box::new(turned.clone()) }, cx);
                })),
            )
            .child(
                button("noi-chuyen", t!("Open its chat"), Some(tokens::accent()))
                    .on_click(cx.listener(move |this, _, _, cx| this.act(Act::Home { bot: id }, cx))),
            );
        let body = match self.part {
            Part::Work => self.render_work(&bot, cx),
            Part::Automations => self.render_autos(&bot, cx),
            Part::Settings => self.render_setup(&bot, cx),
        };
        div().flex().flex_col().gap_3().child(head).child(div().flex().child(tabs)).child(body)
    }

    fn render_work(&mut self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let view = self.view.clone();
        let id = bot.id;
        let mut out = div().flex().flex_col().gap_2();
        let needing = self.needing(Some(id));
        let blocked = self.render_blocked(Some(id), cx);
        if !needing.is_empty() || !blocked.is_empty() {
            out = out.child(Self::heading(t!("Needs you"), "")).children(blocked);
            for item in &needing {
                out = out.child(self.render_ask(item, false, cx));
            }
        }
        out = out.children(self.render_ideas(Some(id), cx));
        let shown: Vec<u32> = needing.iter().map(|i| i.n).collect();
        let mut open: Vec<&Item> = view
            .state
            .items
            .iter()
            .filter(|i| i.bot == id && i.status.is_open() && !shown.contains(&i.n))
            .collect();
        let rank = |s: Status| Status::ALL.iter().position(|a| *a == s);
        open.sort_by_key(|i| rank(i.status));
        out = out.child(Self::heading(t!("On its list"), "")).child(
            div()
                .key_context("Search")
                .on_action(cx.listener(move |this, _: &crate::root::Confirm, _, cx| {
                    let title = this.add.read(cx).text().trim().to_owned();
                    if title.is_empty() {
                        return;
                    }
                    let item = Item { bot: id, title, ..Item::default() };
                    this.act_then(Act::ItemAdd { item: Box::new(item) }, cx, |this, _, cx| {
                        this.add.update(cx, |i, cx| i.set("", cx));
                    });
                }))
                .child(self.add.clone()),
        );
        let none = open.is_empty();
        for item in open {
            out = out.child(self.render_item(item, cx));
        }
        if none {
            out = out
                .child(note(t!("Nothing yet. Ask it for something in its chat, or add it here.")).text_xs());
        }
        out = out.children(self.render_workers(Some(id), cx)).child(self.render_chats(bot, cx));
        let closed: Vec<&Item> =
            view.state.items.iter().filter(|i| i.bot == id && !i.status.is_open()).take(20).collect();
        if !closed.is_empty() {
            out = out.child(Self::heading(t!("Finished"), ""));
            for item in closed {
                out = out.child(self.render_item(item, cx));
            }
        }
        out
    }

    /// Các cuộc chat của bot, kể cả những cuộc nó tự mở.
    fn render_chats(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let id = bot.id;
        let mut all: Vec<_> = self.view.chats.iter().filter(|c| c.role.bot() == Some(id)).collect();
        all.sort_by_key(|c| (bot.home != Some(c.term), std::cmp::Reverse(c.term)));
        let runs = all.iter().filter(|c| matches!(c.role, Role::Run { .. })).count();
        let rows = all.into_iter().map(|c| {
            let (name, sign) = role_look(&c.role);
            let old = matches!(c.role, Role::Home(_)) && bot.home != Some(c.term);
            let name = if old { t!("Earlier main chat") } else { name };
            let about = match &c.role {
                Role::Run { run, .. } => {
                    let runs =
                        self.view.state.routines.iter().flat_map(|r| r.runs.iter().map(move |x| (r, x)));
                    let own = runs.into_iter().find(|(_, x)| x.id == *run);
                    own.map(|(r, x)| format!("{} · {}", r.name, stamp(x.at))).unwrap_or_default()
                }
                Role::Seat { room, .. } => {
                    let own = self.view.state.rooms.iter().find(|r| r.id == *room);
                    own.map(|r| r.name.clone()).unwrap_or_default()
                }
                Role::Side(_) | Role::Far { .. } => c.title.clone(),
                _ => String::new(),
            };
            let term = c.term;
            div()
                .id(("cuoc", term as usize))
                .px_3()
                .py_1p5()
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .child(glyph(sign, tokens::dim()))
                .child(name)
                .child(note(about).flex_1().min_w_0().truncate().text_xs())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Chat(term))))
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().items_end().child(Self::heading(t!("Chats"), "").flex_1()).when(
                runs > 0,
                |d| {
                    d.child(button("don-cuoc", t!("Close finished runs"), None).on_click(
                        cx.listener(move |this, _, _, cx| this.act(Act::Prune { bot: id, dry: false }, cx)),
                    ))
                },
            ))
            .when(!none, |d| d.child(card().overflow_hidden().children(rows)))
            .when(none, |d| d.child(note(t!("No chats yet.")).text_xs()))
    }
}
