//! Lưu cuộc chat xuống đĩa: tắt máy mở lại vẫn còn.
//!
//! Mỗi cuộc một thư mục: `info.json`, và `items.jsonl` chỉ ghi thêm vào cuối. Một mẩu có nhiều bản thì bản sau thắng.

use super::{Change, Info, Item, ItemId, Part, Phase, Ran, Talk};
use crate::paths::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    Gone { gone: ItemId },
    Item(Item),
}

#[derive(Serialize, Deserialize)]
pub struct Head {
    pub cwd: PathBuf,
    pub info: Info,
    /// Lần trước daemon tắt lúc agent đang làm dở.
    #[serde(skip)]
    pub cut: bool,
}

pub fn load_head(dir: &Path) -> Option<Head> {
    let mut head: Head = serde_json::from_slice(&std::fs::read(dir.join("info.json")).ok()?).ok()?;
    let i = &mut head.info;
    if i.phase != Phase::Idle {
        // Daemon tắt giữa chừng.
        (i.phase, i.stopped, head.cut) = (Phase::Idle, true, true);
    }
    i.live = false;
    i.doing.clear();
    i.children.clear();
    Some(head)
}

pub fn load_items(dir: &Path, talk: &mut Talk) {
    let file = dir.join("items.jsonl");
    let Ok(bytes) = std::fs::read(&file) else { return };
    let mut all: BTreeMap<ItemId, Item> = BTreeMap::new();
    let mut lines = 0;
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        lines += 1;
        // Dòng cuối có thể cụt nếu máy tắt đột ngột.
        match serde_json::from_slice(line) {
            Ok(Line::Item(item)) => drop(all.insert(item.id, item)),
            Ok(Line::Gone { gone }) => drop(all.remove(&gone)),
            Err(_) => {}
        }
    }
    let count = all.len();
    talk.load(all.into_values().collect());
    talk.settle();
    // Nhiều bản cũ thừa thì ghi lại cho gọn.
    if lines > count * 2 + 50 {
        let mut out = Vec::new();
        for item in &talk.items {
            let _ = serde_json::to_writer(&mut out, item);
            out.push(b'\n');
        }
        let _ = write_atomic(&file, &out);
    }
}

/// Mẩu còn đang chảy về thì chưa ghi: mỗi chữ một lần ghi là phí đĩa.
fn is_still(part: &Part) -> bool {
    match part {
        Part::Say { done, .. } | Part::Think { done, .. } => *done,
        Part::Tool(tool) => tool.state != Ran::Running,
        _ => true,
    }
}

pub fn save(dir: &Path, cwd: &Path, talk: &Talk, changes: &[Change]) -> std::io::Result<()> {
    let mut out = Vec::new();
    let mut info = false;
    for change in changes {
        let line = match change {
            Change::Item(item) if is_still(&item.part) => serde_json::to_vec(item)?,
            Change::Gone(id) => serde_json::to_vec(&Line::Gone { gone: *id })?,
            Change::Info(_) => {
                info = true;
                continue;
            }
            _ => continue,
        };
        out.extend(line);
        out.push(b'\n');
    }
    if out.is_empty() && !info {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    if !out.is_empty() {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("items.jsonl"))?;
        file.write_all(&out)?;
    }
    if info {
        let body = serde_json::to_vec(&Head { cwd: cwd.into(), info: talk.info.clone(), cut: false })?;
        write_atomic(&dir.join("info.json"), &body)?;
    }
    Ok(())
}
