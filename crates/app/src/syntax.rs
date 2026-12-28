//! Tô màu theo cú pháp thật, bằng tree-sitter và luật tô đi kèm từng ngôn ngữ.
//!
//! Phân tích một file mất vài mili giây tới vài trăm mili giây, nên luôn chạy ở luồng nền. Trong lúc chờ,
//! hoặc với ngôn ngữ không có ở đây, `highlight` lo phần tô nhanh theo từng dòng.

use crate::highlight::{Ink, Inks};
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// Dài hơn thì chỉ tô nhanh.
const LONGEST: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grammar {
    Bash,
    C,
    Container,
    Cpp,
    Css,
    Go,
    Html,
    Java,
    Script,
    Json,
    Lua,
    Php,
    Python,
    Rust,
    Toml,
    Typed,
    TypedMarkup,
    /// HTML có mã TypeScript bên trong: Vue, Svelte, Astro.
    Page,
    Xml,
    Yaml,
}

const COUNT: usize = Grammar::Yaml as usize + 1;

pub fn of_path(path: &Path) -> Option<Grammar> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with("Dockerfile") || name.starts_with("Containerfile") {
        return Some(Grammar::Container);
    }
    match name {
        ".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" | ".zshenv" | ".profile" => Some(Grammar::Bash),
        "Cargo.lock" => Some(Grammar::Toml),
        _ => of_name(path.extension()?.to_str()?),
    }
}

pub fn of_name(name: &str) -> Option<Grammar> {
    use Grammar::*;
    Some(match name.to_lowercase().as_str() {
        "sh" | "bash" | "zsh" | "shell" | "command" => Bash,
        "c" | "h" => C,
        "dockerfile" | "containerfile" => Container,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "c++" => Cpp,
        "css" => Css,
        "go" => Go,
        "html" | "htm" => Html,
        "java" => Java,
        "js" | "jsx" | "mjs" | "cjs" | "javascript" => Script,
        "json" | "jsonc" | "webmanifest" => Json,
        "lua" => Lua,
        "php" => Php,
        "py" | "pyi" | "python" => Python,
        "rs" | "rust" => Rust,
        "toml" => Toml,
        "ts" | "mts" | "cts" | "typescript" => Typed,
        "tsx" => TypedMarkup,
        "vue" | "svelte" | "astro" => Page,
        "xml" | "svg" | "plist" | "xsd" => Xml,
        "yml" | "yaml" => Yaml,
        _ => return None,
    })
}

/// Tên mà luật tô của các ngôn ngữ dùng, và mực tương ứng. Trống là để màu chữ thường.
const NAMES: &[(&str, Option<Ink>)] = &[
    ("attribute", Some(Ink::Mark)),
    ("boolean", Some(Ink::Number)),
    ("character", Some(Ink::Text)),
    ("comment", Some(Ink::Comment)),
    ("constant", Some(Ink::Number)),
    ("constructor", Some(Ink::Type)),
    ("embedded", None),
    ("escape", Some(Ink::Number)),
    ("function", Some(Ink::Call)),
    ("keyword", Some(Ink::Keyword)),
    ("label", Some(Ink::Mark)),
    ("module", None),
    ("number", Some(Ink::Number)),
    ("operator", None),
    ("punctuation", None),
    ("string", Some(Ink::Text)),
    ("string.special.key", Some(Ink::Mark)),
    ("tag", Some(Ink::Keyword)),
    ("tag.error", None),
    ("type", Some(Ink::Type)),
    ("variable", None),
    ("variable.builtin", Some(Ink::Keyword)),
    ("variable.parameter", None),
    // Hai dòng cuối chỉ dùng một, xem `build`.
    ("property", None),
    ("property", Some(Ink::Mark)),
];

/// Luật tô chỉ dựng khi lần đầu gặp ngôn ngữ đó, vì mỗi cái tốn vài mili giây và vài trăm KB.
fn rules(grammar: Grammar) -> Option<&'static HighlightConfiguration> {
    static ALL: [OnceLock<Option<HighlightConfiguration>>; COUNT] = [const { OnceLock::new() }; COUNT];
    ALL[grammar as usize].get_or_init(|| build(grammar)).as_ref()
}

fn build(grammar: Grammar) -> Option<HighlightConfiguration> {
    use tree_sitter_javascript as js;
    use tree_sitter_typescript as ts;
    let typed = || format!("{}\n{}", js::HIGHLIGHT_QUERY, ts::HIGHLIGHTS_QUERY);
    let markup = |base: String| format!("{base}\n{}", js::JSX_HIGHLIGHT_QUERY);
    let html = tree_sitter_html::INJECTIONS_QUERY;
    let (language, rules, inside, locals): (tree_sitter::Language, String, &str, &str) = match grammar {
        Grammar::Bash => {
            (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY.into(), "", "")
        }
        Grammar::C => (tree_sitter_c::LANGUAGE.into(), tree_sitter_c::HIGHLIGHT_QUERY.into(), "", ""),
        Grammar::Container => (
            tree_sitter_containerfile::LANGUAGE.into(),
            tree_sitter_containerfile::HIGHLIGHTS_QUERY.into(),
            "",
            "",
        ),
        Grammar::Cpp => {
            let rules = format!("{}\n{}", tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY);
            (tree_sitter_cpp::LANGUAGE.into(), rules, "", "")
        }
        Grammar::Css => (tree_sitter_css::LANGUAGE.into(), tree_sitter_css::HIGHLIGHTS_QUERY.into(), "", ""),
        Grammar::Go => (tree_sitter_go::LANGUAGE.into(), tree_sitter_go::HIGHLIGHTS_QUERY.into(), "", ""),
        Grammar::Html | Grammar::Page => {
            (tree_sitter_html::LANGUAGE.into(), tree_sitter_html::HIGHLIGHTS_QUERY.into(), html, "")
        }
        Grammar::Java => {
            (tree_sitter_java::LANGUAGE.into(), tree_sitter_java::HIGHLIGHTS_QUERY.into(), "", "")
        }
        Grammar::Script => (js::LANGUAGE.into(), markup(js::HIGHLIGHT_QUERY.into()), "", js::LOCALS_QUERY),
        Grammar::Json => {
            // Luật đứng sau thắng, mà luật gốc xếp tên khoá trước chuỗi.
            let rules =
                format!("{}\n(pair key: (_) @string.special.key)", tree_sitter_json::HIGHLIGHTS_QUERY);
            (tree_sitter_json::LANGUAGE.into(), rules, "", "")
        }
        Grammar::Lua => (tree_sitter_lua::LANGUAGE.into(), tree_sitter_lua::HIGHLIGHTS_QUERY.into(), "", ""),
        Grammar::Php => (
            tree_sitter_php::LANGUAGE_PHP.into(),
            tree_sitter_php::HIGHLIGHTS_QUERY.into(),
            "((text) @injection.content (#set! injection.language \"html\") (#set! injection.combined))",
            "",
        ),
        Grammar::Python => {
            (tree_sitter_python::LANGUAGE.into(), tree_sitter_python::HIGHLIGHTS_QUERY.into(), "", "")
        }
        Grammar::Rust => {
            (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into(), "", "")
        }
        Grammar::Toml => {
            (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(), "", "")
        }
        Grammar::Typed => (ts::LANGUAGE_TYPESCRIPT.into(), typed(), "", js::LOCALS_QUERY),
        Grammar::TypedMarkup => (ts::LANGUAGE_TSX.into(), markup(typed()), "", js::LOCALS_QUERY),
        Grammar::Xml => {
            (tree_sitter_xml::LANGUAGE_XML.into(), tree_sitter_xml::XML_HIGHLIGHT_QUERY.into(), "", "")
        }
        Grammar::Yaml => {
            (tree_sitter_yaml::LANGUAGE.into(), tree_sitter_yaml::HIGHLIGHTS_QUERY.into(), "", "")
        }
    };
    let built = HighlightConfiguration::new(language, format!("{grammar:?}"), &rules, inside, locals);
    let mut built = built.map_err(|e| eprintln!("Broken highlighting rule {grammar:?}: {e}")).ok()?;
    // Ở các ngôn ngữ dữ liệu, `property` là tên khoá và đáng có màu riêng.
    let data = matches!(grammar, Grammar::Css | Grammar::Toml | Grammar::Yaml);
    let mut names: Vec<&str> = NAMES.iter().map(|(name, _)| *name).collect();
    let unused = names.len() - if data { 2 } else { 1 };
    names[unused] = "";
    built.configure(&names);
    Some(built)
}

/// Màu của cả một đoạn, xếp theo dòng.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Colors {
    spans: Vec<(u32, u32, Ink)>,
    /// Dòng thứ `i` gồm các đoạn từ `rows[i]` tới trước `rows[i + 1]`.
    rows: Vec<u32>,
}

impl Colors {
    pub fn row(&self, row: usize) -> impl Iterator<Item = (Range<usize>, Ink)> + '_ {
        let at = |i: usize| self.rows.get(i).map_or(self.spans.len(), |&n| n as usize);
        self.spans[at(row)..at(row + 1)].iter().map(|&(from, to, ink)| (from as usize..to as usize, ink))
    }

    /// Ghép từ nhiều nguồn: mỗi dòng lấy ở bản nào và dòng số mấy của bản đó.
    pub fn gather<'a>(rows: impl Iterator<Item = Option<(&'a Colors, usize)>>) -> Colors {
        let mut out = Colors::default();
        for from in rows {
            out.rows.push(out.spans.len() as u32);
            if let Some((colors, row)) = from {
                out.spans.extend(colors.row(row).map(|(r, ink)| (r.start as u32, r.end as u32, ink)));
            }
        }
        out
    }
}

/// `None` khi đoạn quá dài hoặc không đọc được; khi đó cứ dùng bản tô nhanh.
pub fn color(grammar: Grammar, text: &str) -> Option<Colors> {
    if text.len() > LONGEST {
        return None;
    }
    let mut out = Colors::default();
    let mut starts = vec![0];
    starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
    out.rows = Vec::with_capacity(starts.len());
    let mut row = 0;
    out.rows.push(0);
    each(grammar, text, |range, ink| {
        let mut from = range.start;
        while from < range.end {
            while starts.get(row + 1).is_some_and(|&next| next <= from) {
                row += 1;
                out.rows.push(out.spans.len() as u32);
            }
            let line_end = starts.get(row + 1).map_or(text.len(), |&next| next - 1);
            let to = range.end.min(line_end);
            if from < to {
                out.spans.push(((from - starts[row]) as u32, (to - starts[row]) as u32, ink));
            }
            from = to.max(from) + usize::from(to == line_end);
        }
    })?;
    out.rows.resize(starts.len(), out.spans.len() as u32);
    Some(out)
}

/// Như `color`, nhưng vị trí tính từ đầu đoạn.
pub fn flat(grammar: Grammar, text: &str) -> Option<Inks> {
    let mut out = Vec::new();
    each(grammar, text, |range, ink| out.push((range, ink)))?;
    Some(out)
}

fn each(grammar: Grammar, text: &str, mut put: impl FnMut(Range<usize>, Ink)) -> Option<()> {
    let script = if grammar == Grammar::Page { Grammar::Typed } else { Grammar::Script };
    let inside = move |name: &str| match name {
        "javascript" => rules(script),
        "css" => rules(Grammar::Css),
        "html" => rules(Grammar::Html),
        _ => None,
    };
    let mut painter = Highlighter::new();
    let events = painter.highlight(rules(grammar)?, text.as_bytes(), None, None, inside).ok()?;
    // Tên trong cùng thắng: dấu thoát nằm trong chuỗi, biến nằm trong `${…}`.
    let mut open: Vec<Option<Ink>> = Vec::new();
    for event in events {
        match event.ok()? {
            HighlightEvent::HighlightStart(name) => open.push(NAMES[name.0].1),
            HighlightEvent::HighlightEnd => drop(open.pop()),
            HighlightEvent::Source { start, end } => {
                if let Some(Some(ink)) = open.last() {
                    put(start..end, *ink);
                }
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inks(name: &str, text: &str) -> Vec<(String, Ink)> {
        let all = flat(of_name(name).unwrap(), text).unwrap();
        all.into_iter().map(|(r, ink)| (text[r].to_owned(), ink)).collect()
    }

    #[test]
    fn every_grammar_has_working_rules() {
        let all = [
            "sh",
            "c",
            "dockerfile",
            "cpp",
            "css",
            "go",
            "html",
            "java",
            "js",
            "json",
            "lua",
            "php",
            "py",
            "rs",
            "toml",
            "ts",
            "tsx",
            "vue",
            "xml",
            "yaml",
        ];
        assert_eq!(all.len(), COUNT);
        for name in all {
            assert!(rules(of_name(name).unwrap()).is_some(), "{name}");
            for odd in ["", "\n", "ặ\"'`{(<\\", "\0", "a\r\nb"] {
                assert!(color(of_name(name).unwrap(), odd).is_some(), "{name}: {odd:?}");
            }
        }
    }

    #[test]
    fn understands_what_words_alone_cannot_tell() {
        let has = |all: &[(String, Ink)], word: &str, ink: Ink| {
            assert!(all.iter().any(|(w, i)| w == word && *i == ink), "thiếu {word:?} {ink:?} trong {all:?}");
        };
        let lacks = |all: &[(String, Ink)], word: &str| {
            assert!(!all.iter().any(|(w, _)| w == word), "thừa {word:?} trong {all:?}");
        };
        // Biểu thức trong chuỗi mẫu là mã, dấu gạch chéo có khi là biểu thức chính quy.
        let ts = inks("ts", "const a = `x ${b.type} y`;\nconst r = /[\"/]/g; // hết\ntype T = string");
        lacks(&ts, "b");
        has(&ts, "// hết", Ink::Comment);
        has(&ts, "T", Ink::Type);
        // Chữ giữa hai thẻ không phải mã.
        let tsx = inks("tsx", "const a = <p className=\"x\">if you return</p>");
        lacks(&tsx, "return");
        has(&tsx, "p", Ink::Keyword);
        let rust = inks("rs", "let r#type = br\"a\\\"; // b\nself.match_all()");
        has(&rust, "// b", Ink::Comment);
        has(&rust, "match_all", Ink::Call);
        let html = inks("html", "<style>a{color:red}</style><script>let x = 1</script>");
        has(&html, "let", Ink::Keyword);
        has(&html, "color", Ink::Mark);
        has(&inks("vue", "<script lang=\"ts\">let x: number = 1</script>"), "number", Ink::Type);
        has(&inks("yaml", "tên: a\nb: |\n  c: d\n"), "b", Ink::Mark);
        has(&inks("json", "{\"a\": \"b\"}"), "\"a\"", Ink::Mark);
    }

    #[test]
    fn rows_line_up() {
        let text = "/* a\n\nb */ fn x() {}\n\n// ặ\n";
        let colors = color(Grammar::Rust, text).unwrap();
        let lines: Vec<&str> = text.split('\n').collect();
        let rows: Vec<Vec<&str>> =
            (0..lines.len()).map(|i| colors.row(i).map(|(r, _)| &lines[i][r]).collect()).collect();
        assert_eq!(rows[0], ["/* a"]);
        assert!(rows[1].is_empty());
        assert_eq!(rows[2][..3], ["b */", "fn", "x"]);
        assert_eq!((rows[4].as_slice(), rows.len()), (["// ặ"].as_slice(), 6));
        assert_eq!(colors.row(99).count(), 0);
        let mixed = Colors::gather([Some((&colors, 4)), None, Some((&colors, 0))].into_iter());
        assert_eq!((mixed.row(0).count(), mixed.row(1).count(), mixed.row(2).count()), (1, 0, 1));
    }
}
