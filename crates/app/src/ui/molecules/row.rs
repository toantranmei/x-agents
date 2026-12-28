use crate::ui::atoms::selectable;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Dòng trong menu: ký hiệu, chữ, gợi ý mờ bên phải.
pub fn menu_row(
    id: impl Into<ElementId>,
    sign: impl IntoElement,
    text: impl Into<SharedString>,
    hint: Option<String>,
    lit: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(32.))
        .pl_2()
        .pr_1()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .cursor_pointer()
        .when(lit, |d| d.bg(tokens::chosen()))
        .child(sign)
        .child(div().flex_1().min_w_0().truncate().child(text.into()))
        .children(hint.map(|h| {
            div().flex_none().max_w(px(90.)).truncate().text_xs().text_color(tokens::dim()).child(h)
        }))
}

/// Dòng để chọn một trong nhiều.
pub fn choice_row(id: impl Into<ElementId>, text: impl Into<SharedString>, chosen: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .rounded(tokens::radius())
        .cursor_pointer()
        .map(selectable(chosen))
        .child(text.into())
}
