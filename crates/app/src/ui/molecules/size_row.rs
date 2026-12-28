use crate::ui::atoms::note;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Thanh ngang cho biết đã dùng bao nhiêu phần.
pub fn usage_bar(part: f32, tint: Hsla, thick: f32) -> Div {
    let part = if part.is_finite() { part.clamp(0., 1.) } else { 0. };
    div()
        .w_full()
        .h(px(thick))
        .rounded_full()
        .bg(tokens::hover())
        .overflow_hidden()
        .child(div().h_full().w(relative(part)).rounded_full().bg(tint))
}

/// Một thứ chiếm chỗ: dấu bên trái, tên và lời giải thích, thanh tỉ lệ, rồi con số.
pub fn size_row(
    id: impl Into<ElementId>,
    sign: impl IntoElement,
    name: impl Into<SharedString>,
    about: impl IntoElement,
    share: Option<f32>,
    size: String,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(sign)
        .child(div().flex_1().min_w_0().child(div().truncate().child(name.into())).child(about))
        .children(share.map(|s| div().flex_none().w(px(110.)).child(usage_bar(s, tokens::accent(), 6.))))
        .child(note(size).flex_none().w(px(64.)).text_xs().flex().justify_end())
}
