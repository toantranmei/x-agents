use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Một tab: ký hiệu, tên, nút đóng.
pub fn tab_item(
    index: usize,
    sign: impl IntoElement,
    name: impl IntoElement,
    chosen: bool,
    close: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(("tab", index))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .max_w(px(220.))
        .h(px(28.))
        .pl_2p5()
        .pr_1()
        .rounded(tokens::radius())
        .text_xs()
        .cursor_pointer()
        .map(|d| {
            if chosen {
                d.bg(tokens::chosen())
            } else {
                d.text_color(tokens::dim()).hover(|s| s.bg(tokens::hover()))
            }
        })
        .child(sign)
        .child(name)
        .child(close)
}
