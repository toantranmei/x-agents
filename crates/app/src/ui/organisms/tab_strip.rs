//! Hàng tab, cũng là nửa phải của thanh trên cùng.

use crate::layout::{Axis, Carried, Edges, Extra, Place, Spot};
use crate::root::carry::slot_in;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{Ghost, machine_tag, signal_card, tab_item};
use crate::ui::organisms::window_frame::{lights, own_frame, window_buttons};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::path::PathBuf;
use x_agents_core::scope::machine_of_path;
use x_agents_core::web::WebTab;
use x_agents_lang::t;

pub(super) fn extra_icon(extra: &Extra) -> &'static str {
    match extra {
        Extra::File { .. } => icon::NOTE,
        Extra::Changes => icon::DIFF,
        Extra::Web | Extra::Page { .. } => icon::GLOBE,
        Extra::Search => icon::SEARCH,
        Extra::History { .. } => icon::CLOCK,
        Extra::Bots | Extra::Bot { .. } => icon::BOT,
        Extra::Room { .. } => icon::PEOPLE,
    }
}

/// Biểu tượng của trang web. Agent đang lái thì con trỏ của nó nằm đè lên, biểu tượng mờ đi mà vẫn nhận ra trang.
pub(super) fn page_sign(page: &WebTab, here: bool) -> AnyElement {
    let tint = if here { tokens::text() } else { tokens::dim() };
    let plain = move || glyph(icon::GLOBE, tint).into_any_element();
    let sign = match page.more.icon.is_empty() {
        true => plain(),
        false => img(PathBuf::from(&page.more.icon))
            .size(px(14.))
            .flex_none()
            .rounded_sm()
            .with_fallback(plain)
            .into_any_element(),
    };
    let driven = page.drive.is_some();
    div()
        .relative()
        .flex_none()
        .child(div().when(page.loading, |d| d.opacity(0.5)).when(driven, |d| d.opacity(0.35)).child(sign))
        .when(driven, |d| {
            let pointer = glyph(icon::ARROW, tokens::accent()).size(px(13.));
            d.child(pointer.absolute().left(px(2.)).top(px(2.)))
        })
        .into_any_element()
}

impl Root {
    /// Khung của thanh trên cùng bên phải, dùng cho cả hàng tab lẫn trang cài đặt.
    pub(crate) fn top_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .h(tokens::bar())
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .bg(tokens::side())
            .border_b_1()
            .border_color(tokens::soft_line())
            .when(!self.side_open(window), |d| d.pl(lights(window)).child(self.sidebar_button(cx)))
    }

    pub(crate) fn render_tabs(&self, group: u64, window: &Window, cx: &mut Context<Self>) -> Div {
        let place = self.layout.current();
        let own = place.and_then(|p| p.group_at(group));
        let split = place.is_some_and(Place::is_split);
        let focused = place.is_none_or(|p| p.focus() == group);
        let edges = place.and_then(|p| p.area().edges(group));
        let edges = edges.unwrap_or(Edges { top: true, left: true, right: true });
        let count = own.map_or(0, |g| g.tabs.len());
        let scroll = {
            let mut strips = self.strips.borrow_mut();
            let strip = strips.entry(group).or_default();
            // Tab đang mở luôn phải nhìn thấy. Chỉ cuộn khi có gì đổi, để bạn tự cuộn đi xem tab khác được.
            if let Some(g) = own {
                let width = strip.scroll.bounds().size.width;
                let now = (self.layout.selected.clone(), g.active, g.tabs.len(), width);
                if strip.shown.replace(now.clone()) != Some(now) {
                    strip.scroll.scroll_to_item(g.active);
                    // Bề rộng mới chỉ biết sau khi xếp xong, nên vẽ thêm một lượt.
                    let this = cx.entity().downgrade();
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            }
            strip.scroll.clone()
        };
        let mark = match self.aimed(cx) {
            Some(Spot::Strip { group: to, at }) if to == group => Some(at),
            _ => None,
        };
        let mut bar =
            div().id("tab").min_w_0().flex().items_center().gap_1().overflow_x_scroll().track_scroll(&scroll);
        for (i, tab) in own.iter().flat_map(|g| g.tabs.iter().enumerate()) {
            let here = own.is_some_and(|g| g.active == i);
            let (focus, terms) = (tab.focus, tab.pane.terms());
            let hover = SharedString::from(format!("tab-{i}"));
            let news = terms.iter().filter_map(|&t| self.attention(t)).max();
            let page = self.page_tab(focus);
            let sign = if let Some(page) = page {
                page_sign(page, here)
            } else if let Some((_, extra)) = self.layout.extras.get(&focus) {
                glyph(extra_icon(extra), if here { tokens::text() } else { tokens::dim() }).into_any_element()
            } else if let Some(kind) = self.agent_in(focus) {
                agent_mark(kind, 13.)
                    .relative()
                    .children(news.map(|n| corner_dot(news_tint(n))))
                    .into_any_element()
            } else if let Some(news) = news {
                dot(news_tint(news)).into_any_element()
            } else {
                let tint = if here { tokens::text() } else { tokens::dim() };
                glyph(icon::TERMINAL, tint).into_any_element()
            };
            let pinned = tab.pinned;
            let (sign_of, hint) = if pinned { (icon::PIN, t!("Unpin")) } else { (icon::CLOSE, t!("Close")) };
            let close = icon_button(format!("dong-tab-{i}"), sign_of, hint)
                .when(!here && !pinned, |d| d.invisible().group_hover(hover.clone(), |s| s.visible()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if pinned {
                        this.layout.pin_tab(group, i);
                        return this.changed(window, cx);
                    }
                    // Tab chia ô: đóng ô đang chọn, không dừng cả loạt cùng lúc.
                    let term = if terms.len() == 1 { terms[0] } else { focus };
                    this.close(term, window, cx);
                }));
            let title = match self.extra_name(focus, cx) {
                Some(name) => tab.name.clone().unwrap_or(name),
                None => self.tab_name(tab),
            };
            let name = match self.renaming.as_ref().filter(|r| r.focus == focus) {
                Some(renaming) => div()
                    .w(px(130.))
                    .key_context("Rename")
                    .on_action(cx.listener(|this, _: &Confirm, w, cx| this.finish_rename(true, w, cx)))
                    .on_action(cx.listener(|this, _: &Cancel, w, cx| this.finish_rename(false, w, cx)))
                    .child(renaming.input.clone())
                    .into_any_element(),
                None => div().min_w_0().truncate().child(title.clone()).into_any_element(),
            };
            let ghost = SharedString::from(title);
            let tint = tab.tint;
            bar = bar.child(
                tab_item(i, sign, name, here, close)
                    // Trang đang phát tiếng: thấy ngay là tab nào, bấm để tắt.
                    .when(page.is_some_and(|p| p.more.audible || p.more.muted), |d| {
                        let muted = page.is_some_and(|p| p.more.muted);
                        let (sign, hint) =
                            if muted { (icon::MUTED, t!("Unmute")) } else { (icon::SOUND, t!("Mute")) };
                        d.child(icon_button(format!("tieng-{i}"), sign, hint).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.mute_page(focus, cx);
                            },
                        )))
                    })
                    .group(hover)
                    .relative()
                    // Nhóm không nhận phím thì tab đang mở của nó mờ đi.
                    .when(here && !focused, |d| d.text_color(tokens::dim()))
                    .children(
                        tint.map(|t| dot(tokens::tint(t)).size(px(6.)).absolute().left(px(2.)).top(px(11.))),
                    )
                    .children((mark == Some(i)).then(|| slot_line().left(px(-3.))))
                    .children((mark == Some(count) && i + 1 == count).then(|| slot_line().right(px(-1.))))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.tab_context(group, i, e.position, window, cx);
                        }),
                    )
                    // Bấm chuột giữa là đóng, như trình duyệt.
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if !pinned {
                                this.close(focus, window, cx);
                            }
                        }),
                    )
                    .on_drag(Carried::Tab(focus), move |_, _, _, cx| cx.new(|_| Ghost(ghost.clone())))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if e.click_count() == 2 {
                            return this.start_rename(focus, window, cx);
                        }
                        if this.renaming.is_none() {
                            this.layout.reveal(focus);
                            this.changed(window, cx);
                        }
                    })),
            );
        }
        let machine = self.layout.selected.as_ref().map(|p| machine_of_path(p));
        let host = machine.filter(|m| *m != 0 && edges.top && edges.left).and_then(|m| self.host(m));
        let many = own.and_then(|g| g.tab()).is_some_and(|t| t.pane.terms().len() > 1);
        let shell = self.strip_shell(edges, window, cx);
        shell
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Carried>, _, cx| {
                let (what, at) = (*e.drag(cx), e.event.position);
                let spot = e.bounds.contains(&at).then(|| {
                    let tabs = (0..count).filter_map(|i| scroll.bounds_for_item(i));
                    let at = slot_in(tabs.map(|b| b + scroll.offset()), at.x);
                    Spot::Strip { group, at }
                });
                this.take_aim(what, spot, |s| matches!(s, Spot::Strip { group: g, .. } if *g == group), cx);
            }))
            // Gõ vào đây là chạy ở máy khác: phải thấy ngay, không phải nhớ.
            .children(host.map(|h| {
                machine_tag(h.client().map(|_| &h.signal))
                    .id("may-nay")
                    .tooltip(signal_card(&h.name, &h.signal))
            }))
            .child(bar)
            .children(self.apart_chips(edges, cx))
            // Nút thêm nằm ngoài phần cuộn, nhiều tab mấy vẫn thấy.
            .when(self.layout.selected.is_some(), |d| {
                d.child(quiet_icon_button("tab-moi", icon::PLUS).on_click(cx.listener(
                    move |this, e: &ClickEvent, window, cx| {
                        // Tab mới vào đúng hàng vừa bấm.
                        if let Some(place) = this.layout.current_mut() {
                            place.set_focus(group);
                        }
                        this.open_tab_menu(e.position(), window, cx);
                    },
                )))
            })
            .map(|d| if edges.top { d.child(self.grip("nam-phai", cx)) } else { d.child(div().flex_1()) })
            .when(many && !split, |d| {
                d.child(
                    icon_button("phong-o", icon::EXPAND, t!("Zoom or unzoom the selected pane"))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_zoom(window, cx))),
                )
            })
            .when(split, |d| {
                d.child(quiet_icon_button("khung", icon::MORE).on_click(cx.listener(
                    move |this, e: &ClickEvent, window, cx| {
                        this.group_menu(group, e.position(), window, cx);
                    },
                )))
            })
            // Hẹp quá thì nhường chỗ cho tab; chia ô vẫn có ở phím tắt và chuột phải.
            .when(!split && self.layout.focused().is_some() && self.room(window) >= 520., |d| {
                d.child(
                    icon_button("chia-phai", icon::SPLIT_RIGHT, t!("Split right"))
                        .on_click(cx.listener(|this, _, window, cx| this.split(Axis::Row, window, cx))),
                )
                .child(
                    icon_button("chia-duoi", icon::SPLIT_DOWN, t!("Split down"))
                        .on_click(cx.listener(|this, _, window, cx| this.split(Axis::Column, window, cx))),
                )
            })
            .when(edges.top && edges.right && !self.tree_docked(window), |d| {
                d.children(self.corner_buttons(window, cx))
            })
    }

    /// Tab của chỗ này đang ở cửa sổ khác: bấm để tới cửa sổ đó.
    fn apart_chips(&self, edges: Edges, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let place = self.layout.selected.as_ref();
        let place = place.filter(|_| self.layout.own.is_none() && edges.top && edges.left);
        let all = place.into_iter().flat_map(|p| self.layout.apart_of(p));
        let chips = all.map(|(id, tabs)| {
            chip(("cua-so-rieng", id as usize), "", false)
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .child(glyph(icon::EXTERNAL, tokens::dim()).size(px(12.)))
                .child(tabs.to_string())
                .tooltip(move |_, cx| cx.new(|_| Hint(t!("{tabs} tabs in their own windows").into())).into())
                .on_click(cx.listener(move |this, _, w, cx| this.show_apart(id, w, cx)))
        });
        chips.collect()
    }

    /// Nền của một hàng tab. Hàng trên cùng còn là thanh tiêu đề của cửa sổ.
    fn strip_shell(&self, edges: Edges, window: &Window, cx: &mut Context<Self>) -> Div {
        if edges.top && edges.left {
            return self.top_bar(window, cx);
        }
        let height = if edges.top { tokens::bar() } else { inner_strip() };
        div()
            .h(height)
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .bg(tokens::side())
            .border_b_1()
            .border_color(tokens::soft_line())
    }

    /// Nút của cả cửa sổ, luôn ở góc trên bên phải.
    fn corner_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        if self.selected_project().is_some_and(|p| p.git) {
            let diff = icon_button("thay-doi", icon::DIFF, t!("Changes and commit"))
                .on_click(cx.listener(|this, _, w, cx| this.show_extra(Extra::Changes, w, cx)));
            all.push(diff.into_any_element());
        }
        if self.layout.selected.is_some() {
            // Cột bên phải không có nút đóng riêng: nút × ở đó nằm ngay dưới nút đóng cửa sổ, dễ bấm nhầm.
            let open = |past| self.side_view().is_some() && self.layout.past == past;
            let tree = toggle_button("cay", icon::TREE, t!("File tree"), open(false))
                .on_click(cx.listener(|this, _, w, cx| this.toggle_tree(w, cx)));
            all.push(tree.into_any_element());
            let past = toggle_button("phien-cu", icon::PAST, t!("Old agent sessions"), open(true))
                .on_click(cx.listener(|this, _, w, cx| this.toggle_column(true, w, cx)));
            all.push(past.into_any_element());
        }
        if own_frame(window) {
            all.push(window_buttons().into_any_element());
        }
        all
    }

    /// Thanh trên cùng của cột cây thư mục, khi cột đó chiếm góc phải của cửa sổ.
    pub(crate) fn tree_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        self.strip_shell(Edges { top: true, left: false, right: true }, window, cx)
            .flex_none()
            .child(self.grip("nam-cay", cx))
            .children(self.corner_buttons(window, cx))
    }
}

/// Hàng tab của nhóm nằm phía trong thì thấp hơn, vì không phải thanh tiêu đề.
pub(crate) fn inner_strip() -> Pixels {
    px(32.)
}

/// Vạch chỉ chỗ tab sẽ rơi vào.
fn slot_line() -> Div {
    div().absolute().top(px(2.)).bottom(px(2.)).w(px(2.)).rounded_full().bg(tokens::accent())
}
