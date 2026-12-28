//! Agent hỏi, bạn trả lời. Câu hỏi đang chờ luôn nằm ngay trên ô gõ, và ô gõ nói rõ Enter lúc này sẽ làm gì:
//! không có chuyện gõ một câu rồi nó lặng lẽ thành câu trả lời.

use super::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use std::collections::BTreeMap;
use x_agents_core::chat::{Answer, Ask, Mode, Question, What};
use x_agents_lang::t;

pub struct Asking {
    pub item: ItemId,
    /// Mã câu hỏi → những gì đã chọn.
    picked: BTreeMap<String, Vec<String>>,
    /// Ô "khác" của từng câu.
    others: Vec<Entity<TextInput>>,
    /// Đã bấm trả lời, chờ daemon xác nhận: không cho bấm lần hai.
    sent: bool,
    _changes: Vec<Subscription>,
}

impl ChatPane {
    fn open_ask(&self) -> Option<(ItemId, &Ask)> {
        self.copy.items.iter().rev().find_map(|i| match &i.part {
            Part::Ask(ask) if ask.outcome.is_none() => Some((i.id, &**ask)),
            _ => None,
        })
    }

    /// Câu hỏi mới tới, hoặc câu cũ đã có người trả lời ở máy khác.
    pub(super) fn follow_ask(&mut self, cx: &mut Context<Self>) {
        let now = self.open_ask().map(|(id, ask)| (id, ask.what.clone()));
        match now {
            None => self.asking = None,
            Some((id, what)) if self.asking.as_ref().is_none_or(|a| a.item != id) => {
                let questions = if let What::Questions(all) = what { all } else { Vec::new() };
                let others: Vec<_> = questions
                    .iter()
                    .map(|q| {
                        let hint = if q.options.is_empty() { t!("Reply…") } else { t!("Other…") };
                        cx.new(|cx| TextInput::new(hint, cx))
                    })
                    .collect();
                let changes = others.iter().map(|i| cx.subscribe(i, |_, _, _: &Changed, cx| cx.notify()));
                let changes = changes.collect();
                self.asking = Some(Asking {
                    item: id,
                    picked: BTreeMap::new(),
                    others,
                    sent: false,
                    _changes: changes,
                });
            }
            Some(_) => {}
        }
    }

    pub(super) fn hint(&mut self, cx: &mut Context<Self>) {
        let hint = match self.open_ask().map(|(_, a)| &a.what) {
            Some(What::Allow { .. }) => t!("Type why you refuse, or what to do instead…"),
            Some(What::Questions(_)) => t!("Or type what you want and skip the questions…"),
            Some(What::Plan(_)) => t!("Type what to change in the plan…"),
            None if self.busy() => t!("Add a message, the agent reads it at its next pause…"),
            None => t!("Message…"),
        };
        self.area.update(cx, |a, cx| a.set_placeholder(hint, cx));
    }

    /// Nút gửi lúc này nghĩa là gì, khi agent đang chờ trả lời.
    pub(super) fn words_mean(&self) -> Option<&'static str> {
        Some(match &self.open_ask()?.1.what {
            What::Allow { .. } => t!("Deny with this message"),
            What::Questions(_) => t!("Skip the questions, send this message"),
            What::Plan(_) => t!("Ask to change the plan"),
        })
    }

    /// `true` khi chữ trong ô gõ đã đi thành câu trả lời, hoặc không được phép đi đâu cả.
    pub(super) fn answer_with_words(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if self.asking.is_none() {
            return false;
        }
        if !text.is_empty() {
            self.area.update(cx, |a, cx| a.set("", cx));
            self.reply(Answer::Deny(text.to_owned()), cx);
        }
        true
    }

    fn reply(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.as_mut().filter(|a| !a.sent) else { return };
        asking.sent = true;
        let item = asking.item;
        let (client, term) = (self.client.clone(), self.id);
        cx.spawn(async move |this, cx| {
            let result = ask(&client, Request::Chat { term, act: Act::Answer { item, answer } }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(why) = result {
                    cx.emit(ChatEvent::Say(why));
                    // Chưa tới nơi thì cho trả lời lại.
                    if let Some(asking) = this.asking.as_mut().filter(|a| a.item == item) {
                        asking.sent = false;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// ⌘Enter: đồng ý. Với câu hỏi thì là gửi những gì đã chọn.
    pub(super) fn allow(&mut self, cx: &mut Context<Self>) {
        match self.open_ask().map(|(_, a)| &a.what) {
            Some(What::Allow { .. }) => self.reply(Answer::Allow, cx),
            Some(What::Plan(_)) => self.reply(Answer::Go(Mode::Edits), cx),
            Some(What::Questions(_)) => self.send_choices(cx),
            None => {}
        }
    }

    fn choices(&self, cx: &App) -> BTreeMap<String, Vec<String>> {
        let (Some(asking), Some((_, ask))) = (&self.asking, self.open_ask()) else { return BTreeMap::new() };
        let What::Questions(all) = &ask.what else { return BTreeMap::new() };
        let mut out = asking.picked.clone();
        for (q, other) in all.iter().zip(&asking.others) {
            let text = other.read(cx).text().trim().to_owned();
            if !text.is_empty() {
                let slot = out.entry(q.id.clone()).or_default();
                if !q.many {
                    slot.clear();
                }
                slot.push(text);
            }
        }
        out.retain(|_, v| !v.is_empty());
        out
    }

    fn send_choices(&mut self, cx: &mut Context<Self>) {
        let all = self.choices(cx);
        if !all.is_empty() {
            self.reply(Answer::Choices(all), cx);
        }
    }

    fn choose(&mut self, q: &Question, name: &str, cx: &mut Context<Self>) {
        let Some(asking) = &mut self.asking else { return };
        let slot = asking.picked.entry(q.id.clone()).or_default();
        match slot.iter().position(|p| p == name) {
            Some(at) => drop(slot.remove(at)),
            None if q.many => slot.push(name.to_owned()),
            None => *slot = vec![name.to_owned()],
        }
        cx.notify();
    }

    pub(super) fn render_ask(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, ask) = self.open_ask()?;
        let waiting = self.asking.as_ref().is_some_and(|a| a.sent);
        let accent = Some(tokens::accent());
        let (head, body, buttons) = match &ask.what {
            What::Allow { kind, verb, title, about, why, diff, always, forever } => {
                let code =
                    (!diff.is_empty()).then(|| Code::diff(crate::diff::parse(diff), None, Path::new(title)));
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(tokens::radius())
                            .bg(tokens::side())
                            .border_1()
                            .border_color(tokens::line())
                            .font_family(tokens::mono())
                            .text_size(crate::ui::tokens::text_px(12.))
                            .child(title.clone()),
                    )
                    .when(!about.is_empty(), |d| d.child(note(about.clone())))
                    .when(!why.is_empty(), |d| d.child(note(t!("Why it asks: {why}")).text_xs()))
                    .children(code.map(|c| diff_box(&c, 200)));
                let buttons = vec![
                    button_if(!waiting, "cho-phep", t!("Allow"), accent)
                        .tooltip(|_, cx| {
                            let keys = if cfg!(target_os = "macos") { "⌘↩" } else { "Ctrl+Enter" };
                            cx.new(|_| Hint(t!("Allow this time ({keys})").into())).into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.reply(Answer::Allow, cx))),
                    button_if(!waiting, "tu-choi", t!("Deny"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.reply(Answer::Deny(String::new()), cx))),
                ];
                // Phạm vi của "luôn cho phép" phải đọc được trước khi bấm.
                let always = always.as_ref().map(|scope| {
                    div()
                        .id("luon-cho-phep")
                        .min_w_0()
                        .h(tokens::field_height())
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(tokens::radius())
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens::hover()))
                        .child(div().flex_none().child(if *forever {
                            t!("Always allow from now on:")
                        } else {
                            t!("Allow for this session:")
                        }))
                        .child(note(scope.clone()).min_w_0().truncate())
                        .on_click(cx.listener(|this, _, _, cx| this.reply(Answer::AllowAlways, cx)))
                });
                let head = row_head(does_icon(*kind), verb.clone());
                let row = div().flex().flex_wrap().items_center().gap_2().children(buttons).children(always);
                (head, body, row)
            }
            What::Plan(plan) => {
                let go = |id: &'static str, label: &'static str, mode: Mode, tint| {
                    button_if(!waiting, id, label, tint)
                        .on_click(cx.listener(move |this, _, _, cx| this.reply(Answer::Go(mode), cx)))
                };
                let row = div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(go("lam-luon", t!("Go ahead, edit files automatically"), Mode::Edits, accent))
                    .child(go("lam-hoi", t!("Go ahead, ask at each step"), Mode::Ask, None));
                (row_head(icon::NOTE, t!("The agent proposes a plan").into()), self.plan(plan), row)
            }
            What::Questions(all) => {
                let asking = self.asking.as_ref()?;
                let mut body = div().flex().flex_col().gap_4();
                for (n, q) in all.iter().enumerate() {
                    let on =
                        |name: &str| asking.picked.get(&q.id).is_some_and(|p| p.iter().any(|x| x == name));
                    let rows = q.options.iter().enumerate().map(|(i, (name, about))| {
                        let (q, picked) = (q.clone(), name.clone());
                        option_row(("chon", n * 100 + i), q.many, on(name), name, about)
                            .on_click(cx.listener(move |this, _, _, cx| this.choose(&q, &picked, cx)))
                    });
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(strong(q.text.clone()).flex_1().min_w_0())
                                    .when(q.many, |d| {
                                        d.child(note(t!("choose several")).flex_none().text_xs())
                                    }),
                            )
                            .children(rows.collect::<Vec<_>>())
                            .children(
                                asking.others.get(n).map(|i| div().pt_1().max_w(px(420.)).child(i.clone())),
                            ),
                    );
                }
                let count = self.choices(cx).len();
                let label = if count == all.len() || count == 0 {
                    t!("Answer").to_owned()
                } else {
                    t!("Answer {count}/{} questions", all.len())
                };
                let row = div()
                    .flex()
                    .gap_2()
                    .child(
                        button_if(!waiting && count > 0, "tra-loi", label, accent)
                            .on_click(cx.listener(|this, _, _, cx| this.send_choices(cx))),
                    )
                    .child(button_if(!waiting, "bo-qua", t!("Skip"), None).on_click(
                        cx.listener(|this, _, _, cx| this.reply(Answer::Choices(BTreeMap::new()), cx)),
                    ));
                (row_head(icon::ASK, t!("The agent asks you").into()), body, row)
            }
        };
        Some(
            div()
                .rounded(tokens::radius_large())
                .border_1()
                .border_color(tokens::calling().opacity(0.6))
                .bg(tokens::panel())
                .flex()
                .flex_col()
                .child(div().px_3().pt_2p5().child(head))
                .child(div().id("noi-dung-hoi").px_3().py_2().max_h(px(380.)).overflow_y_scroll().child(body))
                .child(div().px_3().pb_3().pt_1().child(buttons))
                .into_any_element(),
        )
    }
}

fn row_head(sign: &'static str, text: String) -> Div {
    div().flex().items_center().gap_2().child(glyph(sign, tokens::calling())).child(strong(text))
}
