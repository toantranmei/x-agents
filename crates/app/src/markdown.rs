//! Markdown thành các khối đơn giản để vẽ.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub styles: Vec<(Range<usize>, Style)>,
    pub links: Vec<(Range<usize>, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Rich),
    Text(Rich),
    /// Tên ngôn ngữ, có thể trống, và mã.
    Code(String, String),
    /// Dấu đầu dòng, độ sâu, nội dung.
    Item(String, usize, Vec<Block>),
    Quote(Vec<Block>),
    Table(Vec<Vec<Rich>>),
    /// Đường dẫn và chữ thay thế.
    Image(String, String),
    Rule,
}

#[derive(Default)]
struct Builder {
    /// Khối ngoài cùng ở dưới, khối đang mở ở trên.
    open: Vec<Vec<Block>>,
    rich: Rich,
    style: Style,
    link: Option<(usize, String)>,
    /// Số thứ tự kế tiếp của từng danh sách đang mở.
    lists: Vec<Option<u64>>,
    marks: Vec<String>,
    code: Option<(String, String)>,
    /// HTML nhúng đang gom.
    html: String,
    image: Option<(String, usize)>,
    table: Vec<Vec<Rich>>,
}

impl Builder {
    fn push(&mut self, block: Block) {
        if let Some(top) = self.open.last_mut() {
            top.push(block);
        }
    }

    fn text(&mut self, text: &str) {
        let from = self.rich.text.len();
        self.rich.text.push_str(text);
        let to = self.rich.text.len();
        if self.style != Style::default() && from < to {
            self.rich.styles.push((from..to, self.style));
        }
    }

    /// Chữ nằm trực tiếp trong mục danh sách, không có đoạn văn bao quanh.
    fn flush(&mut self) {
        let rich = std::mem::take(&mut self.rich);
        if !rich.text.trim().is_empty() {
            self.push(Block::Text(rich));
        }
    }

    fn inline_image(&mut self, tag: &str) {
        if let Some(path) = attribute(tag, "src") {
            self.flush();
            self.push(Block::Image(path, attribute(tag, "alt").unwrap_or_default()));
        }
    }

    /// README hay mở đầu bằng HTML để căn giữa logo và tiêu đề. Chỉ lấy tiêu đề, ảnh và chữ.
    fn html_block(&mut self) {
        let html = std::mem::take(&mut self.html);
        let (mut rest, mut heading) = (html.as_str(), None);
        while let Some(open) = rest.find('<') {
            self.html_text(&rest[..open]);
            rest = &rest[open..];
            let close = if rest.starts_with("<!--") { "-->" } else { ">" };
            let Some(end) = rest.find(close).map(|i| i + close.len()) else { return self.html_flush() };
            let tag = &rest[..end];
            rest = &rest[end..];
            let name: String = tag[1..].chars().take_while(|c| c.is_alphanumeric() || *c == '/').collect();
            match name.to_lowercase().as_str() {
                "img" => self.inline_image(tag),
                "br" => self.rich.text.push('\n'),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.html_flush();
                    heading = name[1..].parse().ok();
                }
                "/h1" | "/h2" | "/h3" | "/h4" | "/h5" | "/h6" => {
                    let mut rich = std::mem::take(&mut self.rich);
                    rich.text.truncate(rich.text.trim_end().len());
                    if let Some(level) = heading.take().filter(|_| !rich.text.trim().is_empty()) {
                        self.push(Block::Heading(u8::min(level, 4), rich));
                    }
                }
                "p" | "/p" | "div" | "/div" | "li" | "/li" | "tr" | "/tr" | "summary" | "/summary" => {
                    self.html_flush()
                }
                name @ ("script" | "style") => {
                    let close = format!("</{name}");
                    rest = rest.find(&close).map_or("", |i| &rest[i..]);
                }
                _ => {}
            }
        }
        self.html_text(rest);
        self.html_flush();
    }

    fn html_flush(&mut self) {
        self.rich.text.truncate(self.rich.text.trim_end().len());
        self.flush();
    }

    fn html_text(&mut self, text: &str) {
        let space = |rich: &mut Rich| {
            if !rich.text.is_empty() && !rich.text.ends_with([' ', '\n']) {
                rich.text.push(' ');
            }
        };
        let words: Vec<&str> = text.split_whitespace().collect();
        if text.starts_with(char::is_whitespace) {
            space(&mut self.rich);
        }
        if words.is_empty() {
            return;
        }
        let ends = text.ends_with(char::is_whitespace);
        let mut text = words.join(" ");
        for (code, letter) in
            [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&amp;", "&")]
        {
            text = text.replace(code, letter);
        }
        self.rich.text.push_str(&text);
        if ends {
            space(&mut self.rich);
        }
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!(" {name}="))? + name.len() + 2;
    let quote = tag[at..].chars().next().filter(|c| "\"'".contains(*c))?;
    let value = &tag[at + 1..];
    Some(value[..value.find(quote)?].to_owned())
}

impl Block {
    /// Đường dẫn của mọi ảnh trong khối này.
    pub fn pictures(&self) -> Vec<&str> {
        match self {
            Block::Image(path, _) => vec![path],
            Block::Item(_, _, inside) | Block::Quote(inside) => {
                inside.iter().flat_map(Block::pictures).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Chữ của từng đoạn bên trong, đúng thứ tự vẽ.
    pub fn texts<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Block::Heading(_, rich) | Block::Text(rich) => out.push(&rich.text),
            Block::Code(_, code) => out.push(code),
            Block::Item(_, _, inside) | Block::Quote(inside) => inside.iter().for_each(|b| b.texts(out)),
            Block::Table(rows) => out.extend(rows.iter().flatten().map(|cell| cell.text.as_str())),
            Block::Image(..) | Block::Rule => {}
        }
    }

    /// Mọi đoạn mã bên trong: tên ngôn ngữ và mã.
    pub fn codes(&self) -> Vec<(&str, &str)> {
        match self {
            Block::Code(name, code) => vec![(name, code)],
            Block::Item(_, _, inside) | Block::Quote(inside) => {
                inside.iter().flat_map(Block::codes).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Tên để liên kết `#…` trỏ tới, theo cách GitHub đặt.
    pub fn anchor(&self) -> Option<String> {
        let Block::Heading(_, rich) = self else { return None };
        let keep = |c: char| c.is_alphanumeric() || "-_ ".contains(c);
        Some(
            rich.text
                .trim()
                .to_lowercase()
                .chars()
                .filter(|&c| keep(c))
                .collect::<String>()
                .replace(' ', "-"),
        )
    }
}

pub fn parse(source: &str) -> Vec<Block> {
    read(source, false)
}

/// Lời của agent, không phải tài liệu: thẻ HTML là thứ nó đang nói tới nên giữ nguyên, `__tests__` là tên thư mục chứ
/// không phải chữ đậm, và xuống dòng là xuống dòng.
pub fn parse_talk(source: &str) -> Vec<Block> {
    read(source, true)
}

fn read(source: &str, talk: bool) -> Vec<Block> {
    let mut options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    if !talk {
        options |= Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    }
    // Các cặp `__` đang mở được hiểu là chữ thường.
    let mut plain = 0;
    let mut b = Builder { open: vec![Vec::new()], ..Default::default() };
    let mut skip = 0;
    for (event, at) in Parser::new_ext(source, options).into_offset_iter() {
        if skip > 0 {
            match event {
                Event::Start(_) => skip += 1,
                Event::End(_) => skip -= 1,
                _ => {}
            }
            continue;
        }
        if talk {
            let word = source.get(at).unwrap_or_default();
            let name = |w: &str| w.len() > 4 && !w.contains(char::is_whitespace);
            match &event {
                Event::Start(Tag::Strong) if word.starts_with("__") && name(word) => {
                    plain += 1;
                    b.text("__");
                    continue;
                }
                Event::End(TagEnd::Strong) if plain > 0 && word.starts_with("__") && name(word) => {
                    plain -= 1;
                    b.text("__");
                    continue;
                }
                Event::Html(html) | Event::InlineHtml(html) => {
                    b.text(html);
                    continue;
                }
                Event::End(TagEnd::HtmlBlock) => {
                    b.html_flush();
                    continue;
                }
                Event::SoftBreak => {
                    b.text("\n");
                    continue;
                }
                _ => {}
            }
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::MetadataBlock(_) => skip = 1,
                Tag::Heading { .. } | Tag::Paragraph => b.flush(),
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.open.push(Vec::new());
                }
                Tag::CodeBlock(kind) => {
                    b.flush();
                    let name = match &kind {
                        CodeBlockKind::Fenced(name) => name.split([' ', ',', '{']).next().unwrap_or_default(),
                        CodeBlockKind::Indented => "",
                    };
                    b.code = Some((name.to_owned(), String::new()));
                }
                Tag::List(first) => {
                    b.flush();
                    b.lists.push(first);
                }
                Tag::Item => {
                    let mark = match b.lists.last_mut() {
                        Some(Some(n)) => {
                            *n += 1;
                            format!("{}.", *n - 1)
                        }
                        _ => "•".into(),
                    };
                    b.marks.push(mark);
                    b.open.push(Vec::new());
                }
                Tag::Emphasis => b.style.italic = true,
                Tag::Strong => b.style.bold = true,
                Tag::Strikethrough => b.style.strike = true,
                Tag::Link { dest_url, .. } => {
                    b.style.link = true;
                    b.link = Some((b.rich.text.len(), dest_url.into_string()));
                }
                Tag::Image { dest_url, .. } => {
                    b.flush();
                    b.image = Some((dest_url.into_string(), 0));
                }
                Tag::Table(_) => b.table.clear(),
                Tag::TableHead | Tag::TableRow => b.table.push(Vec::new()),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(level) => {
                    let level = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    };
                    let rich = std::mem::take(&mut b.rich);
                    b.push(Block::Heading(level, rich));
                }
                TagEnd::Paragraph => b.flush(),
                TagEnd::HtmlBlock => b.html_block(),
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    let inside = b.open.pop().unwrap_or_default();
                    b.push(Block::Quote(inside));
                }
                TagEnd::CodeBlock => {
                    if let Some((name, code)) = b.code.take() {
                        b.push(Block::Code(name, code.trim_end().replace('\t', "    ")));
                    }
                }
                TagEnd::List(_) => {
                    b.lists.pop();
                }
                TagEnd::Item => {
                    b.flush();
                    let inside = b.open.pop().unwrap_or_default();
                    let (mark, depth) = (b.marks.pop().unwrap_or_default(), b.lists.len().saturating_sub(1));
                    b.push(Block::Item(mark, depth, inside));
                }
                TagEnd::Emphasis => b.style.italic = false,
                TagEnd::Strong => b.style.bold = false,
                TagEnd::Strikethrough => b.style.strike = false,
                TagEnd::Link => {
                    b.style.link = false;
                    if let Some((from, url)) = b.link.take()
                        && from < b.rich.text.len()
                    {
                        let range = from..b.rich.text.len();
                        b.rich.links.push((range, url));
                    }
                }
                TagEnd::Image => {
                    if let Some((path, _)) = b.image.take() {
                        let alt = std::mem::take(&mut b.rich).text;
                        b.push(Block::Image(path, alt));
                    }
                }
                TagEnd::TableCell => {
                    let cell = std::mem::take(&mut b.rich);
                    if let Some(row) = b.table.last_mut() {
                        row.push(cell);
                    }
                }
                TagEnd::Table => {
                    let table = std::mem::take(&mut b.table);
                    b.push(Block::Table(table));
                }
                _ => {}
            },
            Event::Text(text) => match &mut b.code {
                Some((_, code)) => code.push_str(&text),
                None => b.text(&text),
            },
            Event::Code(text) => {
                b.style.code = true;
                b.text(&text);
                b.style.code = false;
            }
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush();
                b.push(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(mark) = b.marks.last_mut() {
                    *mark = if done { "☑" } else { "☐" }.into();
                }
            }
            Event::Html(html) => b.html.push_str(&html),
            Event::InlineHtml(html) => {
                let html = html.to_lowercase();
                if html.starts_with("<br") {
                    b.text("\n");
                } else if html.starts_with("<img") {
                    b.inline_image(&html);
                }
            }
            _ => {}
        }
    }
    b.flush();
    b.open.swap_remove(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_agent_says_is_shown_as_said() {
        let texts = |source: &str| {
            let blocks = parse_talk(source);
            let mut out = Vec::new();
            blocks.iter().for_each(|b| b.texts(&mut out));
            out.join("|")
        };
        assert_eq!(texts("Xem src/__tests__/a.ts và __init__.py"), "Xem src/__tests__/a.ts và __init__.py");
        assert_eq!(texts("Thẻ <div> chưa đóng</div> nhé"), "Thẻ <div> chưa đóng</div> nhé");
        assert_eq!(texts("<details>\nmở\n</details>\n\nsau"), "<details>\nmở\n</details>|sau");
        assert_eq!(texts("PATH=$HOME/bin:$PATH\ndòng hai"), "PATH=$HOME/bin:$PATH\ndòng hai");
        assert_eq!(texts("---\na: 1\n---\n"), "a: 1");
        assert!(
            matches!(&parse_talk("__rất đậm__")[..], [Block::Text(r)] if r.styles[0].1.bold && r.text == "rất đậm")
        );
        assert!(matches!(&parse_talk("**đậm**")[..], [Block::Text(r)] if r.styles[0].1.bold));
    }

    #[test]
    fn covers_what_notes_use() {
        let all = parse(
            "---\na: b\n---\n# Đầu *đề*\n\nXem [đây](b.md) và `mã`.\n\n1. một\n   - [x] con\n2. hai\n\n> trích\n\n```rs\nfn a() {}\n```\n\n| A | B |\n|---|---|\n| 1 | **2** |\n\n![hình](a.png)\n\n---\n",
        );
        let Block::Heading(1, head) = &all[0] else { panic!("{all:?}") };
        assert_eq!((head.text.as_str(), head.styles.len()), ("Đầu đề", 1));
        let Block::Text(text) = &all[1] else { panic!() };
        assert_eq!(text.text, "Xem đây và mã.");
        assert_eq!(&text.text[text.links[0].0.clone()], "đây");
        let Block::Item(mark, 0, inside) = &all[2] else { panic!("{:?}", all[2]) };
        assert_eq!(mark, "1.");
        assert!(matches!(&inside[1], Block::Item(m, 1, _) if m == "☑"));
        assert!(matches!(&all[3], Block::Item(m, 0, _) if m == "2."));
        assert!(matches!(&all[4], Block::Quote(q) if q.len() == 1));
        assert_eq!(all[5], Block::Code("rs".into(), "fn a() {}".into()));
        assert!(matches!(&all[6], Block::Table(t) if t.len() == 2 && t[1][1].text == "2"));
        assert_eq!(all[7], Block::Image("a.png".into(), "hình".into()));
        assert_eq!(all[8], Block::Rule);
        let mut texts = Vec::new();
        all[2].texts(&mut texts);
        assert_eq!(texts, ["một", "con"]);
    }

    #[test]
    fn keeps_what_matters_from_html() {
        let all = parse(
            "<p align=\"center\">\n  <img src=\"logo.png\" alt=\"Logo\" width=\"80\">\n</p>\n<h1 align=\"center\">Tên &amp; app</h1>\n<!-- ẩn <b> -->\n\nDòng một<br>hai\n\n<details><summary>Xem</summary>chữ <b>đậm</b> đây</details>\n",
        );
        assert_eq!(all[0], Block::Image("logo.png".into(), "Logo".into()));
        let Block::Heading(1, head) = &all[1] else { panic!("{all:?}") };
        assert_eq!((head.text.as_str(), all[1].anchor().unwrap().as_str()), ("Tên & app", "tên--app"));
        let mut texts = Vec::new();
        all[2..].iter().for_each(|b| b.texts(&mut texts));
        assert_eq!(texts, ["Dòng một\nhai", "Xem", "chữ đậm đây"]);
        for odd in ["<", "<img", "<!--", "<p", "<script>a", "<img src=>", "<img src=\"a>", "<h1>", "</h1>x"] {
            parse(odd);
            parse(&format!("<div>{odd}\n</div>"));
        }
    }
}
