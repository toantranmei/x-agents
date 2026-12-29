//! Thay bản mới cho daemon mà terminal vẫn sống.
//!
//! Terminal không nằm trong daemon: hệ điều hành giữ chúng, daemon chỉ cầm tay nắm. Vậy nên bản cũ chỉ cần ghi lại
//! màn hình và danh sách, rồi đưa tay nắm sang. Trên Unix, tiến trình tự thay ruột bằng `exec` nên vẫn là chủ của
//! các shell. Trên Windows, bản cũ mở bản mới, chép tay nắm sang, chờ nó nhận xong rồi mới đi.

use crate::paths::{Paths, write_atomic};
use crate::pictures::Picture;
use crate::proto::TermId;
use crate::screen::{Screen, Size};
use crate::status::AgentInfo;
use alacritty_terminal::term::TermMode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use x_agents_lang::t;
use x_agents_pty::Kept;

/// Đi sau `daemon` trên dòng lệnh, kèm đường dẫn của file bàn giao.
pub const TAKE: &str = "--nhan";

#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub next_term: TermId,
    pub terms: Vec<SavedTerm>,
    /// Unix: cổng đang nghe và khoá, để không có lúc nào vắng chủ.
    #[serde(default)]
    pub listener: i32,
    #[serde(default)]
    pub lock: i32,
}

#[derive(Serialize, Deserialize)]
pub struct SavedTerm {
    pub id: TermId,
    pub cwd: PathBuf,
    pub command: Option<String>,
    pub title: String,
    pub agent: Option<AgentInfo>,
    pub size: Size,
    pub main: String,
    /// Chương trình đang chiếm cả màn hình, như vim hay Claude.
    pub alt: Option<String>,
    /// Không có thì shell đã thoát, chỉ còn chữ để đọc.
    pub kept: Option<Kept>,
    /// Còn từ trước khi máy tắt và chưa chạy lại.
    #[serde(default)]
    pub resting: Option<crate::memory::Note>,
    /// Giây Unix lúc chương trình bên trong được mở.
    #[serde(default)]
    pub born: u64,
    #[serde(default)]
    pub pictures: Vec<Picture>,
}

impl Saved {
    pub fn write(&self, paths: &Paths) -> Result<PathBuf, String> {
        let file = paths.home.join("ban-giao.json");
        let body = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        write_atomic(&file, &body).map_err(|e| t!("Could not write the handover: {e}"))?;
        Ok(file)
    }

    /// Đọc rồi xoá: trong đó có chữ trên màn hình của bạn.
    pub fn read(file: &Path) -> Result<Self, String> {
        let body = std::fs::read(file).map_err(|e| t!("Could not read the handover: {e}"))?;
        let _ = std::fs::remove_file(file);
        serde_json::from_slice(&body).map_err(|e| t!("The handover is damaged: {e}"))
    }
}

/// Màn hình chính, và màn hình phụ nếu đang mở.
pub fn pack(screen: &mut Screen) -> (String, Option<String>) {
    let text = |screen: &Screen| String::from_utf8_lossy(&screen.snapshot()).into_owned();
    if !screen.term().mode().contains(TermMode::ALT_SCREEN) {
        return (text(screen), None);
    }
    let alt = text(screen);
    screen.term_mut().swap_alt();
    let main = text(screen);
    screen.term_mut().swap_alt();
    // Vào lại màn hình phụ là nó bị xoá trắng. Vẽ lại, vì nếu không bàn giao được thì bản này còn dùng tiếp.
    screen.feed(alt.as_bytes());
    (main, Some(alt))
}

pub fn unpack(term: &SavedTerm, history: usize) -> Screen {
    let mut screen = Screen::new(term.size, history);
    screen.feed(term.main.as_bytes());
    if let Some(alt) = &term.alt {
        screen.feed(alt.as_bytes());
    }
    screen
}

/// Bản mới có chạy được không, và là bản nào.
pub fn build_of(exe: &Path) -> Result<String, String> {
    let mut ask = std::process::Command::new(exe);
    crate::os::quiet(&mut ask);
    let out = ask.arg("--build").output().map_err(|e| t!("The new version does not run: {e}"))?;
    let build = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !build.is_empty() {
        Ok(build)
    } else {
        Err(t!("The new version does not run").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_screen_program_leaves_the_shell_behind_it_intact() {
        let size = Size::new(40, 8);
        let mut screen = Screen::new(size, 100);
        for n in 0..20 {
            screen.feed(format!("dòng {n}\r\n").as_bytes());
        }
        screen.feed(b"$ vim\r\n\x1b[?1049h\x1b[2J\x1b[Htrong vim\x1b[?1006h");
        let (main, alt) = pack(&mut screen);
        assert!(screen.text(8).contains("trong vim"), "đóng gói không được làm đổi màn hình");
        let term = SavedTerm {
            id: 1,
            cwd: "/".into(),
            command: None,
            title: String::new(),
            agent: None,
            size,
            main,
            alt,
            pictures: Vec::new(),
            kept: None,
            resting: None,
            born: 0,
        };
        let mut again = unpack(&term, 100);
        assert!(again.text(8).contains("trong vim"));
        assert!(again.term().mode().contains(TermMode::SGR_MOUSE));
        again.feed(b"\x1b[?1049l");
        let text = again.text(100);
        assert!(text.contains("dòng 3") && text.contains("$ vim") && !text.contains("trong vim"), "{text}");
    }
}
