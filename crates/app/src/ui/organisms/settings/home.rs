//! Máy này cho máy khác nối vào: công tắc, mã ghép, những máy được vào.

use super::{Group, Section, SettingsPage};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use may_nha::control::{self, Deed, State};
use std::time::Instant;

impl Root {
    pub(super) fn home_groups(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<Group> {
        let group = |title, about, words, rows| Group { section: Section::Home, title, about, words, rows };
        let state = page.home.state.clone().unwrap_or_default();
        let mut all = vec![group(
            "Cho máy khác nối vào",
            "Máy đã ghép xem được màn hình, dự án và terminal của máy này, cả khi máy đang khoá hay vừa khởi \
             động lại. Bật thì Windows hỏi quyền một lần và mở tường lửa cho riêng x-agents.",
            "remote từ xa windows dịch vụ service host mã ghép",
            vec![self.home_switch(page, &state, cx)],
        )];
        if state.on {
            all.push(group(
                "Mã ghép máy",
                "Trên máy kia: x-agents › Cài đặt › Điều khiển từ xa, nhập mã này. Mã chỉ dùng một lần.",
                "mã ghép pair code",
                vec![self.home_code(page, &state, cx)],
            ));
            all.push(group(
                "Máy được nối vào",
                "Bỏ máy nào thì máy đó mất quyền ngay, đang nối cũng bị ngắt.",
                "máy ghép peers",
                self.home_guests(&state, cx),
            ));
            let deed = if state.spare { Deed::DropSpare } else { Deed::AddSpare };
            let about = if state.spare {
                "Đã cài. Chỉ bật khi có người điều khiển mà màn hình thật đang tắt."
            } else {
                "Để vẫn thấy hình khi màn hình tắt hay rút dây. Windows sẽ hỏi có tin nhà phát hành không."
            };
            let act = button_if(!page.home.asking, "man-ao", if state.spare { "Gỡ" } else { "Cài" }, None)
                .on_click(cx.listener(move |this, _, _, cx| this.home_do(deed, cx)));
            all.push(group(
                "Khi màn hình tắt",
                "",
                "màn hình ảo virtual display headless",
                vec![setting_line("Màn hình ảo", about, act).into_any_element()],
            ));
        }
        all
    }

    fn home_switch(&self, page: &SettingsPage, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let home = &page.home;
        let (tint, now) = match (state.on, state.view.online, &state.view.guest) {
            _ if home.asking => (tokens::calling(), "Đang chờ bạn trả lời hộp hỏi quyền của Windows…".into()),
            _ if home.state.is_none() => (tokens::dim(), "Đang xem…".into()),
            (false, ..) => (tokens::dim(), "Đang tắt.".into()),
            (true, _, Some(name)) if state.view.driven => {
                (tokens::accent(), format!("{name} đang điều khiển máy này."))
            }
            (true, _, Some(name)) => (tokens::accent(), format!("{name} đang nối.")),
            (true, true, _) => (tokens::good(), "Sẵn sàng nhận kết nối.".into()),
            (true, false, _) => (tokens::calling(), "Đang ra mạng…".into()),
        };
        let switch = |id, name, on: bool, deed| {
            chip(id, name, state.on == on).px_2p5().on_click(cx.listener(move |this, _, _, cx| {
                let already =
                    this.settings.as_ref().and_then(|p| p.home.state.as_ref()).is_none_or(|s| s.on == on);
                if !already {
                    this.home_do(deed, cx);
                }
            }))
        };
        let buttons = segmented().child(switch("nha-bat", "Bật", true, Deed::TurnOn)).child(switch(
            "nha-tat",
            "Tắt",
            false,
            Deed::TurnOff,
        ));
        let trouble = home.error.clone().or_else(|| state.view.error.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(dot(tint))
                    .child(div().flex_1().min_w(px(160.)).child(now))
                    .when(state.old && !home.asking, |d| {
                        d.child(
                            button("nha-moi", "Cập nhật", Some(tokens::accent()))
                                .on_click(cx.listener(|this, _, _, cx| this.home_do(Deed::TurnOn, cx))),
                        )
                    })
                    .child(buttons),
            )
            .when(state.old, |d| d.child(note("Phần này đang chạy bản khác với app.").text_xs()))
            .when(home.state.is_some() && !state.able, |d| {
                d.child(error("Thiếu may-nha.exe nằm cạnh app. Hãy cài lại x-agents.").text_xs())
            })
            .children(trouble.map(|why| error(why).text_xs()))
            .into_any_element()
    }

    fn home_code(&self, page: &SettingsPage, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let renew = button("ma-moi", "Mã mới", None)
            .on_click(cx.listener(|this, _, _, cx| this.home_ask(control::renew, cx)));
        let row = div().flex().flex_wrap().items_center().gap_2();
        let Some((code, until)) = state.view.code.clone() else {
            return row.child(div().flex_1().child(note("Đang tạo mã…"))).child(renew).into_any_element();
        };
        let left = until.saturating_duration_since(Instant::now()).as_secs();
        let label = if page.home.copied { "Đã chép" } else { "Chép mã" };
        let text = code.clone();
        row.child(
            div()
                .flex_1()
                .min_w(px(180.))
                .child(div().font_family(tokens::mono()).text_size(px(24.)).child(code))
                .child(note(format!("Còn {}:{:02}", left / 60, left % 60)).text_xs()),
        )
        .child(
            button("chep-ma", label, Some(tokens::accent()))
                .on_click(cx.listener(move |this, _, _, cx| this.home_copy(text.clone(), cx))),
        )
        .child(renew)
        .into_any_element()
    }

    fn home_guests(&self, state: &State, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if state.view.peers.is_empty() {
            return vec![note("Chưa có máy nào.").into_any_element()];
        }
        let row = |(i, peer): (usize, &x_agents_meet::Peer)| {
            let here = state.view.guest.as_ref() == Some(&peer.name);
            let id = peer.id.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(glyph(icon::SCREEN, tokens::dim()))
                .child(div().flex_1().min_w_0().truncate().child(peer.name.clone()))
                .when(here, |d| d.child(note("đang nối").text_xs()))
                .child(icon_button(format!("bo-khach-{i}"), icon::CLOSE, "Bỏ máy này").on_click(cx.listener(
                    move |this, _, _, cx| {
                        let id = id.clone();
                        this.home_ask(move || control::forget(&id), cx);
                    },
                )))
                .into_any_element()
        };
        state.view.peers.iter().enumerate().map(row).collect()
    }
}
