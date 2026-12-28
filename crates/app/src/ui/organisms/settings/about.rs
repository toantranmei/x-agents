//! Phiên bản đang dùng và việc tự cập nhật.

use super::{Group, Section};
use crate::fresh::{self, State, Updates};
use crate::launcher::ago;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use gpui::{prelude::*, *};
use std::time::SystemTime;

impl Root {
    pub(super) fn about_groups(&self, cx: &mut Context<Self>) -> Vec<Group> {
        let own = cx.global::<Updates>();
        let (released, auto, state, notes) =
            (own.is_released(), own.auto, own.state.clone(), own.notes.clone());
        let group = |title, about, rows| Group {
            section: Section::About,
            title,
            about,
            words: "phiên bản version cập nhật update mới nhất phát hành",
            rows,
        };
        let line = |text: String, end: Option<Stateful<Div>>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w(tokens::px(180.)).child(text))
                .children(end)
                .into_any_element()
        };
        let again = |label| button("tim-ban-moi", label, None).on_click(|_, _, cx| fresh::look(cx));
        let now = match &state {
            _ if !released => line("Bản tự build, không tự cập nhật.".into(), None),
            State::Current(None) => line("Chưa hỏi lần nào.".into(), Some(again("Tìm bản mới"))),
            State::Current(Some(at)) => {
                let at = at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let when = format!("{} trước", ago(at)).replace("vừa xong trước", "vừa xong");
                line(format!("Đang dùng bản mới nhất. Hỏi {when}."), Some(again("Tìm bản mới")))
            }
            State::Looking => line("Đang tìm bản mới…".into(), None),
            State::Loading(version, done, whole) => {
                let mb = |n: &u64| *n as f64 / 1e6;
                line(format!("Đang tải bản {version}: {:.1} / {:.1} MB", mb(done), mb(whole)), None)
            }
            State::Ready(version) => line(
                format!("Bản {version} đã cài xong. Mở lại app là dùng, terminal đang chạy vẫn giữ nguyên."),
                Some(
                    button("mo-lai", "Mở lại app", Some(tokens::accent()))
                        .on_click(|_, _, cx| fresh::restart(cx)),
                ),
            ),
            State::Failed(why) => line(why.clone(), Some(again("Thử lại"))),
        };
        let mut rows = vec![now];
        if !notes.is_empty() {
            let lines = notes.lines().filter(|l| !l.trim().is_empty()).map(|l| note(l.to_owned()).text_xs());
            rows.push(div().flex().flex_col().gap_1().children(lines).into_any_element());
        }
        if released {
            let pick = |id: &'static str, name: &'static str, on: bool| {
                chip(id, name, auto == on).px_2p5().on_click(move |_, _, cx| fresh::set_auto(on, cx))
            };
            let both = segmented().child(pick("tu-dong", "Bật", true)).child(pick("tu-tay", "Tắt", false));
            rows.push(
                setting_line("Tự cập nhật", "Chỉ tải phần đã đổi, và chỉ nhận bản có chữ ký đúng.", both)
                    .into_any_element(),
            );
        }
        let again = button("xem-chao", "Xem lại", None)
            .on_click(cx.listener(|this, _, window, cx| this.open_welcome(window, cx)));
        rows.push(
            setting_line("Màn chào", "Chọn lại agent, màu và cách báo như lần đầu mở app.", again)
                .into_any_element(),
        );
        vec![group(VERSION, "x-agents tự tìm bản mới mỗi 6 tiếng và cài ở phía sau.", rows)]
    }
}

const VERSION: &str = concat!("x-agents ", env!("CARGO_PKG_VERSION"));
