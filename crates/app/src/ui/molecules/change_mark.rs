use crate::ui::tokens;
use gpui::Hsla;
use x_agents_core::proto::ChangeKind;

/// Chữ cái và màu của một kiểu thay đổi, như git vẫn viết.
pub fn change_mark(kind: ChangeKind) -> (&'static str, Hsla) {
    match kind {
        ChangeKind::Added => ("A", tokens::good()),
        ChangeKind::Modified => ("M", tokens::calling()),
        ChangeKind::Renamed => ("R", tokens::busy()),
        ChangeKind::Deleted => ("D", tokens::danger()),
        ChangeKind::Conflict => ("!", tokens::danger()),
    }
}
