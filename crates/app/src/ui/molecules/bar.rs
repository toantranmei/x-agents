use crate::ui::atoms::{floating, glyph};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Thẻ báo tin, nổi ở góc trên bên phải vùng làm việc: chỗ gõ nằm ở dưới nên không bị che.
pub fn notice_card(text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id("bao-tin")
        .occlude()
        .max_w(px(380.))
        .pl_3()
        .pr_1p5()
        .py_1p5()
        .flex()
        .items_center()
        .gap_2()
        .map(floating)
        .child(div().flex_1().min_w_0().py_0p5().child(text.into()))
}

/// Một mẩu trong thanh trạng thái: biểu tượng nhỏ và chữ.
pub fn status_item(name: &'static str, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .child(glyph(name, tokens::dim()).size(px(12.)))
        .child(div().min_w_0().truncate().child(text.into()))
}
