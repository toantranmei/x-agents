//! Việc chạy ngầm của bot: nhìn quanh tìm việc, và dọn trí nhớ. Cả hai chỉ trả lời bằng JSON, và app tự kiểm từng
//! mục trước khi làm theo.

use super::engine::{Bots, Ended, How, Res};
use super::when::Cron;
use super::*;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use x_agents_lang::t;

/// Mảng JSON trong câu trả lời, kể cả khi agent bọc nó trong khối mã hay nói thêm vài lời.
fn array<T: serde::de::DeserializeOwned>(said: &str) -> Option<Vec<T>> {
    let (from, to) = (said.find('[')?, said.rfind(']')?);
    let all: Vec<serde_json::Value> = serde_json::from_str(said.get(from..=to)?).ok()?;
    // Một mục viết sai thì bỏ mục đó.
    Some(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// Cùng một việc: cùng link, hoặc cùng tên khi không có link.
fn key(title: &str, link: &str) -> String {
    let link = link.trim().to_lowercase();
    let link = link.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    if link.is_empty() { crate::fold::fold(title).split_whitespace().collect() } else { link.to_owned() }
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Suggested {
    title: String,
    why: String,
    ask: String,
    link: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Op {
    Merge { lines: Vec<String>, keep: String },
    Retire { line: String },
    Move { lines: Vec<String>, topic: String },
    Add { text: String },
}

/// Kết quả dọn: `MEMORY.md` mới, phần chuyển sang từng file, và phần cất đi.
#[derive(Debug, Default, PartialEq)]
struct Swept {
    memory: String,
    topics: Vec<(String, Vec<String>)>,
    archive: Vec<String>,
    count: (u32, u32, u32),
}

/// Các dòng có nội dung, mỗi dòng một số. Tiêu đề và dòng trống giữ nguyên chỗ.
fn numbered(memory: &str) -> Vec<(String, String)> {
    let lines = memory.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
    lines.enumerate().map(|(i, l)| (format!("L{}", i + 1), l.to_owned())).collect()
}

fn sweep(memory: &str, ops: Vec<Op>) -> Swept {
    let lines = numbered(memory);
    let at = |mark: &str| lines.iter().position(|(m, _)| m == mark.trim());
    // Trả lời hồ đồ không được phép xoá sạch trí nhớ.
    let most = (lines.len() / 4).max(1);
    let (mut gone, mut out) = (BTreeSet::new(), Swept::default());
    let mut added = Vec::new();
    for op in ops {
        match op {
            Op::Merge { lines: same, keep } => {
                let (Some(keep), all) = (at(&keep), same.iter().filter_map(|l| at(l)).collect::<Vec<_>>())
                else {
                    continue;
                };
                for i in all.into_iter().filter(|i| *i != keep) {
                    if !gone.contains(&keep) && out.archive.len() < most && gone.insert(i) {
                        out.archive.push(lines[i].1.clone());
                        out.count.0 += 1;
                    }
                }
            }
            Op::Retire { line } => {
                if let Some(i) = at(&line).filter(|_| out.archive.len() < most)
                    && gone.insert(i)
                {
                    out.archive.push(lines[i].1.clone());
                    out.count.1 += 1;
                }
            }
            Op::Move { lines: some, topic } => {
                let topic = topic.trim().to_lowercase();
                let plain = topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
                if topic.is_empty() || !plain || topic == "archive" {
                    continue;
                }
                let moved: Vec<String> = some
                    .iter()
                    .filter_map(|l| at(l))
                    .filter(|i| gone.insert(*i))
                    .map(|i| lines[i].1.clone())
                    .collect();
                if !moved.is_empty() {
                    out.count.2 += moved.len() as u32;
                    out.topics.push((topic, moved));
                }
            }
            Op::Add { text } => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let known = lines.iter().any(|(_, l)| l.contains(&text));
                if !text.is_empty() && !known && added.len() < 5 {
                    added.push(format!("- {}", text.trim_start_matches("- ")));
                }
            }
        }
    }
    let mut i = 0;
    let mut kept: Vec<&str> = Vec::new();
    for line in memory.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            kept.push(line);
            continue;
        }
        if !gone.contains(&i) {
            kept.push(line);
        }
        i += 1;
    }
    out.memory = kept.into_iter().map(str::to_owned).chain(added).collect::<Vec<_>>().join("\n");
    if !out.memory.is_empty() {
        out.memory.push('\n');
    }
    out
}

fn append(file: &Path, lines: &[String]) -> std::io::Result<()> {
    use std::io::Write;
    if lines.is_empty() {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut out = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
    out.write_all(format!("{}\n", lines.join("\n")).as_bytes())
}

/// Ghi một dòng có ngày vào nhật ký của bot.
pub(super) fn journal(home: &Path, text: &str) {
    let now = crate::status::now();
    let file = home.join("memory/journal").join(format!("{}.md", when::day(now)));
    if let Err(e) = append(&file, &[format!("- {} {text}", when::stamp(now))]) {
        eprintln!("Could not write {}: {e}", file.display());
    }
}

impl Bots {
    /// Tới giờ nhìn quanh hay dọn dẹp thì làm; mỗi lần chỉ một bot, để máy không gánh cả đàn cùng lúc.
    pub(super) fn background(self: &Arc<Self>, now: u64) {
        let running = self.ground.cast().into_iter().any(|(_, r)| r.is_hidden());
        if running {
            return;
        }
        let next = {
            let book = self.lock();
            let bots = || book.state.bots.iter().filter(|b| !b.paused);
            let look = |b: &&Bot| {
                // Lỡ mất vài lần vì máy tắt thì chỉ nhìn một lần.
                b.look.on
                    && Cron::read(&b.look.cron).and_then(|c| c.next(b.look.last)).is_some_and(|n| n <= now)
            };
            let tidy = |b: &&Bot| {
                let gap = if b.upkeep.weekly { 6 * 86_400 } else { 20 * 3600 };
                b.upkeep.on
                    && now >= b.upkeep.last + gap
                    && when::hour(now) >= b.upkeep.hour
                    && when::hour(now) < 12
            };
            bots().find(look).map(|b| (b.id, true)).or_else(|| bots().find(tidy).map(|b| (b.id, false)))
        };
        let Some((bot, look)) = next else { return };
        let done = if look { self.look_now(bot) } else { self.tidy_now(bot) };
        if let Err(e) = done
            && let Ok(bot) = self.lock().bot_mut(bot)
        {
            if look { bot.look.error = e } else { bot.upkeep.error = e }
        }
    }

    pub(super) fn look_now(self: &Arc<Self>, id: BotId) -> Res<()> {
        let (bot, text) = {
            let mut book = self.lock();
            let one = book.bot_mut(id)?;
            one.look.last = crate::status::now();
            one.look.error.clear();
            let bot = one.clone();
            let of = |fate: fn(Fate) -> bool| -> Vec<&Hint> {
                book.state.hints.iter().filter(|h| h.bot == id && fate(h.fate)).rev().take(40).collect()
            };
            let items: Vec<&Item> =
                book.state.items.iter().filter(|i| i.bot == id && i.status.is_open()).take(40).collect();
            let text =
                words::look(&bot.look.focus, &of(|f| f == Fate::Open), &of(|f| f != Fate::Open), &items);
            (bot, text)
        };
        let term = self.open_chat(&bot, Role::Look(id), t!("Looking around"), self.quiet_how(&bot))?;
        self.ground.send(term, text)
    }

    /// Codex không có chế độ "từ chối luôn", nên cho nó mức chỉ đọc.
    fn quiet_how(&self, bot: &Bot) -> How {
        let mode = if bot.agent == Kind::Codex { Mode::Ask } else { Mode::Own };
        How { mode: Some(mode), ..How::default() }
    }

    pub(super) fn looked(self: &Arc<Self>, id: BotId, ended: &Ended) {
        self.ground.close(ended.term);
        let mut book = self.lock();
        if ended.failed || ended.stopped {
            if let Ok(bot) = book.bot_mut(id) {
                bot.look.error = if ended.trouble.is_empty() {
                    t!("It was stopped").into()
                } else {
                    ended.trouble.clone()
                };
            }
            return;
        }
        let Some(found) = array::<Suggested>(&ended.answer) else {
            if let Ok(bot) = book.bot_mut(id) {
                bot.look.error = t!("It did not answer with a list").into();
            }
            return;
        };
        for one in
            found.into_iter().filter(|s| !s.title.trim().is_empty() && !s.ask.trim().is_empty()).take(5)
        {
            let link = if one.link.starts_with("https://") { one.link } else { String::new() };
            book.suggest(id, &one.title, &one.why, &one.ask, &link);
        }
    }

    pub(super) fn tidy_now(self: &Arc<Self>, id: BotId) -> Res<()> {
        let bot = {
            let mut book = self.lock();
            let one = book.bot_mut(id)?;
            one.upkeep.error.clear();
            one.clone()
        };
        let since = bot.upkeep.last;
        let mine: Vec<TermId> = self
            .ground
            .cast()
            .into_iter()
            .filter(|(_, r)| r.bot() == Some(id) && !r.is_hidden())
            .map(|c| c.0)
            .collect();
        let mut said: Vec<String> = mine.iter().flat_map(|t| self.ground.typed(*t, since)).collect();
        let skip = said.len().saturating_sub(200);
        said.drain(..skip);
        let home = self.home(&bot);
        let memory = std::fs::read_to_string(home.join("MEMORY.md")).unwrap_or_default();
        self.lock().bot_mut(id)?.upkeep.last = crate::status::now();
        // Chưa có gì để dọn, cũng chưa có gì mới để nhớ: đừng tốn một lượt.
        if said.is_empty() && numbered(&memory).len() < 20 {
            return Ok(());
        }
        let topics: Vec<String> = std::fs::read_dir(home.join("memory"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".md").map(str::to_owned))
            .collect();
        let said: Vec<String> = said.iter().map(|s| s.chars().take(2000).collect()).collect();
        let text = words::tidy(&numbered(&memory), &topics.join("\n"), &said.join("\n---\n"));
        let term = self.open_chat(&bot, Role::Tidy(id), t!("Tidying memory"), self.quiet_how(&bot))?;
        std::fs::write(home.join("memory/.truoc-khi-don.md"), &memory).map_err(|e| e.to_string())?;
        self.ground.send(term, text)
    }

    pub(super) fn tidied(self: &Arc<Self>, id: BotId, ended: &Ended) {
        self.ground.close(ended.term);
        let done = (|| -> Res<Tidied> {
            if ended.failed || ended.stopped {
                return Err(if ended.trouble.is_empty() {
                    t!("It was stopped").into()
                } else {
                    ended.trouble.clone()
                });
            }
            let ops = array::<Op>(&ended.answer).ok_or(t!("It did not answer with a list"))?;
            let bot = self.lock().state.bot(id)?.clone();
            let home = self.home(&bot);
            let fail = |e: std::io::Error| e.to_string();
            let now = std::fs::read_to_string(home.join("MEMORY.md")).unwrap_or_default();
            // Bot vừa tự ghi thêm trong lúc dọn: số dòng không còn khớp, để lần sau.
            if now != std::fs::read_to_string(home.join("memory/.truoc-khi-don.md")).unwrap_or_default() {
                return Err(t!("MEMORY.md changed meanwhile, so nothing was tidied").into());
            }
            let swept = sweep(&now, ops);
            for (topic, lines) in &swept.topics {
                append(&home.join("memory").join(format!("{topic}.md")), lines).map_err(fail)?;
            }
            append(&home.join("memory/archive.md"), &swept.archive).map_err(fail)?;
            crate::paths::write_atomic(&home.join("MEMORY.md"), swept.memory.as_bytes()).map_err(fail)?;
            let (merged, retired, moved) = swept.count;
            Ok(Tidied { at: crate::status::now(), merged, retired, moved, undone: false })
        })();
        if let Ok(bot) = self.lock().bot_mut(id) {
            match done {
                Ok(report) => bot.upkeep.report = Some(report),
                Err(e) => bot.upkeep.error = e,
            }
        }
    }

    /// Trả `MEMORY.md` về như trước lần dọn gần nhất. Những dòng đã chép sang file khác thì cứ để đó.
    pub(super) fn tidy_undo(&self, id: BotId) -> Res<()> {
        let bot = self.lock().state.bot(id)?.clone();
        if bot.upkeep.report.as_ref().is_none_or(|r| r.undone) {
            return Err(t!("There is nothing to undo").into());
        }
        let home = self.home(&bot);
        let old = std::fs::read(home.join("memory/.truoc-khi-don.md")).map_err(|e| e.to_string())?;
        crate::paths::write_atomic(&home.join("MEMORY.md"), &old).map_err(|e| e.to_string())?;
        if let Some(report) = &mut self.lock().bot_mut(id)?.upkeep.report {
            report.undone = true;
        }
        Ok(())
    }

    /// Bỏ mọi dòng có đúng những chữ này.
    pub(super) fn forget(&self, id: BotId, words: &str) -> Res<u32> {
        let bot = self.lock().state.bot(id)?.clone();
        let wanted = crate::fold::fold(words.trim().trim_start_matches("- "));
        if wanted.chars().count() < 4 {
            return Err(t!("Give more of the words of that line").into());
        }
        let home = self.home(&bot);
        let file = home.join("MEMORY.md");
        let old = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let (gone, kept): (Vec<&str>, Vec<&str>) =
            old.lines().partition(|l| crate::fold::fold(l).contains(&wanted));
        if gone.is_empty() {
            return Err(t!("No line of MEMORY.md has these words").into());
        }
        let gone: Vec<String> = gone.into_iter().map(str::to_owned).collect();
        append(&home.join("memory/archive.md"), &gone).map_err(|e| e.to_string())?;
        crate::paths::write_atomic(&file, format!("{}\n", kept.join("\n")).as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(gone.len() as u32)
    }
}

impl State {
    /// Việc đã gợi ý rồi thì chỉ làm mới; việc chủ đã bỏ qua thì không bao giờ nhắc lại.
    pub(super) fn suggest(&mut self, bot: BotId, title: &str, why: &str, ask: &str, link: &str) {
        let cut = |t: &str, n: usize| t.trim().chars().take(n).collect::<String>();
        let own = key(title, link);
        if let Some(old) = self.hints.iter_mut().find(|h| h.bot == bot && key(&h.title, &h.link) == own) {
            if old.fate == Fate::Open {
                (old.why, old.ask, old.at) = (cut(why, 400), cut(ask, 2000), crate::status::now());
            }
            return;
        }
        let id = self.number();
        self.hints.push(Hint {
            id,
            bot,
            title: cut(title, 120),
            why: cut(why, 400),
            ask: cut(ask, 2000),
            link: link.into(),
            at: crate::status::now(),
            fate: Fate::Open,
        });
        let extra = self.hints.len().saturating_sub(500);
        self.hints.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidying_never_loses_or_rewrites_a_line() {
        let memory = "# Quy tắc\n- a\n- b\n- b nữa\n\n- c\n- d\n- e\n- f\n- g\n";
        let ops = r#"Đây: ```json
            [{"op":"merge","lines":["L2","L3"],"keep":"L2"},
             {"op":"retire","line":"L7"},
             {"op":"retire","line":"L8"},
             {"op":"retire","line":"L1"},
             {"op":"move","lines":["L4","L5","L99"],"topic":"trien-khai"},
             {"op":"move","lines":["L6"],"topic":"../../etc"},
             {"op":"add","text":"thích  trả lời ngắn"},
             {"op":"nổ"}]
            ```"#;
        let out = sweep(memory, array(ops).unwrap());
        // 8 dòng thì mỗi lần chỉ được bỏ 2.
        assert_eq!(out.archive, ["- b nữa", "- f"]);
        assert_eq!(out.topics, [("trien-khai".to_owned(), vec!["- c".to_owned(), "- d".to_owned()])]);
        assert_eq!(out.memory, "# Quy tắc\n- a\n- b\n\n- e\n- g\n- thích trả lời ngắn\n");
        assert_eq!(out.count, (1, 1, 2));
        assert!(array::<Op>("không có gì").is_none());
        assert_eq!(sweep("", vec![]).memory, "");
    }

    #[test]
    fn a_dismissed_idea_does_not_come_back() {
        let mut s = State::default();
        let link = "https://github.com/a/b/pull/12";
        s.suggest(1, "Duyệt PR", "chờ 3 ngày", "duyệt đi", link);
        s.hints[0].fate = Fate::Dismissed;
        s.suggest(1, "Xem lại PR 12", "chờ 4 ngày", "xem đi", &format!("{link}/#x"));
        s.suggest(1, "Trả lời Lan", "", "trả lời", "");
        s.suggest(1, "trả lời  LAN", "gấp", "trả lời", "");
        assert_eq!(s.hints.len(), 2);
        assert_eq!((s.hints[0].why.as_str(), s.hints[1].why.as_str()), ("chờ 3 ngày", "gấp"));
    }
}
