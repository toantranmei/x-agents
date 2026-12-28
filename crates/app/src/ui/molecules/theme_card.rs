//! Xem trước bộ màu bằng một cửa sổ thu nhỏ, vẽ bằng chính màu của bộ đó.

use crate::theme::Theme;
use crate::ui::atoms::{glyph, icon, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

fn bar(width: f32, tint: u32) -> Div {
    div().flex_none().h(px(4.)).w(relative(width)).rounded_full().bg(rgb(tint))
}

/// Cửa sổ thu nhỏ: cột dự án với các dấu trạng thái, và vài dòng terminal.
/// `overflow_hidden` không cắt theo góc bo, nên góc nào chạm viền thẻ thì phải tự bo: trên trái, dưới trái, trên phải.
fn window(t: &Theme, [top_left, bottom_left, top_right]: [bool; 3]) -> Div {
    let round = tokens::radius_large() - px(2.);
    let agent = |tint: u32, width: f32| {
        let mark = div().flex_none().size(px(5.)).rounded_full().bg(rgb(tint));
        div().flex().items_center().gap(px(4.)).child(mark).child(div().flex_1().child(bar(width, t.dim)))
    };
    let line = |parts: &[(f32, u32)]| {
        div().flex().gap(px(4.)).children(parts.iter().map(|&(width, tint)| bar(width, tint)))
    };
    div()
        .size_full()
        .flex()
        .bg(rgb(t.frame))
        .when(top_left, |d| d.rounded_tl(round))
        .when(bottom_left, |d| d.rounded_bl(round))
        .when(top_right, |d| d.rounded_tr(round))
        .child(
            div()
                .w(relative(0.32))
                .h_full()
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(bar(0.7, t.text))
                .child(agent(t.busy, 0.9))
                .child(agent(t.calling, 0.6))
                .child(agent(t.good, 0.8)),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .bg(rgb(t.base))
                .when(top_right, |d| d.rounded_tr(round))
                .border_l_1()
                .border_color(rgba(t.tint << 8 | 0x22))
                .child(line(&[(0.1, t.ansi[2]), (0.4, t.text)]))
                .child(line(&[(0.25, t.ansi[4]), (0.2, t.ansi[5]), (0.3, t.ansi[3])]))
                .child(line(&[(0.55, t.dim)]))
                .child(line(&[(0.14, t.accent), (0.5, t.text)])),
        )
}

fn frame(id: &'static str, chosen: bool) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(tokens::radius_large())
        .border_2()
        .cursor_pointer()
        .overflow_hidden()
        .border_color(if chosen { tokens::accent() } else { tokens::line() })
        .when(!chosen, |d| d.hover(|s| s.border_color(tokens::ring())))
}

fn title(name: &'static str, chosen: bool) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .child(strong(name))
        .when(chosen, |d| d.child(glyph(icon::CHECK, tokens::accent())))
}

/// Ô nhỏ. Hai bộ màu thì mỗi bộ một nửa.
pub fn theme_card(themes: &[&Theme], name: &'static str, chosen: bool) -> Stateful<Div> {
    let last = themes.len() - 1;
    let half = |(i, t): (usize, &&Theme)| {
        div().flex_1().min_w_0().h_full().child(window(t, [i == 0, false, i == last]))
    };
    frame(name, chosen)
        .flex_1()
        .child(div().h(px(84.)).flex().children(themes.iter().enumerate().map(half)))
        .child(div().px_3().py_2().border_t_1().border_color(tokens::line()).child(title(name, chosen)))
}

/// Ô lớn cho bộ khuyên dùng.
pub fn theme_banner(t: &Theme, chosen: bool) -> Stateful<Div> {
    frame((t.name)(), chosen)
        .flex()
        .child(div().flex_none().w(relative(0.46)).min_h(px(132.)).child(window(t, [true, true, false])))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .justify_center()
                .gap_1()
                .child(
                    title((t.name)(), chosen).child(
                        div()
                            .px_1p5()
                            .rounded(tokens::radius_small())
                            .text_xs()
                            .bg(rgb(t.accent))
                            .text_color(rgb(t.side))
                            .child(t!("Recommended")),
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens::dim())
                        .child(t!("Machine-paint green with aged-paper text and moderate contrast. \
                     Suits dark or medium-lit rooms; in bright rooms choose Light.")),
                ),
        )
}
