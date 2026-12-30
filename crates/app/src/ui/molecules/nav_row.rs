use crate::ui::atoms::{glyph, selectable};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Một mục trong cột điều hướng.
pub fn nav_row(name: impl Into<SharedString>, sign: &'static str, here: bool, slim: bool) -> Stateful<Div> {
    let name = name.into();
    div()
        .id(name.clone())
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .cursor_pointer()
        .map(selectable(here))
        // Rộng bằng ô chữ của dự án, để mọi hình ở cột trái thẳng một hàng dọc.
        .child(
            div()
                .flex_none()
                .w(px(18.))
                .flex()
                .justify_center()
                .child(glyph(sign, if here { tokens::text() } else { tokens::dim() })),
        )
        .when(slim, |d| d.justify_center())
        .when(!slim, |d| d.child(name))
}
