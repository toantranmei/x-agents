//! Kiểu chữ cho mã nguồn.

use crate::highlight::{self, Ink, Lang, State};
use crate::theme;
use crate::ui::tokens;
use gpui::{HighlightStyle, Hsla, rgb};
use std::ops::Range;

pub fn ink_color(ink: Ink) -> Hsla {
    let ansi = |i: usize| rgb(theme::now().ansi[i]).into();
    match ink {
        Ink::Keyword => ansi(5),
        Ink::Text => ansi(2),
        Ink::Comment => tokens::dim(),
        Ink::Number => ansi(3),
        Ink::Type => ansi(6),
        Ink::Call | Ink::Mark => ansi(4),
    }
}

pub type Looks = Vec<(Range<usize>, HighlightStyle)>;

/// Màu chữ của một đoạn mã nhiều dòng.
pub fn looks_of(lang: &'static Lang, code: &str) -> Looks {
    let (mut state, mut from, mut all) = (State::default(), 0, Vec::new());
    for text in code.split('\n') {
        let mut inks = Vec::new();
        state = highlight::line(lang, text, state, &mut inks);
        all.extend(inks.into_iter().map(|(r, ink)| (r.start + from..r.end + from, ink_color(ink).into())));
        from += text.len() + 1;
    }
    all
}

pub fn back(color: Hsla) -> HighlightStyle {
    HighlightStyle { background_color: Some(color), ..Default::default() }
}
