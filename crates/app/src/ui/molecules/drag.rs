use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Bóng theo con trỏ khi đang kéo tab hoặc dự án.
pub struct Ghost(pub SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded(tokens::radius())
            .bg(tokens::raised())
            .border_1()
            .border_color(tokens::ring())
            .text_size(px(13.))
            .text_color(tokens::text())
            .child(self.0.clone())
    }
}

/// Không vẽ gì theo con trỏ: vạch hay mép đang kéo tự nó đã chạy theo rồi.
pub struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Vạch kéo đổi cỡ. Vùng bắt chuột rộng hơn vạch nhìn thấy, để dễ nắm. `upright` là vạch đứng.
pub fn grab_line(id: impl Into<ElementId>, upright: bool) -> Stateful<Div> {
    let group = SharedString::from("vach-keo");
    let line = div().absolute().bg(tokens::accent()).invisible().group_hover(group.clone(), |s| s.visible());
    div().id(id).group(group).absolute().occlude().map(|d| {
        if upright {
            let line = line.left(px(3.)).top_0().h_full().w(px(2.));
            d.top_0().h_full().w(px(8.)).cursor_col_resize().child(line)
        } else {
            let line = line.top(px(3.)).left_0().w_full().h(px(2.));
            d.left_0().w_full().h(px(8.)).cursor_row_resize().child(line)
        }
    })
}

/// Chỗ sẽ nhận thứ đang kéo, tô lên trên nội dung.
pub fn drop_mark(label: Option<&'static str>) -> Div {
    let tint = tokens::accent();
    div().absolute().p_1().child(
        div()
            .size_full()
            .flex()
            .items_end()
            .p_2()
            .rounded(tokens::radius())
            .bg(tint.opacity(0.16))
            .border_1()
            .border_color(tint.opacity(0.7))
            .children(label.map(|text| {
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(tokens::radius_small())
                    .bg(tokens::raised())
                    .text_xs()
                    .text_color(tokens::text())
                    .child(text)
            })),
    )
}

/// Tay nắm ở đầu một ô để kéo ô đi chỗ khác. Ba chấm hiện khi chuột ở trong ô (nhóm `pane`).
pub fn pane_grip(id: impl Into<ElementId>, pane: SharedString) -> Stateful<Div> {
    let dot = || {
        let dot = div().size(px(3.)).rounded_full().bg(tokens::text().opacity(0.7));
        dot.invisible().group_hover(pane.clone(), |s| s.visible())
    };
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .occlude()
        .cursor_grab()
        .hover(|s| s.bg(tokens::chosen()))
        .children([dot(), dot(), dot()])
}
