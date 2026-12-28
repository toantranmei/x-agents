//! Tìm lại các phiên agent cũ của một thư mục, từ file mà chính agent đã lưu.

use crate::accounts::{self, Account};
use crate::agents::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// Giây Unix lần cuối có thay đổi.
    pub at: u64,
    /// Lệnh mở lại phiên, chạy trong đúng thư mục của nó.
    pub resume: String,
    /// Tài khoản đã mở nó, khi khác tài khoản mặc định.
    #[serde(default)]
    pub account: Option<String>,
}

/// Phiên mới nhất đứng đầu.
pub fn list(user: &Path, cwd: &Path, known: &[Account], claude: &str, codex: &str) -> Vec<Session> {
    let mut all = claude_sessions(user, cwd, known, claude);
    all.extend(codex_sessions(user, cwd, known, codex));
    all.sort_by_key(|s| std::cmp::Reverse(s.at));
    all
}

fn age(path: &Path) -> u64 {
    let changed = path.metadata().and_then(|m| m.modified()).ok();
    changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// Tên để hiện cho tài khoản có thư mục cấu hình này.
fn account_name(user: &Path, known: &[Account], kind: Kind, home: &Path) -> Option<String> {
    let default = user.join(if kind == Kind::Codex { ".codex" } else { ".claude" });
    if home == default {
        return None;
    }
    let named = known.iter().find(|a| a.kind == kind && a.home.as_deref() == Some(home));
    let own = || home.file_name().unwrap_or_default().to_string_lossy().trim_start_matches('.').to_owned();
    Some(named.map_or_else(own, |a| a.name.clone()))
}

/// Phiên Claude này nằm ở tài khoản nào, và được mở từ thư mục nào.
pub fn origin(user: &Path, id: &str) -> Option<(PathBuf, PathBuf)> {
    let file = crate::chat::import::find(user, id)?;
    // …/<cấu hình>/projects/<thư mục>/<mã>.jsonl
    let home = file.ancestors().nth(3)?.to_owned();
    let cwd =
        lines(&file, false, &["\"cwd\""]).into_iter().find_map(|v| v["cwd"].as_str().map(PathBuf::from))?;
    Some((home, cwd))
}

fn claude_sessions(user: &Path, cwd: &Path, known: &[Account], command: &str) -> Vec<Session> {
    let folder: String =
        cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mut out = Vec::new();
    for home in accounts::homes(user, Kind::Claude) {
        let files = std::fs::read_dir(home.join("projects").join(&folder)).into_iter().flatten().flatten();
        let mut files: Vec<(u64, PathBuf)> = files
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .map(|p| (age(&p), p))
            .collect();
        files.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let account = account_name(user, known, Kind::Claude, &home);
        for (at, path) in files.into_iter().take(30) {
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            // Phiên chưa có câu nào thì mở lại cũng không được gì.
            let Some(title) = kept(&path, claude_title) else { continue };
            out.push(Session {
                kind: Kind::Claude,
                id: id.into(),
                title,
                at,
                resume: accounts::resume(known, user, Kind::Claude, Some(&home), id, command),
                account: account.clone(),
            });
        }
    }
    out
}

const PEEK: u64 = 96 * 1024;

/// Nhớ điều đã đọc được từ một file cho tới khi file đó đổi. Mở trình đơn là danh sách này được hỏi lại, mà
/// phiên cũ thì gần như không đổi nữa.
fn kept(path: &Path, read: fn(&Path) -> Option<String>) -> Option<String> {
    type Seen = HashMap<PathBuf, ((u64, Option<SystemTime>), Option<String>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let meta = path.metadata().ok()?;
    let stamp = (meta.len(), meta.modified().ok());
    let seen = || SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, found)) = seen().as_ref().and_then(|s| s.get(path))
        && *at == stamp
    {
        return found.clone();
    }
    let found = read(path);
    let mut seen = seen();
    let seen = seen.get_or_insert_default();
    if seen.len() > 4000 {
        seen.clear();
    }
    seen.insert(path.to_owned(), (stamp, found.clone()));
    found
}

/// Các dòng có chứa một trong `marks`. Lọc chữ trước, vì phân tích JSON từng dòng chậm hơn nhiều.
fn lines(path: &Path, from_end: bool, marks: &[&str]) -> Vec<Value> {
    let Ok(mut file) = File::open(path) else { return Vec::new() };
    let len = file.metadata().map_or(0, |m| m.len());
    if from_end && len > PEEK {
        let _ = file.seek(SeekFrom::Start(len - PEEK));
    }
    let mut bytes = Vec::new();
    let _ = file.take(PEEK).read_to_end(&mut bytes);
    // Dòng đầu hoặc cuối bị cắt thì không phân tích được và tự rơi ra.
    let wanted = |line: &&[u8]| marks.iter().any(|m| memchr::memmem::find(line, m.as_bytes()).is_some());
    bytes.split(|b| *b == b'\n').filter(wanted).filter_map(|l| serde_json::from_slice(l).ok()).collect()
}

fn one_line(text: &str) -> Option<String> {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    // Thẻ do máy chèn, không phải lời người gõ.
    (!text.is_empty() && !text.starts_with('<') && !text.starts_with("Caveat:")).then_some(text)
}

fn claude_title(path: &Path) -> Option<String> {
    let named = lines(path, true, &["-title\"", "\"summary\""]).into_iter().rev().find_map(|v| {
        let key = match v["type"].as_str()? {
            "custom-title" => "customTitle",
            "ai-title" => "aiTitle",
            "summary" => "summary",
            _ => return None,
        };
        one_line(v[key].as_str()?)
    });
    named.or_else(|| {
        lines(path, false, &["\"user\""]).into_iter().find_map(|v| {
            if v["type"] != "user" || v["isMeta"] == true || v["isSidechain"] == true {
                return None;
            }
            let content = &v["message"]["content"];
            let text = content.as_str().or_else(|| {
                content
                    .as_array()?
                    .iter()
                    .find_map(|part| part["text"].as_str().filter(|t| !t.starts_with('<')))
            });
            one_line(text?)
        })
    })
}

/// Thư mục, mã phiên và câu hỏi đầu tiên, mỗi thứ một dòng. Phiên của agent con thì bỏ.
fn codex_head(path: &Path) -> Option<String> {
    let mut first = String::new();
    BufReader::new(File::open(path).ok()?.take(PEEK)).read_line(&mut first).ok()?;
    // Dòng đầu chứa cả chỉ dẫn hệ thống nên có thể rất dài.
    let meta = &serde_json::from_str::<Value>(&first).ok()?["payload"];
    if !meta["source"]["subagent"].is_null() {
        return None;
    }
    let title = lines(path, false, &["\"user_message\""]).into_iter().find_map(|v| {
        (v["payload"]["type"] == "user_message").then(|| one_line(v["payload"]["message"].as_str()?))?
    })?;
    Some(format!("{}\n{}\n{title}", meta["cwd"].as_str()?, meta["id"].as_str()?))
}

fn codex_sessions(user: &Path, cwd: &Path, known: &[Account], command: &str) -> Vec<Session> {
    let homes = accounts::homes(user, Kind::Codex);
    homes.iter().flat_map(|home| codex_in(user, home, cwd, known, command)).collect()
}

fn codex_in(user: &Path, home: &Path, cwd: &Path, known: &[Account], command: &str) -> Vec<Session> {
    // Xếp theo năm/tháng/ngày: đi từ mới về cũ rồi dừng, không đọc cả kho.
    fn newest(dir: &Path) -> Vec<PathBuf> {
        let mut all: Vec<_> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort_by(|a, b| b.cmp(a));
        all
    }
    let account = account_name(user, known, Kind::Codex, home);
    let files = newest(&home.join("sessions"))
        .into_iter()
        .flat_map(|year| newest(&year))
        .flat_map(|month| newest(&month))
        .flat_map(|day| newest(&day))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .take(400);
    let mut out = Vec::new();
    for path in files {
        let Some(found) = kept(&path, codex_head) else { continue };
        let mut parts = found.splitn(3, '\n');
        let (Some(place), Some(id), Some(title)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if Path::new(place) != cwd {
            continue;
        }
        out.push(Session {
            kind: Kind::Codex,
            id: id.into(),
            title: title.to_owned(),
            at: age(&path),
            resume: accounts::resume(known, user, Kind::Codex, Some(home), id, command),
            account: account.clone(),
        });
        if out.len() == 30 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sessions_of_this_folder_only() {
        let user = std::env::temp_dir().join(format!("x-agents-phien-{}", std::process::id()));
        let put = |path: &str, text: &str| {
            let path = user.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let ask = r#"{"type":"user","message":{"content":"<command>x"}}
{"type":"user","message":{"content":[{"type":"text","text":"sửa   giỏ hàng"}]}}"#;
        put(".claude/projects/-w-cua-hang/a1.jsonl", ask);
        put(".claude/projects/-w-khac/a2.jsonl", ask);
        put(
            ".claude-p/projects/-w-cua-hang/b1.jsonl",
            "{\"type\":\"ai-title\",\"aiTitle\":\"Thanh toán\"}\n",
        );
        put(".claude-x/projects/-w-cua-hang/c1.jsonl", ask);
        put(".claude-x/projects/-w-cua-hang/c2.jsonl", "{}");
        put(
            ".zshrc",
            "alias claude-pp='CLAUDE_CONFIG_DIR=~/.claude-p2 claude'\nalias claude-p='CLAUDE_CONFIG_DIR=$HOME/.claude-p claude'\n",
        );
        put(
            ".codex/sessions/2026/12/01/rollout-1.jsonl",
            "{\"payload\":{\"id\":\"d1\",\"cwd\":\"/w/cua.hang\"}}\n{\"payload\":{\"type\":\"user_message\",\"message\":\"chào\"}}\n",
        );
        let known = accounts::all(&user, "zsh");
        let mut all: Vec<(String, String)> = list(&user, Path::new("/w/cua.hang"), &known, "claude", "codex")
            .into_iter()
            .map(|s| (s.title, s.resume))
            .collect();
        all.sort();
        let other = format!("CLAUDE_CONFIG_DIR='{}' claude --resume c1", user.join(".claude-x").display());
        let want = [
            ("Thanh toán", "claude-p --resume b1"),
            ("chào", "codex resume d1"),
            ("sửa giỏ hàng", other.as_str()),
            ("sửa giỏ hàng", "claude --resume a1"),
        ];
        assert_eq!(all, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
        std::fs::remove_dir_all(user).unwrap();
    }
}
