use crate::signal::{KEPT, Signal, grade, ms};
use crate::ui::atoms::{floating, glyph, icon, note, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

pub(super) fn tint(bars: Option<u8>) -> Hsla {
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

/// Đường tới một máy trong một phút vừa rồi, vẽ thành hình. Hiện khi rê chuột vào vạch sóng.
pub struct SignalCard {
    name: SharedString,
    signal: Signal,
}

/// Mở thẻ khi rê chuột: `d.tooltip(signal_card(&host.name, &host.signal))`.
pub fn signal_card(name: &str, signal: &Signal) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let (name, signal) = (SharedString::from(name.to_owned()), signal.clone());
    move |_, cx| cx.new(|_| SignalCard { name: name.clone(), signal: signal.clone() }).into()
}

const TALL: f32 = 44.;

impl Render for SignalCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let signal = &self.signal;
        let lit = tint(signal.bars());
        // Đường nhanh thì vẫn chừa chỗ trống ở trên: 3 ms và 5 ms không được trông như giật dữ dội.
        let top = signal.trips().max().unwrap_or_default().as_millis().max(60);
        let missing = KEPT.saturating_sub(signal.trips().len());
        let column = |tall: f32, color: Hsla| div().flex_1().h(px(tall)).rounded(px(1.5)).bg(color);
        let bars = signal.trips().map(|trip| {
            let trip = trip.as_millis();
            column((TALL * trip as f32 / top as f32).max(3.), tint(Some(grade(trip))))
        });
        let empty = (0..missing).map(|_| column(3., tokens::dim().opacity(0.25)));
        let chart = div().flex_1().h(px(TALL)).flex().items_end().gap(px(2.)).children(empty).children(bars);
        let scale = div()
            .h(px(TALL))
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .child(note(format!("{top}")).text_size(px(10.)).line_height(px(10.)))
            .child(note("0").text_size(px(10.)).line_height(px(10.)));
        let wire = |color: Hsla| div().flex_1().h(px(2.)).rounded_full().bg(color);
        // Đi thẳng thì một sợi liền; qua trạm trung gian thì có quả cầu chắn giữa.
        let route = signal.direct.map(|direct| {
            let color = if direct { tokens::good() } else { tokens::calling() };
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(glyph(icon::LAPTOP, tokens::dim()).size(px(14.)))
                .child(wire(color))
                .when(!direct, |d| {
                    d.child(glyph(icon::GLOBE, color).size(px(14.)))
                        .child(note(t!("Relay")).text_xs())
                        .child(wire(color))
                })
                .child(glyph(icon::SCREEN, tokens::dim()).size(px(14.)))
        });
        div()
            .w(px(230.))
            .p_3()
            .flex()
            .flex_col()
            .gap_2p5()
            .map(floating)
            .text_size(px(13.))
            .text_color(tokens::text())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(strong(self.name.clone()).flex_1().min_w_0().truncate())
                    .children(signal.usual().map(|t| strong(ms(t)).text_color(lit).text_size(px(16.)))),
            )
            .child(div().flex().gap_1p5().child(chart).child(scale))
            .children(route)
            .when(signal.stuck, |d| d.child(note(t!("The network is stalling")).text_color(lit).text_xs()))
    }
}
