use crate::ui::tokens;
use gpui::{prelude::*, *};

/// Chữ phụ, mờ hơn.
pub fn note(text: impl Into<SharedString>) -> Div {
    div().text_color(tokens::dim()).child(text.into())
}

pub fn error(text: impl Into<SharedString>) -> Div {
    div().text_color(tokens::danger()).child(text.into())
}

pub fn strong(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

/// Tên một nhóm trong cột dự án; thêm nút vào sau nó được.
pub fn section(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .pl_2()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens::dim())
        .child(div().flex_1().child(text.into()))
}
