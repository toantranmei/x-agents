//! Trang chung của mọi bot: ai đang cần bạn, gợi ý gì, và ai đang làm.

use super::*;
use crate::ui::molecules::{action_row, bot_face, face, pill, setting_group, setting_line};
use x_agents_core::bots::{Fate, Hint as Idea, Worker, WorkerState, templates};

fn worker_look(state: WorkerState) -> (&'static str, Hsla) {
    match state {
        WorkerState::Queued => (t!("Queued"), tokens::dim()),
        WorkerState::Working => (t!("Working"), tokens::busy()),
        WorkerState::Asking => (t!("Asking"), tokens::calling()),
        WorkerState::Done => (t!("Done"), tokens::good()),
        WorkerState::Failed => (t!("Failed"), tokens::danger()),
        WorkerState::Stopped => (t!("Stopped"), tokens::dim()),
    }
}

impl BotsPane {
    pub(super) fn render_board(&mut self, cx: &mut Context<Self>) -> Div {
        let view = self.view.clone();
        let state = &view.state;
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w(px(200.)).child(self.title(t!("Bots"))).child(
                    note(t!("Agents with a name, a memory and a job. They keep working when you are away."))
                        .text_xs(),
                ),
            )
            .when(state.bots.len() > 1, |d| {
                d.child(button("nhom-moi", t!("New group"), None).on_click(cx.listener(|this, _, _, cx| {
                    this.act_then(Act::RoomSave { room: Box::new(this.first_room()) }, cx, |_, said, cx| {
                        if let Said::Number(id) = said {
                            cx.emit(BotsEvent::Room(id));
                        }
                    });
                })))
            })
            .child(
                button("bot-moi", t!("New bot"), Some(tokens::accent()))
                    .on_click(cx.listener(|this, _, _, cx| this.start_making(cx))),
            );
        let mut out = div().flex().flex_col().gap_2().child(head);
        if state.off {
            out = out.child(
                card().p_3().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(t!("All bots are stopped. Nothing starts by itself.")))
                        .child(
                            button("chay-lai", t!("Start them again"), Some(tokens::accent()))
                                .on_click(cx.listener(|this, _, _, cx| this.act(Act::Off(false), cx))),
                        ),
                ),
            );
        }
        if state.bots.is_empty() {
            return out
                .child(self.render_first(cx))
                .children(self.render_workers(None, cx))
                .child(self.render_loose(cx));
        }
        let needing = self.needing(None);
        let blocked = self.render_blocked(None, cx);
        let none = needing.is_empty() && blocked.is_empty();
        out = out.child(Self::heading(t!("Needs you"), "")).children(blocked);
        if none {
            out = out.child(note(t!("Nothing is waiting for you.")));
        }
        for item in &needing {
            out = out.child(self.render_ask(item, true, cx));
        }
        out = out.children(self.render_ideas(None, cx)).children(self.render_workers(None, cx));
        out = out.child(Self::heading(t!("Your bots"), ""));
        let rows: Vec<_> = state
            .bots
            .iter()
            .map(|bot| {
                let id = bot.id;
                let open = state.items.iter().filter(|i| i.bot == id && i.status.is_open()).count();
                let autos = state.routines.iter().filter(|r| r.bot == Some(id) && r.on).count();
                let about = bot.purpose.lines().next().unwrap_or_default().to_owned();
                div()
                    .id(("dong-bot", id))
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens::hover()))
                    .child(bot_face(bot, 30.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(strong(bot.name.clone()).truncate())
                            .child(note(about).text_xs().truncate()),
                    )
                    .when(bot.paused, |d| d.child(pill(t!("Paused"), tokens::dim())))
                    .when(open > 0, |d| d.child(note(t!("{open} open")).text_xs()))
                    .when(autos > 0, |d| {
                        d.child(
                            note(if autos == 1 {
                                t!("1 automation").to_owned()
                            } else {
                                t!("{autos} automations")
                            })
                            .text_xs(),
                        )
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Bot(id))))
                    .into_any_element()
            })
            .collect();
        out.child(card().overflow_hidden().children(rows))
            .child(self.render_loose(cx))
            .child(self.render_common(cx))
    }

    /// Chưa có bot nào: nói bot là gì bằng vài ví dụ bấm được ngay.
    fn render_first(&self, cx: &mut Context<Self>) -> Div {
        let few = ["assistant", "ci", "pr-review", "bugs"];
        let rows = templates::all().into_iter().filter(|t| few.contains(&t.key)).map(|t| {
            let look = x_agents_core::bots::Face { shape: t.shape, color: t.color };
            let key = t.key;
            action_row(t.key, icon::BOT, t.name, t.about, false).child(face(look, 26.)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.start_making(cx);
                    this.pick_template(key, cx);
                },
            ))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .child(Self::heading(
                t!("Start with one of these"),
                t!("A bot runs on your own Claude, Codex or Cursor. Nothing runs on a schedule until you turn it on."),
            ))
            .children(rows)
            .child(
                div().flex().child(
                    button("het-mau", t!("See all templates"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.start_making(cx))),
                ),
            )
    }

    /// Việc nên làm mà bot tìm thấy, và bot nó đề nghị tạo.
    pub(super) fn render_ideas(&self, bot: Option<BotId>, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.view.clone();
        let ideas: Vec<&Idea> = view
            .state
            .hints
            .iter()
            .rev()
            .filter(|h| h.fate == Fate::Open && bot.is_none_or(|b| h.bot == b))
            .collect();
        let offers: Vec<_> =
            view.state.offers.iter().filter(|o| !o.settled && bot.is_none_or(|b| o.by == b)).collect();
        if ideas.is_empty() && offers.is_empty() {
            return None;
        }
        let name = |id| view.bot(id).map(|b| b.name.clone()).unwrap_or_default();
        let ideas = ideas.into_iter().map(|h| {
            let id = h.id;
            let link = h.link.clone();
            let about = if bot.is_some() { h.why.clone() } else { format!("{}: {}", name(h.bot), h.why) };
            let settle = move |fate| Act::HintSettle { id, fate };
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(glyph(icon::SPARK, tokens::accent()))
                .child(div().flex_1().min_w(px(200.)).child(h.title.clone()).child(note(about).text_xs()))
                .when(!link.is_empty(), |d| {
                    d.child(
                        icon_button(format!("xem-{id}"), icon::EXTERNAL, link.clone())
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Url(link.clone())))),
                    )
                })
                .child(
                    button(("lam", id), t!("Do it"), None)
                        .on_click(cx.listener(move |this, _, _, cx| this.act(settle(Fate::Started), cx))),
                )
                .child(
                    icon_button(format!("bo-{id}"), icon::CLOSE, t!("Don't suggest this again"))
                        .on_click(cx.listener(move |this, _, _, cx| this.act(settle(Fate::Dismissed), cx))),
                )
        });
        let ideas: Vec<_> = ideas.collect();
        let offers = offers.into_iter().map(|o| {
            let id = o.id;
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(glyph(icon::BOT, tokens::accent()))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .child(t!("{} suggests a new bot: {}", name(o.by), o.name))
                        .child(note(o.purpose.clone()).text_xs()),
                )
                .child(button(("tao", id), t!("Create it"), None).on_click(
                    cx.listener(move |this, _, _, cx| this.act(Act::OfferSettle { id, accept: true }, cx)),
                ))
                .child(button(("khong", id), t!("No"), None).on_click(
                    cx.listener(move |this, _, _, cx| this.act(Act::OfferSettle { id, accept: false }, cx)),
                ))
        });
        let offers: Vec<_> = offers.collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::heading(t!("Suggestions"), ""))
                .child(card().children(ideas).children(offers)),
        )
    }

    /// Những agent đang làm việc được giao. `bot`: chỉ của bot này.
    pub(super) fn render_workers(&mut self, bot: Option<BotId>, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.view.clone();
        let mut all: Vec<&Worker> =
            view.state.workers.iter().filter(|w| bot.is_none_or(|b| w.bot == Some(b))).collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by_key(|w| (!w.state.is_open(), std::cmp::Reverse(w.id)));
        let done = all.iter().filter(|w| !w.state.is_open()).count();
        let rows: Vec<_> = all.iter().take(20).map(|w| self.render_worker(w, cx)).collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_end()
                        .child(
                            Self::heading(
                                t!("Workers"),
                                t!("Agents doing a task for a bot or for another agent."),
                            )
                            .flex_1(),
                        )
                        .when(done > 0 && bot.is_none(), |d| {
                            d.child(button("don-nguoi", t!("Clear the finished ones"), None).on_click(
                                cx.listener(|this, _, _, cx| this.act(Act::WorkerForget { id: 0 }, cx)),
                            ))
                        }),
                )
                .child(card().children(rows)),
        )
    }

    fn render_worker(&mut self, w: &Worker, cx: &mut Context<Self>) -> Div {
        let id = w.id;
        let open = self.open.contains(&('w', id));
        let (name, tint) = worker_look(w.state);
        let place = w.tree.as_ref().map_or_else(|| crate::root::folder_name(&w.place), |(_, b)| b.clone());
        let place = if w.machine.is_empty() { place } else { format!("{place} · {}", w.machine) };
        let trouble = (w.state.is_open() && !w.trouble.is_empty()).then(|| w.trouble.clone());
        let text = if w.question.is_empty() { &w.report } else { &w.question };
        let line = div()
            .id(("nguoi", id))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .child(agent_mark(w.agent, 14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(w.title.clone()))
                    .child(note(place).text_xs().truncate())
                    .children(
                        trouble.map(|t| div().text_xs().text_color(tokens::calling()).truncate().child(t)),
                    ),
            )
            .child(pill(name, tint))
            .children(w.term.map(|term| {
                icon_button(format!("toi-{id}"), icon::CHAT, t!("Open the chat")).on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(BotsEvent::Chat(term));
                    },
                ))
            }))
            .when(w.state.is_open(), |d| {
                d.child(icon_button(format!("dung-{id}"), icon::STOP, t!("Stop")).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.act(Act::WorkerStop { id }, cx);
                    },
                )))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(('w', id), cx)));
        let part = |name: &'static str, text: &str, n: usize| {
            (!text.trim().is_empty()).then(|| div().child(note(name).text_xs()).child(Self::prose(text, n)))
        };
        div().flex().flex_col().child(line).when(open, |d| {
            d.child(
                div()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(part(t!("Task"), &w.spec, 100_000 + id as usize))
                    .children(part(
                        if w.question.is_empty() { t!("Report") } else { t!("Question") },
                        text,
                        200_000 + id as usize,
                    )),
            )
        })
    }

    /// Giao việc sang máy khác, và nhận việc của máy khác.
    fn render_machines(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.view.state;
        let takes = state.takes_work;
        let mut rows = vec![
            setting_line(
                t!("Take tasks from other machines"),
                t!("Their bots can start workers here, in new worktrees of your projects."),
                check_box("nhan-viec", takes)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(Act::TakeWork { on: !takes }, cx))),
            )
            .into_any_element(),
        ];
        for (id, name, host) in &self.around.machines {
            let (id, on) = (*id, state.hands.iter().any(|h| h.host == *host));
            let own = SharedString::from(format!("muon-{id}"));
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(t!("Give tasks to {name}")).child(
                        note(t!("Its workers report back here, also while this window is closed.")).text_xs(),
                    ))
                    .child(
                        check_box(own, on)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Lend(id, !on)))),
                    )
                    .into_any_element(),
            );
        }
        setting_group(Some(t!("Other machines")), "", rows)
    }

    fn render_common(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.view.state;
        let (at_once, depth) = (state.at_once, state.depth);
        let stepper =
            |id: &'static str, now: u32, most: u32, cx: &mut Context<Self>, act: fn(u32, u32, u32) -> Act| {
                let other = if id == "cung-luc" { depth } else { at_once };
                let step = move |by: i32| (now as i32 + by).clamp(1, most as i32) as u32;
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        button(SharedString::from(format!("{id}-bot")), "−", None).on_click(
                            cx.listener(move |this, _, _, cx| this.act(act(step(-1), other, now), cx)),
                        ),
                    )
                    .child(div().w(px(28.)).text_center().child(now.to_string()))
                    .child(
                        button(SharedString::from(format!("{id}-them")), "+", None).on_click(
                            cx.listener(move |this, _, _, cx| this.act(act(step(1), other, now), cx)),
                        ),
                    )
            };
        let rows = vec![
            setting_line(
                t!("Workers at the same time"),
                t!("More tasks than this wait in line."),
                stepper("cung-luc", at_once, 32, cx, |new, other, _| Act::Limits {
                    at_once: new,
                    depth: other,
                }),
            )
            .into_any_element(),
            setting_line(
                t!("Workers may start workers"),
                t!("1: only bots and your own chats can. 2 or 3: their workers can too."),
                stepper("tang", depth, 3, cx, |new, other, _| Act::Limits { at_once: other, depth: new }),
            )
            .into_any_element(),
            setting_line(
                t!("Stop everything"),
                t!("No automation, message or worker starts until you turn it back on."),
                button("tat-het", if state.off { t!("Start them again") } else { t!("Stop all bots") }, None)
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Off(!this.view.state.off), cx))),
            )
            .into_any_element(),
        ];
        let hub = (!self.view.hub.is_empty()).then(|| error(self.view.hub.clone()).text_xs());
        div()
            .pt_3()
            .flex()
            .flex_col()
            .gap_2()
            .children(hub)
            .child(setting_group(Some(t!("For all bots")), "", rows))
            .child(self.render_machines(cx))
    }
}
