//! Gọi tên công cụ cho người đọc: lệnh gì, file nào, sửa ra sao.

use super::{Does, Tool, text};
use serde_json::Value;
use x_agents_lang::t;

/// Đường dẫn trong dự án thì bỏ phần đầu cho gọn.
pub fn near(path: &str, cwd: &str) -> String {
    let rest = path.strip_prefix(cwd).and_then(|r| r.strip_prefix(['/', '\\']));
    rest.filter(|r| !r.is_empty()).unwrap_or(path).to_owned()
}

/// Công cụ của Claude.
pub fn claude(name: &str, input: &Value, cwd: &str) -> Tool {
    let get = |key: &str| text(&input[key]);
    let path = |key: &str| near(&get(key), cwd);
    let (kind, title, about) = match name {
        "Bash" | "PowerShell" => (Does::Run, get("command"), get("description")),
        "BashOutput" | "TaskOutput" => (Does::Read, t!("Background task result").into(), String::new()),
        "Monitor" => (Does::Run, get("command"), get("description")),
        "Read" => {
            let from = input["offset"].as_u64();
            let lines = input["limit"].as_u64().map(|n| match from {
                Some(from) => t!("lines {from}–{}", from + n.saturating_sub(1)),
                None => t!("first {n} lines"),
            });
            (Does::Read, path("file_path"), lines.or(from.map(|f| t!("from line {f}"))).unwrap_or_default())
        }
        "Write" | "Edit" | "MultiEdit" => (Does::Edit, path("file_path"), String::new()),
        "NotebookEdit" => (Does::Edit, path("notebook_path"), String::new()),
        "Grep" => (Does::Find, get("pattern"), path("path")),
        "Glob" => (Does::Find, get("pattern"), path("path")),
        "ToolSearch" => (Does::Find, get("query"), t!("search tools").into()),
        "WebFetch" => (Does::Web, get("url"), String::new()),
        "WebSearch" => (Does::Web, get("query"), String::new()),
        "Task" | "Agent" => (Does::Agent, get("description"), get("subagent_type")),
        "Skill" => (Does::Other, get("skill"), get("args")),
        _ => (Does::Other, String::new(), String::new()),
    };
    let known = !title.is_empty();
    let own = |name: &str| match name.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
        Some((server, tool)) => format!("{} · {}", server.replace('_', " "), tool.replace('_', " ")),
        None => name.to_owned(),
    };
    let diff = if kind == Does::Edit { proposed(name, input) } else { String::new() };
    Tool {
        name: name.into(),
        kind,
        title: if known { title } else { own(name) },
        about,
        input: match kind {
            Does::Agent => get("prompt"),
            Does::Other if input.as_object().is_some_and(|o| !o.is_empty()) => {
                super::clip(&serde_json::to_string_pretty(input).unwrap_or_default())
            }
            _ => String::new(),
        },
        diff,
        ..Tool::default()
    }
}

/// Bản sửa mà công cụ định làm. Chưa biết nó nằm ở dòng nào nên đánh số từ 1; làm xong sẽ có số thật.
fn proposed(name: &str, input: &Value) -> String {
    match name {
        "Write" => added(input["content"].as_str().unwrap_or_default()),
        "MultiEdit" => {
            let edits = input["edits"].as_array().into_iter().flatten();
            edits.map(replaced).collect()
        }
        _ => replaced(input),
    }
}

fn replaced(edit: &Value) -> String {
    changed(edit["old_string"].as_str().unwrap_or_default(), edit["new_string"].as_str().unwrap_or_default())
}

pub fn added(content: &str) -> String {
    let count = content.lines().count();
    let mut out = format!("@@ -0,0 +1,{count} @@\n");
    for line in content.lines() {
        out += &format!("+{line}\n");
    }
    super::clip(&out)
}

/// So hai đoạn ngắn: phần giống ở đầu và cuối giữ nguyên, khúc giữa là bỏ rồi thêm.
pub fn changed(old: &str, new: &str) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut out = format!("@@ -1,{} +1,{} @@\n", a.len(), b.len());
    let mut put = |sign: char, lines: &[&str]| {
        for line in lines {
            out.push(sign);
            out.push_str(line);
            out.push('\n');
        }
    };
    put(' ', &a[..head]);
    put('-', &a[head..a.len() - tail]);
    put('+', &b[head..b.len() - tail]);
    put(' ', &a[a.len() - tail..]);
    super::clip(&out)
}

/// `structuredPatch` mà Claude trả về sau khi sửa.
pub fn patch(hunks: &Value) -> Option<String> {
    let hunks = hunks.as_array().filter(|h| !h.is_empty())?;
    let mut out = String::new();
    for hunk in hunks {
        let n = |key: &str| hunk[key].as_u64().unwrap_or(0);
        out += &format!("@@ -{},{} +{},{} @@\n", n("oldStart"), n("oldLines"), n("newStart"), n("newLines"));
        for line in hunk["lines"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            out += line;
            out.push('\n');
        }
    }
    Some(super::clip(&out))
}

/// Codex bọc lệnh trong `bash -lc '…'`; người đọc chỉ cần phần bên trong.
pub fn bare_command(command: &str) -> String {
    let mut words = command.splitn(3, ' ');
    let (Some(shell), Some(flag), Some(body)) = (words.next(), words.next(), words.next()) else {
        return command.into();
    };
    let name = shell.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe");
    if !matches!(name, "bash" | "zsh" | "sh" | "powershell" | "pwsh" | "cmd") || !flag.starts_with(['-', '/'])
    {
        return command.into();
    }
    let body = body.strip_prefix("-Command ").unwrap_or(body).trim();
    match body.as_bytes() {
        [b'\'', .., b'\''] => body[1..body.len() - 1].replace(r"'\''", "'").replace(r#"'"'"'"#, "'"),
        [b'"', .., b'"'] => body[1..body.len() - 1].replace("\\\"", "\"").replace("\\$", "$"),
        _ => body.into(),
    }
}

/// Một dòng tả việc đang làm.
pub fn doing(tool: &Tool) -> String {
    let title = super::first_line(&tool.title);
    let verb = match tool.kind {
        Does::Run if !tool.about.is_empty() => return super::first_line(&tool.about),
        Does::Run => t!("Run"),
        Does::Read => t!("Read"),
        Does::Edit => t!("Edit"),
        Does::Find => t!("Search"),
        Does::Web => t!("Read the web"),
        Does::Agent => t!("Delegate"),
        Does::Other => t!("Use"),
    };
    format!("{verb} {title}")
}

pub fn verb(kind: Does) -> &'static str {
    match kind {
        Does::Run => t!("Run a command"),
        Does::Read => t!("Read"),
        Does::Edit => t!("Edit files"),
        Does::Find => t!("Search"),
        Does::Web => t!("Use the web"),
        Does::Agent => t!("Give work to a subagent"),
        Does::Other => t!("Use a tool"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unwraps_shell_commands() {
        assert_eq!(bare_command("/bin/bash -lc 'echo '\\''a'\\'' | wc'"), "echo 'a' | wc");
        assert_eq!(bare_command("/bin/zsh -lc \"echo \\\"a\\\"\""), "echo \"a\"");
        assert_eq!(bare_command("/bin/zsh -lc ls"), "ls");
        assert_eq!(bare_command("git status -s"), "git status -s");
    }

    #[test]
    fn an_edit_shows_only_what_differs() {
        assert_eq!(changed("a\nb\nc", "a\nX\nY\nc"), "@@ -1,3 +1,4 @@\n a\n-b\n+X\n+Y\n c\n");
        assert_eq!(changed("a", "a\na"), "@@ -1,1 +1,2 @@\n a\n+a\n");
    }

    #[test]
    fn names_tools_for_people() {
        let edit = claude(
            "Edit",
            &json!({"file_path": "/du/an/src/a.rs", "old_string": "1", "new_string": "2"}),
            "/du/an",
        );
        assert_eq!((edit.kind, edit.title.as_str()), (Does::Edit, "src/a.rs"));
        let far = claude("Read", &json!({"file_path": "/khac/b.rs", "offset": 10, "limit": 5}), "/du/an");
        assert_eq!((far.title.as_str(), far.about.as_str()), ("/khac/b.rs", "lines 10–14"));
        assert_eq!(claude("mcp__my_db__run_query", &json!({}), "/").title, "my db · run query");
    }
}
