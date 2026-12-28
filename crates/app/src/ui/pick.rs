//! Bôi chữ bằng chuột trên nhiều dòng hoặc nhiều đoạn.

use std::ops::Range;

/// Dòng (hoặc đoạn) thứ mấy, và vị trí trong đó tính bằng byte.
type Spot = (usize, usize);

#[derive(Clone, Debug, Default)]
pub struct Pick {
    from: Spot,
    to: Spot,
    /// Đang giữ chuột.
    held: bool,
}

impl Pick {
    /// Bấm một lần đặt đầu, hai lần lấy cả từ, ba lần lấy cả dòng.
    pub fn press(&mut self, row: usize, at: usize, text: &str, clicks: usize, extend: bool) {
        self.held = true;
        let range = match clicks {
            _ if extend => return self.to = (row, at),
            0 | 1 => at..at,
            2 => word(text, at),
            _ => 0..text.len(),
        };
        (self.from, self.to) = ((row, range.start), (row, range.end));
    }

    /// Trả về `true` khi vùng bôi vừa đổi.
    pub fn drag(&mut self, row: usize, at: usize) -> bool {
        let moved = self.held && self.to != (row, at);
        if moved {
            self.to = (row, at);
        }
        moved
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    pub fn set(&mut self, from: Spot, to: Spot) {
        *self = Self { from, to, held: false };
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }

    pub fn ends(&self) -> (Spot, Spot) {
        (self.from.min(self.to), self.from.max(self.to))
    }

    /// Phần được bôi trong dòng này.
    pub fn on(&self, row: usize, len: usize) -> Option<Range<usize>> {
        let (from, to) = self.ends();
        if self.is_empty() || row < from.0 || row > to.0 {
            return None;
        }
        let start = if row == from.0 { from.1.min(len) } else { 0 };
        let end = if row == to.0 { to.1.min(len) } else { len };
        (start < end).then_some(start..end)
    }
}

fn word(text: &str, at: usize) -> Range<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let at = at.min(text.len());
    let start =
        text[..at].rfind(|c| !part(c)).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(|c| !part(c)).map_or(text.len(), |i| at + i);
    if start < end {
        return start..end;
    }
    at..at + text[at..].chars().next().map_or(0, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_words_lines_and_ranges() {
        let mut p = Pick::default();
        p.press(2, 5, "let tên_dài = 1", 2, false);
        assert_eq!(p.on(2, 99), Some(4.."let tên_dài".len()));
        p.press(2, 5, "abcdef", 1, false);
        assert!(p.is_empty());
        // Kéo ngược lên trên vẫn đúng đầu đuôi.
        assert!(p.drag(0, 3));
        assert!(!p.drag(0, 3));
        assert_eq!(
            (p.on(0, 4), p.on(1, 7), p.on(2, 6), p.on(3, 6)),
            (Some(3..4), Some(0..7), Some(0..5), None)
        );
        p.release();
        assert!(!p.drag(9, 9));
        // Giữ Shift bấm thêm thì kéo dài vùng cũ.
        p.press(4, 1, "abc", 1, true);
        assert_eq!(p.ends(), ((2, 5), (4, 1)));
        assert_eq!(word("a  b", 1), 0..1);
        assert_eq!(word("(ặ)", 0), 0..1);
    }
}
