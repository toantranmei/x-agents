//! Tô màu mã nguồn, từng dòng một.
//!
//! Đây là bộ tách chữ gọn, không phải trình phân tích cú pháp: đủ để nhìn ra từ khoá, chuỗi, chú thích, số,
//! kiểu và lời gọi hàm. Nhờ vậy mỗi dòng chỉ cần biết dòng trước dừng ở đâu (`State`), nên chỉ những dòng đang
//! nhìn thấy mới phải tô.

use std::ops::Range;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Keyword,
    Text,
    Comment,
    Number,
    Type,
    Call,
    /// Tên khoá trong JSON, YAML; thẻ và thuộc tính; chú giải `@…`, `#[…]`.
    Mark,
}

/// Dòng trước dừng ở đâu: trong chú thích hay chuỗi nào, trong thẻ, trong `<script>` hay `<style>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    inside: Inside,
    guest: Guest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Inside {
    #[default]
    Code,
    /// Chú thích khối, và số lớp lồng nhau.
    Comment(u8),
    /// Chuỗi nhiều dòng thứ mấy trong `Lang::long`.
    Long(u8),
    Tag,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Guest {
    #[default]
    None,
    Script,
    Style,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Code,
    /// `khoá: giá trị` hoặc `khoá = giá trị`.
    Data,
    Style,
    Markup,
    Prose,
}

pub struct Lang {
    shape: Shape,
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    nested: bool,
    quotes: &'static str,
    long: &'static [(&'static str, &'static str)],
    words: &'static str,
    /// Từ khoá không phân biệt hoa thường.
    loose: bool,
}

const PLAIN: Lang = Lang {
    shape: Shape::Code,
    line: &["//"],
    block: Some(("/*", "*/")),
    nested: false,
    quotes: "\"'",
    long: &[],
    words: "",
    loose: false,
};

static RUST: Lang = Lang {
    nested: true,
    quotes: "\"",
    long: &[("r#\"", "\"#"), ("\"", "\"")],
    words: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while yield",
    ..PLAIN
};
static SCRIPT: Lang = Lang {
    long: &[("`", "`")],
    words: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in infer instanceof interface is keyof let namespace never new null number object of private protected public readonly return satisfies set static string super switch symbol this throw true try type typeof undefined unknown var void while with yield",
    ..PLAIN
};
static PYTHON: Lang = Lang {
    line: &["#"],
    block: None,
    long: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
    words: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield",
    ..PLAIN
};
static GO: Lang = Lang {
    long: &[("`", "`")],
    words: "any bool break byte case chan const continue default defer else error fallthrough false float32 float64 for func go goto if import int int32 int64 interface iota map nil package range return rune select string struct switch true type uint uint32 uint64 var",
    ..PLAIN
};
static C_LIKE: Lang = Lang {
    words: "abstract as async auto await base bool boolean break byte case catch char class concept const constexpr continue co_await co_return decltype default delete do double else enum event explicit export extends extern false final finally float for foreach friend get goto if implements import in inline instanceof int interface internal is lock long namespace native new noexcept null nullptr object operator out override package params private protected public readonly record ref register requires return sealed set short signed sizeof static string struct super switch synchronized template this throw throws transient true try typedef typename uint union unsigned using var virtual void volatile when where while yield",
    ..PLAIN
};
static SWIFT: Lang = Lang {
    nested: true,
    quotes: "\"",
    long: &[("\"\"\"", "\"\"\"")],
    words: "actor any as associatedtype async await break by case catch class companion const continue convenience data default defer deinit didSet do else enum extension fallthrough false fileprivate final for fun func get guard if import in indirect init inline inout interface internal is lateinit lazy let mutating nil null object open operator out override private protocol public repeat required rethrows return sealed self Self set some static struct subscript super suspend switch this throw throws true try typealias val var weak when where while willSet",
    ..PLAIN
};
static PHP: Lang = Lang {
    line: &["//", "#"],
    words: "abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty enum extends false final finally fn for foreach function global if implements include include_once instanceof interface isset list match namespace new null or print private protected public readonly require require_once return self static switch throw trait true try unset use var while xor yield",
    ..PLAIN
};
static RUBY: Lang = Lang {
    line: &["#"],
    block: Some(("=begin", "=end")),
    words: "alias and begin break case class def defined? do else elsif end ensure extend false for if in include loop module next nil not or private protected public raise redo require require_relative rescue retry return self super then true undef unless until when while yield",
    ..PLAIN
};
static ELIXIR: Lang = Lang {
    line: &["#"],
    block: None,
    long: &[("\"\"\"", "\"\"\"")],
    words: "after alias and case catch cond def defimpl defmacro defmodule defp defprotocol defstruct do else end false fn for if import in nil not or quote raise receive require rescue true try unless unquote use when with",
    ..PLAIN
};
static SHELL: Lang = Lang {
    line: &["#"],
    block: None,
    long: &[],
    words: "alias break case cd continue declare do done echo elif else esac eval exec exit export false fi for function if in local printf read readonly return set shift source then trap true unset until while ADD ARG CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL RUN USER VOLUME WORKDIR",
    ..PLAIN
};
static LUA: Lang = Lang {
    line: &["--"],
    block: Some(("--[[", "]]")),
    long: &[("[[", "]]")],
    words: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
    ..PLAIN
};
static SQL: Lang = Lang {
    line: &["--"],
    loose: true,
    words: "add all alter and as asc begin between bigint boolean by cascade case check column commit constraint create cross database date default delete desc distinct drop else end exists false foreign from full function grant group having if in index inner insert int integer into is join json jsonb key left like limit not null offset on or order outer primary references returning right rollback select serial set table text then timestamp transaction trigger true union unique update uuid values varchar view when where with",
    ..PLAIN
};
static ZIG: Lang = Lang {
    block: None,
    words: "align and anytype asm async await bool break catch comptime const continue defer else enum errdefer error export extern false fn for if inline noalias null or orelse packed pub resume return struct suspend switch test threadlocal true try type undefined union unreachable usingnamespace var void volatile while",
    ..PLAIN
};
static JSON: Lang = Lang { shape: Shape::Data, quotes: "\"", words: "true false null", ..PLAIN };
static YAML: Lang =
    Lang { shape: Shape::Data, line: &["#"], block: None, words: "true false null yes no on off", ..PLAIN };
static TOML: Lang = Lang { long: &[("\"\"\"", "\"\"\""), ("'''", "'''")], ..YAML };
static INI: Lang = Lang { line: &["#", ";"], ..YAML };
static STYLE: Lang =
    Lang { shape: Shape::Style, words: "important inherit initial none auto unset", ..PLAIN };
static MARKUP: Lang = Lang { shape: Shape::Markup, line: &[], block: Some(("<!--", "-->")), ..PLAIN };
static PROSE: Lang = Lang { shape: Shape::Prose, line: &[], block: Some(("<!--", "-->")), ..PLAIN };

/// Theo đuôi file, hoặc tên file với những file không có đuôi.
pub fn of_path(path: &Path) -> Option<&'static Lang> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with("Dockerfile") || name.starts_with(".env") || name.starts_with(".bash") {
        return Some(&SHELL);
    }
    match name {
        "Makefile" | "Justfile" | "justfile" | ".zshrc" | ".zprofile" | ".profile" | ".gitignore"
        | ".worktreeinclude" => Some(&SHELL),
        "Gemfile" | "Rakefile" | "Podfile" => Some(&RUBY),
        "Cargo.lock" => Some(&TOML),
        _ => of_name(path.extension()?.to_str()?),
    }
}

/// Theo tên ghi sau ``` trong Markdown, hoặc đuôi file.
pub fn of_name(name: &str) -> Option<&'static Lang> {
    Some(match name.to_lowercase().as_str() {
        "rs" | "rust" => &RUST,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" | "javascript" | "typescript" => &SCRIPT,
        "py" | "pyi" | "python" => &PYTHON,
        "go" => &GO,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m" | "mm" | "cs" | "java" | "scala" | "dart"
        | "groovy" | "gradle" | "proto" | "glsl" | "c++" | "csharp" => &C_LIKE,
        "swift" | "kt" | "kts" | "kotlin" => &SWIFT,
        "php" => &PHP,
        "rb" | "ruby" => &RUBY,
        "ex" | "exs" | "elixir" => &ELIXIR,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "console" | "command" | "mk" | "dockerfile" => &SHELL,
        "lua" => &LUA,
        "sql" => &SQL,
        "zig" => &ZIG,
        "json" | "jsonc" | "json5" | "webmanifest" => &JSON,
        "yml" | "yaml" => &YAML,
        "toml" => &TOML,
        "ini" | "conf" | "cfg" | "properties" | "editorconfig" => &INI,
        "css" | "scss" | "sass" | "less" => &STYLE,
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" | "astro" | "plist" => &MARKUP,
        "md" | "markdown" | "mdx" => &PROSE,
        _ => return None,
    })
}

pub type Inks = Vec<(Range<usize>, Ink)>;

/// Trạng thái ở đầu mỗi dòng.
pub fn states<'a>(lang: &'static Lang, lines: impl Iterator<Item = &'a str>) -> Vec<State> {
    let mut state = State::default();
    let mut unused = Vec::new();
    lines
        .map(|text| {
            let before = state;
            unused.clear();
            state = line(lang, text, state, &mut unused);
            before
        })
        .collect()
}

/// Tô một dòng vào `out`, trả về trạng thái cho dòng kế tiếp.
pub fn line(lang: &'static Lang, text: &str, state: State, out: &mut Inks) -> State {
    let mut pen = Pen { lang, text, at: 0, state, out };
    if lang.shape == Shape::Prose && state.inside == Inside::Code {
        pen.prose();
    }
    pen.run();
    pen.state
}

struct Pen<'a> {
    lang: &'static Lang,
    text: &'a str,
    at: usize,
    state: State,
    out: &'a mut Inks,
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

impl Pen<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn ink(&mut self, from: usize, to: usize, ink: Ink) {
        if from >= to {
            return;
        }
        match self.out.last_mut() {
            Some((range, last)) if range.end == from && *last == ink => range.end = to,
            _ => self.out.push((from..to, ink)),
        }
    }

    /// Nhảy tới sau `end`; không thấy thì hết dòng.
    fn skip_past(&mut self, end: &str) -> bool {
        let found = self.rest().find(end);
        self.at = found.map_or(self.text.len(), |i| self.at + i + end.len());
        found.is_some()
    }

    /// Ngôn ngữ đang dùng ở đây: trong `<script>` là JS, trong `<style>` là CSS.
    fn now(&self) -> &'static Lang {
        match self.state.guest {
            Guest::None => self.lang,
            Guest::Script => &SCRIPT,
            Guest::Style => &STYLE,
        }
    }

    fn run(&mut self) {
        while self.at < self.text.len() {
            let from = self.at;
            match self.state.inside {
                Inside::Comment(depth) => self.comment(from, depth),
                Inside::Long(which) => self.long(from, which),
                Inside::Tag => self.tag(),
                Inside::Code => {
                    if self.state.guest != Guest::None && self.leave_guest() {
                        continue;
                    }
                    match self.now().shape {
                        Shape::Markup => self.markup(),
                        Shape::Prose => return,
                        _ => self.code(),
                    }
                }
            }
            debug_assert!(self.at > from, "no progress at {:?}", self.rest());
        }
    }

    fn comment(&mut self, from: usize, mut depth: u8) {
        let Some((open, close)) = self.now().block else {
            self.state.inside = Inside::Code;
            return;
        };
        loop {
            let end = self.rest().find(close);
            let deeper = self.rest().find(open).filter(|_| self.now().nested);
            match (end, deeper) {
                (Some(e), Some(d)) if d < e => {
                    depth = depth.saturating_add(1);
                    self.at += d + open.len();
                }
                (Some(e), _) => {
                    depth -= 1;
                    self.at += e + close.len();
                }
                (None, Some(d)) => {
                    depth = depth.saturating_add(1);
                    self.at += d + open.len();
                    continue;
                }
                (None, None) => {
                    self.at = self.text.len();
                    break;
                }
            }
            if depth == 0 {
                break;
            }
        }
        self.state.inside = if depth == 0 { Inside::Code } else { Inside::Comment(depth) };
        self.ink(from, self.at, Ink::Comment);
    }

    fn long(&mut self, from: usize, which: u8) {
        let close = self.now().long[usize::from(which)].1;
        let mut done = false;
        while self.at < self.text.len() {
            if close.len() == 1 && self.rest().starts_with('\\') {
                self.at += 1;
                self.at += self.rest().chars().next().map_or(0, char::len_utf8);
            } else if self.rest().starts_with(close) {
                self.at += close.len();
                done = true;
                break;
            } else {
                self.at += self.rest().chars().next().map_or(1, char::len_utf8);
            }
        }
        if done {
            self.state.inside = Inside::Code;
        }
        self.ink(from, self.at, Ink::Text);
    }

    fn quoted(&mut self, quote: char) {
        let from = self.at;
        self.at += quote.len_utf8();
        let mut escaped = false;
        let mut end = self.text.len();
        for (i, c) in self.rest().char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                end = self.at + i + quote.len_utf8();
                break;
            }
        }
        self.at = end;
        let key = self.now().shape == Shape::Data && self.rest().trim_start().starts_with(':');
        self.ink(from, end, if key { Ink::Mark } else { Ink::Text });
    }

    fn code(&mut self) {
        let lang = self.now();
        let from = self.at;
        let Some(c) = self.rest().chars().next() else { return };
        if c == ' ' {
            self.at += self.rest().len() - self.rest().trim_start_matches(' ').len();
            return;
        }
        if let Some((open, _)) = lang.block
            && self.rest().starts_with(open)
        {
            self.at += open.len();
            self.state.inside = Inside::Comment(1);
            return self.comment(from, 1);
        }
        // `#` giữa chữ (`$#`, `a#b`, màu trong YAML) không phải chú thích.
        let apart = from == 0 || self.text[..from].ends_with([' ', '\t', ';']);
        if lang.line.iter().any(|m| self.rest().starts_with(m) && (*m != "#" || apart)) {
            self.at = self.text.len();
            return self.ink(from, self.at, Ink::Comment);
        }
        if let Some(i) = lang.long.iter().position(|(open, _)| self.rest().starts_with(open)) {
            self.at += lang.long[i].0.len();
            self.state.inside = Inside::Long(i as u8);
            return self.long(from, i as u8);
        }
        if lang.quotes.contains(c) {
            return self.quoted(c);
        }
        if c == '\'' {
            return self.tick();
        }
        if c.is_ascii_digit() {
            return self.number();
        }
        if word_char(c) || c == '-' && lang.shape == Shape::Style {
            return self.word();
        }
        let mark = match c {
            '@' => self.rest()[1..].starts_with(|c: char| c.is_alphabetic()),
            '#' if std::ptr::eq(lang, &RUST) => {
                self.rest().starts_with("#[") || self.rest().starts_with("#![")
            }
            '#' if std::ptr::eq(lang, &C_LIKE) => self.text[..from].trim().is_empty(),
            '#' if lang.shape == Shape::Style => return self.hash(),
            '[' if lang.shape == Shape::Data && !std::ptr::eq(lang, &JSON) => {
                self.text[..from].trim().is_empty() && self.rest().trim_end().ends_with(']')
            }
            _ => false,
        };
        if !mark {
            self.at += c.len_utf8();
            return;
        }
        match c {
            '#' if std::ptr::eq(lang, &C_LIKE) => {
                let end =
                    self.rest()[1..].find(|c: char| !c.is_alphabetic()).map_or(self.rest().len(), |i| i + 1);
                self.at += end;
            }
            '#' => {
                self.skip_past("]");
            }
            '[' => self.at = self.text.len(),
            _ => {
                let end = self.rest()[1..].find(|c: char| !word_char(c) && c != '.').map(|i| i + 1);
                self.at += end.unwrap_or(self.rest().len());
            }
        }
        self.ink(from, self.at, Ink::Mark);
    }

    /// Dấu nháy đơn của Rust, Swift: ký tự `'a'` hay tên vòng đời `'a`.
    fn tick(&mut self) {
        let from = self.at;
        let mut chars = self.rest()[1..].chars();
        let first = chars.next();
        let close = match first {
            Some('\\') => {
                // Ký tự ngay sau `\` có thể chính là dấu nháy.
                let skip = 2 + chars.next().map_or(0, char::len_utf8);
                self.rest()[skip..].find('\'').map(|i| i + skip + 1)
            }
            Some(c) if chars.next() == Some('\'') => Some(c.len_utf8() + 2),
            _ => None,
        };
        match close {
            Some(len) => {
                self.at += len;
                self.ink(from, self.at, Ink::Text);
            }
            None => {
                self.at += 1;
                let end = self.rest().find(|c: char| !word_char(c)).unwrap_or(self.rest().len());
                self.at += end;
                self.ink(from, self.at, Ink::Mark);
            }
        }
    }

    fn number(&mut self) {
        let from = self.at;
        let bytes = self.text.as_bytes();
        while let Some(&b) = bytes.get(self.at) {
            let dot = b == b'.' && bytes.get(self.at + 1).is_some_and(u8::is_ascii_digit);
            if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'%' || dot) {
                break;
            }
            self.at += 1;
        }
        // Chữ có dấu dính ngay sau số thì cả cụm là chữ thường.
        if self.rest().starts_with(word_char) {
            self.at += self.rest().find(|c| !word_char(c)).unwrap_or(self.rest().len());
            return;
        }
        self.ink(from, self.at, Ink::Number);
    }

    /// `#fff` là màu, `#menu` là tên.
    fn hash(&mut self) {
        let from = self.at;
        let end = self.rest()[1..].find(|c: char| !word_char(c) && c != '-').map(|i| i + 1);
        self.at += end.unwrap_or(self.rest().len());
        let value = self.text[..from].contains(':');
        self.ink(from, self.at, if value { Ink::Number } else { Ink::Type });
    }

    fn word(&mut self) {
        let lang = self.now();
        let from = self.at;
        let dash = matches!(lang.shape, Shape::Style | Shape::Data);
        let end =
            self.rest().find(|c: char| !(word_char(c) || dash && c == '-')).unwrap_or(self.rest().len());
        // Dấu hỏi thuộc về tên trong Ruby (`defined?`), nhưng chỉ khi đó là từ khoá.
        self.at += end.max(1);
        let word = &self.text[from..self.at];
        let after = self.rest();
        let ink = match lang.shape {
            Shape::Data => {
                let follows = after.trim_start();
                let key = follows.starts_with('=') || follows.starts_with(':') && !follows.starts_with("::");
                let start = self.text[..from].trim_start_matches([' ', '-', '{', ',', '"']).is_empty();
                if key && (start || !lang.line.contains(&"#")) {
                    Some(Ink::Mark)
                } else {
                    known(lang, word).then_some(Ink::Keyword)
                }
            }
            Shape::Style => {
                let property = after.starts_with(':') && self.text[..from].trim().is_empty();
                if property {
                    Some(Ink::Mark)
                } else if after.starts_with('(') {
                    Some(Ink::Call)
                } else {
                    known(lang, word).then_some(Ink::Keyword)
                }
            }
            _ if self.text[..from].ends_with('.') && after.starts_with('(') => Some(Ink::Call),
            // Sau dấu chấm là tên trường, dù nó trùng với một từ khoá.
            _ if self.text[..from].ends_with('.') && !self.text[..from].ends_with("..") => None,
            _ if known(lang, word) => Some(Ink::Keyword),
            _ => named(word, after),
        };
        if let Some(ink) = ink {
            self.ink(from, self.at, ink);
        }
    }

    fn markup(&mut self) {
        let from = self.at;
        if self.rest().starts_with("<!--") {
            self.at += 4;
            self.state.inside = Inside::Comment(1);
            return self.comment(from, 1);
        }
        let next = self.rest().strip_prefix('<').and_then(|r| r.chars().next());
        if next.is_some_and(|c| c.is_alphabetic() || "/!?".contains(c)) {
            let end = self.rest()[1..].find(|c: char| !(word_char(c) || "/!?-:.".contains(c)));
            self.at += end.map_or(self.rest().len(), |i| i + 1);
            let name = &self.text[from..self.at];
            self.state.guest = match name {
                "<script" => Guest::Script,
                "<style" => Guest::Style,
                _ => Guest::None,
            };
            self.state.inside = Inside::Tag;
            return self.ink(from, self.at, Ink::Keyword);
        }
        let first = self.rest().chars().next().map_or(0, char::len_utf8);
        self.at += self.rest()[first..].find('<').map_or(self.rest().len(), |i| i + first);
    }

    fn tag(&mut self) {
        let from = self.at;
        let Some(c) = self.rest().chars().next() else { return };
        match c {
            '>' => {
                self.at += 1;
                self.state.inside = Inside::Code;
                if self.text[..from].ends_with('/') {
                    self.state.guest = Guest::None;
                }
                self.ink(from, self.at, Ink::Keyword);
            }
            '/' | '?' if self.rest()[1..].starts_with('>') => {
                self.at += 1;
                self.ink(from, self.at, Ink::Keyword);
            }
            '"' | '\'' => {
                self.at += 1;
                self.skip_past(if c == '"' { "\"" } else { "'" });
                self.ink(from, self.at, Ink::Text);
            }
            c if word_char(c) || "@:#".contains(c) => {
                let end = self.rest().find(|c: char| !(word_char(c) || "@:#-.".contains(c)));
                self.at += end.unwrap_or(self.rest().len());
                self.ink(from, self.at, Ink::Mark);
            }
            c => self.at += c.len_utf8(),
        }
    }

    fn leave_guest(&mut self) -> bool {
        let close = if self.state.guest == Guest::Script { "</script" } else { "</style" };
        if !self.rest().starts_with(close) {
            return false;
        }
        self.state.guest = Guest::None;
        let from = self.at;
        self.at += close.len();
        self.state.inside = Inside::Tag;
        self.ink(from, self.at, Ink::Keyword);
        true
    }

    /// Mã nguồn Markdown: tiêu đề, dấu đầu dòng, mã trong dòng.
    fn prose(&mut self) {
        let text = self.text;
        let lead = text.len() - text.trim_start().len();
        let body = &text[lead..];
        if body.starts_with("<!--") {
            self.at = lead + 4;
            self.state.inside = Inside::Comment(1);
            return self.comment(lead, 1);
        }
        if body.starts_with('#') && body.trim_start_matches('#').starts_with(' ') {
            self.at = text.len();
            return self.ink(lead, text.len(), Ink::Keyword);
        }
        if body.starts_with("```") || body.starts_with("---") {
            self.at = text.len();
            return self.ink(lead, text.len(), Ink::Comment);
        }
        let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let mark = if ["- ", "* ", "+ ", "> "].iter().any(|m| body.starts_with(m)) {
            1
        } else if digits > 0 && body[digits..].starts_with(". ") {
            digits + 1
        } else {
            0
        };
        self.ink(lead, lead + mark, Ink::Mark);
        let mut at = lead + mark;
        while let Some(open) = text[at..].find('`').map(|i| at + i) {
            let Some(close) = text[open + 1..].find('`').map(|i| open + 2 + i) else { break };
            self.ink(open, close, Ink::Text);
            at = close;
        }
        self.at = text.len();
    }
}

fn known(lang: &Lang, word: &str) -> bool {
    // Danh sách ngắn và so độ dài trước, nên dò thẳng vẫn nhanh.
    lang.words.split(' ').any(|w| w == word || lang.loose && w.eq_ignore_ascii_case(word))
}

fn named(word: &str, after: &str) -> Option<Ink> {
    let mut chars = word.chars();
    let upper = chars.next().is_some_and(char::is_uppercase);
    let lower = word.chars().any(char::is_lowercase);
    match () {
        _ if upper && lower => Some(Ink::Type),
        _ if upper && word.len() > 1 => Some(Ink::Number),
        _ if after.starts_with('(') || after.starts_with("!(") || after.starts_with("::<") => Some(Ink::Call),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(name: &str, text: &str) -> Vec<(String, Ink)> {
        let lang = of_name(name).unwrap();
        let (mut state, mut all) = (State::default(), Vec::new());
        for l in text.lines() {
            let mut out = Vec::new();
            state = line(lang, l, state, &mut out);
            all.extend(out.into_iter().map(|(r, ink)| (l[r].to_owned(), ink)));
        }
        all
    }

    fn has(name: &str, text: &str, wanted: &[(&str, Ink)]) {
        let all = show(name, text);
        for (word, ink) in wanted {
            assert!(all.iter().any(|(w, i)| w == word && i == ink), "thiếu {word:?} {ink:?} trong {all:?}");
        }
    }

    #[test]
    fn reads_common_languages() {
        use Ink::*;
        has(
            "rs",
            "#[test]\npub fn mở<'a>(x: &'a Path) -> Option<u8> { let c = '\\''; go(0x1f, \"a\\\"b\"); // hết\n}",
            &[
                ("#[test]", Mark),
                ("pub", Keyword),
                ("'a", Mark),
                ("Path", Type),
                ("'\\''", Text),
                ("go", Call),
                ("0x1f", Number),
                ("\"a\\\"b\"", Text),
                ("// hết", Comment),
            ],
        );
        has("tsx", "const a = `x\n${b} y`;\nfoo.map(1)", &[("`x", Text), ("${b} y`", Text), ("map", Call)]);
        has(
            "py",
            "@cache\ndef a():\n  \"\"\"dài\n  hai\"\"\" # ghi\n",
            &[("@cache", Mark), ("  hai\"\"\"", Text), ("# ghi", Comment)],
        );
        has(
            "json",
            "{\"tên\": \"x\", \"n\": -1.5, \"b\": true}",
            &[("\"tên\"", Mark), ("\"x\"", Text), ("1.5", Number), ("true", Keyword)],
        );
        has("yaml", "a-b: 1 # c\n- url: http://x#y", &[("a-b", Mark), ("# c", Comment), ("url", Mark)]);
        has("toml", "[a.b]\nx = \"1\"", &[("[a.b]", Mark), ("x", Mark), ("\"1\"", Text)]);
        has("sql", "SELECT a FROM b -- x", &[("SELECT", Keyword), ("FROM", Keyword), ("-- x", Comment)]);
        has("css", ".a { color: #fff; margin: calc(1px) }", &[("#fff", Number), ("calc", Call)]);
        has(
            "html",
            "<!-- a\nb --><script src=\"x\">\nconst a = 1\n</script><p class='k'>const</p>",
            &[("b -->", Comment), ("<script", Keyword), ("src", Mark), ("const", Keyword), ("'k'", Text)],
        );
        // Chữ thường trong thẻ `p` không được tô như JS.
        assert_eq!(show("html", "<p>const</p>").iter().filter(|(w, _)| w == "const").count(), 0);
        has("rs", "/* a /* b */ c\nd */ let", &[("d */", Comment), ("let", Keyword)]);
        has("md", "# Đề\n1. dùng `x`", &[("# Đề", Keyword), ("1.", Mark), ("`x`", Text)]);
    }

    #[test]
    fn never_stalls_or_splits_a_letter() {
        let odd = [
            "",
            "'",
            "\"",
            "\\",
            "'\\",
            "`",
            "<",
            "</",
            "<!",
            "#",
            "#[",
            "@",
            "ặ'ặ\"ặ",
            "1ặ",
            "--[[",
            "'''",
            "r#\"",
            "🦀 <🦀 '🦀' #🦀 @🦀",
            "<a b='ặ",
            "/*/*/",
            "-",
            "$",
            "..a(",
            "\u{0301}a",
            "[[",
            "=begin",
        ];
        let langs = [
            "rs", "ts", "py", "go", "c", "swift", "php", "rb", "ex", "sh", "lua", "sql", "zig", "json",
            "yaml", "toml", "ini", "css", "html", "md",
        ];
        for name in langs {
            let lang = of_name(name).unwrap();
            for a in odd {
                for b in odd {
                    let mut state = State::default();
                    for text in [format!("{a}{b}"), format!("{b} {a}")] {
                        let mut out = Vec::new();
                        state = line(lang, &text, state, &mut out);
                        let mut end = 0;
                        for (r, _) in out {
                            assert!(r.start >= end && r.end > r.start, "{name}: {text:?}");
                            end = r.end;
                            let _ = &text[r];
                        }
                    }
                }
            }
        }
    }
}
