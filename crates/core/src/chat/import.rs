//! Đọc lại phiên Claude cũ từ file mà chính Claude lưu.

use super::claude::Claude;
use super::{Brain, Talk};
use crate::agents::Kind;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Phiên dài thì chỉ đọc phần cuối: đủ để nhớ đang làm gì, và mở vẫn nhanh.
const TAIL: u64 = 12 * 1024 * 1024;

/// Phiên này nằm ở file nào, trong mọi thư mục cấu hình của người dùng.
pub fn find(user: &Path, id: &str) -> Option<PathBuf> {
    // Phiên đã chuyển tài khoản thì có ở vài nơi; bản ghi sau cùng mới là bản đang dùng.
    let written = |f: &PathBuf| f.metadata().and_then(|m| m.modified()).ok();
    let homes = crate::accounts::homes(user, crate::agents::Kind::Claude);
    homes.iter().filter_map(|home| inside(home, id)).max_by_key(written)
}

/// Chép phiên `id` sang thư mục cấu hình `to` để tài khoản ở đó nói tiếp được. Bản cũ để nguyên.
pub fn carry(user: &Path, kind: Kind, id: &str, to: &Path) -> std::io::Result<()> {
    let missing = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let (file, root) = match kind {
        Kind::Claude => {
            let file = find(user, id).ok_or_else(missing)?;
            let root = file.ancestors().nth(3).map(Path::to_path_buf);
            (file, root.ok_or_else(missing)?)
        }
        Kind::Codex => {
            let homes = crate::accounts::homes(user, kind);
            let own = |home: &PathBuf| Some((rollout(&home.join("sessions"), id, 0)?, home.clone()));
            let written = |(f, _): &(PathBuf, PathBuf)| f.metadata().and_then(|m| m.modified()).ok();
            homes.iter().filter_map(own).max_by_key(written).ok_or_else(missing)?
        }
        Kind::Cursor => return Ok(()),
    };
    if root == to {
        return Ok(());
    }
    let place = to.join(file.strip_prefix(&root).map_err(|_| missing())?);
    std::fs::create_dir_all(place.parent().ok_or_else(missing)?)?;
    std::fs::copy(&file, &place)?;
    // Việc của agent con và kết quả dài của công cụ nằm trong thư mục cùng tên.
    let beside = file.with_extension("");
    if kind == Kind::Claude && beside.is_dir() {
        copy_all(&beside, &place.with_extension(""))?;
    }
    Ok(())
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, to) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_all(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// `sessions/năm/tháng/ngày/rollout-…-<mã>.jsonl`.
fn rollout(dir: &Path, id: &str, depth: u32) -> Option<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    all.sort();
    all.into_iter().rev().find_map(|path| {
        if depth < 3 {
            return path.is_dir().then(|| rollout(&path, id, depth + 1)).flatten();
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        (name.starts_with("rollout-") && name.ends_with(&format!("{id}.jsonl"))).then_some(path)
    })
}

/// Bản ghi phiên `id` trong thư mục cấu hình `home` của một tài khoản.
pub fn inside(home: &Path, id: &str) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let projects = std::fs::read_dir(home.join("projects")).ok()?;
    projects.flatten().map(|p| p.path().join(&name)).find(|p| p.is_file())
}

/// Trả về số token ngữ cảnh phiên đang mang.
pub fn claude(file: &Path, cwd: &str, talk: &mut Talk) -> std::io::Result<u64> {
    let mut source = File::open(file)?;
    let size = source.metadata()?.len();
    if size > TAIL {
        source.seek(SeekFrom::Start(size - TAIL))?;
    }
    let mut bytes = Vec::new();
    source.take(TAIL).read_to_end(&mut bytes)?;
    let mut brain = Claude::replay(cwd);
    let lines = bytes.split(|b| *b == b'\n').skip(usize::from(size > TAIL));
    for line in lines {
        // Phần lớn dung lượng là ảnh chụp file để hoàn tác; bỏ qua mà không cần phân tích.
        let kind = |k: &str| memchr::memmem::find(line, k.as_bytes()).is_some();
        let queued = kind("\"queued_command\"");
        if !queued && !kind("\"type\":\"user\"") && !kind("\"type\":\"assistant\"") {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<Value>(line) else { continue };
        if line["isSidechain"] == true {
            continue;
        }
        let late = &line["attachment"];
        if late["type"] == "queued_command" && late["commandMode"] != "task-notification" {
            // Câu gửi lúc agent đang bận không được ghi như một câu của người dùng.
            let said = json!({"type": "user", "uuid": late["source_uuid"], "timestamp": line["timestamp"],
                "message": {"content": late["prompt"]}});
            brain.hear(&said, talk);
        } else if line["type"] == "user" || line["type"] == "assistant" {
            brain.hear(&line, talk);
        }
    }
    talk.settle();
    Ok(talk.info.context.0)
}

/// Chỗ ngay trước câu `key` trong bản ghi. `None`: đó là câu đầu tiên.
pub fn before(file: &Path, key: &str) -> Result<Option<String>, String> {
    let bytes = std::fs::read(file).map_err(|e| t!("Could not read the session: {e}"))?;
    let mut spoke = false;
    for line in bytes.split(|b| *b == b'\n') {
        let has = |k: &str| memchr::memmem::find(line, k.as_bytes()).is_some();
        spoke |= has("\"type\":\"assistant\"");
        if !has(key) {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<Value>(line) else { continue };
        if line["attachment"]["source_uuid"] == key {
            return Err(t!("This message came in the middle of a turn. Go back to the message that \
             started the turn.")
            .into());
        }
        if line["type"] == "user" && line["uuid"] == key {
            return match line["parentUuid"].as_str() {
                Some(point) if spoke => Ok(Some(point.into())),
                None if spoke => {
                    Err(t!("The part before this message was summarized, so you cannot go back to it.")
                        .into())
                }
                _ => Ok(None),
            };
        }
    }
    Err(t!("This message was not found in the Claude session").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Part, Ran, Sent};

    #[test]
    fn an_old_session_reads_like_a_chat() {
        let file = std::env::temp_dir().join(format!("x-agents-phien-{}.jsonl", std::process::id()));
        let lines = [
            r#"{"type":"user","isMeta":true,"message":{"content":"Caveat: máy chèn"},"uuid":"0"}"#,
            r#"{"type":"user","message":{"role":"user","content":"sửa lỗi"},"uuid":"1","timestamp":"2026-12-26T01:00:00Z"}"#,
            r#"{"type":"assistant","message":{"id":"m1","model":"x","usage":{"input_tokens":5,"cache_read_input_tokens":120000,"output_tokens":10},"content":[{"type":"text","text":"Để mình xem."}]},"uuid":"2"}"#,
            r#"{"type":"assistant","message":{"id":"m1","model":"x","content":[{"type":"tool_use","id":"t","name":"Edit","input":{"file_path":"/du/an/a.rs","old_string":"1","new_string":"2"}}]},"uuid":"3"}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]},"toolUseResult":{"structuredPatch":[{"oldStart":7,"oldLines":1,"newStart":7,"newLines":1,"lines":["-1","+2"]}]},"uuid":"4"}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":[{"type":"text","text":"thêm nhé"}],"source_uuid":"q","commandMode":"prompt"},"uuid":"7"}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"id":"m9","content":[{"type":"text","text":"agent con nói"}]},"uuid":"5"}"#,
            r#"{"type":"user","message":{"content":"<command-name>/compact</command-name><command-args></command-args>"},"uuid":"6"}"#,
        ];
        std::fs::write(&file, lines.join("\n")).unwrap();
        let mut talk = Talk::default();
        let size = claude(&file, "/du/an", &mut talk).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(size, 120_015);
        let parts: Vec<_> = talk.items.iter().map(|i| &i.part).collect();
        assert_eq!(parts.len(), 5, "{parts:?}");
        assert!(matches!(parts[0], Part::User { text, state: Sent::Seen, .. } if text == "sửa lỗi"));
        assert_eq!(talk.items[0].at, 1_798_246_800);
        assert!(matches!(parts[1], Part::Say { text, done: true } if text == "Để mình xem."));
        assert!(
            matches!(parts[2], Part::Tool(t) if t.state == Ran::Done && t.diff == "@@ -7,1 +7,1 @@\n-1\n+2\n" && t.title == "a.rs")
        );
        assert!(matches!(parts[3], Part::User { text, .. } if text == "thêm nhé"));
        assert!(matches!(parts[4], Part::User { text, .. } if text == "/compact"));
        assert_eq!(talk.info.phase, crate::chat::Phase::Idle, "đọc lại thì không có gì đang chạy");
    }
}
