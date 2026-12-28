use super::{glyph, icon};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::agents::Kind;

/// Chấm báo có thứ đang chờ bạn.
pub fn dot(tint: Hsla) -> Div {
    div().flex_none().size(px(8.)).rounded_full().bg(tint)
}

/// Chấm nhỏ ở góc ký hiệu agent, có viền tối để tách khỏi nền màu.
pub fn corner_dot(tint: Hsla) -> Div {
    dot(tint).absolute().right(px(-3.)).bottom(px(-3.)).border_1().border_color(tokens::side())
}

fn letters(text: String, side: Pixels, tint: Hsla) -> Div {
    div()
        .flex_none()
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .rounded(side / 4.)
        .bg(tint)
        // Nền ký hiệu luôn đậm, nên chữ luôn trắng, kể cả ở bộ màu sáng.
        .text_color(white())
        .text_size(side * 0.46)
        .font_weight(FontWeight::BOLD)
        .child(text)
}

/// Ô vuông hai chữ cái, màu theo tên nên mỗi dự án luôn một màu.
pub fn badge(name: &str) -> Div {
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let text: String = match (words.next(), words.next()) {
        (Some(a), Some(b)) => a.chars().take(1).chain(b.chars().take(1)).collect(),
        (Some(a), None) => a.chars().take(2).collect(),
        _ => "?".into(),
    };
    let hue =
        name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into())).wrapping_mul(137) % 360;
    letters(text.to_uppercase(), px(18.), hsla(hue as f32 / 360., 0.38, 0.3, 1.))
}

/// Dấu hiệu của từng agent, cỡ `side`.
pub fn agent_mark(kind: Kind, side: f32) -> Div {
    let (name, tint) = match kind {
        Kind::Claude => (icon::CLAUDE, rgb(0xd97757).into()),
        // Hai hãng này dùng một màu đen hoặc trắng, tuỳ nền.
        Kind::Codex => (icon::CODEX, tokens::text()),
        Kind::Cursor => (icon::CURSOR, tokens::text()),
    };
    div().flex_none().size(px(side)).child(glyph(name, tint).size_full())
}
