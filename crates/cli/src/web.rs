//! `x-agents web …` và `x-agents mcp`: điều khiển trình duyệt từ dòng lệnh, chủ yếu cho agent và e2e.

use crate::{Res, connect, odd};
use base64::Engine;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::sync::Arc;
use x_agents_core::client::Client;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::web::{Action, Aim, words};
use x_agents_lang::t;

const HEAD: &str = "\
x-agents web <command>: drive the x-agents browser

A target is a number from the snapshot, or a CSS selector, //xpath, text=Save, label=Email,
placeholder=…, testid=…, role=button Save. f1.3 is item 3 inside frame f1.

";
const TAIL: &str = "

  run <file | - | code> [--timeout <s>]
      many steps in one call, written in JavaScript: web.open(url); web.type('label=Email', 'a@b.c',
      {enter: true}); print(web.get('text', 'h1')). Only what you print comes back.
  help <words>
      commands about something, e.g. help cookies
  show | hide | quit
      Chrome window, when the browser plugin is not installed

  Before or after any command:
  --tab <n>   that tab; --here: the tab the person is looking at. Otherwise your own tab
  --see       then show what changed on the page
  --json      {\"ok\": …, \"text\": …}; for tabs, every detail
";

/// Đoạn hướng dẫn cho mô hình, cũng là toàn bộ những gì MCP tốn.
const RUN: &str = "Drive the x-agents browser with a short JavaScript program. Synchronous, no await. \
`web.<command>(...args, {option: value})` runs a command and returns its text (web.eval returns the value; pass it a \
function to run in the page). `print(x)` is the only output, so read pages inside the program and print just what you \
need. Throws on failure. Example: web.open('https://a.com'); web.type('label=Search', 'tea', {enter: true}); \
web.wait({for: '.result'}); print(web.eval(() => [...document.querySelectorAll('.result')].map(e => e.innerText))); \
Targets: a number from web.snapshot(), CSS, //xpath, text=…, label=…, role=button Name. \
Common: open snapshot click type key wait get eval shot tabs. Use the help tool for the rest.";

pub fn run(paths: &Paths, args: &[&str]) -> Res<()> {
    let (mut tab, mut here, mut see, mut json) = (None, false, false, false);
    let mut rest = Vec::new();
    let mut all = args.iter();
    while let Some(arg) = all.next() {
        match *arg {
            "--tab" => tab = Some(*all.next().ok_or("--tab needs a number")?),
            "--here" => here = true,
            "--see" => see = true,
            "--json" => json = true,
            "--" => {
                rest.push("--".to_owned());
                rest.extend(all.by_ref().map(|s| (*s).to_owned()));
            }
            other => rest.push(other.to_owned()),
        }
    }
    let line: Vec<&str> = rest.iter().map(String::as_str).collect();
    match line[..] {
        [] | ["help"] => {
            print!("{HEAD}{}{TAIL}", words::help(""));
            return Ok(());
        }
        ["help", ref what @ ..] => {
            println!("{}", words::help(&what.join(" ")));
            return Ok(());
        }
        _ => {}
    }
    let (action, file) = read(&line, &rest)?;
    let client = connect(paths)?;
    let mut aim = Aim { place: std::env::current_dir().unwrap_or_default(), ..Aim::default() };
    if here || tab.is_some() {
        let Reply::Web { state } = client.call(Request::WebStateGet)? else { return Err(odd()) };
        let at = match tab {
            Some(n) => {
                n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or("--tab needs a number")?
            }
            None => state.active,
        };
        aim.tab = Some(state.tabs.get(at).ok_or("No such tab")?.id.clone());
    }
    if json && matches!(action, Action::Tabs) {
        let Reply::Web { state } = client.call(Request::WebStateGet)? else { return Err(odd()) };
        println!("{}", serde_json::to_string(&state.tabs).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let done = go(&client, action, &aim, file).and_then(|text| {
        if !see {
            return Ok(text);
        }
        let look = Action::Do { what: "snapshot".into(), args: json!({ "diff": true }) };
        go(&client, look, &aim, None)
    });
    match (json, done) {
        (false, done) => println!("{}", done?),
        (true, Ok(text)) => println!("{}", json!({ "ok": true, "text": text })),
        (true, Err(e)) => {
            println!("{}", json!({ "ok": false, "error": e }));
            std::process::exit(1);
        }
    }
    Ok(())
}

fn read(line: &[&str], whole: &[String]) -> Res<(Action, Option<String>)> {
    Ok(match line {
        ["show"] => (Action::Window { show: true }, None),
        ["hide"] => (Action::Window { show: false }, None),
        ["quit"] => (Action::Quit, None),
        ["run", code, rest @ ..] => {
            let seconds = match rest {
                [] => 120,
                ["--timeout", s] => s.parse().map_err(|_| "--timeout needs seconds")?,
                _ => return Err("Usage: run <file | - | code> [--timeout <s>]".into()),
            };
            let code = if *code == "-" {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
                text
            } else if !code.contains(['(', '\n']) {
                std::fs::read_to_string(code).map_err(|e| format!("{code}: {e}"))?
            } else {
                (*code).to_owned()
            };
            (Action::Script { code, seconds }, None)
        }
        _ => {
            let parsed = words::parse(whole)?;
            (parsed.action, parsed.file)
        }
    })
}

fn go(client: &Client, action: Action, aim: &Aim, file: Option<String>) -> Res<String> {
    match client.call(Request::Web { action, aim: aim.clone() })? {
        Reply::Text { text } => Ok(text),
        Reply::Bytes { data } => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
            let file = file.ok_or_else(odd)?;
            std::fs::write(&file, bytes).map_err(|e| t!("Could not write {file}: {e}"))?;
            Ok(file)
        }
        _ => Err(odd()),
    }
}

/// MCP qua stdin/stdout, cho agent không có dòng lệnh. Chỉ hai công cụ, nên nằm trong ngữ cảnh rất ít.
pub fn mcp(paths: &Paths) -> Res<()> {
    let aim = Aim { place: std::env::current_dir().unwrap_or_default(), ..Aim::default() };
    let mut client = None;
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let Ok(asked) = serde_json::from_str::<Value>(&line) else { continue };
        // Không có số là lời báo, không cần trả lời.
        let Some(id) = asked.get("id").filter(|id| !id.is_null()) else { continue };
        let params = &asked["params"];
        let answer = match asked["method"].as_str().unwrap_or_default() {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "x-agents-browser", "version": env!("CARGO_PKG_VERSION") },
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": [
                {
                    "name": "run", "description": RUN,
                    "inputSchema": { "type": "object", "required": ["code"], "properties": {
                        "code": { "type": "string" }, "timeout": { "type": "number", "description": "seconds, 120" },
                    } },
                },
                {
                    "name": "help", "description": "Find browser commands and how to write them.",
                    "inputSchema": { "type": "object", "properties": { "words": { "type": "string" } } },
                },
            ] })),
            "tools/call" => Ok(tool(paths, &mut client, &aim, params)),
            other => Err(json!({ "code": -32601, "message": format!("Unknown method {other}") })),
        };
        let reply = match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        };
        let mut out = std::io::stdout().lock();
        writeln!(out, "{reply}").and_then(|()| out.flush()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn tool(paths: &Paths, client: &mut Option<Arc<Client>>, aim: &Aim, params: &Value) -> Value {
    let given = &params["arguments"];
    let done = match params["name"].as_str().unwrap_or_default() {
        "help" => Ok(words::help(given["words"].as_str().unwrap_or_default())),
        "run" => {
            let code = given["code"].as_str().unwrap_or_default().to_owned();
            let seconds = given["timeout"].as_f64().unwrap_or(120.) as u64;
            let mut once = || {
                if client.is_none() {
                    *client = Some(connect(paths)?);
                }
                let client = client.as_ref().ok_or_else(odd)?;
                go(client, Action::Script { code: code.clone(), seconds }, aim, None)
            };
            let done = once();
            if done.is_err() {
                // Có thể phần chạy nền vừa khởi động lại: lần sau nối mới.
                *client = None;
            }
            done
        }
        other => Err(format!("Unknown tool {other}")),
    };
    let failed = done.is_err();
    let text = done.unwrap_or_else(|e| e);
    let mut content = vec![json!({ "type": "text", "text": text })];
    let shots = x_agents_core::web::pictures(&text).into_iter();
    content.extend(shots.map(|(kind, data)| json!({ "type": "image", "mimeType": kind, "data": data })));
    json!({ "content": content, "isError": failed })
}
