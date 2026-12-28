use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn finds_languages_however_they_are_written() {
    let vi = find("vi").expect("there is a Vietnamese translation");
    for tag in ["vi-VN", "vi_VN.UTF-8", "VI", "vi-Latn-VN"] {
        assert_eq!(find(tag), Some(vi), "{tag}");
    }
    assert_eq!(find("en-US"), Some(0));
    assert_eq!(find("xx"), None);
    assert_eq!(find(""), None);
}

#[test]
fn remembers_the_choice() {
    let home = std::env::temp_dir().join(format!("x-agents-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(chosen(&home), None);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(file(&home), "vi\n").unwrap();
    assert_eq!(chosen(&home).as_deref(), Some("vi"));
    std::fs::write(file(&home), "xx").unwrap();
    assert_eq!(chosen(&home), None);
    std::fs::remove_dir_all(&home).unwrap();
}

/// Every text given to `t!` in the source, line continuations joined and escapes resolved.
fn texts_in(source: &str, into: &mut BTreeSet<String>) {
    for (at, _) in source.match_indices("t!(") {
        if source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(rest) = source[at + 3..].trim_start().strip_prefix('"') else { continue };
        let (mut text, mut chars) = (String::new(), rest.chars().peekable());
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    Some('n') => text.push('\n'),
                    Some('r') => text.push('\r'),
                    Some('t') => text.push('\t'),
                    Some(c) => text.push(c),
                    None => break,
                },
                c => text.push(c),
            }
        }
        into.insert(text);
    }
}

fn walk(dir: &Path, into: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("lang-macros/src/lib.rs") {
            texts_in(&std::fs::read_to_string(&path).unwrap(), into);
        }
    }
}

/// A new text without a translation, or a translation nothing uses anymore, fails here with its name.
#[test]
fn translations_match_the_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut used = BTreeSet::new();
    for one in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        if one.file_name() != "lang" && one.path().join("src").is_dir() {
            walk(&one.path().join("src"), &mut used);
        }
    }
    assert!(used.len() > 1000, "only {} texts found", used.len());
    for (code, _) in &ALL[1..] {
        let bytes = std::fs::read(root.join(format!("locales/{code}.json"))).unwrap();
        let known: BTreeMap<String, String> = serde_json::from_slice(&bytes).unwrap();
        let known: BTreeSet<String> = known.into_keys().filter(|k| k != "@name").collect();
        let missing: Vec<_> = used.difference(&known).collect();
        let unused: Vec<_> = known.difference(&used).collect();
        assert!(missing.is_empty() && unused.is_empty(), "{code}: missing {missing:#?}, unused {unused:#?}");
    }
}
