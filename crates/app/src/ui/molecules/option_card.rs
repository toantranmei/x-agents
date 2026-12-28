use crate::ui::atoms::{glyph, icon, note, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Dòng lớn cho một việc: hình trong ô vuông, tên, một câu giải thích.
pub fn action_row(
    id: impl Into<ElementId>,
    sign: &'static str,
    name: impl Into<SharedString>,
    about: impl Into<SharedString>,
    lit: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_2p5()
        .flex()
        .items_center()
        .gap_3()
        .rounded(tokens::radius_large())
        .border_1()
        .border_color(if lit { tokens::ring() } else { tokens::soft_line() })
        .bg(tokens::hover())
        .cursor_pointer()
        .hover(|s| s.border_color(tokens::ring()))
        .child(
            div()
                .flex_none()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(tokens::radius())
                .bg(tokens::chosen())
                .child(glyph(sign, tokens::text()).size(px(16.))),
        )
        .child(div().flex_1().min_w_0().child(strong(name)).child(note(about).text_xs()))
}

/// Thẻ để chọn một trong vài thứ, đặt cạnh nhau.
pub fn option_card(
    id: impl Into<ElementId>,
    sign: impl IntoElement,
    name: impl Into<SharedString>,
    about: impl IntoElement,
    chosen: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_w(px(150.))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(tokens::radius_large())
        .border_2()
        .border_color(if chosen { tokens::accent() } else { tokens::line() })
        .bg(tokens::hover())
        .cursor_pointer()
        .when(!chosen, |d| d.hover(|s| s.border_color(tokens::ring())))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(sign)
                .child(strong(name).flex_1())
                .when(chosen, |d| d.child(glyph(icon::CHECK, tokens::accent()))),
        )
        .child(div().text_xs().text_color(tokens::dim()).child(about))
}
