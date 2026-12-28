//! Tách unified diff thành từng dòng có số.

use gpui::SharedString;
use x_agents_lang::t;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Same,
    Added,
    Removed,
    /// Đầu một đoạn.
    Hunk,
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: SharedString,
}

pub fn parse(diff: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let (mut old, mut new, mut inside) = (0, 0, false);
    // Dòng kế tiếp của bản mới, để biết giữa hai đoạn đã lược bao nhiêu.
    let mut next = 1;
    for line in diff.lines() {
        let show =
            |s: &str| -> SharedString { s.replace('\t', "    ").trim_end_matches('\r').to_owned().into() };
        if let Some(rest) = line.strip_prefix("@@ -") {
            let number = |s: &str| s.split([',', ' ']).next().and_then(|n| n.parse().ok()).unwrap_or(0);
            old = number(rest);
            new = rest.split_once('+').map_or(0, |(_, r)| number(r));
            inside = true;
            // Sau `@@` thứ hai là tên hàm, có ích hơn mấy con số.
            let place = show(rest.split_once("@@").map_or("", |(_, p)| p.trim()));
            let hidden: u32 = u32::saturating_sub(new, next);
            // Đoạn mở đầu file thì không lược gì, khỏi cần dòng ngăn.
            if hidden > 0 {
                let gap = t!("{hidden} unchanged lines");
                let text = if place.is_empty() { gap } else { format!("{gap} · {place}") }.into();
                out.push(Line { kind: Kind::Hunk, old: None, new: None, text });
            }
        } else if line.starts_with("diff --git") {
            inside = false;
        } else if !inside {
            if line.starts_with("Binary files") {
                let text = t!("Binary file, no line-by-line diff.").into();
                out.push(Line { kind: Kind::Note, old: None, new: None, text });
            }
        } else if let Some(text) = line.strip_prefix('+') {
            out.push(Line { kind: Kind::Added, old: None, new: Some(new), text: show(text) });
            new += 1;
            next = new;
        } else if let Some(text) = line.strip_prefix('-') {
            out.push(Line { kind: Kind::Removed, old: Some(old), new: None, text: show(text) });
            old += 1;
        } else if line.starts_with('\\') {
            out.push(Line {
                kind: Kind::Note,
                old: None,
                new: None,
                text: t!("no newline at the end").into(),
            });
        } else {
            let text = show(line.strip_prefix(' ').unwrap_or(line));
            out.push(Line { kind: Kind::Same, old: Some(old), new: Some(new), text });
            (old, new) = (old + 1, new + 1);
            next = new;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_both_sides() {
        let diff = "diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -3,3 +3,4 @@ fn main\n a\n-b\n+c\n+-- d\n e\n\\ No newline at end of file\n";
        let lines = parse(diff);
        let short: Vec<_> = lines.iter().map(|l| (l.kind, l.old, l.new, l.text.as_ref())).collect();
        use Kind::*;
        assert_eq!(
            short[..6],
            [
                (Hunk, None, None, "2 unchanged lines · fn main"),
                (Same, Some(3), Some(3), "a"),
                (Removed, Some(4), None, "b"),
                (Added, None, Some(4), "c"),
                (Added, None, Some(5), "-- d"),
                (Same, Some(5), Some(6), "e"),
            ]
        );
        assert_eq!(lines[6].kind, Note);
        assert!(parse("").is_empty());
        // File mới bắt đầu ngay bằng nội dung.
        let fresh = parse("diff --git a/x b/x\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+a\n");
        assert_eq!((fresh.len(), fresh[0].kind), (1, Added));
    }
}
