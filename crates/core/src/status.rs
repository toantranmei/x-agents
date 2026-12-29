//! Agent trong terminal đang chạy, đang chờ người, hay đã xong.
//!
//! Claude Code báo thẳng qua hook. Agent không có hook (hoặc máy có bản cũ) thì đoán từ tiêu đề
//! terminal: các agent đều quay một ký hiệu ở đó khi đang làm việc.

use crate::paths::{Paths, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use x_agents_lang::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Vừa mở, chưa làm gì.
    Ready,
    Running,
    /// Cần người trả lời hoặc cho phép.
    Waiting,
    /// Trả lời xong, nhưng việc nó để chạy nền (máy chủ thử, bản dựng…) vẫn chạy.
    Monitoring,
    /// Lượt bị ngắt vì lỗi: hết hạn mức, mất mạng…
    Failed,
    /// Bạn bấm dừng giữa chừng.
    Interrupted,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// `claude`, `codex`, `cursor`…
    pub kind: String,
    pub state: State,
    /// Giây Unix lúc vào trạng thái này.
    pub since: u64,
    /// Mã phiên để mở lại sau này.
    pub session: Option<String>,
    /// Thư mục cấu hình của agent, khi khác mặc định (mỗi tài khoản một thư mục).
    pub home: Option<PathBuf>,
    /// Việc người dùng giao gần nhất.
    #[serde(default)]
    pub task: String,
    /// Đang chạy: công cụ đang dùng. Đang chờ: điều cần hỏi. Xong: lời cuối.
    pub note: String,
    /// Agent con còn đang chạy.
    #[serde(default)]
    pub children: Vec<Child>,
    /// Mô tả việc vừa giao cho agent con, chờ nó báo tên.
    #[serde(skip)]
    given: Vec<String>,
    /// Có hook báo thật, nên không đoán từ tiêu đề nữa.
    #[serde(default)]
    pub hooked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Child {
    pub id: String,
    pub name: String,
    pub note: String,
    pub since: u64,
}

impl AgentInfo {
    pub fn new(kind: &str, state: State, hooked: bool) -> Self {
        Self {
            kind: kind.into(),
            state,
            since: now(),
            session: None,
            home: None,
            task: String::new(),
            note: String::new(),
            children: Vec::new(),
            given: Vec::new(),
            hooked,
        }
    }
}

/// Tin về một agent con.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildReport {
    /// Agent chính vừa giao việc này.
    Given(String),
    Started {
        id: String,
        name: String,
    },
    Doing {
        id: String,
        note: String,
    },
    Ended {
        id: String,
    },
    /// Tên việc của từng agent con, theo mã: giao nhiều việc một lúc thì lúc này mới biết cái nào là của ai.
    Named(Vec<(String, String)>),
    /// Chỉ còn những agent con này đang chạy.
    Left(Vec<String>),
    /// Dùng xong một công cụ: nếu vừa phải xin phép thì là đã được cho.
    Allowed,
}

/// Tin một hook gửi về; trường nào trống thì giữ như cũ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub kind: String,
    /// `None`: agent đã thoát.
    pub state: Option<State>,
    pub session: Option<String>,
    pub home: Option<PathBuf>,
    pub note: Option<String>,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub child: Option<ChildReport>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Áp tin mới; trả về `true` nếu có gì đổi.
pub fn apply(slot: &mut Option<AgentInfo>, report: Report) -> bool {
    let Some(state) = report.state else { return slot.take().is_some() };
    let before = slot.clone();
    let agent = slot.get_or_insert_with(|| AgentInfo::new(&report.kind, state, true));
    match report.child {
        // Agent con làm gì thì agent chính vẫn ở nguyên trạng thái của nó.
        Some(ChildReport::Started { id, name }) => {
            // Giao nhiều việc một lúc thì không biết cái nào là của ai: thà ghi loại còn hơn ghi nhầm.
            let given = std::mem::take(&mut agent.given);
            let name = if let [only] = &given[..] { only.clone() } else { name };
            agent.children.retain(|c| c.id != id);
            agent.children.push(Child { id, name, note: String::new(), since: now() });
            return *slot != before;
        }
        Some(ChildReport::Doing { id, note }) => {
            if let Some(child) = agent.children.iter_mut().find(|c| c.id == id) {
                child.note = note;
            }
            return *slot != before;
        }
        Some(ChildReport::Ended { id }) => {
            agent.children.retain(|c| c.id != id);
            // Đang chỉ ngồi canh mà tin này nói không còn gì chạy nền nữa.
            if agent.state == State::Monitoring && state == State::Done {
                // Ghi chú đang kể việc nền vừa hết.
                agent.note.clear();
                (agent.state, agent.since) = (state, now());
            }
            return *slot != before;
        }
        Some(ChildReport::Named(names)) => name_children(agent, &names),
        Some(ChildReport::Left(ids)) => agent.children.retain(|c| ids.contains(&c.id)),
        // Agent chính có thể đã xong lượt mà agent con vẫn chạy nền.
        Some(ChildReport::Allowed) if agent.state != State::Waiting => return false,
        Some(ChildReport::Given(what)) => agent.given.push(what),
        Some(ChildReport::Allowed) | None => {}
    }
    // Bản Claude cũ không kể việc nền lúc dừng: còn agent con chạy thì vẫn là chưa xong.
    let state = if state == State::Done && !agent.children.is_empty() { State::Monitoring } else { state };
    if agent.state == State::Waiting && state == State::Running {
        agent.note.clear();
    }
    if agent.state != state {
        agent.since = now();
    }
    (agent.state, agent.kind, agent.hooked) = (state, report.kind, true);
    if report.session.is_some() {
        if state == State::Ready && report.session != agent.session {
            // Cuộc trò chuyện mới (`/clear`): việc cũ không còn là việc của nó.
            (agent.task, agent.note, agent.children) = Default::default();
        }
        (agent.session, agent.home) = (report.session, report.home);
    }
    if let Some(task) = report.task {
        (agent.task, agent.note) = (task, String::new());
        agent.given.clear();
        agent.since = now();
    }
    if let Some(note) = report.note {
        agent.note = note;
    }
    *slot != before
}

/// Tiêu đề nói gì về trạng thái. `None` là không nói gì.
pub fn from_title(title: &str) -> Option<State> {
    let title = title.trim_start();
    if title.to_lowercase().contains("action required") {
        return Some(State::Waiting);
    }
    match title.chars().next()? {
        // Chữ nổi và vòng tròn một phần tư: các khung hình của ký hiệu quay.
        '\u{2801}'..='\u{28ff}' | '\u{25d0}'..='\u{25d3}' => Some(State::Running),
        '✳' => Some(State::Done),
        _ => None,
    }
}

/// Tiêu đề không kèm ký hiệu quay ở đầu.
pub fn plain_title(title: &str) -> &str {
    let mark = |c: char| c == '✳' || matches!(c, '\u{2800}'..='\u{28ff}' | '\u{25d0}'..='\u{25d3}');
    let trimmed = title.trim();
    let rest = trimmed.trim_start_matches(mark);
    if rest.len() < trimmed.len() { rest.trim_start() } else { trimmed }
}

/// Tên agent từ tên chương trình đang chạy.
pub fn agent_named(program: &str) -> Option<&'static str> {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    ["claude", "codex", "cursor-agent", "gemini", "opencode"].into_iter().find(|a| name.starts_with(a)).map(
        |a| match a {
            "cursor-agent" => "cursor",
            a => a,
        },
    )
}

/// Agent trong một dòng lệnh, có thể đứng sau trình chạy như `node` hay `npx`.
pub fn agent_in_line(line: &str) -> Option<&'static str> {
    line.split_whitespace().take(3).find_map(agent_named)
}

/// Tiêu đề vừa đổi. `who` chỉ được gọi khi cần biết chương trình nào đang chạy.
pub fn title_changed(
    slot: &mut Option<AgentInfo>,
    title: &str,
    who: impl FnOnce() -> Option<&'static str>,
) -> bool {
    let seen = from_title(title);
    match slot {
        Some(agent) => {
            let next = match (seen, agent.state) {
                (Some(State::Running), State::Ready | State::Done) if !agent.hooked => State::Running,
                (Some(State::Running), State::Waiting) if !agent.hooked => State::Running,
                (Some(State::Waiting), now) if now != State::Waiting => State::Waiting,
                // Bấm Esc giữa chừng thì hook Stop không chạy, chỉ tiêu đề cho biết đã dừng. Nếu thật ra là
                // xong và tin của hook tới sau thì nó sửa lại ngay.
                (Some(State::Done), State::Running) if agent.hooked => State::Interrupted,
                (Some(State::Done), State::Running) => State::Done,
                // Hết quay mà tiêu đề trở về chữ thường: với agent không có hook nghĩa là xong lượt.
                (None, State::Running | State::Waiting) if !agent.hooked => State::Done,
                _ => return false,
            };
            (agent.state, agent.since) = (next, now());
            if next == State::Interrupted {
                agent.note.clear();
                agent.children.clear();
            }
            true
        }
        None => {
            let Some(state) = seen else { return false };
            let Some(kind) = who() else { return false };
            // Mới thấy lần đầu mà đang nghỉ thì là vừa mở, chưa có gì để báo xong.
            let state = if state == State::Done { State::Ready } else { state };
            *slot = Some(AgentInfo::new(kind, state, false));
            true
        }
    }
}

fn name_children(agent: &mut AgentInfo, names: &[(String, String)]) {
    for child in &mut agent.children {
        if let Some((_, name)) = names.iter().find(|(id, _)| *id == child.id) {
            child.name.clone_from(name);
        }
    }
}

/// Đầu những "lời nhắc" do chính Claude Code gửi để đánh thức agent, không phải việc bạn giao.
const WAKING: [&str; 4] = ["<task-notification", "<agent-message", "<teammate-message", "<system-reminder"];

const NOTE_MAX: usize = 300;

fn short(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NOTE_MAX).collect()
}

/// Một dòng cho biết công cụ đang làm gì với cái gì.
fn doing(tool: &str, input: &Value) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = |key: &str| text(key).rsplit('/').next().unwrap_or_default().to_owned();
    let line = match tool {
        // Claude tự viết mô tả cho lệnh, dễ hiểu hơn chính câu lệnh.
        "Bash" if !text("description").is_empty() => text("description").into(),
        "Bash" => t!("Run {}", text("command")),
        "Edit" | "MultiEdit" => t!("Edit {}", file("file_path")),
        "NotebookEdit" => t!("Edit {}", file("notebook_path")),
        "Write" => t!("Write {}", file("file_path")),
        "Read" => t!("Read {}", file("file_path")),
        "Grep" | "Glob" => t!("Search {}", text("pattern")),
        "WebSearch" => t!("Search the web: {}", text("query")),
        "WebFetch" => t!("Read {}", text("url")),
        "Task" | "Agent" => t!("Delegate: {}", text("description")),
        // Công cụ của MCP có tên `mcp__máy_chủ__việc`.
        other => t!("Use {}", other.rsplit("__").next().unwrap_or(other)),
    };
    short(&line)
}

/// Dịch một hook của Claude Code. `None` là không có gì cần báo.
pub fn claude_hook(input: &Value, home: Option<PathBuf>) -> Option<Report> {
    let text = |key: &str| input[key].as_str().map(str::to_owned);
    let mut report = Report {
        kind: "claude".into(),
        state: Some(State::Running),
        session: text("session_id"),
        home,
        note: None,
        task: None,
        child: None,
    };
    let (tool, args) = (input["tool_name"].as_str().unwrap_or_default(), &input["tool_input"]);
    let child = text("agent_id");
    match input["hook_event_name"].as_str()? {
        // Nén hội thoại cũng gửi SessionStart, nhưng lúc đó agent vẫn đang chạy.
        "SessionStart" if input["source"] == "compact" => return None,
        "SessionStart" => report.state = Some(State::Ready),
        // Việc nền xong cũng đánh thức agent bằng một "lời nhắc", không phải bạn giao việc mới.
        "UserPromptSubmit" => {
            report.task = text("prompt")
                .filter(|p| !WAKING.iter().any(|w| p.trim_start().starts_with(w)))
                .map(|p| short(&p));
        }
        "SubagentStart" => {
            let name = text("agent_type").unwrap_or_else(|| t!("subagent").into());
            report.child = Some(ChildReport::Started { id: child?, name });
        }
        "SubagentStop" => {
            let id = child?;
            if input["background_tasks"].is_array() && in_background(input, Some(&id)).is_empty() {
                report.state = Some(State::Done);
            }
            report.child = Some(ChildReport::Ended { id });
        }
        "PermissionRequest" => (report.state, report.note) = (Some(State::Waiting), Some(asking(tool, args))),
        "PreToolUse" if ["AskUserQuestion", "ExitPlanMode"].contains(&tool) => {
            (report.state, report.note) = (Some(State::Waiting), Some(asking(tool, args)));
        }
        "PreToolUse" => {
            let note = doing(tool, args);
            match child {
                Some(id) => report.child = Some(ChildReport::Doing { id, note }),
                None => {
                    if tool == "Task" || tool == "Agent" {
                        report.child = args["description"].as_str().map(|d| ChildReport::Given(short(d)));
                    }
                    report.note = Some(note);
                }
            }
        }
        // Sau khi được cho phép thì không hook nào khác báo là đã chạy tiếp.
        "PostToolUse" if child.is_none() && matches!(tool, "Task" | "Agent") => {
            let made = &input["tool_response"];
            let id = made["agentId"].as_str().or(made["agent_id"].as_str())?;
            let name = args["description"].as_str().or(made["description"].as_str())?;
            report.child = Some(ChildReport::Named(vec![(id.into(), short(name))]));
        }
        "PostToolUse" | "PostToolUseFailure" => report.child = child.map(|_| ChildReport::Allowed),
        "Notification" => match input["notification_type"].as_str() {
            Some("permission_prompt" | "elicitation_dialog") => report.state = Some(State::Waiting),
            _ => return None,
        },
        "Stop" => {
            let tasks = input["background_tasks"].as_array().into_iter().flatten();
            let names =
                tasks.filter_map(|t| Some((t["id"].as_str()?.into(), short(t["description"].as_str()?))));
            let names: Vec<_> = names.filter(|(_, name)| !name.is_empty()).collect();
            let mut left = in_background(input, None);
            report.child = match (names.is_empty(), left.is_empty() && input["background_tasks"].is_array()) {
                (_, true) => Some(ChildReport::Left(Vec::new())),
                (false, _) => Some(ChildReport::Named(names)),
                _ => None,
            };
            // Hẹn giờ quay lại xem bản dựng cũng là chưa xong.
            let timers = input["session_crons"].as_array().into_iter().flatten();
            left.extend(timers.map(|t| short(t["prompt"].as_str().unwrap_or(t!("a task")))));
            (report.state, report.note) = if left.is_empty() {
                (Some(State::Done), Some(short(&text("last_assistant_message").unwrap_or_default())))
            } else {
                (Some(State::Monitoring), Some(short(&t!("In background: {}", left.join(", ")))))
            };
        }
        "StopFailure" => {
            let why = match input["error"].as_str().unwrap_or_default() {
                "rate_limit" => t!("Usage limit reached, wait and try again").into(),
                "authentication_failed" | "oauth_org_not_allowed" => t!("Needs to sign in again").into(),
                "billing_error" | "account_on_hold" => t!("The account has a billing problem").into(),
                "server_error" => t!("The agent's servers have an error").into(),
                _ => text("last_assistant_message").map_or(t!("Stopped by an error").into(), |t| short(&t)),
            };
            (report.state, report.note) = (Some(State::Failed), Some(why));
        }
        "SessionEnd" => report.state = None,
        _ => return None,
    }
    Some(report)
}

/// Những việc agent còn để chạy nền, trừ `except`.
fn in_background(input: &Value, except: Option<&str>) -> Vec<String> {
    let tasks = input["background_tasks"].as_array().map_or(&[][..], |t| t);
    let live = tasks.iter().filter(|t| {
        !matches!(t["status"].as_str(), Some("completed" | "failed" | "killed" | "stopped" | "cancelled"))
            && (except.is_none() || t["id"].as_str() != except)
    });
    live.map(|t| {
        let name = ["description", "command", "name", "type"].iter().find_map(|k| t[k].as_str());
        name.filter(|n| !n.is_empty()).unwrap_or(t!("a task")).to_owned()
    })
    .collect()
}

fn asking(tool: &str, input: &Value) -> String {
    short(&match tool {
        "AskUserQuestion" => {
            input["questions"][0]["question"].as_str().unwrap_or(t!("Has a question for you")).to_owned()
        }
        "ExitPlanMode" => t!("The plan is waiting for your approval").into(),
        "Bash" => t!("Wants to run: {}", input["command"].as_str().unwrap_or(t!("a command"))),
        "" => t!("Waiting for your permission").into(),
        tool => t!("Wants to use {tool}"),
    })
}

/// Lệnh `x-agents` viết cho shell. Claude trên Windows cũng chạy hook bằng bash (Git Bash) nên viết như nhau.
pub(crate) fn tool_word(paths: &Paths) -> String {
    let tool = crate::os::slashed(&paths.tool());
    format!("'{}'", tool.display().to_string().replace('\'', r"'\''"))
}

/// Plugin nạp vào mọi Claude Code mở từ x-agents, qua biến `CLAUDE_CODE_PLUGIN_DIRS`.
/// Nhờ vậy không phải sửa cấu hình của bạn, và tài khoản nào, alias nào cũng dùng được.
pub fn write_claude_plugin(paths: &Paths) -> io::Result<PathBuf> {
    let root = paths.home.join("claude-plugin");
    let command = format!("{} hook claude", tool_word(paths));
    // Không lọc theo công cụ: nhờ vậy mới biết agent đang làm gì. Mỗi lần gọi tốn vài mili giây.
    let run = json!([{ "type": "command", "command": command, "timeout": 5 }]);
    let always = json!([{ "hooks": run }]);
    let mut hooks = serde_json::Map::new();
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "SubagentStart",
        "SubagentStop",
        "PermissionRequest",
        "Notification",
        "Stop",
        "StopFailure",
        "SessionEnd",
    ] {
        hooks.insert(event.into(), always.clone());
    }
    let manifest = json!({
        "name": "x-agents",
        "version": env!("CARGO_PKG_VERSION"),
        "description": t!("Reports status to x-agents and explains the x-agents command"),
    });
    let skill = format!("{SKILL_HEAD}{}", crate::guide::TEXT);
    let files: [(&str, Vec<u8>); 3] = [
        (".claude-plugin/plugin.json", serde_json::to_vec_pretty(&manifest)?),
        ("hooks/hooks.json", serde_json::to_vec_pretty(&json!({ "hooks": hooks }))?),
        ("skills/x-agents/SKILL.md", skill.into_bytes()),
    ];
    for (name, body) in files {
        let path = root.join(name);
        if std::fs::read(&path).is_ok_and(|old| old == body) {
            continue;
        }
        std::fs::create_dir_all(path.parent().unwrap_or(&root))?;
        write_atomic(&path, &body)?;
    }
    Ok(root)
}

const SKILL_HEAD: &str = "\
---
name: x-agents
description: Use when the user asks to open, watch or delegate to another agent or terminal, create a worktree, or drive a real Chrome browser (open a page, click, type, screenshot, end-to-end test). You are running inside x-agents and the `x-agents` command does these.
---

";

/// Đặt lệnh `x-agents` ở chỗ cố định, để hook và agent gọi được dù app nằm đâu.
pub fn link_tool(paths: &Paths) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let link = paths.tool();
    // Terminal mở từ hồi app còn tên cũ vẫn gọi lệnh bằng tên đó.
    let old = link.with_file_name("xuong");
    if cfg!(unix) && old.symlink_metadata().is_ok() && std::fs::read_link(&old).ok().as_ref() != Some(&link) {
        let _ = std::fs::remove_file(&old);
        let _ = crate::os::symlink(&link, &old);
    }
    if exe == link {
        return Ok(());
    }
    let cli = exe.with_file_name(crate::os::tool_name());
    let cli = if cli.is_file() { cli } else { exe };
    if std::fs::read_link(&link).is_ok_and(|to| to == cli) {
        return Ok(());
    }
    // Ở máy điều khiển từ xa, chỗ này là file thật do app chép sang: đừng đè.
    if link.symlink_metadata().is_ok_and(|m| m.is_file()) && same_build(&link) {
        return Ok(());
    }
    std::fs::create_dir_all(link.parent().unwrap_or(Path::new("/")))?;
    // Windows không cho xoá chương trình đang chạy, nhưng cho đổi tên nó.
    if std::fs::remove_file(&link).is_err() {
        let _ = std::fs::rename(&link, link.with_extension(format!("cu-{}", std::process::id())));
    }
    // Hook gọi vào đây hàng trăm lần một ngày: Windows cần quyền mới tạo được liên kết, nên chép hẳn sang.
    if cfg!(windows) { std::fs::copy(cli, link).map(drop) } else { crate::os::symlink(&cli, &link) }
}

fn same_build(tool: &Path) -> bool {
    let mut ask = std::process::Command::new(tool);
    crate::os::quiet(&mut ask);
    let out = ask.arg("--build").output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == crate::BUILD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(slot: &Option<AgentInfo>) -> Option<State> {
        slot.as_ref().map(|a| a.state)
    }

    #[test]
    fn hooks_drive_the_state() {
        let mut slot = None;
        let mut hook = |body: Value| {
            if let Some(report) = claude_hook(&body, None) {
                apply(&mut slot, report);
            }
            (state(&slot), slot.as_ref().map(|a| a.note.clone()).unwrap_or_default())
        };
        assert_eq!(hook(json!({"hook_event_name":"SessionStart","session_id":"s1"})).0, Some(State::Ready));
        let (now, note) = hook(json!({"hook_event_name":"UserPromptSubmit","prompt":"sửa\n  lỗi"}));
        assert_eq!((now, note.as_str()), (Some(State::Running), ""));
        let ask =
            json!({"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"make"}});
        assert_eq!(hook(ask), (Some(State::Waiting), "Wants to run: make".into()));
        assert_eq!(hook(json!({"hook_event_name":"PostToolUse"})).0, Some(State::Running));
        assert_eq!(
            hook(json!({"hook_event_name":"SessionStart","source":"compact"})).0,
            Some(State::Running)
        );
        assert_eq!(
            hook(json!({"hook_event_name":"Notification","notification_type":"idle_prompt"})).0,
            Some(State::Running)
        );
        assert_eq!(hook(json!({"hook_event_name":"Stop"})).0, Some(State::Done));
        assert_eq!(hook(json!({"hook_event_name":"SessionEnd"})).0, None);
    }

    #[test]
    fn rows_say_what_each_agent_is_doing() {
        let mut slot = None;
        let mut hook = |body: Value| {
            apply(&mut slot, claude_hook(&body, None).unwrap());
            slot.clone().unwrap()
        };
        let pre = |tool: &str, input: Value| json!({"hook_event_name":"PreToolUse","tool_name":tool,"tool_input":input});
        hook(json!({"hook_event_name":"UserPromptSubmit","prompt":"sửa\n  lỗi","session_id":"s1"}));
        let a = hook(pre("Edit", json!({"file_path":"/a/b/gio.rs"})));
        assert_eq!((a.task.as_str(), a.note.as_str()), ("sửa lỗi", "Edit gio.rs"));
        assert_eq!(hook(pre("mcp__jira__get_issue", json!({}))).note, "Use get_issue");

        hook(pre("Agent", json!({"description":"Tìm chỗ gọi"})));
        hook(json!({"hook_event_name":"SubagentStart","agent_id":"c1","agent_type":"Explore"}));
        let mut inner = pre("Grep", json!({"pattern":"gio"}));
        inner["agent_id"] = "c1".into();
        let a = hook(inner);
        assert_eq!((a.children[0].name.as_str(), a.children[0].note.as_str()), ("Tìm chỗ gọi", "Search gio"));
        assert_eq!(a.note, "Delegate: Tìm chỗ gọi");
        // Hai việc giao cùng lúc: không đoán việc nào của ai.
        hook(pre("Agent", json!({"description":"x"})));
        hook(pre("Agent", json!({"description":"y"})));
        let a = hook(json!({"hook_event_name":"SubagentStart","agent_id":"c2","agent_type":"Explore"}));
        assert_eq!(a.children[1].name, "Explore");
        let a = hook(json!({"hook_event_name":"SubagentStop","agent_id":"c1"}));
        assert_eq!((a.children.len(), a.state), (1, State::Running));
        let a = hook(json!({"hook_event_name":"Stop","last_assistant_message":"Đã sửa","session_id":"s1"}));
        assert_eq!((a.task.as_str(), a.note.as_str(), a.state), ("sửa lỗi", "Đã sửa", State::Monitoring));
        // Agent con chạy nền dùng công cụ thì agent chính vẫn chỉ đang chờ nó.
        let a = hook(json!({"hook_event_name":"PostToolUse","tool_name":"Read","agent_id":"c2"}));
        assert_eq!(a.state, State::Monitoring);
        let a = hook(
            json!({"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls"},"agent_id":"c2"}),
        );
        assert_eq!((a.state, a.note.as_str()), (State::Waiting, "Wants to run: ls"));
        let a = hook(json!({"hook_event_name":"PostToolUse","tool_name":"Bash","agent_id":"c2"}));
        assert_eq!((a.state, a.note.as_str()), (State::Running, ""));
        // Biết mã rồi thì gọi đúng tên việc.
        hook(json!({"hook_event_name":"PostToolUse","tool_name":"Agent","tool_input":{"description":"y"},
            "tool_response":{"agentId":"c2","status":"async_launched"}}));
        let a =
            hook(json!({"hook_event_name":"UserPromptSubmit","prompt":"<agent-message from=\"c2\">xong"}));
        assert_eq!((a.children[0].name.as_str(), a.task.as_str()), ("y", "sửa lỗi"));
        // Trả lời xong mà còn việc chạy nền, rồi việc đó đánh thức nó.
        let a = hook(json!({"hook_event_name":"Stop","last_assistant_message":"Đã bật","background_tasks":[
            {"id":"b1","type":"shell","status":"running","description":"Máy chủ thử","command":"npm run dev"}]}));
        assert_eq!((a.state, a.note.as_str()), (State::Monitoring, "In background: Máy chủ thử"));
        let a = hook(json!({"hook_event_name":"UserPromptSubmit","prompt":"<task-notification>b1"}));
        assert_eq!((a.state, a.task.as_str()), (State::Running, "sửa lỗi"));
        let sub = json!([{"id":"c2","type":"subagent","status":"running","description":"y"}]);
        let a = hook(json!({"hook_event_name":"Stop","background_tasks":sub}));
        assert_eq!(a.state, State::Monitoring);
        let a = hook(json!({"hook_event_name":"SubagentStop","agent_id":"c2","background_tasks":sub}));
        assert_eq!((a.state, a.children.len()), (State::Done, 0));
        let a = hook(json!({"hook_event_name":"Stop","background_tasks":[],
            "session_crons":[{"id":"k","prompt":"xem lại bản dựng"}]}));
        assert_eq!((a.state, a.note.as_str()), (State::Monitoring, "In background: xem lại bản dựng"));
        // Không còn gì chạy nữa mới là xong, kể cả khi lỡ mất tin một agent con đã dừng.
        hook(json!({"hook_event_name":"SubagentStart","agent_id":"c9","agent_type":"Explore"}));
        let a = hook(json!({"hook_event_name":"Stop","background_tasks":[]}));
        assert_eq!((a.state, a.children.len()), (State::Done, 0));
        let a = hook(json!({"hook_event_name":"StopFailure","error":"rate_limit"}));
        assert_eq!((a.state, a.note.as_str()), (State::Failed, "Usage limit reached, wait and try again"));
        let a = hook(json!({"hook_event_name":"SessionStart","source":"clear","session_id":"s2"}));
        assert_eq!((a.task.as_str(), a.children.len()), ("", 0));
    }

    #[test]
    fn titles_fill_in_when_there_are_no_hooks() {
        let mut slot = None;
        assert!(!title_changed(&mut slot, "⠋ npm", || None));
        assert!(!title_changed(&mut slot, "zsh", || panic!("không cần hỏi")));
        assert!(title_changed(&mut slot, "⠋ dự án", || Some("codex")));
        assert_eq!(state(&slot), Some(State::Running));
        title_changed(&mut slot, "[ ! ] Action Required | dự án", || None);
        assert_eq!(state(&slot), Some(State::Waiting));
        title_changed(&mut slot, "⠙ dự án", || None);
        title_changed(&mut slot, "dự án", || None);
        assert_eq!(state(&slot), Some(State::Done));
        // Có hook thì chỉ tin tiêu đề ở hai điểm hook không báo.
        slot.as_mut().unwrap().hooked = true;
        title_changed(&mut slot, "⠙ x", || None);
        assert_eq!(state(&slot), Some(State::Done));
        slot.as_mut().unwrap().state = State::Running;
        title_changed(&mut slot, "✳ x", || None);
        assert_eq!(state(&slot), Some(State::Interrupted));
    }

    #[test]
    fn program_names() {
        assert_eq!(agent_named("/opt/node/bin/claude"), Some("claude"));
        assert_eq!(agent_named("codex-aarch64-apple"), Some("codex"));
        assert_eq!(agent_named("cursor-agent"), Some("cursor"));
        assert_eq!(agent_named("vim"), None);
    }
}
