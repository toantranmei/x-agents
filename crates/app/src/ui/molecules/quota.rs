//! Hạn mức của agent: thanh nhỏ ở dưới cùng, và dòng thời gian trong bảng chi tiết.

use crate::ui::atoms::{Hint, agent_mark, note, strong};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::agents::Kind;
use x_agents_lang::t;

/// Một khung giờ, đủ để vẽ. Phần nào cũng tính từ 0 tới 1.
pub struct Span {
    pub name: SharedString,
    pub used: f32,
    /// Khung giờ đã trôi qua bao nhiêu.
    pub passed: f32,
    pub from: String,
    pub to: String,
    /// Đếm ngược tới lúc làm mới.
    pub left: String,
    /// Theo đà này thì sao, và có đáng lo không.
    pub pace: Option<(String, bool)>,
    /// Số vạch chia: 5 giờ thì 5, một tuần thì 7.
    pub parts: usize,
}

fn tone(used: f32) -> Hsla {
    match used {
        0.9.. => tokens::danger(),
        0.75.. => tokens::calling(),
        _ => tokens::good(),
    }
}

fn percent(used: f32) -> String {
    format!("{:.0}%", (used * 100.).clamp(0., 100.))
}

/// Thanh dưới cùng: mỗi khung giờ một vạch nhỏ, vạch đứng là bây giờ.
pub fn quota(kind: Kind, spans: &[Span], open: bool, hint: &'static str) -> Stateful<Div> {
    let spans = spans.iter().map(|s| {
        let tint = if s.used >= 0.75 { tone(s.used) } else { tokens::text() };
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(s.name.clone())
            .child(track(s, px(40.).into(), px(5.)))
            .child(div().text_color(tint).child(percent(s.used)))
            .when(s.used >= 0.9, |d| d.child(note(s.left.clone())))
    });
    div()
        .id(SharedString::from(format!("han-muc-{}", kind.name())))
        .flex_none()
        .h(px(20.))
        .px_1p5()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .map(crate::ui::atoms::selectable(open))
        .child(agent_mark(kind, 12.))
        .children(spans)
        .when(!open, |d| d.tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into()))
}

fn track(span: &Span, width: Length, high: Pixels) -> Div {
    let now = div()
        .absolute()
        .top(px(-2.))
        .bottom(px(-2.))
        .left(relative(span.passed.clamp(0., 0.99)))
        .w(px(2.))
        .rounded_full()
        .bg(tokens::text());
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(high)
        .rounded_full()
        .bg(tokens::field_line())
        .child(
            div()
                .h_full()
                // Đã dùng chút ít thì cũng phải thấy được.
                .w(relative(if span.used > 0. { span.used.clamp(0.03, 1.) } else { 0. }))
                .rounded_full()
                .bg(tone(span.used)),
        )
        .child(now)
}

/// Dòng thời gian của một khung giờ: đầu là lúc mở, cuối là lúc làm mới, vạch đứng đang chạy là bây giờ.
/// Phần tô màu là hạn mức đã dùng: tô vượt vạch nghĩa là đang dùng nhanh hơn giờ trôi.
pub fn quota_line(span: &Span) -> Div {
    let marks = (1..span.parts).map(|i| {
        let at = i as f32 / span.parts as f32;
        div().absolute().top_0().left(relative(at)).w(px(1.)).h(px(4.)).bg(tokens::field_line())
    });
    let pace = span.pace.as_ref().map(|(text, bad)| {
        let tint = if *bad { tokens::calling() } else { tokens::dim() };
        div().min_w_0().truncate().text_color(tint).child(text.clone())
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(strong(span.name.clone()))
                .child(note(t!("resets in")))
                .child(div().flex_1().child(span.left.clone()))
                .child(div().text_color(tone(span.used)).child(t!("{} used", percent(span.used)))),
        )
        .child(track(span, relative(1.).into(), px(8.)).mt_1())
        .child(div().relative().h(px(4.)).children(marks))
        .child(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .text_color(tokens::dim())
                .child(div().flex_none().child(span.from.clone()))
                .children(pace)
                .child(div().flex_none().child(span.to.clone())),
        )
}
