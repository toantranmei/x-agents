//! Con số và phần chia, dùng trong các bảng kể về cuộc chat.

use crate::ui::atoms::{note, strong};
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};

/// Một con số to và tên của nó ở dưới.
pub fn stat(value: impl IntoElement, name: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .min_w(px(110.))
        .px_3()
        .py_2()
        .rounded(tokens::radius())
        .bg(tokens::hover())
        .child(div().text_size(text_px(16.)).font_weight(FontWeight::SEMIBOLD).child(value))
        .child(note(name.into()).text_xs())
}

/// Nhiều phần nối nhau trên một thanh; phần còn lại là chỗ trống. `mark`: vạch đứng ở chỗ đáng để ý.
pub fn stacked_bar(parts: impl IntoIterator<Item = (f32, Hsla)>, mark: Option<f32>) -> Div {
    let parts = parts.into_iter().filter(|p| p.0 > 0.);
    // Phần nhỏ tới đâu cũng còn thấy được một vạch.
    let parts = parts.map(|(part, tint)| div().h_full().min_w(px(2.)).w(relative(part)).bg(tint));
    let mark = mark.map(|at| {
        div()
            .absolute()
            .top(px(-3.))
            .bottom(px(-3.))
            .left(relative(at.clamp(0., 0.995)))
            .w(px(2.))
            .rounded_full()
            .bg(tokens::text())
    });
    div()
        .relative()
        .w_full()
        .h(px(12.))
        .child(
            div()
                .size_full()
                .flex()
                .gap(px(1.))
                .overflow_hidden()
                .rounded(tokens::radius_small())
                .bg(tokens::field_line())
                .children(parts),
        )
        .children(mark)
}

/// Dòng chú giải: ô màu, tên, con số, phần trăm.
pub fn share_row(tint: Hsla, name: impl Into<SharedString>, value: String, part: f32) -> Div {
    let whole = part * 100.;
    let part = if whole > 0. && whole < 0.1 { "<0.1%".to_owned() } else { format!("{whole:.1}%") };
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(div().flex_none().size(px(9.)).rounded(px(2.)).bg(tint))
        .child(div().flex_1().min_w_0().truncate().child(name.into()))
        .child(div().flex_none().child(value))
        .child(note(part).flex_none().w(px(44.)).flex().justify_end())
}

/// Tên bên trái, giá trị bên phải.
pub fn fact_row(name: &'static str, value: impl IntoElement) -> Div {
    div()
        .min_h(px(24.))
        .flex()
        .items_center()
        .gap_3()
        .text_xs()
        .child(note(name).flex_none().w(px(120.)))
        .child(div().flex_1().min_w_0().child(value))
}

/// Tên một nhóm trong bảng.
pub fn group_name(name: impl Into<SharedString>) -> Div {
    strong(name).text_xs().text_color(tokens::dim())
}
