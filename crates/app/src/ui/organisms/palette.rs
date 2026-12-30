//! Bảng nhảy nhanh, nổi giữa cửa sổ.

use crate::root::jump::{Goal, Palette};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{jump_height, jump_row, state_mark};
use crate::ui::organisms::tab_strip::extra_icon;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::status::State;
use x_agents_lang::t;

impl Root {
    pub(crate) fn render_jump(&self, jump: &Palette, window: &Window, cx: &mut Context<Self>) -> Div {
        let targets = self.targets(cx);
        let empty = targets.is_empty();
        let most = (window.viewport_size().height - px(84.) - px(44.) - px(20.)).clamp(px(100.), px(420.));
        let high = (jump_height() * targets.len() as f32 + px(8.)).min(most);
        // Chỉ dựng những dòng đang nhìn thấy: mỗi phím gõ là cả bảng vẽ lại.
        let list = uniform_list(
            "dich",
            targets.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let lit = this.jump.as_ref().map(|j| j.index);
                let row = |i: usize| {
                    let target = &targets[i];
                    let goal = target.goal.clone();
                    let (sign, name, side) =
                        (this.jump_sign(&goal), target.name.clone(), target.side.clone());
                    jump_row(("dich", i), sign, name, side, lit == Some(i))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| this.jump_hover(i, cx)))
                        .on_click(cx.listener(move |this, _, w, cx| this.jump_to(goal.clone(), w, cx)))
                };
                range.map(row).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&jump.scroll)
        .p_1()
        .h(high);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(tokens::veil())
            .flex()
            .justify_center()
            .items_start()
            .px_3()
            .pt(px(84.))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, w, cx| this.close_jump(w, cx)))
            .child(
                sheet("nhay", px(600.))
                    .relative()
                    .max_w_full()
                    // Dùng chung phím lên, xuống, Enter, Esc với menu tab mới.
                    .key_context("TabMenu")
                    .on_action(cx.listener(|this, _: &Cancel, w, cx| this.close_jump(w, cx)))
                    .on_action(cx.listener(Self::jump_confirm))
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.jump_move(-1, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.jump_move(1, cx)))
                    .child(
                        div()
                            .px_3()
                            .h(px(44.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(tokens::line())
                            .child(glyph(icon::SEARCH, tokens::dim()))
                            .child(div().flex_1().min_w_0().child(jump.input.clone())),
                    )
                    .map(|d| {
                        if empty {
                            d.child(
                                note(if jump.is_waiting() {
                                    t!("Reading the branch list…")
                                } else {
                                    t!("No matches.")
                                })
                                .p_4(),
                            )
                        } else {
                            d.child(list)
                        }
                    }),
            )
    }

    fn jump_sign(&self, goal: &Goal) -> AnyElement {
        let plain = |name| glyph(name, tokens::dim()).into_any_element();
        match goal {
            Goal::Term(id) => match (self.agent_in(*id), self.terms.get(id).and_then(|t| t.agent.as_ref())) {
                (Some(kind), Some(agent)) => {
                    let unseen = self.calling.contains(id);
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(state_mark(agent.state, unseen || agent.state == State::Waiting))
                        .child(agent_mark(kind, 14.))
                        .into_any_element()
                }
                _ => plain(self.layout.extras.get(id).map_or(icon::TERMINAL, |(_, e)| extra_icon(e))),
            },
            Goal::Place(_) => plain(icon::BRANCH),
            Goal::File(_) => plain(icon::NOTE),
            Goal::Do(_) => plain(icon::BOLT),
            Goal::Bot(machine, id) => match self.bots.get(machine).and_then(|k| k.view.bot(*id)) {
                Some(bot) => crate::ui::molecules::bot_face(bot, 16.).into_any_element(),
                None => plain(icon::BOT),
            },
            Goal::Room(..) => plain(icon::PEOPLE),
            Goal::Switch { create, .. } => plain(if *create { icon::PLUS } else { icon::BRANCH }),
        }
    }
}
