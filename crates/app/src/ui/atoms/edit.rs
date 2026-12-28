//! Chữ đang gõ và con trỏ, không biết gì về cách vẽ. Ô một dòng và ô nhiều dòng cùng dùng.

use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub text: String,
    /// Đầu cố định và đầu di chuyển của vùng chọn, tính theo byte.
    pub anchor: usize,
    pub head: usize,
    /// Đoạn bộ gõ đang ghép.
    pub marked: Option<Range<usize>>,
}

impl Edit {
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn put(&mut self, at: usize, keep_anchor: bool) {
        self.head = at;
        if !keep_anchor {
            self.anchor = at;
        }
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.to_owned();
        self.marked = None;
        self.put(self.text.len(), false);
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        self.text.replace_range(range.clone(), text);
        self.marked = None;
        self.put(range.start + text.len(), false);
    }

    /// Bên cạnh con trỏ một chữ.
    pub fn step(&self, forward: bool) -> usize {
        if forward {
            self.text[self.head..].chars().next().map_or(self.head, |c| self.head + c.len_utf8())
        } else {
            self.text[..self.head].char_indices().next_back().map_or(0, |(i, _)| i)
        }
    }

    /// Bên cạnh con trỏ một từ.
    pub fn word(&self, forward: bool) -> usize {
        let part = |c: char| c.is_alphanumeric() || c == '_';
        if forward {
            let rest = &self.text[self.head..];
            let start = rest.find(part).unwrap_or(rest.len());
            self.head + rest[start..].find(|c| !part(c)).map_or(rest.len(), |i| start + i)
        } else {
            let before = self.text[..self.head].trim_end_matches(|c| !part(c));
            before.trim_end_matches(part).len()
        }
    }

    /// Mũi tên trái phải: đang bôi thì về đầu hoặc cuối vùng bôi.
    pub fn arrow(&self, forward: bool) -> usize {
        let sel = self.selection();
        match (sel.is_empty(), forward) {
            (true, _) => self.step(forward),
            (false, true) => sel.end,
            (false, false) => sel.start,
        }
    }

    /// Phần sẽ mất khi xoá: vùng bôi, không thì từ con trỏ tới `to`.
    pub fn doomed(&self, to: usize) -> Range<usize> {
        let sel = self.selection();
        if sel.is_empty() { self.head.min(to)..self.head.max(to) } else { sel }
    }

    pub fn byte_at(&self, at: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            if units >= at {
                return i;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    pub fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |to: usize| self.text[..to].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    /// Đoạn bộ gõ muốn thay: đoạn nó chỉ, không thì đoạn đang ghép, không thì vùng chọn.
    pub fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.byte_at(r.start)..self.byte_at(r.end))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }
}

#[cfg(test)]
mod tests {
    use super::Edit;

    #[test]
    fn walks_by_word_in_vietnamese() {
        let mut e = Edit::default();
        e.set("sửa  lỗi, nhé");
        assert_eq!(&e.text[e.word(false)..], "nhé");
        e.put(0, false);
        assert_eq!(&e.text[..e.word(true)], "sửa");
        e.put("sửa".len(), false);
        assert_eq!(&e.text[..e.word(true)], "sửa  lỗi");
        assert_eq!(e.doomed(e.word(false)), 0.."sửa".len());
    }
}
