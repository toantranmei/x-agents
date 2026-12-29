//! Giao việc cho agent khác, chờ nó, và nhận tin từ hook của agent.

use crate::{Res, connect, connect_with, odd, there};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use x_agents_core::agents::{Commands, KINDS};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Event, Reply, Request, TermId, TermInfo};
use x_agents_core::status::{State, claude_hook};
use x_agents_core::store;
use x_agents_lang::t;

/// Chạy bên trong agent nên không bao giờ được làm phiền nó: lỗi gì cũng im lặng bỏ qua.
pub fn hook(paths: &Paths, kind: &str) {
    let Some(term) = std::env::var("X_AGENTS_TERM")
        .or_else(|_| std::env::var("XUONG_TERM"))
        .ok()
        .and_then(|t| t.parse().ok())
    else {
        return;
    };
    // Daemon treo thì cũng không giữ chân agent.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        std::process::exit(0);
    });
    let mut input = String::new();
    if kind != "claude" || std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let home = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    let Ok(input) = serde_json::from_str::<serde_json::Value>(&input) else { return };
    // Mở bằng cách nào, tài khoản nào thì Claude cũng biết dự án có thêm những thư mục nào.
    if input["hook_event_name"] == "SessionStart"
        && let Some(place) = input["cwd"].as_str()
        && let Some(note) = store::about_folders(&store::folders_at(paths, Path::new(place)))
    {
        let more = serde_json::json!({ "hookEventName": "SessionStart", "additionalContext": note });
        println!("{}", serde_json::json!({ "hookSpecificOutput": more }));
    }
    let Some(report) = claude_hook(&input, home) else { return };
    if let Ok(client) = Client::connect(paths, |_| {}) {
        let _ = client.call(Request::AgentReport { term, report });
    }
}

pub fn launch(paths: &Paths, kind: &str, args: &[&str]) -> Res<()> {
    let kind = KINDS
        .into_iter()
        .find(|k| k.name() == kind)
        .ok_or(t!("Only claude, codex or cursor can be opened"))?;
    let (mut dir, mut model, mut effort) = (PathBuf::from("."), None, None);
    let mut rest = args;
    let words = loop {
        match rest {
            ["-C", value, more @ ..] => (dir, rest) = (PathBuf::from(value), more),
            ["--model", value, more @ ..] => (model, rest) = (Some(*value), more),
            ["--effort", value, more @ ..] => (effort, rest) = (Some(*value), more),
            ["--", words @ ..] => break words,
            words => break words,
        }
    };
    let commands = Commands::load(&paths.agents());
    let command = Some(commands.get(kind)).filter(|c| !c.is_empty()).unwrap_or(kind.default_command());
    let command = kind.launch(command, model, effort, &words.join(" "));
    let cwd = there(dir)?;
    let request = Request::TermOpen { cwd, command: Some(command), cols: 120, rows: 40 };
    let Reply::Term { term } = connect(paths)?.call(request)? else { return Err(odd()) };
    println!("{}", term.id);
    Ok(())
}

pub fn table(client: &Client) -> Res<()> {
    let Reply::Terms { terms } = client.call(Request::TermList)? else { return Err(odd()) };
    for (id, a) in terms.into_iter().filter_map(|t| Some((t.id, t.agent?))) {
        let state = match a.state {
            State::Ready => "ready",
            State::Running => "running",
            State::Waiting => "waiting",
            State::Monitoring => "monitoring",
            State::Failed => "failed",
            State::Interrupted => "interrupted",
            State::Done => "done",
        };
        // Cột cuối: agent tự báo hay x-agents đoán từ tiêu đề.
        let source = if a.hooked { "told" } else { "guessed" };
        println!("{id}\t{}\t{state}\t{}\t{}\t{}\t{source}", a.kind, a.children.len(), a.task, a.note);
    }
    Ok(())
}

/// `None`: vẫn đang chạy.
fn outcome(term: Option<&TermInfo>) -> Option<&'static str> {
    let Some(term) = term.filter(|t| t.alive) else { return Some("gone") };
    match term.agent.as_ref()?.state {
        State::Running | State::Ready => None,
        State::Waiting => Some("waiting"),
        State::Done => Some("done"),
        // Đã trả lời xong; việc chạy nền có thể không bao giờ dừng, như một máy chủ thử.
        State::Monitoring => Some("monitoring"),
        State::Failed => Some("failed"),
        State::Interrupted => Some("interrupted"),
    }
}

pub fn wait(paths: &Paths, args: &[&str]) -> Res<()> {
    let (mut ids, mut all, mut limit) = (Vec::<TermId>::new(), false, Duration::from_secs(30 * 60));
    let mut rest = args;
    while let [first, more @ ..] = rest {
        rest = more;
        match *first {
            "--all" => all = true,
            "--timeout" => {
                let [value, more @ ..] = rest else {
                    return Err(t!("--timeout needs a number of seconds").into());
                };
                limit = Duration::from_secs(
                    value.parse().map_err(|_| t!("--timeout needs a number of seconds"))?,
                );
                rest = more;
            }
            id => ids.push(id.parse().map_err(|_| t!("\"{id}\" is not a terminal number"))?),
        }
    }
    if ids.is_empty() {
        return Err(t!("Usage: x-agents wait <number...> [--all] [--timeout <seconds>]").into());
    }
    let (tx, rx) = channel();
    let client = connect_with(paths, move |m| drop(tx.send(m)))?;
    let Reply::Terms { mut terms } = client.call(Request::TermList)? else { return Err(odd()) };
    if let Some(id) = ids.iter().find(|id| !terms.iter().any(|t| t.id == **id)) {
        return Err(t!("There is no terminal {id}"));
    }
    let start = Instant::now();
    let mut shown = Vec::new();
    loop {
        for &id in &ids {
            let Some(state) = outcome(terms.iter().find(|t| t.id == id)).filter(|_| !shown.contains(&id))
            else {
                continue;
            };
            shown.push(id);
            let note =
                terms.iter().find(|t| t.id == id).and_then(|t| t.agent.as_ref()).map(|a| a.note.clone());
            println!("{id} {state} {}", note.unwrap_or_default());
        }
        if shown.len() == ids.len() || (!all && !shown.is_empty()) {
            return Ok(());
        }
        let left = limit.saturating_sub(start.elapsed());
        match rx.recv_timeout(left) {
            Ok(Incoming::Event(Event::TermChanged { term })) => {
                terms.retain(|t| t.id != term.id);
                terms.push(term);
            }
            Ok(Incoming::Event(Event::TermExited { term, .. } | Event::TermClosed { term })) => {
                terms.retain(|t| t.id != term);
            }
            Ok(Incoming::Closed) | Err(RecvTimeoutError::Disconnected) => {
                return Err(t!("Lost the connection to the daemon").into());
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                return Err(t!("Not finished after {} seconds", limit.as_secs()));
            }
        }
    }
}
