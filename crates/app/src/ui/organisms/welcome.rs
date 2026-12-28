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

fn words(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Agent => (
            "Bạn hay làm việc với agent nào?",
            "Agent bạn chọn đứng đầu mọi danh sách và mở được bằng phím tắt.",
        ),
        Step::Look => ("Chọn màu dễ nhìn với bạn", "Áp dụng ngay, bấm thử thoải mái."),
        Step::Notice => ("Khi agent cần bạn", "Agent thường chạy lâu, nên bạn không phải ngồi canh."),
        Step::Project => ("Mở dự án đầu tiên", "Thêm bao nhiêu dự án cũng được, bằng dấu + ở cột trái."),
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
                        chip("bo-qua", "Bỏ qua", false)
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
                        button("lui", "Quay lại", None)
                            .on_click(cx.listener(|this, _, w, cx| this.welcome_step(-1, w, cx)))
                    })))
                    .child(div().flex().gap_2().children(dots))
                    .child(div().flex_1().flex().justify_end().child(if last {
                        button("de-sau", "Để sau", None)
                            .on_click(cx.listener(|this, _, w, cx| this.leave_welcome(w, cx)))
                    } else {
                        button("tiep", "Tiếp tục", Some(tokens::accent()))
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
                None => note("Đang tìm trên máy…"),
                Some(f) if f.agents.contains(&kind) => {
                    let ready = dot(tokens::good()).size(px(6.));
                    div().flex().items_center().gap_1p5().child(ready).child("Có trên máy")
                }
                Some(_) => div().child("Chưa thấy trên máy"),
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
            let copy =
                button("chep-lenh", "Chép lệnh cài", None).on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(command.into()));
                    this.say("Đã chép. Dán vào terminal để cài, hoặc vào app rồi bấm Cài.", cx);
                }));
            rows.push(line(format!("{} chưa có trên máy này.", kind.label()), copy));
        }
        if found.is_some_and(|f| !f.git) {
            let url = "https://git-scm.com/downloads";
            let get = button("tai-git", "Tải git", None).on_click(move |_, _, cx| cx.open_url(url));
            rows.push(line(
                "Máy chưa có git. Thiếu nó thì không tách worktree và xem thay đổi được.".into(),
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
        let terminal = "Đúng như bạn gõ lệnh, có đủ mọi tính năng của agent.";
        let chat = "Dễ đọc, bấm nút để cho phép, xem thay đổi ngay trong câu trả lời.";
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().flex().flex_wrap().gap_3().children(cards))
            .when(!rows.is_empty(), |d| d.child(setting_group(None, "", rows)))
            .child(
                div().flex().flex_col().gap_2().child(strong("Mở agent bằng").px_1()).child(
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
        let tell = segmented().child(tell("chao-bao", "Báo qua hệ thống", true, cx)).child(tell(
            "chao-im",
            "Chỉ trong app",
            false,
            cx,
        ));
        let keep = segmented().child(keep("chao-thuc", "Giữ máy thức", true, cx)).child(keep(
            "chao-ngu",
            "Để máy ngủ",
            false,
            cx,
        ));
        let rows = [
            setting_line(
                "Thông báo",
                "Khi agent làm xong hoặc cần bạn trả lời mà bạn đang không nhìn nó.",
                tell,
            ),
            setting_line(
                "Trong lúc agent làm việc",
                "Màn hình vẫn tắt như thường. Gập máy lại thì máy vẫn ngủ.",
                keep,
            ),
        ];
        setting_group(None, "", rows.map(IntoElement::into_any_element))
    }
}
