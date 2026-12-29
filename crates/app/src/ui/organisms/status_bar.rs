//! Thanh dưới cùng: đang nối với máy nào, ở nhánh nào, thư mục nào.

use crate::fresh::{self, State, Updates};
use crate::root::clean::bytes;
use crate::root::disk::Tab;
use crate::root::quota::span;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{quota, signal_card, signal_mark, status_item};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::scope::{machine_of_path, plain};
use x_agents_lang::t;

impl Root {
    pub(crate) fn render_status(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let place = self.layout.selected.as_ref();
        let host = self.host(place.map_or(0, |p| machine_of_path(p))).unwrap_or(&self.hosts[0]);
        let tree = self.projects.iter().flat_map(|p| &p.worktrees).find(|w| Some(&w.path) == place);
        div()
            .flex_none()
            .w_full()
            .h(tokens::status())
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_4()
            .text_xs()
            .text_color(tokens::dim())
            .child(host_state(host))
            .children(tree.map(|w| {
                status_item(icon::BRANCH, branch_name(w))
                    .id("nhanh")
                    .min_w_0()
                    .max_w(px(260.))
                    .cursor_pointer()
                    .hover(|s| s.text_color(tokens::text()))
                    .tooltip(|_, cx| cx.new(|_| Hint(t!("Switch branch").into())).into())
                    .on_click(cx.listener(|this, _, w, cx| this.open_branches(w, cx)))
            }))
            .children(
                place
                    .filter(|_| self.room(window) >= 600.)
                    .map(|p| status_item(icon::FOLDER, plain(p).display().to_string())),
            )
            .child(div().flex_1())
            .children(self.quotas(host.id).into_iter().map(|(kind, account)| {
                let (machine, time) = (host.id, x_agents_core::status::now());
                let mut spans: Vec<_> = account.windows.iter().map(|w| span(w, time)).collect();
                // Chật chỗ thì giữ khung sắp hết hơn.
                if self.room(window) < 620. {
                    spans.sort_by(|a, b| b.used.total_cmp(&a.used));
                    spans.truncate(1);
                }
                quota(kind, &spans, self.quota_panel.is_some(), t!("Usage so far, click for details"))
                    .on_click(cx.listener(move |this, _, w, cx| this.toggle_quota(machine, w, cx)))
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_1()
                    .child(self.load_button(host.id, cx))
                    .children(self.port_button(host.id, cx)),
            )
            .children(self.low_volume(host.id).map(|v| {
                chip("o-day", t!("Only {} left on disk", bytes(v.free)), true)
                    .flex_none()
                    .text_color(tokens::calling())
                    .on_click(cx.listener(|this, _, w, cx| this.open_clean(Tab::Junk, w, cx)))
            }))
            .children(fresh_chip(cx.global::<Updates>()))
            .child(
                icon_button("cai-dat", icon::GEAR, t!("Settings"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
    }
}

/// Đã cài xong và chờ mở lại, mà người dùng đã đóng thẻ mời.
fn fresh_chip(updates: &Updates) -> Option<impl IntoElement> {
    let State::Ready(version) = &updates.state else { return None };
    updates.put_off.as_ref().filter(|v| *v == version)?;
    let hint = t!("Running terminals are kept");
    Some(
        chip("ban-moi", t!("Reopen to use version {version}"), true)
            .flex_none()
            .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
            .on_click(|_, _, cx| fresh::restart(cx)),
    )
}

/// Đang nối tới máy đó thế nào.
fn host_state(host: &Host) -> Stateful<Div> {
    let line = |tint: Hsla, text: String| {
        div().flex().items_center().gap_1p5().child(dot(tint).size(px(6.))).child(text)
    };
    let (body, about) = match &host.link {
        Link::Ready(_) if host.id == 0 => (line(tokens::good(), host.name.clone()), None),
        Link::Ready(_) => {
            let body = div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(host.name.clone())
                .child(signal_mark(Some(&host.signal)));
            return div().id("may").flex_none().child(body).tooltip(signal_card(&host.name, &host.signal));
        }
        Link::Connecting => (line(tokens::dim(), t!("{} · connecting", host.name)), None),
        Link::Lost(why) => (line(tokens::danger(), t!("{} · connection lost", host.name)), Some(why.clone())),
    };
    div()
        .id("may")
        .flex_none()
        .child(body)
        .when_some(about, |d, about| d.tooltip(move |_, cx| cx.new(|_| Hint(about.clone().into())).into()))
}
