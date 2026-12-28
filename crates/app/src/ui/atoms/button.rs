use super::icon::glyph;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

/// Nút có chữ. `main` là màu nền khi đây là hành động chính.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, main: Option<Hsla>) -> Stateful<Div> {
    frame(id, main).child(label.into())
}

fn frame(id: impl Into<ElementId>, main: Option<Hsla>) -> Stateful<Div> {
    div()
        .id(id)
        .h(tokens::field_height())
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::radius())
        .cursor_pointer()
        .border_1()
        .map(|d| match main {
            Some(tint) => d.bg(tint).border_color(tint).text_color(tokens::side()).hover(|s| s.opacity(0.88)),
            None => d.border_color(tokens::field_line()).hover(|s| s.bg(tokens::hover())),
        })
}

/// Như `button`, nhưng lúc không dùng được thì hiện trung tính: chữ vẫn đọc được, rê chuột không sáng lên.
pub fn button_if(
    on: bool,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    main: Option<Hsla>,
) -> Stateful<Div> {
    if on {
        return button(id, label, main);
    }
    div()
        .id(id)
        .h(tokens::field_height())
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::radius())
        .cursor_default()
        .bg(tokens::hover())
        .text_color(tokens::ring())
        .child(label.into())
}

/// Ô đánh dấu. Màu trung tính: nhiều ô được chọn sẵn thì không nên là thứ nổi nhất màn hình.
pub fn check_box(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(15.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .border_1()
        .map(|d| {
            if on {
                d.bg(tokens::ring())
                    .border_color(tokens::ring())
                    .child(glyph(super::icon::CHECK, tokens::base()).size(px(13.)))
            } else {
                d.border_color(tokens::ring())
            }
        })
}

/// Nút chỉ có biểu tượng, rê chuột hiện chú thích.
pub fn icon_button(
    id: impl Into<SharedString>,
    name: &'static str,
    hint: impl Into<SharedString>,
) -> Stateful<Div> {
    let hint = hint.into();
    quiet_icon_button(id, name).tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into())
}

/// Nút mở và đóng một phần của màn hình: sáng lên khi phần đó đang mở, bấm lần nữa là đóng.
pub fn toggle_button(
    id: impl Into<SharedString>,
    name: &'static str,
    what: &'static str,
    open: bool,
) -> Stateful<Div> {
    let hint = if open { t!("Close {}", lower_first(what)) } else { what.into() };
    icon_button(id, name, hint).when(open, |d| d.bg(tokens::chosen()))
}

fn lower_first(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or_else(String::new, |c| c.to_lowercase().chain(all).collect())
}

/// Nút không có chú thích, cho những nút bấm vào là hiện bảng: chú thích sẽ che mất bảng.
pub fn quiet_icon_button(id: impl Into<SharedString>, name: &'static str) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .hover(|s| s.bg(tokens::hover()))
        .child(glyph(name, tokens::dim()))
}

/// Lựa chọn nhỏ đứng cạnh nhau, sáng lên khi đang chọn.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, chosen: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px_1p5()
        .py_0p5()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .map(|d| {
            if chosen {
                d.bg(tokens::chosen())
            } else {
                d.text_color(tokens::dim()).hover(|s| s.bg(tokens::hover()))
            }
        })
        .child(label.into())
}

pub struct Hint(pub SharedString);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(420.))
            .px_2()
            .py_1()
            .rounded(tokens::radius_small())
            .bg(tokens::panel())
            .border_1()
            .border_color(tokens::line())
            .text_size(px(13.))
            .text_color(tokens::text())
            .child(self.0.clone())
    }
}

/// Ô màu để chọn. Không có màu thì là ô "bỏ màu".
pub fn swatch(id: impl Into<ElementId>, tint: Option<Hsla>, chosen: bool) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .border_2()
        .border_color(if chosen { tokens::text() } else { transparent_black() })
        .hover(|s| s.bg(tokens::chosen()))
        .child(match tint {
            Some(tint) => div().size(px(12.)).rounded_full().bg(tint).into_any_element(),
            None => glyph(super::icon::CLOSE, tokens::dim()).size(px(11.)).into_any_element(),
        })
}
