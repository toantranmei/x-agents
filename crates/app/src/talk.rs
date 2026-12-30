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

/// Các mẩu của lượt kết thúc ở mẩu `end`, không kể chính nó.
pub fn turn(items: &[Item], end: ItemId) -> &[Item] {
    let upto = items.partition_point(|i| i.id < end);
    let from = items[..upto].iter().rposition(|i| matches!(i.part, Part::End { .. })).map_or(0, |i| i + 1);
    &items[from..upto]
}

/// Một file, và mọi thay đổi của nó trong lượt.
#[derive(Debug, PartialEq)]
pub struct Edited {
    pub path: String,
    pub diff: String,
}

/// Lượt này đã sửa những file nào, theo thứ tự sửa lần đầu.
pub fn edited(items: &[Item], end: ItemId) -> Vec<Edited> {
    let mut out: Vec<Edited> = Vec::new();
    let mut add = |path: &str, diff: &str| match out.iter_mut().find(|e| e.path == path) {
        Some(own) => own.diff += diff,
        None => out.push(Edited { path: path.into(), diff: diff.into() }),
    };
    for item in turn(items, end) {
        let Part::Tool(tool) = &item.part else { continue };
        if tool.kind != Does::Edit || tool.state != Ran::Done || tool.diff.is_empty() {
            continue;
        }
        let ended = if tool.diff.ends_with('\n') { tool.diff.clone() } else { format!("{}\n", tool.diff) };
        // Codex sửa nhiều file trong một việc: mỗi file mở đầu bằng tên của nó.
        match ended.strip_prefix("diff --git ") {
            None => add(&tool.title, &ended),
            Some(all) => {
                for one in all.split("\ndiff --git ") {
                    let (path, diff) = one.split_once('\n').unwrap_or((one, ""));
                    add(path, &format!("{}\n", diff.trim_end_matches('\n')));
                }
            }
        }
    }
    out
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

/// `claude-opus-5-6-20261001` thành `Opus 5.6`. Tên lạ thì để nguyên.
pub fn model(id: &str) -> String {
    let Some(rest) = id.strip_prefix("claude-") else { return id.to_owned() };
    let mut parts = rest.split('-');
    let name = parts.next().unwrap_or_default();
    let numbers: Vec<_> = parts.take_while(|p| p.len() < 3 && p.parse::<u8>().is_ok()).collect();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || numbers.is_empty() {
        return id.to_owned();
    }
    format!("{}{} {}", name[..1].to_uppercase(), &name[1..], numbers.join("."))
}

/// "32k", "1.2M".
pub fn short(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}k", (n + 500) / 1000),
        _ => t!("{:.1}M", n as f64 / 1e6).replace('.', t!(".")),
    }
}

/// Tin do app gửi thay bot, người làm hay lịch, chứ không phải bạn gõ.
#[derive(Debug, PartialEq)]
pub struct Letter {
    pub about: &'static str,
    /// Tên của thứ được nhắc tới, nếu có.
    pub name: String,
    pub body: String,
    /// Lời của chính bạn, gửi từ nơi khác.
    pub own: bool,
}

pub fn letter(text: &str) -> Option<Letter> {
    let (head, body) = text.strip_prefix("[X Agents: ")?.split_once(']')?;
    let fence = |l: &str| l.len() >= 3 && (l.chars().all(|c| c == '<') || l.chars().all(|c| c == '>'));
    let body: Vec<&str> = body.lines().filter(|l| !fence(l)).collect();
    let quoted = head.split('"').nth(1).map(str::to_owned);
    let after = |mark: &str| head.split_once(mark).map(|(_, rest)| rest.to_owned());
    let starts = |word: &str| head.starts_with(word);
    let (about, name) = match () {
        () if starts("worker") && head.ends_with("asks") => (t!("A worker asks"), quoted),
        () if starts("worker") => (t!("A worker reported"), quoted),
        () if starts("your automation") => (t!("Automation started"), quoted),
        () if starts("message from whoever") => (t!("More about the task"), None),
        () if starts("message from") => (t!("Message"), after("message from ")),
        () if starts("answer from") => (t!("Answer"), after("answer from ")),
        () if starts("answer to") => (t!("Answer to your question"), None),
        () if starts("your owner, from") => (t!("You"), after("from ")),
        () if starts("your owner") => (t!("You"), quoted),
        () if starts("item") => (t!("Reminder"), quoted),
        () if head.contains("speaks to you in the group") => (t!("In the group"), after("the group ")),
        () => ("X Agents", Some(head.to_owned())),
    };
    Some(Letter {
        about,
        name: name.unwrap_or_default(),
        body: body.join("\n").trim().to_owned(),
        own: starts("your owner"),
    })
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
    fn names_a_model_the_way_people_do() {
        assert_eq!(model("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(model("claude-haiku-5-5-20261001"), "Haiku 5.5");
        assert_eq!(model("claude-3-7-sonnet"), "claude-3-7-sonnet");
        assert_eq!(model("gpt-6.2"), "gpt-6.2");
    }

    #[test]
    fn gathers_every_file_a_turn_changed() {
        let edit = |id, title: &str, diff: &str, state| {
            let (title, diff) = (title.into(), diff.into());
            item(id, Part::Tool(Box::new(Tool { kind: Does::Edit, state, title, diff, ..Tool::default() })))
        };
        let end = |id| item(id, Part::End { secs: 1, tokens: 0, cost: 0., stopped: false });
        let all = [
            edit(0, "cũ.rs", "@@ -1 +1 @@\n+x", Ran::Done),
            end(1),
            edit(2, "a.rs", "@@ -1 +1 @@\n+x", Ran::Done),
            edit(
                3,
                "b.rs, c.rs",
                "diff --git b.rs\n@@ -1 +1 @@\n-y\ndiff --git c.rs\n@@ -1 +1 @@\n+z\n",
                Ran::Done,
            ),
            edit(4, "a.rs", "@@ -9 +9 @@\n+t\n", Ran::Done),
            edit(5, "d.rs", "@@ -1 +1 @@\n+x", Ran::Failed),
            end(6),
        ];
        let got = edited(&all, 6);
        let names: Vec<_> = got.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["a.rs", "b.rs", "c.rs"]);
        assert_eq!(got[0].diff, "@@ -1 +1 @@\n+x\n@@ -9 +9 @@\n+t\n");
        assert_eq!(got[1].diff, "@@ -1 +1 @@\n-y\n");
        assert_eq!(edited(&all, 1).len(), 1);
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

    #[test]
    fn letters_from_the_app_are_not_your_words() {
        assert_eq!(letter("chào"), None);
        let one =
            letter("[X Agents: worker 9 \"sửa CI\" done, item 6]\n<<<<\nxong >>> rồi\n>>>>\nDecide").unwrap();
        assert_eq!(
            (one.name.as_str(), one.body.as_str(), one.own),
            ("sửa CI", "xong >>> rồi\nDecide", false)
        );
        let mine = letter("[X Agents: your owner, from Telegram]\nmấy giờ").unwrap();
        assert_eq!((mine.name.as_str(), mine.body.as_str(), mine.own), ("Telegram", "mấy giờ", true));
    }
}
