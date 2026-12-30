//! Vùng làm việc: các ô terminal, màn chào khi chưa mở gì, và dòng báo tin.

use crate::fresh::{self, State, Updates};
use crate::layout::{Axis, Carried, Place, Side, Spot, Tree};
use crate::root::carry::{Divider, nearest_side, outer_side};
use crate::root::extras::is_extra;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{
    Ghost, NoGhost, coming_line, drop_mark, find_bar, grab_line, notice_card, pane_grip,
};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::HashMap;
use x_agents_core::proto::TermId;
use x_agents_core::scope::{machine_of_path, machine_of_term};
use x_agents_lang::t;

impl Root {
    /// Các ô trong một khung chia, và vạch kéo giữa chúng. `group` trống là chia giữa các nhóm.
    fn render_split(
        &self,
        tree: &Tree,
        group: Option<u64>,
        path: &[usize],
        leaf: &mut dyn FnMut(u64, &mut Context<Self>) -> AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (axis, items, weights) = match tree {
            Tree::Leaf(id) => return leaf(*id, cx),
            Tree::Split { axis, items, weights } => (*axis, items, weights),
        };
        let even = weights.len() != items.len();
        let total: f32 = if even { items.len() as f32 } else { weights.iter().sum() };
        let row = axis == Axis::Row;
        let mut out = div().size_full().relative().flex().when(!row, |d| d.flex_col());
        let mut lines = Vec::new();
        let mut before = 0.;
        for (i, item) in items.iter().enumerate() {
            let share = if even { 1. } else { weights[i] } / total;
            let mut deeper = path.to_vec();
            deeper.push(i);
            out = out.child(
                div()
                    .flex_none()
                    .overflow_hidden()
                    .map(|d| match axis {
                        Axis::Row => d.h_full().w(relative(share)).when(i > 0, |d| d.border_l_1()),
                        Axis::Column => d.w_full().h(relative(share)).when(i > 0, |d| d.border_t_1()),
                    })
                    .border_color(tokens::line())
                    .child(self.render_split(item, group, &deeper, leaf, cx)),
            );
            before += share;
            if i + 1 < items.len() {
                let id = SharedString::from(format!("vach-{group:?}-{path:?}-{i}"));
                let line = grab_line(id, row)
                    .map(|d| {
                        if row {
                            d.left(relative(before)).ml(px(-4.))
                        } else {
                            d.top(relative(before)).mt(px(-4.))
                        }
                    })
                    .on_drag(Divider { group, path: path.to_vec(), index: i }, |_, _, _, cx| {
                        cx.new(|_| NoGhost)
                    })
                    // Bấm đúp là chia đều lại.
                    .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                        if e.click_count() == 2 {
                            this.layout.even_panes();
                            this.changed(window, cx);
                        }
                    }));
                lines.push(line);
            }
        }
        let own = path.to_vec();
        // Vạch nằm trên mọi ô, không thì nửa vùng nắm bị ô bên phải che mất.
        out.children(lines)
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Divider>, _, cx| {
                let line = e.drag(cx);
                if line.group != group || line.path != own {
                    return;
                }
                let (at, b) = (e.event.position, e.bounds);
                let at =
                    if row { (at.x - b.left()) / b.size.width } else { (at.y - b.top()) / b.size.height };
                let line = Divider { group, path: own.clone(), index: line.index };
                this.drag_line(&line, at, cx);
            }))
            .into_any_element()
    }

    /// Một nhóm: hàng tab, rồi tab đang mở. Kéo tab khác vào mép là tách khung mới.
    fn render_frame(&self, id: u64, strip: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let place = self.layout.current();
        let split = place.is_some_and(Place::is_split);
        let body = match place.and_then(|p| p.group_at(id)?.tab()) {
            Some(tab) if tab.zoomed => self.render_leaf(tab.focus, id, false, split, cx),
            Some(tab) => {
                let many = matches!(tab.pane, Tree::Split { .. });
                let mut leaf = |term, cx: &mut Context<Self>| self.render_leaf(term, id, many, split, cx);
                self.render_split(&tab.pane, Some(id), &[], &mut leaf, cx)
            }
            None => self.render_empty(cx),
        };
        let aimed = match self.aimed(cx) {
            Some(Spot::Edge { group, side }) if group == id => {
                Some(half(drop_mark(Some(t!("New pane"))), Some(side)))
            }
            Some(Spot::Body { group }) if group == id => Some(half(drop_mark(None), None)),
            _ => None,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(strip)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(body)
                    .children(aimed)
                    .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Carried>, _, cx| {
                        let what = *e.drag(cx);
                        // Ô lẻ thì từng ô tự nhận, xem `render_leaf`.
                        if matches!(what, Carried::Pane(_)) {
                            return;
                        }
                        let term = what.term().unwrap_or_default();
                        let home = this.layout.current().and_then(|p| p.find(term)).map(|f| f.0) == Some(id);
                        let at = e.event.position;
                        let spot = e.bounds.contains(&at).then(|| match outer_side(e.bounds, at, home) {
                            Some(side) => Some(Spot::Edge { group: id, side }),
                            None => (!home).then_some(Spot::Body { group: id }),
                        });
                        let here = |s: &Spot| {
                            matches!(s, Spot::Edge { group, .. } | Spot::Body { group } if *group == id)
                        };
                        this.take_aim(what, spot.flatten(), here, cx);
                    })),
            )
            .into_any_element()
    }

    /// Chưa mở gì ở đây.
    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        match self.host(machine).unwrap_or(&self.hosts[0]).link {
            // Nối xong trong chớp mắt: đừng nháy lên thứ sắp đổi.
            Link::Connecting => div().size_full().into_any_element(),
            _ => self.render_starter(cx),
        }
    }

    pub(crate) fn render_work(
        &self,
        mut strips: HashMap<u64, AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.layout.current() {
            Some(place) => {
                let mut group = |id, cx: &mut Context<Self>| self.render_frame(id, strips.remove(&id), cx);
                self.render_split(place.area(), None, &[], &mut group, cx)
            }
            None => self.render_frame(0, strips.remove(&0), cx),
        }
    }

    /// `many`: tab này có nhiều ô. `split`: chỗ này có nhiều nhóm.
    fn render_leaf(
        &self,
        id: TermId,
        group: u64,
        many: bool,
        split: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let here = self.layout.focused() == Some(id);
        let dead = self.terms.get(&id).is_some_and(|t| !t.alive);
        let pane = div()
            .size_full()
            .flex()
            .flex_col()
            // Ô không được chọn mờ đi một chút, đỡ gõ nhầm chỗ.
            .when((many || split) && !here && !is_extra(id), |d| d.opacity(0.72))
            .children(self.extras.get(&id).map(|(v, _)| div().flex_1().min_h_0().child(v.element())))
            .children(self.chats.get(&id).map(|(p, _)| {
                let full = StyleRefinement::default().size_full();
                div().flex_1().min_h_0().child(AnyView::from(p.clone()).cached(full))
            }))
            .children(self.views.get(&id).map(|(v, _)| {
                // Ô khác vẽ lại thì ô này dùng lại hình cũ.
                let full = StyleRefinement::default().size_full();
                div().flex_1().min_h_0().child(AnyView::from(v.clone()).cached(full))
            }))
            .when(!self.is_shown(id) && self.client_on(machine_of_term(id)).is_none(), |d| {
                d.child(self.render_away(machine_of_term(id)))
            })
            .when(dead, |d| d.child(note(t!("Finished. Press Enter to close.")).flex_none().px_2().py_1()));
        let find =
            self.find.as_ref().filter(|f| f.term == id).map(|f| self.render_find(f.input.clone(), id, cx));
        let name = SharedString::from(self.extra_name(id, cx).unwrap_or_else(|| self.term_name(id)));
        let hover = SharedString::from(format!("o-{id}"));
        let grip = many.then(|| {
            pane_grip(SharedString::from(format!("nam-o-{id}")), hover.clone())
                .on_drag(Carried::Pane(id), move |_, _, _, cx| cx.new(|_| Ghost(name.clone())))
        });
        let aimed = match self.aimed(cx) {
            Some(Spot::Beside { term, side }) if term == id => Some(half(drop_mark(None), Some(side))),
            _ => None,
        };
        div()
            .size_full()
            .relative()
            .group(hover)
            .bg(tokens::base())
            .child(pane)
            .children(find)
            .children(grip)
            .children(aimed)
            // Bấm vào ô không phải terminal thì nhóm của nó cũng thành nhóm đang chọn.
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                let place = this.layout.current_mut().filter(|p| p.focus() != group);
                if let Some(place) = place {
                    place.set_focus(group);
                    this.layout.reveal(id);
                    this.changed(window, cx);
                }
            }))
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Carried>, _, cx| {
                let what = *e.drag(cx);
                let Carried::Pane(term) = what else { return };
                let at = e.event.position;
                let over = e.bounds.contains(&at) && term != id;
                let spot = over.then(|| Spot::Beside { term: id, side: nearest_side(e.bounds, at) });
                let here = |s: &Spot| matches!(s, Spot::Beside { term, .. } if *term == id);
                this.take_aim(what, spot, here, cx);
            }))
            .into_any_element()
    }

    fn is_shown(&self, id: TermId) -> bool {
        self.views.contains_key(&id) || self.chats.contains_key(&id) || is_extra(id)
    }

    /// Ô của một máy chưa nối được: terminal vẫn chạy bên đó, chỉ là chưa thấy.
    fn render_away(&self, machine: u16) -> Div {
        let Some(host) = self.host(machine).filter(|h| h.id != 0) else { return div() };
        // Mất kết nối thì đã có thẻ ở phía trên nói và có nút, ở đây chỉ cần yên tâm là không mất gì.
        let text = match &host.link {
            Link::Lost(_) => {
                t!("The terminal is still running over there. It comes back as it was once reconnected.")
                    .into()
            }
            _ => t!("Connecting to {}…", host.name),
        };
        div().size_full().flex().items_center().justify_center().child(note(text).text_xs())
    }

    fn render_find(&self, input: Entity<TextInput>, id: TermId, cx: &mut Context<Self>) -> Div {
        let empty = input.read(cx).text().is_empty();
        let failed = self.views.get(&id).is_some_and(|(v, _)| v.read(cx).find_failed());
        let count = if failed && !empty { t!("not found") } else { "" };
        find_bar(input, count)
            .key_context("Find")
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.close_find(window, cx)))
            .child(
                quiet_icon_button("tim-len", icon::UP)
                    .on_click(cx.listener(|this, _, _, cx| this.find_step(true, cx))),
            )
            .child(
                quiet_icon_button("tim-duoi", icon::DOWN)
                    .on_click(cx.listener(|this, _, _, cx| this.find_step(false, cx))),
            )
            .child(
                quiet_icon_button("tim-dong", icon::CLOSE)
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }

    /// Bản mới đã nằm sẵn trên máy: mời mở lại, ở góc dưới bên phải để không che chỗ đang làm.
    pub(crate) fn render_fresh(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let updates = cx.global::<Updates>();
        let State::Ready(version) = &updates.state else { return None };
        if updates.put_off.as_ref() == Some(version) {
            return None;
        }
        let page = fresh::page(version);
        Some(
            div()
                .id("ban-moi-day")
                .w(px(300.))
                .p_3()
                .flex()
                .flex_col()
                .gap_3()
                .map(floating)
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(logo(px(36.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(strong(t!("Version {version} is ready")))
                                .child(note(t!("Running terminals are kept")).text_xs()),
                        )
                        .child(
                            quiet_icon_button("de-sau-ban-moi", icon::CLOSE)
                                .on_click(|_, _, cx| fresh::put_off(cx)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button("co-gi-moi", t!("What's new"), None)
                                .on_click(move |_, _, cx| cx.open_url(&page)),
                        )
                        .child(
                            button("cap-nhat-ngay", t!("Restart to update"), Some(tokens::accent()))
                                .flex_1()
                                .on_click(|_, _, cx| fresh::restart(cx)),
                        ),
                ),
        )
    }

    pub(crate) fn render_notice(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if let Link::Lost(why) = &self.hosts[0].link {
            return Some(notice_card(why.clone()));
        }
        if let Some(notice) = &self.notice {
            let close =
                icon_button("dong-tin", icon::CLOSE, t!("Close")).on_click(cx.listener(|this, _, _, cx| {
                    this.notice = None;
                    cx.notify();
                }));
            return Some(
                notice_card(notice.text.clone())
                    .children(notice.far.map(|far| coming_line(Some(far)).w(px(130.)).flex_none()))
                    .child(close)
                    .on_hover(cx.listener(|this, over: &bool, _, _| {
                        if let Some(notice) = &mut this.notice {
                            notice.held = *over;
                        }
                    })),
            );
        }
        let wants = |h: &&Host| (h.stale || h.outdated) && !h.later && h.client().is_some();
        self.hosts.iter().find(wants).map(|host| {
            let machine = host.id;
            if host.outdated {
                return notice_card(t!(
                    "{} runs an older version of X Agents, so new features and fixes do not \
                 work there yet.",
                    host.name
                ))
                .child(
                    button("cap-nhat-kia", t!("Update it"), None).flex_none().on_click(
                        cx.listener(move |this, _, window, cx| this.update_there(machine, window, cx)),
                    ),
                )
                .child(icon_button("de-sau", icon::CLOSE, t!("Later")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(host) = this.host_mut(machine) {
                            host.later = true;
                        }
                        cx.notify();
                    }),
                ));
            }
            let on = if machine == 0 { String::new() } else { t!(" on {}", host.name) };
            notice_card(t!("The background process{on} is still the old version, so the update is not \
             fully in effect."))
            .child(
                button("lam-moi", t!("Restart"), None).flex_none().on_click(
                    cx.listener(move |this, _, window, cx| this.restart_daemon(machine, window, cx)),
                ),
            )
            .child(icon_button("de-sau", icon::CLOSE, t!("Later")).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(host) = this.host_mut(machine) {
                        host.later = true;
                    }
                    cx.notify();
                },
            )))
        })
    }
}

/// Đặt vào nửa `side` của khung chứa, hoặc phủ hết.
fn half(mark: Div, side: Option<Side>) -> Div {
    let half = relative(0.5);
    match side {
        None => mark.inset_0(),
        Some(Side::Left) => mark.top_0().left_0().h_full().w(half),
        Some(Side::Right) => mark.top_0().right_0().h_full().w(half),
        Some(Side::Up) => mark.top_0().left_0().w_full().h(half),
        Some(Side::Down) => mark.bottom_0().left_0().w_full().h(half),
    }
}
