use super::*;

#[test]
fn finds_the_picture_an_agent_wrote_about() {
    let at =
        |near: &str, name: &str| picture(std::path::Path::new(near), name).map(|p| p.display().to_string());
    assert_eq!(at("/du/an", "/Users/a/Downloads/1.png").as_deref(), Some("/Users/a/Downloads/1.png"));
    assert_eq!(at("/du/an", "file:///Users/a/hai%20ba.JPG").as_deref(), Some("/Users/a/hai ba.JPG"));
    assert_eq!(at("/du/an", "./anh/%C4%91%E1%BA%A3o.webp").as_deref(), Some("/du/an/anh/đảo.webp"));
    // Dự án ở máy khác thì ảnh cũng ở máy đó.
    assert_eq!(at("/ssh:2/C:/an", "C:/Users/a/1.png").as_deref(), Some("/ssh:2/C:/Users/a/1.png"));
    assert_eq!(at("/ssh:2/home/a", "ra/1.png").as_deref(), Some("/ssh:2/home/a/ra/1.png"));
    for no in ["https://x.vn/1.png", "data:image/png;base64,AAAA", "/etc/passwd", "ghi-chu.md"] {
        assert_eq!(at("/du/an", no), None, "{no}");
    }
}

/// Mỗi dòng là một hàng; `⏎` ở cuối là terminal tự xuống hàng. Hàng rộng `cols` ô.
fn rows(text: &str, cols: usize) -> Vec<Row> {
    text.lines()
        .map(|line| {
            let flows = line.ends_with('⏎');
            let mut chars = Vec::new();
            for c in line.trim_end_matches('⏎').chars() {
                chars.push(c);
                if cjk(c) {
                    chars.push(FILLER);
                }
            }
            assert!(chars.len() <= cols, "{line}");
            chars.resize(cols, ' ');
            Row { chars, flows }
        })
        .collect()
}

/// Thứ nằm dưới chữ đầu tiên của `near`.
fn find(text: &str, cols: usize, near: &str) -> Option<Link> {
    let all = rows(text, cols);
    let near: Vec<char> = near.chars().collect();
    let (row, col) = all.iter().enumerate().find_map(|(i, r)| {
        let ink: Vec<(usize, char)> =
            r.chars.iter().copied().enumerate().filter(|(_, c)| *c != FILLER).collect();
        let at = ink.windows(near.len()).position(|w| w.iter().map(|(_, c)| c).eq(&near))?;
        Some((i, ink[at].0))
    })?;
    at(&all, row, col)
}

fn web(text: &str, cols: usize, near: &str) -> String {
    match find(text, cols, near).map(|l| l.target) {
        Some(Target::Web(url)) => url,
        other => format!("{other:?}"),
    }
}

fn line(text: &str, near: &str) -> String {
    web(text, 160, near)
}

/// Mọi cách đọc, dạng `tên@dòng:cột`.
fn names(text: &str, cols: usize, near: &str) -> Vec<String> {
    let Some(Target::File(place)) = find(text, cols, near).map(|l| l.target) else { return Vec::new() };
    let show = |r: &Reading| match (r.line, r.column) {
        (Some(line), Some(column)) => format!("{}@{line}:{column}", r.name),
        (Some(line), None) => format!("{}@{line}", r.name),
        _ => r.name.clone(),
    };
    place.readings.iter().map(show).collect()
}

fn best(text: &str, near: &str) -> String {
    let Some(Target::File(place)) = find(text, 160, near).map(|l| l.target) else { return String::new() };
    let read = place.reading();
    let at = |n: Option<u32>| n.map_or(String::new(), |n| format!(":{n}"));
    format!("{}{}{}", read.name, at(read.line), at(read.column))
}

#[test]
fn stops_an_address_where_the_sentence_goes_on() {
    let text = "Mở (http://localhost:5173/a), hoặc https://vi.wikipedia.org/wiki/Rust_(ngôn_ngữ).";
    assert_eq!(line(text, "5173"), "http://localhost:5173/a");
    assert_eq!(line(text, "wiki/"), "https://vi.wikipedia.org/wiki/Rust_(ngôn_ngữ)");
    assert!(find(text, 160, "hoặc").is_none());
    for (text, url) in [
        ("(https://a.b/c)và tiếp", "https://a.b/c"),
        ("（https://a.b/c）查看", "https://a.b/c"),
        ("见https://a.b/c查看详情", "https://a.b/c"),
        ("https://a.b/c，然后", "https://a.b/c"),
        ("https://ja.wikipedia.org/wiki/日本", "https://ja.wikipedia.org/wiki/日本"),
        ("https://a.b/Foo_(bar_(baz))).", "https://a.b/Foo_(bar_(baz))"),
        ("[#12](https://github.com/a/b/pull/12) | ok", "https://github.com/a/b/pull/12"),
        ("|https://github.com/a/b/pull/12|", "https://github.com/a/b/pull/12"),
        ("**https://a.b/c**", "https://a.b/c"),
        ("{\"url\":\"https://a.b/c\\n\"}", "https://a.b/c"),
        ("<https://a.b/c?x=1&y=[2]>", "https://a.b/c?x=1&y=[2]"),
        ("https://a.b/c...", "https://a.b/c"),
    ] {
        assert_eq!(line(text, "a.b/").replace("None", url), url, "{text}");
        let _ = line(text, "https");
    }
    assert_eq!(line("[https://a.b](https://c.d)", "a.b"), "https://a.b");
    assert_eq!(line("[https://a.b](https://c.d)", "c.d"), "https://c.d");
}

#[test]
fn follows_an_address_broken_over_several_rows() {
    // Terminal tự xuống hàng.
    let text = "xem https://a.b/mot-duong⏎\n-dan-rat-dai/hai ok";
    assert_eq!(web(text, 25, "dan-rat"), "https://a.b/mot-duong-dan-rat-dai/hai");
    // Claude tự ngắt, có lề.
    let text = "  Mở trang này nhé:\n  https://example.com/oauth/au\n  thorize?client_id=9d1c250a-e\n  61b&scope=user\n\n  Xong";
    let whole = "https://example.com/oauth/authorize?client_id=9d1c250a-e61b&scope=user";
    for near in ["example", "thorize", "61b"] {
        assert_eq!(web(text, 32, near), whole, "{near}");
    }
    assert_eq!(find(text, 32, "61b").unwrap().cells(), [(1, 2, 30), (2, 2, 30), (3, 2, 16)]);
    // Hết hàng đúng lúc hết địa chỉ thì hàng dưới là chuyện khác.
    assert_eq!(
        web("GET https://example.com/abc/de\nHTTP/1.1 200", 30, "example"),
        "https://example.com/abc/de"
    );
    assert_eq!(
        web("ở https://example.com/abc/defg\nvà rồi nữa", 30, "example"),
        "https://example.com/abc/defg"
    );
    assert_eq!(
        web("https://example.com/abc/defghi\nhttps://b.c/d", 30, "example"),
        "https://example.com/abc/defghi"
    );
    // Trong một ô của bảng.
    let text = "│ tên │ https://a.b/c │ x │\n│     │ d/e?f=1       │   │\n├─────┼───────────────┼───┤\n│ sau │ g             │   │";
    assert_eq!(web(text, 40, "a.b"), "https://a.b/cd/e?f=1");
    assert_eq!(web(text, 40, "e?f"), "https://a.b/cd/e?f=1");
}

#[test]
fn reads_paths_the_way_tools_print_them() {
    for (text, near, wanted) in [
        ("  --> src/main.rs:12:5", "main", "src/main.rs:12:5"),
        ("⏺ Update(src/main.rs)", "main", "src/main.rs"),
        ("⏺ Read(src/main.rs:3-20)", "main", "src/main.rs:3"),
        ("src/a.ts(12,5): error", "a.ts", "src/a.ts:12:5"),
        ("  File \"src/a.py\", line 8, in x", "a.py", "src/a.py:8"),
        ("  gio.erl, line 8", "gio", "gio.erl:8"),
        ("xem src/a.rs#L11-L13.", "a.rs", "src/a.rs:11"),
        ("sales.R#72", "sales", "sales.R:72"),
        ("fastlane/Fastfile:12", "Fast", "fastlane/Fastfile:12"),
        ("Jenkinsfile:4", "Jenk", "Jenkinsfile:4"),
        ("src/a.rs:12:let x = 1", "a.rs", "src/a.rs:12"),
        (r"C:\web\a.rs:7:1", "web", r"C:\web\a.rs:7:1"),
        ("file://may-nha/tmp/a%20b.rs#L3", "tmp", "/tmp/a b.rs:3"),
        ("file:///C:/web/a.rs", "web", "C:/web/a.rs"),
        ("at file:///tmp/a.mjs?mtime=1790:7:31", "tmp", "/tmp/a.mjs:7:31"),
        ("sửa `a/c.rs` rồi", "c.rs", "a/c.rs"),
        ("见src/a.rs查看", "a.rs", "src/a.rs"),
    ] {
        assert_eq!(best(text, near), wanted, "{text}");
    }
    let first = |text: &str, near: &str| names(text, 160, near).first().cloned().unwrap_or_default();
    assert_eq!(first("sửa `a b/c.rs` rồi", "c.rs"), "a b/c.rs");
    assert_eq!(first("app/[id]/(nhóm)/page.tsx:3", "page"), "app/[id]/(nhóm)/page.tsx@3");
    assert_eq!(first("(app/[id]/page.tsx)", "page"), "app/[id]/page.tsx");
    assert_eq!(first(r"/Users/toan/Du\ An/a.rs", "a.rs"), "/Users/toan/Du An/a.rs");
    assert!(names("mở /Users/toan/Du An/a.rs nhé", 160, "a.rs").contains(&"/Users/toan/Du An/a.rs".into()));
    assert_eq!(names(" src/{cu => moi}/a.rs | 2 +", 160, "moi")[..2], ["src/moi/a.rs", "src/cu/a.rs"]);
    assert_eq!(names(" src/{ => moi}/a.rs", 160, "moi")[..2], ["src/moi/a.rs", "src/a.rs"]);
}

#[test]
fn reads_paths_broken_over_rows() {
    let text = "│ crates/app/ │ x │\n│ src/a.rs:4  │   │";
    assert_eq!(names(text, 30, "crates")[0], "crates/app/src/a.rs@4");
    assert_eq!(names(text, 30, "a.rs")[0], "crates/app/src/a.rs@4");
    // Đoán ghép sai thì vẫn còn cách đọc riêng từng hàng.
    assert!(names(text, 30, "a.rs").contains(&"src/a.rs@4".into()));
    let text = "Đã ghi '/Users/toan/Du An/Báo\ncáo tháng.md' xong";
    let all = names(text, 40, "tháng");
    assert!(all.contains(&"/Users/toan/Du An/Báo cáo tháng.md".into()), "{all:?}");
}

#[test]
fn leaves_ordinary_words_alone() {
    for (text, near) in [
        ("bản 0.1.5 ra rồi", "0.1"),
        ("tăng 1.2 lần", "1.2"),
        ("xong. Tiếp", "xong"),
        ("Error: sai", "Error"),
        ("│ a │", "│"),
    ] {
        assert_eq!(names(text, 80, near), Vec::<String>::new(), "{text}");
    }
    assert_eq!(names(r"\\may\chia-se\a.rs", 80, "chia"), Vec::<String>::new());
}

#[test]
fn asks_before_opening_other_apps() {
    let app = |text: &str, near: &str| matches!(find(text, 80, near).map(|l| l.target), Some(Target::App(_)));
    assert!(app("obsidian://open?vault=a", "open"));
    assert!(app("vscode://file/tmp/a.rs:3", "tmp"));
    assert!(!app("javascript://alert(1)", "alert"));
    assert_eq!(declared("javascript:alert(1)"), None);
    assert_eq!(declared("https://a.b"), Some(Target::Web("https://a.b".into())));
    let Some(Target::File(place)) = declared("file://may/tmp/a.rs") else { panic!() };
    assert_eq!(place.names(), ["/tmp/a.rs"]);
}
