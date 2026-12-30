//! Các bot ở cột trái.

use crate::root::bots::sign;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{bot_row, fold_mark};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::bots::Bot;
use x_agents_core::fold::fold;
use x_agents_lang::t;

/// Tên của phần này trong danh sách những thứ đang gập.
const KEY: &str = "bot";

impl Root {
    pub(crate) fn render_bots(&self, wanted: &str, cx: &mut Context<Self>) -> Div {
        let out = div().flex_none().flex().flex_col().px_2().pb_1();
        // Hai nút ở đầu thẳng hàng với hai nút của phần Dự án.
        let mut hosts: Vec<_> = self.hosts.iter().filter_map(|h| Some((h, self.bots.get(&h.id)?))).collect();
        hosts.retain(|(h, k)| h.client().is_some() && (h.id == 0 || !k.view.state.bots.is_empty()));
        if hosts.is_empty() || (!wanted.is_empty() && hosts.iter().all(|(_, k)| k.view.state.bots.is_empty()))
        {
            return out;
        }
        let folded = wanted.is_empty() && self.layout.collapsed.contains(KEY);
        let mut needs = 0;
        let mut rows: Vec<AnyElement> = Vec::new();
        // Chỉ có bot ở máy này thì khỏi nói máy nào.
        let many = hosts.iter().any(|(h, k)| h.id != 0 && !k.view.state.bots.is_empty());
        for (host, known) in &hosts {
            let (machine, view) = (host.id, &known.view);
            let mut bots: Vec<&Bot> =
                view.state.bots.iter().filter(|b| fold(&b.name).contains(wanted)).collect();
            bots.sort_by_key(|b| (b.shelf.is_empty(), fold(&b.shelf), b.order));
            if many && !bots.is_empty() {
                rows.push(note(host.name.clone()).px_2().pt_1().text_xs().truncate().into_any_element());
            }
            let mut shelf = "";
            for bot in bots {
                let own = sign(view, &self.terms, bot, machine);
                needs += own.needs;
                // Ngăn chỉ là một dòng tên: đỡ một lần bấm so với thư mục phải mở ra.
                if bot.shelf != shelf {
                    shelf = &bot.shelf;
                    let name = if shelf.is_empty() { t!("Other").to_owned() } else { shelf.to_owned() };
                    rows.push(note(name).px_2().pt_1p5().text_xs().truncate().into_any_element());
                }
                let id = bot.id;
                let here = self.layout.selected.as_ref() == Some(&view.home(bot));
                let state = (own.needs, own.working, own.news, bot.paused || view.state.off);
                rows.push(
                    bot_row(
                        ("bot", (u64::from(machine) << 32) | u64::from(id)),
                        bot,
                        bot.name.clone(),
                        here,
                        state,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open_bot(machine, id, window, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.bot_menu(machine, id, e.position, window, cx);
                        }),
                    )
                    .into_any_element(),
                );
            }
            for room in view.state.rooms.iter().filter(|r| fold(&r.name).contains(wanted)) {
                let id = room.id;
                let busy = room.posts.iter().any(|p| !p.waits.is_empty());
                let shown = self.layout.focused().and_then(|f| self.layout.extras.get(&f));
                let here = shown.is_some_and(|(p, e)| {
                    *e == crate::layout::Extra::Room { room: id } && p.starts_with(&view.root)
                });
                rows.push(
                    div()
                        .id(("nhom", (u64::from(machine) << 32) | u64::from(id)))
                        .h(px(30.))
                        .px_2()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .rounded(tokens::radius())
                        .cursor_pointer()
                        .map(selectable(here))
                        .child(
                            div()
                                .flex_none()
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph(icon::PEOPLE, tokens::dim()).size(px(16.))),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(room.name.clone()))
                        .when(busy, |d| d.child(glyph(icon::RING, tokens::busy())))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.open_room(machine, id, window, cx)),
                        )
                        .into_any_element(),
                );
            }
        }
        let none = rows.is_empty();
        let head = section(t!("Bots"))
            .id("dau-bot")
            .pt_1()
            .pr_2()
            .cursor_pointer()
            .when(!none, |d| d.child(fold_mark(folded)))
            .when(folded && needs > 0, |d| {
                d.child(crate::ui::molecules::pill(needs.to_string(), tokens::calling()))
            })
            .child(icon_button("trang-bot", icon::BELL, t!("Everything that needs you")).on_click(
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_board(this.bots_here(), window, cx);
                }),
            ))
            .child(icon_button("them-bot", icon::PLUS, t!("New bot")).on_click(cx.listener(
                |this, _, window, cx| {
                    cx.stop_propagation();
                    this.new_bot(window, cx);
                },
            )))
            .on_click(cx.listener(move |this, _, window, cx| {
                if none {
                    return this.open_board(this.bots_here(), window, cx);
                }
                if !this.layout.collapsed.remove(KEY) {
                    this.layout.collapsed.insert(KEY.into());
                }
                this.changed(window, cx);
            }));
        out.child(head).when(!folded, |d| {
            d.child(
                div()
                    .id("cac-bot")
                    .max_h(px(330.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows),
            )
        })
    }
}
