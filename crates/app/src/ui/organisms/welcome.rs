//! Màn chào lần đầu mở app: agent, màu, cách báo, rồi dự án đầu tiên.

use super::starter::logo;
use crate::root::begin::{Step, install_line};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{option_card, segmented, setting_group, setting_line};
use crate::ui::organisms::window_frame::{lights, own_frame, window_buttons};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::agents::KINDS;
use x_agents_lang::t;

fn words(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Agent => (
            t!("Which agent do you use most?"),
            t!("The one you choose comes first in every list and has its own shortcut."),
        ),
        Step::Look => (
            t!("Choose colors that are easy on your eyes"),
            t!("Applies right away, so feel free to try them."),
        ),
        Step::Notice => (
            t!("When an agent needs you"),
            t!("Agents often run for a long time, so you do not have to sit and watch."),
        ),
        Step::Project => {
            (t!("Open your first project"), t!("Add as many projects as you like with the + on the left."))
        }
    }
}

impl Root {
    pub(crate) fn render_welcome(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(page) = &self.welcome else { return div() };
        let step = page.step;
        let last = step == Step::Project;
        let (title, about) = words(step);
        let body = match step {
            Step::Agent => self.welcome_agents(cx),
            Step::Look => div().flex().flex_col().gap_4().children(self.theme_rows(cx)).child(setting_group(
                None,
                "",
                [self.font_row(cx)],
            )),
            Step::Notice => self.welcome_notice(page.awake, cx),
            Step::Project => self.add_rows(cx),
        };
        let dots = Step::ALL.into_iter().map(|s| {
            let tint = if s == step { tokens::accent() } else { tokens::line() };
            dot(tint).size(px(7.))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Welcome")
            .track_focus(&page.focus)
            .on_action(cx.listener(|this, _: &Confirm, w, cx| {
                // Bước cuối phải chọn một cách thêm dự án, Enter theo đà không được nhảy qua.
                if this.welcome.as_ref().is_some_and(|p| p.step != Step::Project) {
                    this.welcome_step(1, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cancel, w, cx| this.welcome_step(-1, w, cx)))
            .child(
                div()
                    .flex_none()
                    .h(tokens::bar())
                    .pl(lights(window))
                    .pr_2()
                    .flex()
                    .items_center()
                    .child(self.grip("nam-chao", cx))
                    .child(
                        chip("bo-qua", t!("Skip"), false)
                            .on_click(cx.listener(|this, _, w, cx| this.leave_welcome(w, cx))),
                    )
                    .when(own_frame(window), |d| d.child(window_buttons())),
            )
            .child(
                div().id(("buoc", step.index())).flex_1().min_h_0().overflow_y_scroll().child(
                    div().min_h_full().flex().flex_col().items_center().justify_center().p_6().child(
                        div()
                            .w_full()
                            .max_w(px(if step == Step::Project { 440. } else { 600. }))
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_2()
                                    .child(logo(52.))
                                    .child(strong(title).text_size(px(20.)))
                                    .child(note(about)),
                            )
                            .child(body),
                    ),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .px_6()
                    .py_4()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(tokens::soft_line())
                    .child(div().flex_1().flex().children((step.index() > 0).then(|| {
                        button("lui", t!("Back to app"), None)
                            .on_click(cx.listener(|this, _, w, cx| this.welcome_step(-1, w, cx)))
                    })))
                    .child(div().flex().gap_2().children(dots))
                    .child(div().flex_1().flex().justify_end().child(if last {
                        button("de-sau", t!("Later"), None)
                            .on_click(cx.listener(|this, _, w, cx| this.leave_welcome(w, cx)))
                    } else {
                        button("tiep", t!("Continue"), Some(tokens::accent()))
                            .on_click(cx.listener(|this, _, w, cx| this.welcome_step(1, w, cx)))
                    })),
            )
    }

    fn welcome_agents(&self, cx: &mut Context<Self>) -> Div {
        let found = self.found.get(&0);
        let first = found.and_then(|f| f.agents.first().copied());
        let chosen = self.layout.agent.or(first);
        let cards = KINDS.into_iter().map(|kind| {
            let state = match found {
                None => note(t!("Looking on this machine…")),
                Some(f) if f.agents.contains(&kind) => {
                    let ready = dot(tokens::good()).size(px(6.));
                    div().flex().items_center().gap_1p5().child(ready).child(t!("Installed"))
                }
                Some(_) => div().child(t!("Not found on this machine")),
            };
            option_card(kind.name(), agent_mark(kind, 20.), kind.label(), state, chosen == Some(kind))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.layout.agent = Some(kind);
                    this.changed(w, cx);
                }))
        });
        // Agent đang chọn mà chưa cài thì đưa luôn lệnh cài.
        let lacking = chosen.filter(|k| found.is_some_and(|f| !f.agents.contains(k)));
        let line = |text: String, end: Stateful<Div>| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(text))
                .child(end.flex_none())
                .into_any_element()
        };
        let mut rows = Vec::new();
        if let Some(kind) = lacking {
            let command = install_line(kind, cfg!(windows));
            let copy = button("chep-lenh", t!("Copy install command"), None).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(command.into()));
                    this.say(
                        t!("Copied. Paste it into a terminal, or enter the app and choose Install."),
                        cx,
                    );
                },
            ));
            rows.push(line(t!("{} is not on this machine yet.", kind.label()), copy));
        }
        if found.is_some_and(|f| !f.git) {
            let url = "https://git-scm.com/downloads";
            let get = button("tai-git", t!("Download git"), None).on_click(move |_, _, cx| cx.open_url(url));
            rows.push(line(
                t!("Git is not installed. Without it you cannot create worktrees or see changes.").into(),
                get,
            ));
        }
        let pick = |id: &'static str, sign, name, about: &'static str, chat: bool, cx: &mut Context<Self>| {
            option_card(id, glyph(sign, tokens::text()), name, about, self.layout.chat == chat).on_click(
                cx.listener(move |this, _, w, cx| {
                    this.layout.chat = chat;
                    this.changed(w, cx);
                }),
            )
        };
        let terminal = t!("Just like typing the command yourself, with every feature of the agent.");
        let chat = t!("Easy to read, buttons to allow actions, and changes shown inside the answer.");
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().flex().flex_wrap().gap_3().children(cards))
            .when(!rows.is_empty(), |d| d.child(setting_group(None, "", rows)))
            .child(
                div().flex().flex_col().gap_2().child(strong(t!("Open agents in")).px_1()).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(pick("chao-tm", icon::TERMINAL, "Terminal", terminal, false, cx))
                        .child(pick("chao-chat", icon::CHAT, "Chat", chat, true, cx)),
                ),
            )
    }

    fn welcome_notice(&self, awake: bool, cx: &mut Context<Self>) -> Div {
        let tell = |id: &'static str, name: &'static str, on: bool, cx: &mut Context<Self>| {
            chip(id, name, self.layout.notify == on).px_2p5().on_click(cx.listener(move |this, _, w, cx| {
                this.layout.notify = on;
                this.changed(w, cx);
            }))
        };
        let keep = |id: &'static str, name: &'static str, on: bool, cx: &mut Context<Self>| {
            chip(id, name, awake == on)
                .px_2p5()
                .on_click(cx.listener(move |this, _, w, cx| this.welcome_awake(on, w, cx)))
        };
        let tell = segmented()
            .child(tell("chao-bao", t!("Notify through the system"), true, cx))
            .child(tell("chao-im", t!("Only in the app"), false, cx));
        let keep = segmented().child(keep("chao-thuc", t!("Keep awake"), true, cx)).child(keep(
            "chao-ngu",
            t!("Allow sleep"),
            false,
            cx,
        ));
        let rows = [
            setting_line(
                t!("Notifications"),
                t!("When an agent finishes or needs an answer while you are not looking at it."),
                tell,
            ),
            setting_line(
                t!("While agents are working"),
                t!("The screen still turns off as usual. Closing the lid still sleeps."),
                keep,
            ),
        ];
        setting_group(None, "", rows.map(IntoElement::into_any_element))
    }
}
