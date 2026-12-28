use crate::signal::{Signal, ms};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

fn tint(bars: Option<u8>) -> Hsla {
    match bars {
        None => tokens::dim(),
        Some(3..) => tokens::good(),
        Some(2) => tokens::calling(),
        Some(_) => tokens::danger(),
    }
}

/// Bốn vạch sóng và số mili giây. `signal` là `None` khi mất nối.
pub fn signal_mark(signal: Option<&Signal>) -> Div {
    let bars = signal.map_or(Some(0), Signal::bars);
    let lit = tint(bars);
    let bar = |i: u8| {
        div().w(px(2.5)).h(px(3. + 2.5 * f32::from(i))).rounded(px(1.)).bg(if bars.is_some_and(|b| i < b) {
            lit
        } else {
            tokens::dim().opacity(0.35)
        })
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(div().h(px(11.)).flex().items_end().gap(px(1.5)).children((0..4).map(bar)))
        .children(signal.and_then(Signal::usual).map(|t| div().text_color(lit).child(ms(t))))
}
