//! Việc bot đang theo dõi, và chỗ trả lời khi nó cần bạn.

use super::*;
use crate::ui::molecules::{bot_face, option_row, pill};
use std::collections::BTreeSet;
use x_agents_core::bots::when::stamp;
use x_agents_core::bots::{Item, ItemChange, Link, Status, What, Who};

/// Đang chọn gì cho từng câu hỏi, và lời viết thêm.
pub(super) struct Draft {
    picks: Vec<BTreeSet<usize>>,
    words: Entity<TextArea>,
}

pub(super) fn status_look(status: Status) -> (&'static str, Hsla) {
    match status {
        Status::NeedsYou => (t!("Needs you"), tokens::calling()),
        Status::Working => (t!("In progress"), tokens::busy()),
        Status::Waiting => (t!("Waiting"), tokens::dim()),
        Status::Planned => (t!("Planned"), tokens::dim()),
        Status::Done => (t!("Done"), tokens::good()),
        Status::Canceled => (t!("Canceled"), tokens::dim()),
    }
}

impl BotsPane {
    /// Bot hỏi, bạn bấm hoặc viết. `who`: ghi tên bot khi đứng ở trang chung.
    pub(super) fn render_ask(&mut self, item: &Item, who: bool, cx: &mut Context<Self>) -> Div {
        let n = item.n;
        let draft = self.drafts.entry(n).or_insert_with(|| Draft {
            picks: Vec::new(),
            words: cx.new(|cx| TextArea::new(t!("Or answer in your own words"), cx)),
        });
        draft.picks.resize(item.asks.len(), BTreeSet::new());
        let words = draft.words.clone();
        let picks = draft.picks.clone();
        let ready = picks.iter().any(|p| !p.is_empty()) || !words.read(cx).text().trim().is_empty();
        let said = item.events.iter().rev().find_map(|e| match &e.what {
            What::Said { text, .. } if e.who != Who::Owner && !text.is_empty() => Some(text.clone()),
            _ => None,
        });
        let bot = self.view.bot(item.bot).cloned().filter(|_| who);
        let single = item.asks.len() == 1 && !item.asks[0].many;
        let asks = item.asks.iter().enumerate().map(|(q, ask)| {
            let rows = ask.options.iter().enumerate().map(|(i, (label, about))| {
                let on = picks[q].contains(&i);
                let best = ask.best as usize == i + 1;
                let name = if best { t!("{label} (recommended)") } else { label.clone() };
                let many = ask.many;
                option_row(SharedString::from(format!("chon-{n}-{q}-{i}")), many, on, &name, about).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let Some(draft) = this.drafts.get_mut(&n) else { return };
                        if !draft.picks[q].remove(&i) {
                            if !many {
                                draft.picks[q].clear();
                            }
                            draft.picks[q].insert(i);
                        }
                        cx.notify();
                    }),
                )
            });
            let rows: Vec<_> = rows.collect();
            div().flex().flex_col().gap_1().child(strong(ask.text.clone())).children(rows)
        });
        let asks: Vec<_> = asks.collect();
        let _ = single;
        card()
            .p_3()
            .gap_2p5()
            .border_color(Hsla { a: 0.5, ..tokens::calling() })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(bot.map(|b| {
                        let id = b.id;
                        div()
                            .id(("mat", n))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .child(bot_face(&b, 20.))
                            .child(note(b.name))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Bot(id))))
                    }))
                    .child(strong(item.title.clone()).flex_1().min_w_0())
                    .children(item.events.last().map(|e| note(crate::launcher::age(e.at)).text_xs())),
            )
            .children(said.map(|text| Self::prose(&text, n as usize)))
            .children(asks)
            .child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(tokens::radius())
                    .border_1()
                    .border_color(tokens::field_line())
                    .bg(tokens::field())
                    .child(words),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        button_if(ready && !self.busy, ("gui", n), t!("Send answer"), Some(tokens::accent()))
                            .on_click(cx.listener(move |this, _, _, cx| this.answer(n, cx))),
                    )
                    .children(item.chat.map(|term| {
                        button(("chat", n), t!("Open the chat"), None)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Chat(term))))
                    }))
                    .child(
                        button(("mai", n), t!("Later"), None)
                            .tooltip(|_, cx| cx.new(|_| Hint(t!("Hide it for 4 hours").into())).into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let until = x_agents_core::status::now() + 4 * 3600;
                                this.act(Act::ItemSnooze { n, until }, cx);
                            })),
                    )
                    .child(self.closer(n, Status::Done, t!("Mark done"), cx)),
            )
    }

    fn closer(&self, n: u32, to: Status, label: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        button(SharedString::from(format!("{}-{n}", to.name())), label, None).on_click(cx.listener(
            move |this, _, _, cx| {
                let change = ItemChange { n, status: Some(to), force: true, ..ItemChange::default() };
                this.act(Act::ItemSet(Box::new(change)), cx);
            },
        ))
    }

    fn answer(&mut self, n: u32, cx: &mut Context<Self>) {
        let Some(item) = self.view.state.items.iter().find(|i| i.n == n) else { return };
        let Some(draft) = self.drafts.get(&n) else { return };
        let pick = |(ask, picks): (&x_agents_core::bots::Ask, &BTreeSet<usize>)| {
            let names: Vec<_> =
                picks.iter().filter_map(|i| ask.options.get(*i)).map(|o| o.0.clone()).collect();
            (!names.is_empty()).then(|| names.join(", "))
        };
        let answers = item.asks.iter().zip(&draft.picks).map(pick).collect();
        let text = draft.words.read(cx).text().trim().to_owned();
        self.act_then(Act::ItemAnswer { n, answers, text }, cx, move |this, _, _| {
            this.drafts.remove(&n);
        });
    }

    /// Một dòng; bấm vào thì mở ra xem hết.
    pub(super) fn render_item(&mut self, item: &Item, cx: &mut Context<Self>) -> Div {
        let n = item.n;
        let open = self.open.contains(&('v', n));
        let (name, tint) = status_look(item.status);
        let snoozed = item.snooze > x_agents_core::status::now();
        let line = div()
            .id(("viec", n))
            .px_2()
            .py_1p5()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius())
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .child(crate::ui::molecules::fold_mark(!open))
            .child(div().flex_1().min_w_0().truncate().child(item.title.clone()))
            .when(!item.note.is_empty() && !open, |d| {
                let note_text = item.note.lines().next().unwrap_or_default().to_owned();
                d.child(note(note_text).max_w(relative(0.4)).truncate().text_xs())
            })
            .when(item.mine, |d| d.child(pill(t!("Yours"), tokens::accent())))
            .when(snoozed, |d| d.child(pill(t!("Later"), tokens::dim())))
            .child(pill(name, tint))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(('v', n), cx)));
        div().flex().flex_col().child(line).when(open, |d| d.child(self.render_item_inside(item, cx)))
    }

    fn render_item_inside(&mut self, item: &Item, cx: &mut Context<Self>) -> Div {
        let n = item.n;
        let events = item.events.iter().rev().take(30).map(|e| {
            let who = match e.who {
                Who::Owner => t!("You").to_owned(),
                Who::App => "X Agents".into(),
                Who::Bot(id) => self.view.bot(id).map_or_else(|| t!("Bot").into(), |b| b.name.clone()),
            };
            let what = match &e.what {
                What::Added => t!("added this").to_owned(),
                What::Edited => t!("changed the text").into(),
                What::Moved { to, why } if why.is_empty() => t!("set it to: {}", status_look(*to).0),
                What::Moved { to, why } => t!("set it to: {} ({why})", status_look(*to).0),
                What::Said { text, .. } => text.clone(),
                What::Asked(all) => t!("asked: {}", all.join(" / ")),
                What::Linked(link) => t!("linked {}", self.link_name(link)),
                What::Gave { to } => t!("gave it to {to}"),
            };
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(note(stamp(e.at)).flex_none())
                .child(div().flex_1().min_w_0().child(format!("{who}: {what}")))
        });
        let events: Vec<_> = events.collect();
        let links: Vec<_> =
            item.links.iter().enumerate().map(|(i, link)| self.render_link(n, i, link, cx)).collect();
        let line = |name: &'static str, text: &str| {
            (!text.trim().is_empty())
                .then(|| div().child(note(name).text_xs()).child(div().child(text.trim().to_owned())))
        };
        let open = item.status.is_open();
        div()
            .ml_5()
            .mb_2()
            .pl_3()
            .py_1()
            .border_l_1()
            .border_color(tokens::line())
            .flex()
            .flex_col()
            .gap_2()
            .children(line(t!("About"), &item.about))
            .children(line(t!("Done when"), &item.done_means))
            .children(line(t!("Note"), &item.note))
            .when(!links.is_empty(), |d| d.child(div().flex().flex_wrap().gap_1p5().children(links)))
            .children(events)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(item.chat.map(|term| {
                        button(("chat", n), t!("Open the chat"), None)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Chat(term))))
                    }))
                    .when(open, |d| {
                        d.child(self.closer(n, Status::Done, t!("Mark done"), cx))
                            .child(self.closer(n, Status::Canceled, t!("Cancel it"), cx))
                            .child(
                                button(
                                    ("giu", n),
                                    if item.mine { t!("Give it back") } else { t!("I'll do it") },
                                    None,
                                )
                                .on_click({
                                    let to = item.mine.then_some(item.bot);
                                    cx.listener(move |this, _, _, cx| {
                                        this.act(Act::ItemGive { n, to, note: String::new() }, cx);
                                    })
                                }),
                            )
                    })
                    .when(!open, |d| d.child(self.closer(n, Status::Planned, t!("Open it again"), cx))),
            )
    }

    fn link_name(&self, link: &Link) -> String {
        match link {
            Link::Worker(id) => {
                let found = self.view.state.workers.iter().find(|w| w.id == *id);
                found.map_or_else(|| t!("worker {id}"), |w| w.title.clone())
            }
            Link::Routine(id) => {
                let found = self.view.state.routines.iter().find(|r| r.id == *id);
                found.map_or_else(|| t!("automation {id}"), |r| r.name.clone())
            }
            Link::Url(url) => url.trim_start_matches("https://").trim_start_matches("github.com/").to_owned(),
            Link::File(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    fn render_link(&self, n: u32, i: usize, link: &Link, cx: &mut Context<Self>) -> Stateful<Div> {
        let sign = match link {
            Link::Worker(_) => icon::WORKTREE,
            Link::Routine(_) => icon::CLOCK,
            Link::Url(_) => icon::EXTERNAL,
            Link::File(_) => icon::NOTE,
        };
        let name = self.link_name(link);
        let term = match link {
            Link::Worker(id) => self.view.state.workers.iter().find(|w| w.id == *id).and_then(|w| w.term),
            _ => None,
        };
        let link = link.clone();
        div()
            .id(SharedString::from(format!("link-{n}-{i}")))
            .px_1p5()
            .py_0p5()
            .flex()
            .items_center()
            .gap_1()
            .rounded(tokens::radius_small())
            .bg(tokens::hover())
            .cursor_pointer()
            .text_xs()
            .child(glyph(sign, tokens::dim()).size(px(12.)))
            .child(div().max_w(px(260.)).truncate().child(name))
            .on_click(cx.listener(move |_, _, _, cx| match &link {
                Link::Url(url) => cx.emit(BotsEvent::Url(url.clone())),
                Link::File(path) => cx.emit(BotsEvent::File(path.clone())),
                _ => {
                    if let Some(term) = term {
                        cx.emit(BotsEvent::Chat(term));
                    }
                }
            }))
    }

    /// Việc đang cần bạn, mới nhất trước.
    pub(super) fn needing(&self, bot: Option<BotId>) -> Vec<Item> {
        let now = x_agents_core::status::now();
        let fits =
            |i: &&Item| i.status == Status::NeedsYou && i.snooze <= now && bot.is_none_or(|b| i.bot == b);
        self.view.state.items.iter().filter(fits).cloned().collect()
    }
}
