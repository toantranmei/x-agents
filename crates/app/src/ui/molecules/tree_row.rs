use crate::ui::atoms::{TextInput, glyph, icon};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Một dòng của cây thư mục. `folder` là đang mở hay đóng; `None` là file.
pub fn tree_row(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    depth: usize,
    folder: Option<bool>,
    faint: bool,
    mark: Option<(&'static str, Hsla)>,
) -> Stateful<Div> {
    let tint = if faint { tokens::dim().opacity(0.6) } else { mark.map_or(tokens::text(), |(_, t)| t) };
    let sign = match folder {
        Some(true) => glyph(icon::DOWN, tokens::dim()).size(px(12.)).into_any_element(),
        Some(false) => glyph(icon::CHEVRON, tokens::dim()).size(px(12.)).into_any_element(),
        None => div().flex_none().size(px(12.)).into_any_element(),
    };
    div()
        .id(id)
        .w_full()
        .h(px(24.))
        .pl(px(6. + 13. * depth as f32))
        .pr_1p5()
        .flex()
        .items_center()
        .gap_1()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(tint)
        .hover(|s| s.bg(tokens::hover()))
        .child(sign)
        .child(div().flex_1().min_w_0().truncate().child(name.into()))
        .children(
            mark.filter(|(letter, _)| !letter.is_empty())
                .map(|(letter, _)| div().flex_none().text_xs().child(letter)),
        )
}

/// Dòng của cây đang gõ tên, cho mục mới hoặc mục đang đổi tên.
pub fn tree_input(input: Entity<TextInput>, depth: usize, folder: bool) -> Div {
    div()
        .w_full()
        .h(px(24.))
        .pl(px(6. + 13. * depth as f32))
        .pr_1p5()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(12.))
        .child(if folder {
            glyph(icon::CHEVRON, tokens::dim()).size(px(12.)).into_any_element()
        } else {
            div().flex_none().size(px(12.)).into_any_element()
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(22.))
                .px_1()
                .flex()
                .items_center()
                .rounded(tokens::radius_small())
                .border_1()
                .border_color(tokens::ring())
                .bg(tokens::field())
                .child(input),
        )
}
