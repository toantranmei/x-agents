use crate::ui::atoms::{card, note, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Một nhóm cài đặt: tên, lời giải thích, rồi khối chứa các dòng.
pub fn setting_group(
    title: Option<&'static str>,
    about: &'static str,
    rows: impl IntoIterator<Item = AnyElement>,
) -> Div {
    let rows = rows.into_iter().enumerate().map(|(i, row)| {
        div().px_3().py_2p5().when(i > 0, |d| d.border_t_1().border_color(tokens::soft_line())).child(row)
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when(title.is_some() || !about.is_empty(), |d| {
            let about = (!about.is_empty()).then(|| note(about).text_xs());
            d.child(div().px_1().children(title.map(strong)).children(about))
        })
        .child(card().children(rows))
}

/// Tên bên trái, ô chỉnh bên phải.
pub fn setting_row(sign: impl IntoElement, name: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(sign)
        .child(div().w(px(90.)).flex_none().child(name.into()))
        .child(div().flex_1().min_w_0().child(control))
}

/// Khung cho các lựa chọn loại trừ nhau, đặt `chip` bên trong.
pub fn segmented() -> Div {
    div()
        .flex()
        .flex_wrap()
        .max_w_full()
        .gap(px(2.))
        .p(px(2.))
        .rounded(tokens::radius())
        .bg(tokens::hover())
        .border_1()
        .border_color(tokens::soft_line())
}

/// Hai ô nhập cạnh nhau: tên ngắn bên trái, nội dung bên phải.
pub fn pair_row(name: impl IntoElement, value: impl IntoElement, end: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(relative(0.35)).max_w(px(190.)).flex_none().child(name))
        .child(div().flex_1().min_w_0().child(value))
        .child(end)
}

/// Tên và lời giải thích bên trái, lựa chọn bên phải; hẹp quá thì xuống hàng.
pub fn setting_line(name: &'static str, about: impl Into<SharedString>, control: impl IntoElement) -> Div {
    let about = about.into();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_2()
        .child(
            div()
                .flex_1()
                .min_w(px(190.))
                .child(name)
                .when(!about.is_empty(), |d| d.child(note(about).text_xs())),
        )
        .child(div().max_w_full().child(control))
}

/// Tên nhỏ nằm trên phần chọn, cho bảng hẹp.
pub fn titled(name: &'static str, control: impl IntoElement) -> Div {
    div().flex().flex_col().gap_1().child(note(name).text_xs()).child(control)
}
