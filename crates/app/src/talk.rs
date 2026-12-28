//! Cuộc chat hiện ra thế nào: mẩu nào thành dòng nào, những gì gộp lại, chép ra ngoài ra sao.

use std::collections::HashSet;
use std::fmt::Write;
use x_agents_core::chat::{Does, Item, ItemId, Mirror, OWN_SHELL, Part, Ran, Sent, Tool, What};
use x_agents_lang::t;

/// Một dòng trong danh sách. So hai danh sách dòng là biết phải vẽ lại chỗ nào.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    One(ItemId),
    /// Nhiều việc lặt vặt liền nhau, gộp thành một dòng tóm tắt.
    Fold {
        first: ItemId,
        last: ItemId,
    },
}

impl Row {
    pub fn has(self, id: ItemId) -> bool {
        match self {
            Row::One(own) => own == id,
            Row::Fold { first, last } => (first..=last).contains(&id),
        }
    }
}

/// Mẩu này có gì để xem không.
fn is_shown(item: &Item) -> bool {
    match &item.part {
        Part::User { state, .. } => *state != Sent::Taken,
        Part::Say { text, done } => !done || !text.trim().is_empty(),
        Part::Think { text, done, secs } => !done || !text.trim().is_empty() || *secs > 1,
        // Kế hoạch được viết ra file rồi mới đưa duyệt; bản duyệt đã hiện đủ.
        Part::Tool(tool) if tool.title.contains("/.claude") && tool.title.contains("/plans/") => false,
        // Những công cụ này đã có chỗ hiện riêng: danh sách việc, câu hỏi, kế hoạch.
        Part::Tool(tool) => !matches!(
            tool.name.as_str(),
            "TodoWrite"
                | "TaskCreate"
                | "TaskUpdate"
                | "TaskList"
                | "TaskGet"
                | "AskUserQuestion"
                | "ExitPlanMode"
        ),
        // Còn chờ thì nằm ở trên ô gõ. Cho phép rồi thì dòng của chính công cụ đã nói đủ.
        Part::Ask(ask) => match (&ask.what, &ask.outcome) {
            (_, None) => false,
            (What::Allow { .. }, Some(outcome)) => outcome.starts_with(t!("Denied:")),
            _ => true,
        },
        Part::Note { .. } | Part::End { .. } => true,
    }
}

/// Việc đọc và tìm thì gộp được. Sửa file, việc hỏng, lời nói thì không bao giờ giấu.
fn is_minor(item: &Item) -> bool {
    match &item.part {
        Part::Tool(t) => {
            t.state == Ran::Done && t.name != OWN_SHELL && !matches!(t.kind, Does::Edit | Does::Agent)
        }
        Part::Think { done, .. } => *done,
        _ => false,
    }
}

/// `open`: những chỗ gộp bạn đã bấm mở, gọi theo mẩu đầu tiên. `busy`: lượt cuối còn đang chạy.
pub fn rows(items: &[Item], open: &HashSet<ItemId>, busy: bool) -> Vec<Row> {
    let shown: Vec<&Item> = items.iter().filter(|i| is_shown(i)).collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < shown.len() {
        let run = shown[at..].iter().take_while(|i| is_minor(i)).count();
        let tools = shown[at..at + run].iter().filter(|i| matches!(i.part, Part::Tool(_))).count();
        // Loạt việc cuối cùng để nguyên khi agent còn làm: đó chính là thứ bạn đang theo dõi.
        let live = busy && at + run == shown.len();
        if tools >= 3 && !live {
            let (first, last) = (shown[at].id, shown[at + run - 1].id);
            out.push(Row::Fold { first, last });
            if open.contains(&first) {
                out.extend(shown[at..at + run].iter().map(|i| Row::One(i.id)));
            }
            at += run;
        } else {
            out.extend(shown[at..at + run.max(1)].iter().map(|i| Row::One(i.id)));
            at += run.max(1);
        }
    }
    out
}

/// "Đọc 4 file · chạy 2 lệnh".
pub fn summary(items: &[Item]) -> String {
    let tools = || items.iter().filter_map(|i| if let Part::Tool(t) = &i.part { Some(t) } else { None });
    let count = |kind: Does| tools().filter(|t| t.kind == kind).count();
    let all = [Does::Read, Does::Find, Does::Run, Does::Web, Does::Other];
    // Tiếng Anh cần dạng số ít.
    let line = |kind: Does, n: usize| match (kind, n) {
        (Does::Read, 1) => t!("read 1 file").into(),
        (Does::Read, n) => t!("read {n} files"),
        (Does::Find, 1) => t!("searched once").into(),
        (Does::Find, n) => t!("searched {n} times"),
        (Does::Run, 1) => t!("ran 1 command").into(),
        (Does::Run, n) => t!("ran {n} commands"),
        (Does::Web, 1) => t!("viewed 1 web page").into(),
        (Does::Web, n) => t!("viewed {n} web pages"),
        (_, 1) => t!("used 1 tool").into(),
        (_, n) => t!("used {n} tools"),
    };
    let parts = all
        .into_iter()
        .map(|kind| (kind, count(kind)))
        .filter(|(_, n)| *n > 0)
        .map(|(kind, n)| -> String { line(kind, n) });
    let text = parts.collect::<Vec<_>>().join(" · ");
    let mut letters = text.chars();
    letters.next().map_or(text.clone(), |c| c.to_uppercase().chain(letters).collect())
}

/// Lời của agent trong lượt kết thúc ở mẩu `end`.
pub fn answer(items: &[Item], end: ItemId) -> String {
    let upto = items.partition_point(|i| i.id < end);
    let from = items[..upto].iter().rposition(|i| matches!(i.part, Part::User { .. })).map_or(0, |i| i + 1);
    let said = items[from..upto].iter().filter_map(|i| match &i.part {
        Part::Say { text, .. } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    said.collect::<Vec<_>>().join("\n\n")
}

/// Cả cuộc chat dưới dạng Markdown.
pub fn markdown(copy: &Mirror) -> String {
    let mut out = format!("# {}\n", copy.info.title);
    for item in copy.items.iter().filter(|i| is_shown(i)) {
        match &item.part {
            Part::User { text, .. } => {
                let quoted: String = text.lines().map(|l| format!("> {l}\n")).collect();
                let _ = write!(out, "{}", t!("\n**You**\n\n{quoted}"));
            }
            Part::Say { text, .. } => drop(write!(out, "\n{}\n", text.trim())),
            Part::Tool(t) => drop(write!(out, "\n- {}: `{}`\n", word(t), t.title.replace('\n', " "))),
            Part::Ask(ask) => {
                if let Some(outcome) = &ask.outcome {
                    let _ = write!(out, "\n*{outcome}*\n");
                }
            }
            Part::Note { text, .. } => drop(write!(out, "\n*{text}*\n")),
            Part::Think { .. } | Part::End { .. } => {}
        }
    }
    out
}

pub fn word(tool: &Tool) -> &'static str {
    match tool.kind {
        Does::Run if tool.name == OWN_SHELL => t!("You ran"),
        Does::Run => t!("Run"),
        Does::Read => t!("Read"),
        Does::Edit => t!("Edit"),
        Does::Find => t!("Search"),
        Does::Web => "Web",
        Does::Agent => t!("Delegate"),
        Does::Other => t!("Use"),
    }
}

/// "45 giây", "3 phút 5 giây", "1 giờ 2 phút".
pub fn length(secs: u64) -> String {
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => t!("{s} s"),
        (0, m, 0) => t!("{m} min"),
        (0, m, s) => t!("{m} min {s} s"),
        (h, m, _) => t!("{h} h {m} min"),
    }
}

/// "32k", "1.2M".
pub fn short(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}k", (n + 500) / 1000),
        _ => t!("{:.1}M", n as f64 / 1e6).replace('.', t!(".")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: ItemId, part: Part) -> Item {
        Item { id, at: 0, part }
    }

    fn tool(id: ItemId, kind: Does, state: Ran) -> Item {
        item(id, Part::Tool(Box::new(Tool { kind, state, ..Tool::default() })))
    }

    fn say(id: ItemId, text: &str) -> Item {
        item(id, Part::Say { text: text.into(), done: true })
    }

    #[test]
    fn words_between_tools_are_never_folded_away() {
        let read = |id| tool(id, Does::Read, Ran::Done);
        let all = [read(0), read(1), read(2), say(3, "thấy rồi"), read(4), say(5, "xong")];
        let none = HashSet::new();
        assert_eq!(
            rows(&all, &none, false),
            [Row::Fold { first: 0, last: 2 }, Row::One(3), Row::One(4), Row::One(5)]
        );
        assert_eq!(rows(&all, &HashSet::from([0]), false).len(), 7);
    }

    #[test]
    fn work_in_progress_failures_and_edits_stay_in_sight() {
        let none = HashSet::new();
        let read = |id| tool(id, Does::Read, Ran::Done);
        assert_eq!(rows(&[read(0), read(1), read(2)], &none, true).len(), 3);
        assert_eq!(rows(&[read(0), read(1), read(2)], &none, false).len(), 1);
        let bad = tool(2, Does::Run, Ran::Failed);
        assert_eq!(rows(&[read(0), read(1), bad, read(3), read(4)], &none, false).len(), 5);
        let edit = tool(1, Does::Edit, Ran::Done);
        assert_eq!(rows(&[read(0), edit, read(2), read(3)], &none, false).len(), 4);
    }

    #[test]
    fn sums_up_what_was_done() {
        let all =
            [tool(0, Does::Run, Ran::Done), tool(1, Does::Read, Ran::Done), tool(2, Does::Read, Ran::Done)];
        assert_eq!(summary(&all), "Read 2 files · ran 1 command");
    }

    #[test]
    fn copies_only_the_answer_of_that_turn() {
        let user = |id| {
            item(id, Part::User { key: String::new(), text: "?".into(), images: vec![], state: Sent::Seen })
        };
        let all =
            [user(0), say(1, "cũ"), user(2), say(3, "một"), tool(4, Does::Run, Ran::Done), say(5, "hai")];
        assert_eq!(answer(&all, 6), "một\n\nhai");
    }

    #[test]
    fn numbers_for_people() {
        assert_eq!([length(45), length(185), length(3720)], ["45 s", "3 min 5 s", "1 h 2 min"]);
        assert_eq!([short(900), short(32_100), short(1_200_000)], ["900", "32k", "1.2M"]);
    }
}
