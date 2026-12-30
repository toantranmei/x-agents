use super::signal::tint as signal_tint;
use crate::signal::{Signal, ms};
use crate::ui::atoms::{badge, glyph, icon, selectable, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Tên dự án với huy hiệu; các nút thêm vào sau.
pub fn project_header(id: impl Into<ElementId>, name: &str) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(tokens::radius())
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(28.))
        .child(badge(name))
        .child(strong(name.to_owned()).flex_1().min_w_0().truncate())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Plain,
    /// Bên trong có dòng đang chọn, nên thẻ chỉ sáng nhẹ.
    Around,
    Chosen,
}

/// Thẻ một worktree: tên, phần cuối dòng, và dòng nhỏ cho biết bên trong đang mở gì.
pub fn place_card(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    look: Look,
    missing: bool,
    trailing: impl IntoElement,
    sign: &'static str,
    inside: &[String],
) -> Stateful<Div> {
    let more = inside.len().saturating_sub(3);
    let first = inside.iter().take(3).cloned().collect::<Vec<_>>().join(" · ");
    div()
        .id(id)
        .w_full()
        .pl_3()
        .pr_2()
        .py_1p5()
        .rounded(tokens::radius())
        .cursor_pointer()
        .map(|d| match look {
            Look::Around => d.bg(tokens::around()),
            look => selectable(look == Look::Chosen)(d),
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(20.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(missing, |d| d.text_color(tokens::dim()).line_through())
                        .child(name.into()),
                )
                .child(trailing),
        )
        .when(!inside.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(tokens::dim())
                    .child(glyph(sign, tokens::dim()).size(px(12.)))
                    .child(div().min_w_0().truncate().child(first))
                    .when(more > 0, |d| d.child(div().flex_none().child(format!("+{more}")))),
            )
        })
}

/// Tên một máy, đứng đầu vùng các dự án của nó. Thêm nút vào sau được.
pub fn machine_header(
    id: impl Into<ElementId>,
    sign: &'static str,
    name: &str,
    about: impl IntoElement,
    lit: bool,
    folded: bool,
) -> Stateful<Div> {
    let tint = if lit { tokens::text() } else { tokens::dim() };
    div()
        .id(id)
        .flex_none()
        .h(px(30.))
        .mt_1()
        .pl_2()
        .pr_1()
        .rounded(tokens::radius())
        .hover(|s| s.bg(tokens::hover()))
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .text_color(tint)
        // Rộng bằng ô chữ của dự án, để hình và tên thẳng cột với các dòng bên dưới.
        .child(div().flex_none().w(px(18.)).flex().justify_center().child(glyph(sign, tint)))
        .child(strong(name.to_owned()).min_w_0().truncate())
        .child(div().flex_1().min_w(px(58.)).overflow_hidden().flex().items_center().text_xs().child(about))
        .child(
            glyph(icon::CHEVRON, tokens::dim())
                .size(px(12.))
                .when(!folded, |s| s.with_transformation(Transformation::rotate(percentage(0.25)))),
        )
}

/// Nhãn nhỏ cho biết đang làm việc trên máy khác: hình máy và độ trễ, màu theo độ tốt của đường nối.
/// Tên máy đã có ở cột bên và khi rê chuột, viết lại ở đây chỉ chật chỗ của tab.
pub fn machine_tag(signal: Option<&Signal>) -> Div {
    let tint = signal.map_or_else(tokens::danger, |s| signal_tint(s.bars()));
    div()
        .flex_none()
        .h(px(22.))
        .px_1p5()
        .rounded(tokens::radius_small())
        .bg(tint.opacity(0.14))
        .text_xs()
        .text_color(tint)
        .flex()
        .items_center()
        .gap_1()
        .child(glyph(icon::SCREEN, tint).size(px(13.)))
        .children(signal.and_then(Signal::usual).map(ms))
}
