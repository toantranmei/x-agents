use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

pub fn jump_height() -> Pixels {
    px(34.)
}

/// Dòng trong bảng nhảy nhanh: ký hiệu, tên, và một mẩu mờ bên phải cho biết ở đâu hoặc phím nào.
pub fn jump_row(
    id: impl Into<ElementId>,
    sign: impl IntoElement,
    text: impl Into<SharedString>,
    side: impl Into<SharedString>,
    lit: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(jump_height())
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .cursor_pointer()
        .when(lit, |d| d.bg(tokens::chosen()))
        .child(sign)
        .child(div().flex_1().min_w_0().truncate().child(text.into()))
        .child(
            div()
                .flex_none()
                .max_w(px(230.))
                .truncate()
                .text_xs()
                .text_color(tokens::dim())
                .child(side.into()),
        )
}
