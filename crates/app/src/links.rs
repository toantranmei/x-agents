//! Tìm liên kết và đường dẫn trong chữ mà terminal đang hiện.
//!
//! Chương trình bên trong không nói đâu là liên kết, chỉ in ra chữ: có thể dính dấu câu, bị ngắt giữa chừng khi hết
//! dòng, hoặc nằm trong một ô của bảng. Đường dẫn thì đưa ra nhiều cách đọc, rồi hỏi máy đó xem cách nào có thật.

use crate::ask::ask;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::Arc;
use x_agents_core::client::Client;
use x_agents_core::files::Spot;
use x_agents_core::pictures::Picture;
use x_agents_core::proto::{Reply, Request, TermId};
use x_agents_lang::t;

/// Bấm thường vào một liên kết thì làm gì. Giữ ⌘ hoặc Ctrl thì luôn mở.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Click {
    /// Hiện các lựa chọn.
    #[default]
    Ask,
    Open,
    /// Chỉ mở khi giữ ⌘ hoặc Ctrl.
    Held,
}

/// Mở một liên kết theo cách nào.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Ask,
    /// Lựa chọn đứng đầu.
    Open,
    /// Lựa chọn đứng thứ hai.
    Other,
}

thread_local! {
    static CLICK: Cell<Click> = const { Cell::new(Click::Ask) };
    static PACE: Cell<f32> = const { Cell::new(1.) };
}

/// Hệ số tốc độ cuộn người dùng chọn.
pub fn pace() -> f32 {
    PACE.get()
}

pub fn set_pace(pace: f32) {
    PACE.set(pace);
}

pub fn click() -> Click {
    CLICK.get()
}

pub fn set_click(click: Click) {
    CLICK.set(click);
}

/// Tổ hợp để mở thẳng, hoặc mở theo lựa chọn thứ hai.
pub fn keys(other: bool) -> &'static str {
    match (cfg!(target_os = "macos"), other) {
        (true, false) => t!("⌘ click"),
        (true, true) => t!("⇧⌘ click"),
        (false, false) => t!("Ctrl+click"),
        (false, true) => t!("Ctrl+Shift+click"),
    }
}

/// Nửa sau của một ký tự rộng: không phải chữ, cũng không phải khoảng trắng.
pub const FILLER: char = '\0';

/// Một hàng trên màn hình, mỗi ô một ký tự.
pub struct Row {
    pub chars: Vec<char>,
    /// Hết chỗ nên terminal tự viết tiếp xuống hàng dưới.
    pub flows: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(String),
    /// Địa chỉ để một app khác mở, như `vscode://` hay `obsidian://`.
    App(String),
    File(Place),
    /// Ảnh vẽ ngay trong terminal.
    Picture(Box<Picture>),
}

/// Chữ trông như đường dẫn, và mọi cách đọc nó.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub readings: Vec<Reading>,
    /// Cách đọc nên tin nhất khi chưa hỏi được ai.
    pub best: usize,
    /// Nó là file nào, sau khi đã hỏi.
    pub spot: Option<Spot>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub name: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    cells: Vec<Strip>,
}

/// Một đoạn ô liền nhau: hàng, từ cột, tới trước cột.
pub type Strip = (usize, usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub target: Target,
    pub cells: Vec<Strip>,
    /// Chương trình tự khai, không phải đoán từ chữ.
    pub declared: bool,
}

impl Link {
    fn new(target: Target, cells: Vec<Strip>) -> Self {
        Self { target, cells, declared: false }
    }

    /// Đổi số hàng của mọi đoạn; `None` thì bỏ đoạn đó.
    pub fn move_rows(&mut self, to: impl Fn(usize) -> Option<usize>) {
        let shift = |cells: &mut Vec<Strip>| {
            *cells = cells.iter().filter_map(|&(row, a, b)| Some((to(row)?, a, b))).collect();
        };
        shift(&mut self.cells);
        if let Target::File(place) = &mut self.target {
            place.readings.iter_mut().for_each(|r| shift(&mut r.cells));
        }
    }

    /// Những ô cần gạch chân.
    pub fn cells(&self) -> &[Strip] {
        match &self.target {
            Target::File(place) if !place.reading().cells.is_empty() => &place.reading().cells,
            _ => &self.cells,
        }
    }
}

impl Place {
    /// Từ chữ của người khác đưa, như trong tin nhắn.
    pub fn of(text: &str) -> Self {
        let text = text.strip_prefix("file://").map_or_else(|| text.to_owned(), |_| file_name(text));
        Self { readings: vec![reading(&text, "")], ..Self::default() }
    }

    pub fn reading(&self) -> &Reading {
        &self.readings[self.spot.as_ref().map_or(self.best, |s| s.which).min(self.readings.len() - 1)]
    }

    pub fn names(&self) -> Vec<String> {
        self.readings.iter().map(|r| r.name.clone()).collect()
    }
}

/// Hỏi máy của terminal đó xem đây là file nào. Lỗi khi máy đó còn dùng bản cũ, chưa biết trả lời.
pub async fn look(
    client: &Arc<Client>,
    term: TermId,
    home: std::path::PathBuf,
    names: Vec<String>,
) -> Result<Option<Spot>, String> {
    match ask(client, Request::FileSpot { term, place: home, names }).await? {
        Reply::Spot { spot } => Ok(spot),
        _ => Ok(None),
    }
}

/// Liên kết do chương trình tự khai (OSC 8).
pub fn declared(uri: &str) -> Option<Target> {
    let (scheme, _) = uri.split_once(':')?;
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => Some(Target::Web(uri.to_owned())),
        "file" => Some(Target::File(Place::of(uri))),
        _ => app(uri).then(|| Target::App(uri.to_owned())),
    }
}

/// Địa chỉ mở được bằng app khác. Loại chạy mã thì không.
fn app(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once(':') else { return false };
    let name = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(name)
        && !["javascript", "data", "vbscript", "file"].contains(&scheme.to_ascii_lowercase().as_str())
        && (rest.starts_with("//") && rest.len() > 2 || scheme == "mailto")
}

/// Thứ nằm dưới ô (`row`, `col`).
pub fn at(rows: &[Row], row: usize, col: usize) -> Option<Link> {
    let flat = Flat::around(rows, row, col)?;
    let hit = flat.at.iter().position(|&(r, c)| r == row && c == col)?;
    if let Some((from, to)) = address(&flat.text, hit) {
        let text: String = flat.text[from..to].iter().collect();
        let cells = flat.cells(from, to);
        return match declared(&text)? {
            Target::File(mut place) => {
                place.readings[0].cells = cells;
                Some(Link::new(Target::File(place), Vec::new()))
            }
            target => Some(Link::new(target, cells)),
        };
    }
    let place = place(rows, &flat, hit)?;
    Some(Link::new(Target::File(place), Vec::new()))
}

// ── Ghép các hàng ──

#[derive(Clone, Copy, PartialEq)]
enum Join {
    No,
    /// Terminal tự xuống hàng.
    Flow,
    /// Chương trình tự ngắt một từ dài.
    Cut,
}

/// Chữ liền mạch quanh con trỏ, kèm ô của từng ký tự.
struct Flat {
    text: Vec<char>,
    at: Vec<(usize, usize)>,
    /// Chỗ hai hàng được ghép theo phỏng đoán.
    cuts: Vec<usize>,
    lane: Lane,
}

/// Phần của hàng đang xét: cả hàng, hoặc một ô của bảng.
#[derive(Clone, Copy)]
struct Lane {
    from: usize,
    to: usize,
    left: Option<char>,
    right: Option<char>,
}

/// Xét chừng này hàng về mỗi phía.
pub const FAR: usize = 24;

fn frame(c: char) -> bool {
    ('\u{2500}'..='\u{259f}').contains(&c)
}

fn blank(c: char) -> bool {
    c.is_whitespace() || c.is_control() && c != FILLER
}

impl Lane {
    fn at(rows: &[Row], row: usize, col: usize) -> Option<Self> {
        let chars = &rows[row].chars;
        // `|` chỉ là vạch bảng khi hàng gần đó cũng có nó ở đúng cột này.
        let near = |i: usize| rows.get(i).is_some_and(|r| r.chars.get(col).is_some());
        let lined = |c: usize| {
            let same = |i: usize| rows.get(i).is_some_and(|r| matches!(r.chars.get(c), Some('|' | '+')));
            frame(chars[c]) || chars[c] == '|' && (same(row + 1) || row > 0 && same(row - 1))
        };
        if !near(row) || lined(col) {
            return None;
        }
        let left = (0..col).rev().find(|&c| lined(c));
        let right = (col + 1..chars.len()).find(|&c| lined(c));
        Some(Self {
            from: left.map_or(0, |c| c + 1),
            to: right.unwrap_or(chars.len()),
            left: left.map(|c| chars[c]),
            right: right.map(|c| chars[c]),
        })
    }

    fn whole(self) -> bool {
        self.left.is_none() && self.right.is_none()
    }

    /// Hàng này có cùng vạch ở hai bên không.
    fn holds(&self, row: &Row) -> bool {
        let side = |mark: Option<char>, at: usize| mark.is_none_or(|m| row.chars.get(at) == Some(&m));
        self.left.is_none_or(|m| self.from > 0 && row.chars.get(self.from - 1) == Some(&m))
            && side(self.right, self.to)
    }

    /// Phần có chữ của hàng, trong khoảng này.
    fn ink(&self, row: &Row) -> Option<(usize, usize)> {
        let part = row.chars.get(self.from..self.to.min(row.chars.len()))?;
        let from = part.iter().position(|c| !blank(*c))?;
        let to = part.iter().rposition(|c| !blank(*c))?;
        Some((self.from + from, self.from + to + 1))
    }

    /// Hàng này đã viết hết chỗ, nên từ cuối có thể bị ngắt.
    fn full(&self, rows: &[Row], row: usize) -> bool {
        let Some((_, end)) = self.ink(&rows[row]) else { return false };
        if self.right.is_some() {
            return self.to - end <= 1;
        }
        if end + 14 < self.to {
            return false;
        }
        // Có hàng cùng đoạn viết xa hơn nghĩa là chỗ này chưa phải mép.
        let farther = |i: usize| {
            let ink = self.ink(&rows[i]).filter(|&(from, _)| !frame(rows[i].chars[from]));
            ink.map(|(_, to)| to > end)
        };
        let up = (0..row).rev().take(8).map_while(farther).any(|x| x);
        let down = (row + 1..rows.len()).take(8).map_while(farther).any(|x| x);
        !up && !down
    }
}

/// Từ cuối hàng trên và từ đầu hàng dưới có phải hai nửa của một từ không.
fn halves(above: &[char], below: &[char]) -> bool {
    let a = above.iter().rposition(|c| blank(*c)).map_or(above, |i| &above[i + 1..]);
    let b = below.iter().position(|c| blank(*c)).map_or(below, |i| &below[..i]);
    let (Some(&last), Some(&first)) = (a.last(), b.first()) else { return false };
    let more = b.len() < below.len();
    let text: String = b.iter().collect();
    let letters = b.iter().all(|c| c.is_alphabetic());
    let dotted = last == '.' && !(first.is_ascii_lowercase() || first.is_ascii_digit());
    // Nửa trên phải ra dáng một địa chỉ, hoặc dài tới mức chiếm cả hàng.
    (a.iter().any(|c| "/\\".contains(*c)) || a.len() == above.len())
        && !text.contains("://")
        && !text.starts_with("HTTP/")
        && !dotted
        && !"\"'`<>()[]{},;:!…".contains(last)
        && !"\"'`<>([{•●⏺⎿*>$❯".contains(first)
        && !cjk(first)
        && !(letters && (more || first.is_uppercase()))
}

impl Flat {
    fn around(rows: &[Row], row: usize, col: usize) -> Option<Self> {
        let flows = rows.get(row)?.flows || row > 0 && rows[row - 1].flows;
        let all = Lane { from: 0, to: rows[row].chars.len(), left: None, right: None };
        let lane = if flows { all } else { Lane::at(rows, row, col)? };
        let join = |i: usize| {
            if i + 1 >= rows.len() {
                return Join::No;
            }
            if rows[i].flows {
                return if lane.whole() { Join::Flow } else { Join::No };
            }
            if !lane.holds(&rows[i]) || !lane.holds(&rows[i + 1]) || !lane.full(rows, i) {
                return Join::No;
            }
            let (Some((a, b)), Some((c, d))) = (lane.ink(&rows[i]), lane.ink(&rows[i + 1])) else {
                return Join::No;
            };
            if halves(&rows[i].chars[a..b], &rows[i + 1].chars[c..d]) { Join::Cut } else { Join::No }
        };
        let first = (row.saturating_sub(FAR)..row).rev().take_while(|&i| join(i) != Join::No).last();
        let last = (row..row + FAR).take_while(|&i| join(i) != Join::No).last().map_or(row, |i| i + 1);
        let mut flat = Self { text: Vec::new(), at: Vec::new(), cuts: Vec::new(), lane };
        let mut above = Join::No;
        for (i, line) in rows.iter().enumerate().take(last + 1).skip(first.unwrap_or(row)) {
            let below = if i < last { join(i) } else { Join::No };
            let (from, to) = lane.ink(line).unwrap_or((lane.from, lane.from));
            let from = if above == Join::Cut { from } else { lane.from };
            let to = if below == Join::Cut { to } else { lane.to };
            if above == Join::Cut {
                flat.cuts.push(flat.text.len());
            }
            for c in from..to.min(line.chars.len()) {
                flat.text.push(line.chars[c]);
                flat.at.push((i, c));
            }
            above = below;
        }
        Some(flat)
    }

    fn cells(&self, from: usize, to: usize) -> Vec<Strip> {
        let mut out: Vec<Strip> = Vec::new();
        for &(row, col) in &self.at[from..to] {
            match out.last_mut() {
                Some((r, _, end)) if *r == row && *end == col => *end += 1,
                _ => out.push((row, col, col + 1)),
            }
        }
        out
    }
}

// ── Địa chỉ ──

fn cjk(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Không bao giờ thuộc về một địa chỉ.
fn stops(c: char) -> bool {
    blank(c)
        || frame(c)
        || "\"'<>`|\\^“”‘’…".contains(c)
        || matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}'
            | '\u{ff3b}'..='\u{ff3d}' | '\u{ff5b}'..='\u{ff65}')
}

/// Địa chỉ có `://` chứa vị trí `hit`.
fn address(text: &[char], hit: usize) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 3 < text.len() {
        if text[i..i + 3] != [':', '/', '/'] {
            i += 1;
            continue;
        }
        let name = |c: &char| c.is_ascii_alphanumeric() || "+-.".contains(*c);
        let mut from = text[..i].iter().rposition(|c| !name(c)).map_or(0, |p| p + 1);
        from += text[from..i].iter().position(char::is_ascii_alphabetic).unwrap_or(i - from);
        // Chữ dính ngay trước `http` không phải tên giao thức.
        let word: String = text[from..i].iter().collect();
        for known in ["https", "http", "file"] {
            if word.len() > known.len() && word.ends_with(known) {
                from = i - known.len();
                break;
            }
        }
        let to = address_end(text, i + 3);
        if i - from > 1 && to > i + 3 && (from..to).contains(&hit) {
            return Some((from, to));
        }
        i = to.max(i + 3);
    }
    None
}

fn address_end(text: &[char], from: usize) -> usize {
    let mut open: Vec<char> = Vec::new();
    let mut at = from;
    while at < text.len() {
        let c = text[at];
        if stops(c) {
            break;
        }
        match c {
            '(' | '[' | '{' => open.push(c),
            // Dấu đóng không có dấu mở thì thuộc về câu văn: `(xem https://a.b)và`.
            ')' | ']' | '}' => {
                let pair = if c == ')' {
                    '('
                } else if c == ']' {
                    '['
                } else {
                    '{'
                };
                match open.iter().rposition(|o| *o == pair) {
                    Some(i) => open.truncate(i),
                    None => break,
                }
            }
            // `https://a.b/c查看` là địa chỉ rồi tới câu văn, còn `/wiki/日本` thì không.
            c if cjk(c) && at > from => {
                let before = text[from..at].iter().rev().find(|c| **c != FILLER);
                if before.is_some_and(|b| b.is_ascii_alphanumeric()) {
                    break;
                }
            }
            _ => {}
        }
        at += 1;
    }
    trim(text, from, at)
}

/// Bỏ dấu câu ở cuối, và dấu mở ngoặc chưa kịp đóng.
fn trim(text: &[char], from: usize, mut to: usize) -> usize {
    while to > from && ".,;:!?*~([{\0".contains(text[to - 1]) {
        // Nửa sau của chữ rộng đứng cuối thì giữ.
        if text[to - 1] == FILLER && to - 1 > from && !".,;:!?".contains(text[to - 2]) {
            break;
        }
        to -= 1;
    }
    to
}

// ── Đường dẫn ──

fn place(rows: &[Row], flat: &Flat, hit: usize) -> Option<Place> {
    let text = &flat.text;
    let mut place = Place::default();
    let mut add = |from: usize, to: usize, name: Option<String>| {
        let to = trim(text, from, to);
        if !(from..to).contains(&hit) {
            return false;
        }
        let word = name.unwrap_or_else(|| clean(&text[from..to]));
        let after: String = text[to..text.len().min(to + 24)].iter().collect();
        let mut read = reading(&word, &after);
        if !shaped(&read) || place.readings.iter().any(|r| r.name == read.name) {
            return false;
        }
        read.cells = flat.cells(from, to);
        place.readings.push(read);
        true
    };

    if let Some((from, to)) = quoted(text, hit) {
        add(from, to, None);
    }
    // `src/{cũ => mới}/a.rs` của git: file giờ mang tên mới.
    if let Some((from, to, names)) = renamed(text, hit) {
        for name in names {
            add(from, to, Some(name));
        }
    }
    let part = |i: usize| {
        let c = text[i];
        // `\ ` là khoảng trắng nằm trong tên.
        let kept = c == ' ' && i > 0 && text[i - 1] == '\\' && text.get(i + 1).is_some_and(|c| !blank(*c));
        kept || !blank(c) && !frame(c) && !"\"'<>`“”‘’…".contains(c) && !(c == '|')
    };
    if !part(hit) {
        return (!place.readings.is_empty()).then_some(place);
    }
    let from = (0..hit).rev().find(|&i| !part(i)).map_or(0, |i| i + 1);
    let to = (hit..text.len()).find(|&i| !part(i)).unwrap_or(text.len());
    // `/Users/toan/Du An/a.rs` không có dấu nháy: thử nối thêm vài từ hai bên.
    for (a, b) in spaced(text, from, to) {
        add(a, b, None);
    }
    let (wide_from, wide_to) = balanced(text, from, to, hit);
    add(wide_from, wide_to, None);
    // Phần trong cùng, không lấy dấu ngoặc nào: `Update(src/a.rs)`.
    let bare = |c: char| "()[]{}*,;=⏺⎿•●".contains(c) || cjk(c);
    let inner_from = (from..hit).rev().find(|&i| bare(text[i])).map_or(from, |i| i + 1);
    let inner_to = (hit..to).find(|&i| bare(text[i])).unwrap_or(to);
    let strict = add(inner_from, inner_to, None);
    // Hai hàng được ghép theo phỏng đoán thì thử cả khi không ghép.
    let above = flat.cuts.iter().rev().find(|&&c| c <= hit && c > inner_from).copied();
    let below = flat.cuts.iter().find(|&&c| c > hit && c < inner_to).copied();
    if above.or(below).is_some() {
        add(above.unwrap_or(inner_from), below.unwrap_or(inner_to), None);
    }
    place.best = if strict {
        place.readings.iter().position(|r| r.name == word(text, inner_from, inner_to))?
    } else {
        0
    };
    // Tên có khoảng trắng trong dấu nháy, bị xuống hàng đúng ở khoảng trắng.
    let (row, col) = flat.at[hit];
    for (name, cells) in wrapped_quote(rows, flat.lane, row, col) {
        let mut read = reading(&name, "");
        read.cells = cells;
        place.readings.insert(0, read);
        place.best += 1;
    }
    (!place.readings.is_empty()).then_some(place)
}

fn word(text: &[char], from: usize, to: usize) -> String {
    reading(&clean(&text[from..trim(text, from, to)]), "").name
}

fn clean(text: &[char]) -> String {
    let text: String = text.iter().filter(|c| **c != FILLER).collect();
    text.replace("\\ ", " ")
}

/// Khoảng nằm giữa một cặp dấu nháy quanh `hit`.
fn quoted(text: &[char], hit: usize) -> Option<(usize, usize)> {
    "\"'`".chars().find_map(|mark| {
        let from = text[..hit].iter().rposition(|c| *c == mark)? + 1;
        let to = hit + text[hit..].iter().position(|c| *c == mark)?;
        // Nháy đóng của chữ trước không phải nháy mở của chữ này.
        let opens = from < 2 || !text[from - 2].is_alphanumeric();
        let ink = to > from && !blank(text[from]) && !blank(text[to - 1]);
        (opens && ink && to - from < 400).then_some((from, to))
    })
}

fn wrapped_quote(rows: &[Row], lane: Lane, row: usize, col: usize) -> Vec<(String, Vec<Strip>)> {
    let near = row.saturating_sub(3)..(row + 4).min(rows.len());
    let ink = |i: usize| lane.ink(&rows[i]).filter(|_| lane.holds(&rows[i]) && !rows[i].flows);
    let Some(here) = ink(row).filter(|&(a, b)| (a..b).contains(&col)) else { return Vec::new() };
    let first = (near.start..row).rev().take_while(|&i| ink(i).is_some()).last().unwrap_or(row);
    let last = (row..near.end).take_while(|&i| ink(i).is_some()).last().unwrap_or(row);
    let (mut text, mut at, mut hit) = (Vec::new(), Vec::new(), 0);
    for (i, line) in rows.iter().enumerate().take(last + 1).skip(first) {
        let (from, to) = if i == row { here } else { ink(i).unwrap_or_default() };
        if i > first {
            text.push(' ');
            at.push(None);
        }
        for c in from..to {
            if (i, c) == (row, col) {
                hit = text.len();
            }
            text.push(line.chars[c]);
            at.push(Some((i, c)));
        }
    }
    let Some((from, to)) = quoted(&text, hit) else { return Vec::new() };
    let breaks: Vec<usize> = (from..to).filter(|&i| at[i].is_none()).collect();
    let inside: String = text[from..to].iter().collect();
    let rooted = inside.starts_with(['/', '~', '.']) || inside.as_bytes().get(1) == Some(&b':');
    if breaks.is_empty() || !rooted || !inside.contains(['/', '\\']) {
        return Vec::new();
    }
    let mut cells: Vec<Strip> = Vec::new();
    for (row, col) in at[from..to].iter().flatten().copied() {
        match cells.last_mut() {
            Some((r, _, end)) if *r == row && *end == col => *end += 1,
            _ => cells.push((row, col, col + 1)),
        }
    }
    let whole = clean(&text[from..to]);
    let glued: Vec<char> = (from..to).filter(|i| !breaks.contains(i)).map(|i| text[i]).collect();
    vec![(clean(&glued), cells.clone()), (whole, cells)]
}

/// Các khoảng dài hơn từ đang trỏ, bắt đầu bằng một đường dẫn từ gốc; dài đứng trước.
fn spaced(text: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    const WORDS: usize = 4;
    let word = |c: char| !blank(c) && !frame(c) && !"\"'<>`|".contains(c);
    let mut starts = vec![from];
    let mut at = from;
    while starts.len() < WORDS && at > 1 && text[at - 1] == ' ' && word(text[at - 2]) {
        at = text[..at - 1].iter().rposition(|c| !word(*c)).map_or(0, |i| i + 1);
        starts.push(at);
    }
    let mut ends = vec![to];
    let mut at = to;
    while ends.len() < WORDS && at + 1 < text.len() && text[at] == ' ' && word(text[at + 1]) {
        at = text[at + 1..].iter().position(|c| !word(*c)).map_or(text.len(), |i| at + 1 + i);
        ends.push(at);
    }
    let rooted = |i: usize| match text[i] {
        '/' | '~' => text.get(i + 1).is_some_and(|c| !blank(*c)),
        c => {
            c.is_ascii_alphabetic()
                && text.get(i + 1) == Some(&':')
                && matches!(text.get(i + 2), Some('/' | '\\'))
        }
    };
    let mut out = Vec::new();
    for &a in starts.iter().filter(|&&a| rooted(a)) {
        out.extend(ends.iter().filter(|&&b| (a, b) != (from, to)).map(|&b| (a, b)));
    }
    out.sort_by_key(|(a, b)| std::cmp::Reverse(b - a));
    out
}

/// Bỏ dấu ngoặc lẻ ở hai đầu, giữ dấu có đủ cặp: `app/[id]/(nhóm)/page.tsx`.
fn balanced(text: &[char], mut from: usize, mut to: usize, hit: usize) -> (usize, usize) {
    let count = |a: usize, b: usize, c: char| text[a..b].iter().filter(|x| **x == c).count();
    loop {
        let before = (from, to);
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            if from < hit && text[from] == open && count(from, to, open) > count(from, to, close) {
                from += 1;
            }
            if to > hit + 1 && text[to - 1] == close && count(from, to, close) > count(from, to, open) {
                to -= 1;
            }
            // `(src/a.rs)` cả cặp nằm ngoài cùng thì cũng không thuộc về tên.
            if from < hit && to > hit + 1 && text[from] == open && text[to - 1] == close {
                (from, to) = (from + 1, to - 1);
            }
        }
        if (from, to) == before {
            return before;
        }
    }
}

/// `trước{cũ => mới}sau`, và tên file của nó: mới trước, cũ sau.
fn renamed(text: &[char], hit: usize) -> Option<(usize, usize, [String; 2])> {
    let arrow = [' ', '=', '>', ' '];
    let near = hit.saturating_sub(200);
    let mid = (near..text.len().min(hit + 200)).find(|&i| {
        text[i..].starts_with(&arrow) || i > 0 && text[i - 1] == '{' && text[i..].starts_with(&arrow[1..])
    })?;
    let open = text[..mid].iter().rposition(|c| *c == '{')?;
    let close = mid + text[mid..].iter().position(|c| *c == '}')?;
    let from = text[..open].iter().rposition(|c| blank(*c)).map_or(0, |i| i + 1);
    let to = text[close..].iter().position(|c| blank(*c)).map_or(text.len(), |i| close + i);
    let all: String = text[open + 1..close].iter().collect();
    let (old, new) = all.split_once("=>")?;
    let name = |middle: &str| {
        let (head, tail) = (clean(&text[from..open]), clean(&text[close + 1..to]));
        format!("{head}{}{tail}", middle.trim()).replace("//", "/")
    };
    (from..to).contains(&hit).then(|| (from, to, [name(new), name(old)]))
}

/// Có đáng để hỏi không: có dấu `/`, có đuôi file, có số dòng, hoặc là tên file quen thuộc không đuôi.
fn shaped(read: &Reading) -> bool {
    const KNOWN: &[&str] = &[
        "Makefile",
        "Dockerfile",
        "Containerfile",
        "Justfile",
        "justfile",
        "Gemfile",
        "Rakefile",
        "Procfile",
        "Fastfile",
        "Jenkinsfile",
        "Vagrantfile",
        "Brewfile",
        "Podfile",
        "Caddyfile",
        "Tiltfile",
        "LICENSE",
        "README",
        "CHANGELOG",
        "CODEOWNERS",
        "BUILD",
        "WORKSPACE",
        "makefile",
        "NOTICE",
        "AUTHORS",
    ];
    let name = read.name.as_str();
    if name.starts_with("//") || name.starts_with("\\\\") || name.len() > 1024 {
        return false;
    }
    if name.contains(['/', '\\']) {
        return name.chars().any(char::is_alphanumeric);
    }
    let tail = name.rsplit_once('.').is_some_and(|(stem, end)| {
        let plain =
            end.chars().all(|c| c.is_ascii_alphanumeric()) && end.chars().any(|c| c.is_ascii_alphabetic());
        // `.env` cũng là file; `v1.2` thì không.
        (!stem.is_empty() || end.len() > 2) && (1..=10).contains(&end.len()) && plain
    });
    tail || KNOWN.contains(&name)
}

/// Tách tên file khỏi số dòng và cột. `after` là chữ đứng ngay sau nó.
fn reading(word: &str, after: &str) -> Reading {
    let mut read = Reading { name: word.to_owned(), ..Reading::default() };
    let number = |s: &str| -> Option<(u32, usize)> {
        let len = s.bytes().take_while(u8::is_ascii_digit).count();
        Some((s[..len].parse().ok()?, len))
    };
    // `#L11`, `#L11C3`, `#L11-L13`, và `sales.R#72` của R.
    if let Some((name, mark)) = word.rsplit_once('#').filter(|(n, _)| !n.is_empty()) {
        let digits = mark.strip_prefix(['L', 'l']).unwrap_or(mark);
        if let Some((line, len)) = number(digits) {
            let rest = &digits[len..];
            if rest.is_empty() || rest.starts_with(['-', 'C', 'c', ':']) {
                read.line = Some(line);
                read.column = rest.strip_prefix(['C', 'c', ':']).and_then(number).map(|(n, _)| n);
                read.name = name.to_owned();
                // `a.rs:7:31#L7`
                if let Some((bare, ..)) = colons(name) {
                    read.name = bare;
                }
                return read;
            }
        }
    }
    if let Some((name, line, column)) = colons(word) {
        return Reading { name, line: Some(line), column, ..read };
    }
    // `a.ts(12,5)` của trình dịch TypeScript.
    if let Some((name, mark)) =
        word.strip_suffix(')').and_then(|w| w.rsplit_once('(')).filter(|(n, _)| !n.is_empty())
        && let Some((line, len)) = number(mark)
        && (mark.len() == len || mark[len..].starts_with(','))
    {
        let column = mark.get(len + 1..).and_then(number).map(|(n, _)| n);
        return Reading { name: name.to_owned(), line: Some(line), column, ..read };
    }
    // `(12,5)` đứng ngoài phần vừa đọc; `File "a.py", line 8`; `mã.erl, line 8`.
    let after = after.trim_start_matches(['"', '\'', '`', ')']);
    if let Some((line, _)) = after.strip_prefix('(').and_then(number).filter(|_| word.contains('.')) {
        read.line = Some(line);
    } else if let Some((line, _)) =
        after.trim_start_matches([',', ' ', ':']).strip_prefix("line ").and_then(number)
    {
        read.line = Some(line);
    }
    read
}

/// Tên, dòng, cột của `tên:12`, `tên:12:5`, `tên:12-15`, `tên:12:chữ`.
fn colons(word: &str) -> Option<(String, u32, Option<u32>)> {
    let skip = usize::from(word.as_bytes().get(1) == Some(&b':')) * 2;
    let mut from = skip;
    while let Some(at) = word[from..].find(':').map(|i| from + i) {
        let rest = &word[at + 1..];
        let len = rest.bytes().take_while(u8::is_ascii_digit).count();
        let whole = rest[len..].is_empty() || rest[len..].starts_with([':', '-', ',', ')']);
        if at > 0
            && whole
            && let Ok(line) = rest[..len].parse()
        {
            let next = rest[len..].strip_prefix(':').unwrap_or_default();
            let digits = next.bytes().take_while(u8::is_ascii_digit).count();
            return Some((word[..at].to_owned(), line, next[..digits].parse().ok()));
        }
        from = at + 1;
    }
    None
}

/// Đường dẫn agent viết trong `![…](…)`, thành đường dẫn mở được từ máy này. `None` là ảnh trên mạng hoặc không phải
/// ảnh. Ảnh trên mạng thì không tự tải: chỉ cần hiện câu trả lời mà đã gọi ra ngoài là lộ được những gì nằm trong địa
/// chỉ ấy.
pub fn picture(near: &std::path::Path, written: &str) -> Option<std::path::PathBuf> {
    let own = written.starts_with("file://");
    if !own && (written.contains("://") || written.starts_with("data:")) {
        return None;
    }
    let name = if own { file_name(written) } else { unescape(written) };
    let whole = |n: &str| n.starts_with(['/', '\\']) || n.as_bytes().get(1) == Some(&b':');
    let end = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "bmp", "ico"].contains(&end.as_str()) {
        return None;
    }
    if whole(&name) {
        let there = x_agents_core::scope::Scope { machine: x_agents_core::scope::machine_of_path(near) };
        return Some(there.path(&x_agents_core::os::slashed(std::path::Path::new(&name))));
    }
    match name.strip_prefix("~/") {
        Some(rest) if x_agents_core::scope::machine_of_path(near) == 0 => {
            x_agents_core::os::home().map(|h| h.join(rest))
        }
        Some(_) => None,
        None => Some(near.join(name.trim_start_matches("./"))),
    }
}

/// `file://máy/đường%20dẫn?mtime=1:7:31` thành `/đường dẫn:7:31`.
fn file_name(uri: &str) -> String {
    let rest = uri.strip_prefix("file://").unwrap_or(uri);
    // Tên máy ở đầu chỉ để cho biết, terminal này đang chạy ở chính máy đó.
    let path = rest.find('/').map_or(rest, |at| &rest[at..]);
    let (path, mark) = path.split_once('#').map_or((path, String::new()), |(p, m)| (p, format!("#{m}")));
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let place = query.find(':').map_or("", |at| &query[at..]);
    let path = unescape(path);
    let drive = matches!(path.as_bytes(), [b'/', letter, b':', ..] if letter.is_ascii_alphabetic());
    format!("{}{place}{mark}", if drive { &path[1..] } else { &path })
}

/// `%20` thành dấu cách.
fn unescape(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut left = path.as_bytes();
    while let [first, rest @ ..] = left {
        let code = rest.get(..2).and_then(|h| std::str::from_utf8(h).ok()).filter(|_| *first == b'%');
        match code.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                left = &rest[2..];
            }
            None => {
                bytes.push(*first);
                left = rest;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests;
