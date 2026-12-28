//! Tên các lệnh của `x-agents web`. Dòng lệnh, kịch bản và MCP cùng đọc bảng này, nên có ở đâu cũng giống nhau.

use super::{Action, Item};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use x_agents_lang::t;

/// (lệnh, cách viết, việc nó làm)
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("open", "<url> [--new] [--hidden]", "go to a page (--new: in a new tab)"),
    (
        "snapshot",
        "[target] [--only] [--diff]",
        "the page as text; --only: just the things you can use; --diff: what changed since the last one",
    ),
    ("click", "<target> [--right|--middle|--double]", "click"),
    ("type", "<target> <text> [--enter]", "replace what is in a field, or choose an option in a list"),
    ("write", "<text>", "insert text where the cursor is"),
    ("key", "<key>", "Enter, Escape, Tab, Control+a…"),
    ("check", "<target>", "tick a checkbox or radio; no-op if already ticked"),
    ("uncheck", "<target>", "untick"),
    ("focus", "<target>", "focus"),
    ("clear", "<target>", "empty a field"),
    ("select-all", "<target>", "select everything in a field"),
    ("hover", "<target>", "move the mouse over it"),
    ("drag", "<target> <target>", "drag one onto another"),
    ("view", "<target>", "scroll it into view"),
    ("scroll", "<px> [--in <target>]", "scroll the page or one part of it"),
    ("highlight", "<target>", "outline it for 4 s, to show the person"),
    (
        "mouse",
        "move|down|up|click|wheel <x> <y> [--right|--middle]",
        "raw mouse; for wheel, the pixels to turn",
    ),
    (
        "get",
        "text|html|value|box|count <target> | attr|style <target> <name> | url | title",
        "read something",
    ),
    ("is", "visible|enabled|checked|focused <target>", "true or false"),
    (
        "wait",
        "<text> | --for <target> | --url <pattern> | --js <code> | --idle  [--gone] [--timeout <s>]",
        "wait, 10 s at most unless told otherwise",
    ),
    (
        "shot",
        "<file> [--full] [--of <target>] [--labels]",
        "picture; .jpg or .png; --labels draws the snapshot numbers on it",
    ),
    ("pdf", "<file>", "save as PDF"),
    ("upload", "<target> <file>…", "put files in a file field"),
    ("download", "<target> <file> [--timeout <s>]", "click it and wait for the file"),
    ("eval", "<javascript> [--timeout <s>]", "run code in the page; may be async"),
    (
        "notes",
        "[--clear]",
        "what the person pointed at on this page for you; with --here: the tab they are looking at",
    ),
    ("console", "[--errors] [--limit <n>]", "logs and errors since the page opened"),
    ("network", "[--failed] [--url <pattern>] [--limit <n>] [--clear]", "requests of this tab"),
    (
        "route",
        "<pattern> block | <pattern> <body> [--status <n>] [--type <mime>] | list | off [pattern]",
        "block requests or answer them yourself",
    ),
    (
        "cookies",
        "[get [name] | set <name> <value> | delete <name>] [--url <url>] [--domain <d>] [--path <p>] [--same-site <s>] [--secure] [--http-only] [--expires <epoch>]",
        "cookies of this page",
    ),
    (
        "storage",
        "local|session [get [key] | set <key> <value> | delete <key> | clear]",
        "localStorage and sessionStorage",
    ),
    ("headers", "<json>", "extra headers on every request"),
    ("auth", "<user> <password>", "answer for HTTP sign-in; no arguments: forget it"),
    ("offline", "on|off", "cut the network"),
    ("geo", "<lat> <lon> [--accuracy <m>]", "pretend to be somewhere"),
    ("media", "dark|light|print|off [--reduced-motion]", "colour scheme and print layout"),
    ("device", "iphone|iphone-se|iphone-max|ipad|pixel|galaxy", "pretend to be a phone or tablet"),
    ("size", "<width> <height>", "pretend size; 0 0: back to normal"),
    ("reset", "", "undo device, geo, media, headers, offline, routes and auth"),
    ("clipboard", "[text]", "read, or copy text"),
    ("dialog", "yes|no [text]", "answer an open alert, confirm or prompt"),
    ("back", "", ""),
    ("forward", "", ""),
    ("reload", "[--hard]", "--hard: ignore the cache"),
    ("stop", "", "stop loading"),
    ("tabs", "", "all tabs, * is yours"),
    ("tab", "<n>", "switch to a tab"),
    ("close", "", "close the tab"),
];

/// Cờ có giá trị đi kèm; còn lại chỉ là bật.
const VALUED: &[&str] = &[
    "in",
    "for",
    "url",
    "js",
    "timeout",
    "of",
    "limit",
    "status",
    "type",
    "domain",
    "path",
    "same-site",
    "expires",
    "accuracy",
];
const FLAGS: &[&str] = &[
    "new",
    "hidden",
    "only",
    "diff",
    "right",
    "middle",
    "double",
    "enter",
    "gone",
    "idle",
    "full",
    "labels",
    "errors",
    "failed",
    "clear",
    "secure",
    "http-only",
    "reduced-motion",
    "hard",
];

/// Những lệnh khớp với chữ cần tìm; trống là tất cả.
pub fn help(words: &str) -> String {
    let words = words.to_lowercase();
    let wanted: Vec<&str> = words.split_whitespace().collect();
    let fits = |c: &&(&str, &str, &str)| {
        let all = format!("{} {} {}", c.0, c.1, c.2).to_lowercase();
        wanted.is_empty() || wanted.iter().any(|w| all.contains(w))
    };
    let line = |c: &(&str, &str, &str)| format!("  {}\n      {}", format!("{} {}", c.0, c.1).trim_end(), c.2);
    let found: Vec<_> = COMMANDS.iter().filter(fits).map(line).collect();
    if found.is_empty() { "(no such command)".into() } else { found.join("\n") }
}

/// Một lệnh đã hiểu. `file`: nơi ghi hình.
pub struct Parsed {
    pub action: Action,
    pub file: Option<String>,
}

pub fn parse(args: &[String]) -> Result<Parsed, String> {
    let (name, rest) = args.split_first().ok_or(t!("Missing command"))?;
    let name = name.as_str();
    let usage = || {
        let known = COMMANDS.iter().find(|c| c.0 == name);
        known.map_or(format!("Unknown command: {name}"), |c| format!("Usage: {} {}", c.0, c.1))
    };
    if !COMMANDS.iter().any(|c| c.0 == name) {
        return Err(usage());
    }
    let (mut words, mut flags) = (Vec::new(), Map::new());
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        match word.strip_prefix("--") {
            // Sau `--` là chữ thường, kể cả khi bắt đầu bằng dấu gạch.
            Some("") => words.extend(rest.by_ref().map(String::as_str)),
            Some(flag) if VALUED.contains(&flag) => {
                let value = rest.next().ok_or_else(|| format!("--{flag} needs a value"))?;
                flags.insert(flag.into(), value.as_str().into());
            }
            Some(flag) if FLAGS.contains(&flag) => drop(flags.insert(flag.into(), true.into())),
            Some(flag) => return Err(format!("Unknown option --{flag}. {}", usage())),
            None => words.push(word),
        }
    }
    let has = |flag: &str| flags.contains_key(flag);
    let flag = |name: &str| flags.get(name).and_then(Value::as_str);
    let number = |s: &str| s.parse::<f64>().map_err(|_| format!("\"{s}\" is not a number"));
    let valued = |name: &str| flag(name).map(number).transpose();
    let item = |s: &str| Item::from(s);
    let act = |what: &str, args: Value| Action::Do { what: what.into(), args };
    let button = if has("right") {
        "right"
    } else if has("middle") {
        "middle"
    } else {
        "left"
    };
    let seconds = valued("timeout")?;
    let mut file = None;
    let action = match (name, &words[..]) {
        ("open", [url]) => {
            Action::Open { url: (*url).into(), new_tab: has("new"), hidden: has("hidden").then_some(true) }
        }
        ("open", []) => {
            Action::Open { url: String::new(), new_tab: false, hidden: has("hidden").then_some(true) }
        }
        ("snapshot", target @ ([] | [_])) => {
            act("snapshot", json!({ "item": target.first(), "only": has("only"), "diff": has("diff") }))
        }
        ("click", [t]) => {
            act("click", json!({ "item": t, "button": button, "times": if has("double") { 2 } else { 1 } }))
        }
        ("type", [t, text]) => Action::Type { item: item(t), text: (*text).into(), enter: has("enter") },
        ("write", [text]) => act("write", json!({ "text": text })),
        ("key", [key]) => Action::Key { key: (*key).into() },
        ("check" | "uncheck", [t]) => act("check", json!({ "item": t, "on": name == "check" })),
        ("focus" | "clear" | "view" | "highlight", [t]) => act(name, json!({ "item": t })),
        ("select-all", [t]) => act("select_all", json!({ "item": t })),
        ("hover", [t]) => Action::Hover { item: item(t) },
        ("drag", [from, to]) => act("drag", json!({ "from": from, "to": to })),
        ("scroll", [by]) if has("in") => act("scroll", json!({ "item": flag("in"), "by": number(by)? })),
        ("scroll", [by]) => Action::Scroll { by: number(by)? as i32 },
        ("mouse", ["wheel", x, y]) => {
            act("mouse", json!({ "do": "wheel", "dx": number(x)?, "dy": number(y)? }))
        }
        ("mouse", [what @ ("move" | "down" | "up" | "click"), x, y]) => {
            act("mouse", json!({ "do": what, "x": number(x)?, "y": number(y)?, "button": button }))
        }
        ("get", [what @ ("url" | "title")]) => act("get", json!({ "what": what })),
        ("get", [what @ ("text" | "html" | "value" | "box" | "count"), t]) => {
            act("get", json!({ "what": what, "item": t }))
        }
        ("get", [what @ ("attr" | "style"), t, one]) => {
            act("get", json!({ "what": what, "item": t, "name": one }))
        }
        ("is", [what @ ("visible" | "enabled" | "checked" | "focused"), t]) => {
            act("is", json!({ "what": what, "item": t }))
        }
        ("wait", [text]) => {
            Action::Wait { text: (*text).into(), gone: has("gone"), seconds: seconds.unwrap_or(10.) as u64 }
        }
        ("wait", []) if has("for") || has("url") || has("js") || has("idle") => {
            let seconds = seconds.unwrap_or(10.) as u64;
            let what = json!({
                "item": flag("for"), "url": flag("url"), "code": flag("js"), "gone": has("gone"), "seconds": seconds,
            });
            act("wait", what)
        }
        ("shot", [to]) => {
            file = Some((*to).to_owned());
            let jpeg = [".jpg", ".jpeg"].iter().any(|e| to.to_lowercase().ends_with(e));
            if jpeg || has("of") || has("labels") {
                let how =
                    json!({ "item": flag("of"), "labels": has("labels"), "jpeg": jpeg, "full": has("full") });
                act("shot", how)
            } else {
                Action::Shot { full: has("full") }
            }
        }
        ("pdf", [to]) => Action::Pdf { file: whole(to)? },
        ("upload", [t, files @ ..]) if !files.is_empty() => {
            let files = files.iter().map(|f| whole(f)).collect::<Result<_, _>>()?;
            Action::Upload { item: item(t), files }
        }
        ("download", [t, to]) => {
            act("download", json!({ "item": t, "file": whole(to)?, "seconds": seconds.unwrap_or(60.) }))
        }
        ("eval", [code]) => Action::Eval { code: (*code).into(), seconds: seconds.map(|s| s as u64) },
        ("notes", []) => act("notes", json!({ "clear": has("clear") })),
        ("console", []) => act(
            "console",
            json!({ "errors": has("errors"), "limit": valued("limit")?.unwrap_or(100.) as u64 }),
        ),
        ("network", []) => {
            let limit = valued("limit")?.unwrap_or(50.) as u64;
            act(
                "network",
                json!({ "failed": has("failed"), "clear": has("clear"), "url": flag("url"), "limit": limit }),
            )
        }
        ("route", ["list"]) => act("route", json!({ "do": "list" })),
        ("route", ["off", pattern @ ..]) => act("route", json!({ "do": "off", "pattern": pattern.first() })),
        ("route", [pattern, "block"]) => act("route", json!({ "do": "block", "pattern": pattern })),
        ("route", [pattern, body]) => {
            let status = valued("status")?.unwrap_or(200.) as u16;
            let answer = json!({ "do": "answer", "pattern": pattern, "body": body, "status": status, "type": flag("type") });
            act("route", answer)
        }
        ("cookies", [] | ["get"]) => act("cookies", json!({ "do": "get", "url": flag("url") })),
        ("cookies", ["get", one]) => act("cookies", json!({ "do": "get", "name": one, "url": flag("url") })),
        ("cookies", ["delete", one]) => {
            act("cookies", json!({ "do": "delete", "name": one, "url": flag("url") }))
        }
        ("cookies", ["set", one, value]) => {
            let mut cookie = json!({ "do": "set", "name": one, "value": value, "url": flag("url") });
            for (key, name) in [("domain", "domain"), ("path", "path"), ("same-site", "sameSite")] {
                cookie[name] = flag(key).into();
            }
            cookie["expires"] = valued("expires")?.into();
            for (key, name) in [("secure", "secure"), ("http-only", "httpOnly")] {
                cookie[name] = has(key).then_some(true).into();
            }
            act("cookies", cookie)
        }
        ("storage", [kind @ ("local" | "session"), what @ ..]) => {
            let (what, key, value) = match *what {
                [] | ["get"] => ("get", "", ""),
                [what @ ("get" | "delete"), key] => (what, key, ""),
                ["set", key, value] => ("set", key, value),
                ["clear"] => ("clear", "", ""),
                _ => return Err(usage()),
            };
            act("storage", json!({ "kind": kind, "do": what, "key": key, "value": value }))
        }
        ("headers", [all]) => {
            let all: Map<String, Value> = serde_json::from_str(all).map_err(|e| format!("headers: {e}"))?;
            act("headers", json!({ "headers": all }))
        }
        ("auth", []) => act("auth", json!({})),
        ("auth", [user, pass]) => act("auth", json!({ "user": user, "pass": pass })),
        ("offline", [on @ ("on" | "off")]) => act("offline", json!({ "on": *on == "on" })),
        ("geo", [lat, lon]) => {
            let at = json!({ "lat": number(lat)?, "lon": number(lon)?, "accuracy": valued("accuracy")? });
            act("geo", at)
        }
        ("media", [what @ ("dark" | "light" | "print" | "off")]) => {
            let scheme = if matches!(*what, "dark" | "light") { *what } else { "" };
            let media = if *what == "print" { "print" } else { "" };
            let motion = if has("reduced-motion") { "reduce" } else { "" };
            act("media", json!({ "scheme": scheme, "media": media, "motion": motion }))
        }
        ("device", [device]) => act("device", json!({ "name": device })),
        ("size", [width, height]) => {
            Action::Size { width: number(width)? as u32, height: number(height)? as u32 }
        }
        ("reset", []) => act("reset", json!({})),
        ("clipboard", []) => act("clipboard", json!({})),
        ("clipboard", [text]) => act("clipboard", json!({ "text": text })),
        ("dialog", [answer @ ("yes" | "no"), rest @ ..]) => {
            let text = (!rest.is_empty()).then(|| rest.join(" "));
            Action::Answer { id: None, yes: *answer == "yes", text }
        }
        ("back", []) => Action::Back,
        ("forward", []) => Action::Forward,
        ("reload", []) if has("hard") => Action::HardReload,
        ("reload", []) => Action::Reload,
        ("stop", []) => Action::Stop,
        ("tabs", []) => Action::Tabs,
        ("tab", [n]) => Action::Tab { index: number(n)? as usize },
        ("close", []) => Action::CloseTab,
        _ => return Err(usage()),
    };
    Ok(Parsed { action, file })
}

fn whole(file: &str) -> Result<PathBuf, String> {
    std::path::absolute(file).map_err(|e| format!("{file}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(line: &str) -> Result<Action, String> {
        parse(&line.split(' ').map(str::to_owned).collect::<Vec<_>>()).map(|p| p.action)
    }

    #[test]
    fn commands_read_the_same_everywhere() {
        assert!(matches!(said("type #a xin --enter"), Ok(Action::Type { enter: true, .. })));
        assert!(matches!(said("scroll -300"), Ok(Action::Scroll { by: -300 })));
        assert!(matches!(said("wait --url */xong --timeout 3"), Ok(Action::Do { .. })));
        assert!(matches!(said("write -- --khong-phai-co"), Ok(Action::Do { .. })));
        assert!(said("click").unwrap_err().starts_with("Usage: click"));
        assert!(said("click 1 --la").unwrap_err().contains("--la"));
        assert!(said("bay").unwrap_err().contains("bay"));
        assert!(help("cookie").contains("cookies") && !help("cookie").contains("drag"));
    }
}
