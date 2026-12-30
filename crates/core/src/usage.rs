//! Hạn mức còn lại của tài khoản Claude và Codex.
//!
//! Không đụng tới mật khẩu hay token nào. Claude tự gửi con số này cho lệnh vẽ dòng trạng thái của nó,
//! nên x-agents đăng ký một lệnh như vậy cho Claude mở từ đây. Codex ghi vào nhật ký phiên trên máy.

use crate::paths::{Paths, write_atomic};
use crate::status::now;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use x_agents_lang::t;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// Đã dùng, 0–100.
    pub used: f32,
    /// Độ dài khung tính, theo phút.
    pub minutes: u32,
    /// Giây Unix lúc về lại 0.
    pub resets: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// `claude` hoặc `codex`.
    pub kind: String,
    /// Thư mục cấu hình khi khác mặc định: mỗi tài khoản một thư mục.
    pub home: Option<PathBuf>,
    pub windows: Vec<Window>,
    /// Giây Unix lúc biết con số này.
    pub at: u64,
    /// Lượt nạp lại hạn mức đang để dành. `None`: không biết.
    #[serde(default)]
    pub refills: Option<Refills>,
}

/// Lượt nạp lại mà hãng tặng: dùng một lượt thì hạn mức đầy lại ngay, không chờ hết khung giờ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refills {
    pub count: u32,
    /// Giây Unix lúc lượt gần nhất hết hạn.
    pub until: Option<u64>,
}

/// Mọi tài khoản biết được, mới nhất đứng đầu. Khung đã qua giờ làm mới thì bỏ.
pub fn all(paths: &Paths, user: &Path) -> Vec<Account> {
    let (asked, mut all): (Vec<Account>, _) = load(paths).into_values().partition(|a| a.kind == "codex");
    let default = user.join(".codex");
    all.extend(crate::accounts::homes(user, crate::agents::Kind::Codex).iter().filter_map(|home| {
        let account = codex(home)?;
        Some(Account { home: (*home != default).then(|| home.clone()), ..account })
    }));
    // Con số hỏi thẳng Codex và con số trong nhật ký: cái nào mới hơn thì đúng hơn.
    for own in asked {
        match all.iter_mut().find(|a| a.kind == own.kind && a.home == own.home) {
            Some(old) if old.at > own.at => old.refills = own.refills,
            Some(old) => *old = own,
            None => all.push(own),
        }
    }
    let now = now();
    for account in &mut all {
        account.windows.retain(|w| w.resets > now);
    }
    all.retain(|a| !a.windows.is_empty());
    all.sort_by_key(|a| std::cmp::Reverse(a.at));
    all
}

fn key_of(account: &Account) -> String {
    let home = account.home.as_ref().map_or(String::new(), |h| h.display().to_string());
    if account.kind == "codex" { format!("codex:{home}") } else { home }
}

fn load(paths: &Paths) -> BTreeMap<String, Account> {
    let read = || serde_json::from_slice(&std::fs::read(paths.usage()).ok()?).ok();
    let all: BTreeMap<String, Account> = read().unwrap_or_default();
    // Bản trước ghi đường dẫn Windows theo cả hai kiểu, thành hai tài khoản; giữ con số mới hơn.
    let mut out: BTreeMap<String, Account> = BTreeMap::new();
    for (_, mut account) in all {
        account.home = account.home.map(|h| crate::os::slashed(&h));
        let key = key_of(&account);
        if out.get(&key).is_none_or(|old| old.at < account.at) {
            out.insert(key, account);
        }
    }
    out
}

/// Cài đặt truyền cho Claude mở từ x-agents. Nằm riêng, không sửa cài đặt của người dùng.
pub fn write_claude_settings(paths: &Paths) -> io::Result<()> {
    let line = json!({ "type": "command", "command": format!("{} statusline claude", crate::status::tool_word(paths)) });
    let body = serde_json::to_vec_pretty(&json!({ "statusLine": line }))?;
    let path = paths.claude_settings();
    if std::fs::read(&path).is_ok_and(|old| old == body) { Ok(()) } else { write_atomic(&path, &body) }
}

/// Thêm cài đặt trên vào lệnh mở Claude. `own` là các lệnh Claude người dùng đã đặt, có thể là alias.
/// Lệnh khác, hoặc đã tự truyền `--settings`, thì giữ nguyên.
pub fn with_settings(line: &str, own: &[&str], settings: &Path) -> String {
    let first = |s: &str| {
        // Bỏ qua các biến đặt ở đầu, như `CLAUDE_CONFIG_DIR=… claude`.
        let mut at = 0;
        for word in s.split_inclusive(char::is_whitespace) {
            let trimmed = word.trim();
            let variable = trimmed.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if !trimmed.is_empty() && !variable {
                return Some((at + trimmed.len(), trimmed.to_owned()));
            }
            at += word.len();
        }
        None
    };
    let line = line.trim();
    let Some((end, word)) = first(line) else { return line.into() };
    let known = word.rsplit('/').next() == Some("claude")
        || own.iter().any(|own| first(own).is_some_and(|(_, w)| w == word));
    if !known || line.contains("--settings") {
        return line.into();
    }
    let path = settings.display().to_string().replace('\'', r"'\''");
    format!("{} --settings '{path}'{}", &line[..end], &line[end..])
}

/// Claude gọi lệnh này mỗi khi vẽ lại dòng trạng thái. Ghi hạn mức, rồi nhường chỗ cho dòng trạng thái
/// của chính người dùng nếu có.
pub fn statusline(paths: &Paths, user: &Path, input: &str, out: &mut impl Write) -> io::Result<()> {
    let Ok(value) = serde_json::from_str::<Value>(input) else { return Ok(()) };
    let home =
        std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).filter(|h| *h != user.join(".claude"));
    let home = home.map(|h| crate::os::slashed(&h));
    if let Some(account) = from_claude(&value, home.clone()) {
        let key = key_of(&account);
        let mut all = load(paths);
        // Lệnh này chạy vài lần mỗi giây: con số không đổi thì khỏi ghi.
        let fresh =
            all.get(&key).is_some_and(|old| old.windows == account.windows && account.at < old.at + 60);
        if !fresh {
            all.insert(key, account);
            write_atomic(&paths.usage(), &serde_json::to_vec(&all)?)?;
        }
    }
    let project = value["workspace"]["project_dir"].as_str().map(|d| Path::new(d).join(".claude"));
    let own = home.unwrap_or_else(|| user.join(".claude"));
    let places = project.iter().flat_map(|p| [p.join("settings.local.json"), p.join("settings.json")]);
    let command = places.chain([own.join("settings.json")]).find_map(|file| {
        let settings: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        settings["statusLine"]["command"].as_str().map(str::to_owned)
    });
    let Some(command) = command.filter(|c| !c.contains("statusline claude")) else { return Ok(()) };
    let mut child = Command::new("sh")
        .args(["-c", &command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // Lệnh không thèm đọc hết thì thôi.
        let _ = stdin.write_all(input.as_bytes());
    }
    out.write_all(&child.wait_with_output()?.stdout)
}

fn from_claude(value: &Value, home: Option<PathBuf>) -> Option<Account> {
    let windows = claude_windows(&value["rate_limits"]);
    (!windows.is_empty()).then(|| Account { kind: "claude".into(), home, windows, at: now(), refills: None })
}

/// Con số cuối cùng Codex ghi trong nhật ký phiên gần nhất.
fn codex(home: &Path) -> Option<Account> {
    // `sessions/năm/tháng/ngày/rollout-….jsonl`: tên xếp theo thời gian.
    let newest = |dir: &Path| {
        let mut all: Vec<PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort();
        all.into_iter().rev()
    };
    let days = newest(&home.join("sessions")).flat_map(|y| newest(&y)).flat_map(|m| newest(&m));
    let files = days.take(8).flat_map(|d| newest(&d)).filter(|f| f.extension().is_some_and(|e| e == "jsonl"));
    files.take(12).find_map(|file| {
        let at = file.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        let mut file = std::fs::File::open(file).ok()?;
        let len = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(256 * 1024))).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        String::from_utf8_lossy(&tail).lines().rev().filter(|l| l.contains("rate_limits")).find_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            let windows = codex_windows(&value["payload"]["rate_limits"], at);
            (!windows.is_empty()).then(|| Account {
                kind: "codex".into(),
                home: None,
                windows,
                at,
                refills: None,
            })
        })
    })
}

fn codex_windows(limits: &Value, at: u64) -> Vec<Window> {
    let window = |key: &str| {
        let w = &limits[key];
        let resets = w["resets_at"].as_u64().or_else(|| Some(at + w["resets_in_seconds"].as_u64()?))?;
        let minutes = w["window_minutes"].as_u64()? as u32;
        Some(Window { used: w["used_percent"].as_f64()? as f32, minutes, resets })
    };
    ["primary", "secondary"].into_iter().filter_map(window).collect()
}

/// Hỏi thẳng Codex hạn mức và số lượt nạp lại, qua `codex app-server`. Codex tự dùng đăng nhập của nó.
pub fn ask_codex(paths: &Paths, command: &str, home: Option<PathBuf>) -> Result<(), String> {
    let reply = codex_call(command, "account/rateLimits/read", json!({}))?;
    let account = from_codex(&reply, home, now());
    let mut all = load(paths);
    all.insert(key_of(&account), account);
    let body = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    write_atomic(&paths.usage(), &body).map_err(|e| e.to_string())
}

/// Hỏi thẳng Claude, như lệnh `/usage` của nó. Không gửi câu nào nên không tốn hạn mức, và Claude tự dùng đăng nhập
/// của nó. Nhờ vậy tài khoản gõ tay trong shell hay dùng trong chat cũng có số, không chỉ tài khoản mở từ menu.
pub fn ask_claude(paths: &Paths, command: &str, home: Option<PathBuf>) -> Result<(), String> {
    // Mỗi Claude tốn vài trăm MB lúc bật: hỏi lần lượt chứ đừng bật cả loạt.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--strict-mcp-config",
        "--no-session-persistence",
    ];
    let args = args.map(str::to_owned);
    let mut run = crate::os::talk_to(command, &args, crate::daemon::plain_env());
    run.current_dir(&paths.home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = run.spawn().map_err(|e| t!("Could not start Claude: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let ask = json!({"type": "control_request", "request_id": "han-muc",
        "request": {"subtype": "get_usage", "skip_behaviors": true}});
    let sent = child.stdin.as_mut().is_some_and(|input| writeln!(input, "{ask}").is_ok());
    if let Some(output) = child.stdout.take() {
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in io::BufReader::new(output).lines().map_while(Result::ok) {
                let value: Value = serde_json::from_str(&line).unwrap_or_default();
                if value["response"]["request_id"] == "han-muc" {
                    let _ = tx.send(value["response"].clone());
                    return;
                }
            }
        });
    }
    let reply = rx.recv_timeout(std::time::Duration::from_secs(25));
    crate::os::end_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
    let reply = reply.ok().filter(|_| sent).ok_or(t!("Claude does not answer"))?;
    if reply["subtype"] != "success" {
        return Err(t!("This version of Claude is too old, update it and try again").into());
    }
    let windows = claude_windows(&reply["response"]["rate_limits"]);
    if windows.is_empty() {
        return Err(t!("No limits to show: not signed in, or it pays per use").into());
    }
    let account = Account { kind: "claude".into(), home, windows, at: now(), refills: None };
    let mut all = load(paths);
    all.insert(key_of(&account), account);
    let body = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    write_atomic(&paths.usage(), &body).map_err(|e| e.to_string())
}

/// Dòng trạng thái dùng `used_percentage` và giây Unix; câu trả lời của `/usage` dùng `utilization` và ngày giờ ISO.
fn claude_windows(limits: &Value) -> Vec<Window> {
    let window = |(key, minutes): (&str, u32)| claude_window(&limits[key], minutes);
    [("five_hour", 300), ("seven_day", 10080)].into_iter().filter_map(window).collect()
}

pub(crate) fn claude_window(window: &Value, minutes: u32) -> Option<Window> {
    let used = window["used_percentage"].as_f64().or(window["utilization"].as_f64())? as f32;
    let at = &window["resets_at"];
    let resets = at.as_f64().map(|s| s as u64).or_else(|| crate::chat::iso(at))?;
    Some(Window { used, minutes, resets })
}

/// Dùng một lượt nạp lại của Codex. Gửi lại với cùng `key` thì không tốn thêm lượt.
pub fn refill_codex(command: &str, key: &str) -> Result<(), String> {
    let reply =
        codex_call(command, "account/rateLimitResetCredit/consume", json!({ "idempotencyKey": key }))?;
    match reply["outcome"].as_str() {
        Some("reset" | "alreadyRedeemed") => Ok(()),
        Some("nothingToReset") => {
            Err(t!("The limit is not used up, so Codex did not reset it; you still have the reset").into())
        }
        Some("noCredit") => Err(t!("This account has no limit resets left").into()),
        other => Err(t!("Unexpected reply from Codex: {}", other.unwrap_or(t!("no result")))),
    }
}

pub(crate) fn from_codex(reply: &Value, home: Option<PathBuf>, at: u64) -> Account {
    let limits = &reply["rateLimits"];
    let window = |key: &str| {
        let w = &limits[key];
        let (used, minutes) = (w["usedPercent"].as_f64()? as f32, w["windowDurationMins"].as_u64()? as u32);
        Some(Window { used, minutes, resets: w["resetsAt"].as_u64()? })
    };
    let credits = &reply["rateLimitResetCredits"];
    let ends = credits["credits"].as_array().into_iter().flatten().filter(|c| c["status"] == "available");
    let refills = credits["availableCount"].as_u64().map(|count| Refills {
        count: count as u32,
        until: ends.filter_map(|c| c["expiresAt"].as_u64()).min(),
    });
    let windows = ["primary", "secondary"].into_iter().filter_map(window).collect();
    Account { kind: "codex".into(), home, windows, at, refills }
}

/// Một câu hỏi, một câu trả lời, rồi tắt.
fn codex_call(command: &str, method: &str, params: Value) -> Result<Value, String> {
    let mut run = crate::os::talk_to(command, &["app-server".into()], crate::daemon::plain_env());
    run.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = run.spawn().map_err(|e| t!("Could not start Codex: {e}"))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(t!("Could not talk to Codex").into());
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in io::BufReader::new(output).lines().map_while(Result::ok) {
            if let Ok(value) = serde_json::from_str::<Value>(&line)
                && tx.send(value).is_err()
            {
                return;
            }
        }
    });
    let mut say = |value: Value| writeln!(input, "{value}").map_err(|e| t!("Codex stopped: {e}"));
    let wait = |id: u64| loop {
        let value =
            rx.recv_timeout(std::time::Duration::from_secs(20)).map_err(|_| t!("Codex does not answer"))?;
        if value["id"].as_u64() != Some(id) {
            continue;
        }
        return match value["error"]["message"].as_str() {
            None => Ok(value["result"].clone()),
            Some(_) if value["error"]["code"] == -32601 => {
                Err(t!("This version of Codex is too old, update it and try again").into())
            }
            Some(why) => Err(t!("Codex says: {}", why.chars().take(200).collect::<String>())),
        };
    };
    let hello = json!({ "clientInfo": { "name": "x-agents", "version": env!("CARGO_PKG_VERSION") } });
    let done: Result<Value, String> = (|| {
        say(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello }))?;
        wait(1)?;
        say(json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }))?;
        say(json!({ "jsonrpc": "2.0", "id": 2, "method": method, "params": params }))?;
        wait(2)
    })();
    crate::os::end_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_claude_gets_the_settings() {
        let add = |line: &str| with_settings(line, &["claude-p --x"], Path::new("/h/c.json"));
        assert_eq!(add("claude"), "claude --settings '/h/c.json'");
        assert_eq!(
            add("claude --model opus -- 'a b'"),
            "claude --settings '/h/c.json' --model opus -- 'a b'"
        );
        assert_eq!(
            add("CLAUDE_CONFIG_DIR='/x' claude --resume 1"),
            "CLAUDE_CONFIG_DIR='/x' claude --settings '/h/c.json' --resume 1"
        );
        assert_eq!(add("claude-p -c"), "claude-p --settings '/h/c.json' -c");
        for same in ["codex", "claude --settings a.json", "claude-monitor", "", "npm run claude"] {
            assert_eq!(add(same), same);
        }
    }

    #[test]
    fn claude_says_it_in_two_ways() {
        let line = json!({"five_hour": {"used_percentage": 40, "resets_at": 1_767_225_600}});
        let asked = json!({"five_hour": {"utilization": 40.0, "resets_at": "2026-01-01T00:00:00.123456+00:00"},
            "seven_day": null});
        assert_eq!(claude_windows(&line), claude_windows(&asked));
        assert_eq!(claude_windows(&line)[0].resets, 1_767_225_600);
        assert!(claude_windows(&Value::Null).is_empty());
    }

    #[test]
    fn codex_tells_its_refills() {
        let reply = json!({
            "rateLimits": { "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 900 } },
            "rateLimitResetCredits": { "availableCount": 2, "credits": [
                { "status": "redeemed", "expiresAt": 1 }, { "status": "available", "expiresAt": 70 },
                { "status": "available", "expiresAt": 50 }] }
        });
        let account = from_codex(&reply, None, 5);
        assert_eq!(account.windows, [Window { used: 100., minutes: 300, resets: 900 }]);
        assert_eq!(account.refills, Some(Refills { count: 2, until: Some(50) }));
    }

    #[test]
    fn reads_both_agents() {
        let root = std::env::temp_dir().join(format!("x-agents-usage-{}", std::process::id()));
        let paths = Paths { home: root.join("x") };
        paths.ensure().unwrap();
        let later = now() + 3600;
        let day = root.join(".codex/sessions/2026/12/24");
        std::fs::create_dir_all(&day).unwrap();
        let line = json!({"type":"event_msg","payload":{"type":"token_count","rate_limits":{
            "primary":{"used_percent":12.5,"window_minutes":300,"resets_at":later},
            "secondary":{"used_percent":99.0,"window_minutes":10080,"resets_at":5}}}});
        std::fs::write(day.join("rollout-1.jsonl"), format!("{{}}\n{line}\n{{\"a\":1}}\n")).unwrap();
        // Dòng trạng thái của người dùng vẫn chạy và nhận đúng đầu vào.
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::write(
            root.join(".claude/settings.json"),
            r#"{"statusLine":{"type":"command","command":"printf 'cua toi '; head -c 1"}}"#,
        )
        .unwrap();
        let input = json!({"rate_limits":{"five_hour":{"used_percentage":40,"resets_at":later}}}).to_string();
        let mut out = Vec::new();
        statusline(&paths, &root, &input, &mut out).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "cua toi {");
        let found = all(&paths, &root);
        let of = |kind: &str| found.iter().find(|a| a.kind == kind).unwrap().windows.clone();
        assert_eq!(of("claude"), [Window { used: 40., minutes: 300, resets: later }]);
        assert_eq!(of("codex"), [Window { used: 12.5, minutes: 300, resets: later }]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
