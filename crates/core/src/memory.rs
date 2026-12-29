//! Trí nhớ của phần chạy nền: máy tắt, mất điện hay phần chạy nền chết thì lần sau vẫn còn đủ terminal cũ.
//!
//! Mỗi terminal hai file trong `~/.x-agents/terms`: `.json` là nó ở đâu, đang mở phiên agent nào; `.txt` là chữ trên màn
//! hình. Chỉ ghi khi có gì đổi, và ghi thưa khi chữ chạy liên tục. Lúc bật lại chỉ đọc lên, chưa mở chương trình nào:
//! terminal nào có người xem thì shell của nó mới chạy.

use crate::agents::Kind;
use crate::paths::write_atomic;
use crate::proto::TermId;
use crate::screen::Size;
use crate::status::now;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Số dòng cuối được giữ.
pub const LINES: usize = 1000;
/// Bỏ lâu thế này thì thôi.
const OLDEST: u64 = 30 * 24 * 3600;

/// Agent đang mở trong terminal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub kind: String,
    pub session: Option<String>,
    pub home: Option<PathBuf>,
    pub task: String,
}

impl Who {
    pub fn known(&self) -> Option<Kind> {
        crate::agents::KINDS.into_iter().find(|k| k.name() == self.kind)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: TermId,
    /// Chỗ làm việc mà terminal thuộc về.
    pub cwd: PathBuf,
    /// Thư mục shell đang đứng, khi khác `cwd`.
    #[serde(default)]
    pub at: Option<PathBuf>,
    pub command: Option<String>,
    pub title: String,
    pub agent: Option<Who>,
    pub size: Size,
    /// Giây Unix lúc terminal được mở.
    pub born: u64,
    /// Ảnh mà chữ đã chép còn nhắc tới.
    #[serde(default)]
    pub pictures: Vec<crate::pictures::Picture>,
}

pub struct Memory {
    dir: PathBuf,
}

impl Memory {
    pub fn new(home: &Path) -> Self {
        Self { dir: home.join("terms") }
    }

    fn file(&self, id: TermId, kind: &str) -> PathBuf {
        self.dir.join(format!("{id}.{kind}"))
    }

    pub fn note(&self, note: &Note) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        write_atomic(&self.file(note.id, "json"), &serde_json::to_vec(note)?)
    }

    /// Mất điện đúng lúc ghi thì chỉ mất chữ cũ, nên không bắt ổ đĩa chép xong ngay như `write_atomic`.
    pub fn screen(&self, id: TermId, text: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (to, new) = (self.file(id, "txt"), self.file(id, "moi"));
        std::fs::write(&new, text)?;
        std::fs::rename(new, to)
    }

    pub fn forget(&self, id: TermId) {
        for kind in ["json", "txt"] {
            let _ = std::fs::remove_file(self.file(id, kind));
        }
    }

    /// Mọi terminal còn nhớ, theo thứ tự mở.
    pub fn load(&self) -> Vec<(Note, Vec<u8>)> {
        let mut all = Vec::new();
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let read = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Note>(&b).ok());
            let Some(note) = read else {
                let _ = std::fs::remove_file(&path);
                continue;
            };
            let text = self.file(note.id, "txt");
            let at = [&path, &text].into_iter().filter_map(|p| p.metadata().ok()?.modified().ok()).max();
            let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            if now().saturating_sub(at) > OLDEST || !note.cwd.is_dir() {
                self.forget(note.id);
                continue;
            }
            all.push((note, std::fs::read(text).unwrap_or_default()));
        }
        all.sort_by_key(|(n, _)| n.id);
        all
    }
}
