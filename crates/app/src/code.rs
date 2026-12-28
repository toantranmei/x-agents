//! Chuẩn bị mã để hiện: tách dòng, tô màu. Chạy ở luồng nền, nên file lớn không làm khựng cửa sổ.

use crate::diff::{Kind, Line};
use crate::highlight::{self, Ink, Lang, State};
use crate::syntax::{self, Colors, Grammar};
use std::ops::Range;
use std::path::Path;

/// Dài hơn thế này thì hiện bản tô nhanh trước, có bản tô kỹ thì thay vào sau.
const WAIT: usize = 512 * 1024;

#[derive(Default)]
pub struct Code {
    pub lines: Vec<Line>,
    /// Hai cột số, nền xanh đỏ.
    pub diff: bool,
    lang: Option<&'static Lang>,
    states: Vec<State>,
    colors: Option<Colors>,
}

impl Code {
    pub fn empty(diff: bool) -> Self {
        Self { diff, ..Self::default() }
    }

    pub fn file(text: &str, path: &Path) -> Self {
        let line = |(i, l): (usize, &str)| Line {
            kind: Kind::Same,
            old: None,
            new: Some(i as u32 + 1),
            text: spaced(l).into(),
        };
        let mut code = Self::plain(text.lines().enumerate().map(line).collect(), path, false);
        if text.len() <= WAIT {
            code.colors = file_colors(text, path);
        }
        code
    }

    /// `after` là nội dung file sau khi đổi. Có nó thì tô được đúng, vì vài dòng rời không đủ để biết mình đang
    /// ở trong chuỗi hay chú thích nào.
    pub fn diff(lines: Vec<Line>, after: Option<&str>, path: &Path) -> Self {
        let mut code = Self::plain(lines, path, true);
        let grammar = syntax::of_path(path);
        code.colors =
            grammar.zip(after).and_then(|(grammar, after)| diff_colors(grammar, &code.lines, after));
        code
    }

    fn plain(lines: Vec<Line>, path: &Path, diff: bool) -> Self {
        let lang = highlight::of_path(path);
        Self { states: states(lang, &lines, diff), lines, diff, lang, colors: None }
    }

    /// Phần của dòng `row` được tô, chỉ xét `text` là đầu dòng đang hiện.
    pub fn inks(&self, row: usize, text: &str) -> Vec<(Range<usize>, Ink)> {
        if let Some(colors) = &self.colors {
            return colors.row(row).filter(|(r, _)| text.get(r.clone()).is_some()).collect();
        }
        let mut inks = Vec::new();
        if let (Some(lang), Some(&state)) = (self.lang, self.states.get(row))
            && !matches!(self.lines[row].kind, Kind::Hunk | Kind::Note)
        {
            highlight::line(lang, text, state, &mut inks);
        }
        inks
    }

    pub fn is_rough(&self) -> bool {
        self.colors.is_none()
    }

    pub fn refine(&mut self, colors: Colors) {
        self.colors = Some(colors);
    }
}

/// Tab thành bốn dấu cách, để cột và bề rộng tính được.
fn spaced(text: &str) -> String {
    text.replace('\t', "    ")
}

pub fn file_colors(text: &str, path: &Path) -> Option<Colors> {
    // Phải tô đúng chữ sẽ hiện, nếu không vị trí lệch.
    let shown: String = text.lines().map(spaced).collect::<Vec<_>>().join("\n");
    syntax::color(syntax::of_path(path)?, &shown)
}

/// Diff có hai dòng chảy: bản cũ và bản mới, mỗi bên giữ trạng thái riêng.
fn states(lang: Option<&'static Lang>, lines: &[Line], diff: bool) -> Vec<State> {
    let Some(lang) = lang else { return Vec::new() };
    if !diff {
        return highlight::states(lang, lines.iter().map(|l| l.text.as_ref()));
    }
    let (mut old, mut new, mut unused) = (State::default(), State::default(), Vec::new());
    let mut step = |text: &str, state: State| {
        unused.clear();
        highlight::line(lang, text, state, &mut unused)
    };
    lines
        .iter()
        .map(|l| match l.kind {
            Kind::Removed => {
                let before = old;
                old = step(&l.text, old);
                before
            }
            Kind::Added => {
                let before = new;
                new = step(&l.text, new);
                before
            }
            Kind::Same => {
                let before = new;
                (old, new) = (step(&l.text, old), step(&l.text, new));
                before
            }
            // Giữa hai đoạn có phần bị lược, không biết trong đó mở hay đóng gì.
            Kind::Hunk => {
                (old, new) = Default::default();
                State::default()
            }
            Kind::Note => State::default(),
        })
        .collect()
}

/// Dựng lại trọn bản cũ từ bản mới và diff, tô cả hai, rồi mỗi dòng của diff lấy màu ở đúng bản của nó.
fn diff_colors(grammar: Grammar, lines: &[Line], after: &str) -> Option<Colors> {
    let new: Vec<String> = after.lines().map(spaced).collect();
    let old = before(lines, &new)?;
    let new_colors = syntax::color(grammar, &new.join("\n"))?;
    let old_colors = syntax::color(grammar, &old.join("\n"))?;
    let at = |n: Option<u32>| Some(n? as usize - 1);
    Some(Colors::gather(lines.iter().map(|l| match l.kind {
        Kind::Removed => Some((&old_colors, at(l.old)?)),
        Kind::Added | Kind::Same => Some((&new_colors, at(l.new)?)),
        Kind::Hunk | Kind::Note => None,
    })))
}

/// `None` khi file đã đổi tiếp sau lúc lấy diff, hai bên không còn khớp nhau.
fn before(lines: &[Line], new: &[String]) -> Option<Vec<String>> {
    let (mut old, mut next): (Vec<String>, usize) = (Vec::new(), 0);
    for line in lines {
        match line.kind {
            Kind::Same | Kind::Removed => {
                while old.len() + 1 < line.old? as usize {
                    old.push(new.get(next)?.clone());
                    next += 1;
                }
                old.push(line.text.to_string());
                if line.kind == Kind::Same {
                    if new.get(next)? != line.text.as_ref() {
                        return None;
                    }
                    next += 1;
                }
            }
            Kind::Added => {
                while next + 1 < line.new? as usize {
                    old.push(new.get(next)?.clone());
                    next += 1;
                }
                if new.get(next)? != line.text.as_ref() {
                    return None;
                }
                next += 1;
            }
            Kind::Hunk | Kind::Note => {}
        }
    }
    old.extend(new.get(next..)?.iter().cloned());
    Some(old)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilds_the_old_file() {
        let new: Vec<String> = ["a", "b2", "c", "d", "e", "f", "g", "h", "i", "k"].map(String::from).into();
        let diff =
            "diff --git a/x b/x\n@@ -1,3 +1,3 @@\n a\n-b\n+b2\n c\n@@ -8,3 +8,3 @@\n h\n-i0\n-j\n+i\n+k\n";
        let lines = crate::diff::parse(diff);
        assert_eq!(before(&lines, &new).unwrap(), ["a", "b", "c", "d", "e", "f", "g", "h", "i0", "j"]);
        // File vừa đổi tiếp thì thôi, đừng tô sai.
        assert_eq!(before(&lines, &new[1..]), None);
        // Xoá hẳn file.
        let gone = crate::diff::parse("diff --git a/x b/x\n@@ -1,2 +0,0 @@\n-a\n-b\n");
        assert_eq!(before(&gone, &[]).unwrap(), ["a", "b"]);
        // Chỉ thêm, giữa hai đoạn không đổi.
        let more = crate::diff::parse("diff --git a/x b/x\n@@ -3,0 +4 @@\n+d\n");
        assert_eq!(before(&more, &new[..5]).unwrap(), ["a", "b2", "c", "e"]);
    }

    #[test]
    fn diff_lines_know_what_surrounds_them() {
        // Dòng đổi nằm giữa một chú thích dài; chỉ nhìn vài dòng của diff thì không biết.
        let after = "/*\n1\n2\n3\n4\nlet x = 1;\n*/\nfn a() {}\n";
        let diff = "diff --git a/x.rs b/x.rs\n@@ -6 +6 @@\n-let y = 1;\n+let x = 1;\n";
        let path = Path::new("x.rs");
        let code = Code::diff(crate::diff::parse(diff), Some(after), path);
        let rows: Vec<_> = (0..code.lines.len()).map(|i| code.inks(i, &code.lines[i].text)).collect();
        assert_eq!(rows.iter().filter(|r| **r == [(0..10, Ink::Comment)]).count(), 2, "{rows:?}");
        let rough = Code::diff(crate::diff::parse(diff), None, path);
        assert!(rough.is_rough() && rough.inks(1, "let y = 1;")[0].1 == Ink::Keyword);
    }
}
