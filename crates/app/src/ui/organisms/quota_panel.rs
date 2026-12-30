//! Bảng hạn mức mở từ thanh dưới.

use crate::launcher::since;
use crate::root::quota::{QuotaPanel, span};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::quota_line;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::status::now;
use x_agents_core::usage::Account;
use x_agents_lang::t;

impl Root {
    pub(crate) fn render_quota(&self, panel: &QuotaPanel, window: &Window, cx: &mut Context<Self>) -> Div {
        let room = window.viewport_size();
        let machine = panel.machine;
        // Tài khoản của ô đang chọn đứng đầu.
        let focused = self.layout.focused().and_then(|id| self.terms.get(&id)?.agent.as_ref());
        let using = |a: &Account| focused.is_some_and(|f| f.kind == a.kind && f.home == a.home);
        let mut all: Vec<&Account> = self.usage.get(&machine).into_iter().flatten().collect();
        all.sort_by_key(|a| !using(a));
        let cards =
            all.iter().enumerate().map(|(i, account)| self.quota_card(i, account, using(account), panel, cx));
        let mut cards: Vec<_> = cards.collect();
        // Tài khoản chưa có số vẫn phải có mặt, kèm lý do.
        for (kind, home) in self.quota_accounts(machine) {
            if all.iter().any(|a| a.kind == kind.name() && a.home == home) {
                continue;
            }
            let why = panel.notes.get(&(kind.name().to_owned(), home.clone())).cloned();
            let why = why.unwrap_or_else(|| {
                if panel.busy > 0 { t!("asking…").into() } else { t!("No figures yet").into() }
            });
            let blank = Account { kind: kind.name().into(), home, windows: Vec::new(), at: 0, refills: None };
            let here = using(&blank);
            let first = cards.is_empty();
            let card = div()
                .flex_none()
                .p_3()
                .when(!first, |d| d.border_t_1().border_color(tokens::soft_line()))
                .child(self.quota_head(&blank, machine, here, None))
                .child(note(why).text_xs());
            // Đang dùng mà chưa có số thì càng phải thấy ngay.
            if here { cards.insert(0, card) } else { cards.push(card) }
        }
        let away = |this: &mut Root, _: &MouseDownEvent, w: &mut Window, cx: &mut Context<Root>| {
            this.close_quota(w, cx)
        };
        div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(away)).child(
            sheet("bang-han-muc", px(400.).min(room.width - px(16.)))
                .right(px(8.))
                .bottom(tokens::status() + px(6.))
                .max_h(px(620.).min(room.height - tokens::status() - px(24.)))
                .flex()
                .flex_col()
                .key_context("ContextMenu")
                .track_focus(&panel.focus)
                .on_action(cx.listener(|this, _: &Cancel, w, cx| this.close_quota(w, cx)))
                .child(
                    div()
                        .flex_none()
                        .h(px(40.))
                        .pl_3()
                        .pr_1p5()
                        .flex()
                        .items_center()
                        .border_b_1()
                        .border_color(tokens::soft_line())
                        .child(strong(t!("Usage limits")).flex_1())
                        .when(panel.busy > 0, |d| d.child(note(t!("asking…")).text_xs().pr_1()))
                        .child(icon_button("hoi-han-muc", icon::RELOAD, t!("Ask again")).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.ask_usage(machine, w, cx);
                                this.ask_quotas(machine, true, w, cx);
                            }),
                        )),
                )
                .child(
                    div()
                        .id("ds-han-muc")
                        .track_scroll(&panel.scroll)
                        .overflow_y_scroll()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .children(cards),
                ),
        )
    }

    fn quota_head(&self, account: &Account, machine: u16, here: bool, old: Option<String>) -> Div {
        let kind = x_agents_core::agents::KINDS.into_iter().find(|k| k.name() == account.kind);
        div()
            .flex()
            .items_center()
            .gap_2()
            .children(kind.map(|k| agent_mark(k, 14.)))
            .child(strong(self.account_name(machine, account)).min_w_0().truncate())
            .when(here, |d| {
                let tag = div().px_1p5().rounded(tokens::radius_small()).bg(tokens::chosen()).text_xs();
                d.child(tag.child(t!("in use")))
            })
            .child(div().flex_1())
            .children(old.map(|old| note(old).text_xs()))
    }

    fn quota_card(
        &self,
        i: usize,
        account: &Account,
        here: bool,
        panel: &QuotaPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let time = now();
        let spans: Vec<_> = account.windows.iter().map(|w| span(w, time)).collect();
        let low = spans.iter().any(|s| s.used >= 0.9);
        let armed = panel.arming.as_ref().is_some_and(|(k, h)| *k == account.kind && *h == account.home);
        let old = t!("figures from {}", since(account.at));
        let head = self.quota_head(account, panel.machine, here, Some(old));
        div()
            .flex_none()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .when(i > 0, |d| d.border_t_1().border_color(tokens::soft_line()))
            .child(head)
            .children(spans.iter().map(quota_line))
            .children(self.refill_row(i, account, low, armed, cx))
    }

    /// Lượt nạp lại: Codex cho biết còn mấy lượt; Claude thì chỉ chính nó biết, nên mở lệnh của nó.
    fn refill_row(
        &self,
        i: usize,
        account: &Account,
        low: bool,
        armed: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let claude = account.kind == "claude";
        let text = match &account.refills {
            Some(r) if r.count > 0 => {
                let until = r.until.map(|t| t!(", use within {}", crate::root::side::until(t)));
                t!("{} limit resets available{}", r.count, until.unwrap_or_default())
            }
            Some(_) => return Some(div().child(note(t!("No limit resets available")).text_xs())),
            None if claude => t!("Claude keeps any limit resets itself").into(),
            None => return None,
        };
        let label = match (armed, claude) {
            (true, _) => t!("Press again to use it"),
            (_, true) => t!("Reset…"),
            _ => t!("Use 1 reset…"),
        };
        let own = account.clone();
        let main = (armed || low).then(tokens::accent);
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(div().flex_1().min_w_0().text_color(tokens::dim()).child(text))
                .child(
                    button(("nap-lai", i), label, main)
                        .h(px(26.))
                        .flex_none()
                        .on_click(cx.listener(move |this, _, w, cx| this.refill(&own, w, cx))),
                ),
        )
    }
}
