//! File Word, PowerPoint, Excel: nhờ chương trình của plugin Office đổi ra thứ app vẽ được. Chạy ngay trên máy đang
//! xem, kể cả file ở máy khác, và chỉ sống trong lúc đổi.

use crate::ui::organisms::table_view::Sheet;
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x_agents_lang::t;

/// File lạ có thể làm nó quay mãi.
const PATIENCE: Duration = Duration::from_secs(120);
/// Số thoát mà plugin dùng để báo file có mật khẩu.
const LOCKED: i32 = 3;

pub enum Trouble {
    Locked,
    Broken(String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Đổi thành PDF.
    Pages,
    /// Đổi thành các bảng.
    Tables,
}

pub fn kind(end: &str) -> Option<Kind> {
    match end {
        "docx" | "docm" | "dotx" | "pptx" | "pptm" | "ppsx" | "potx" => Some(Kind::Pages),
        "xlsx" | "xlsm" | "xltx" | "xlsb" | "xls" | "ods" => Some(Kind::Tables),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Raw {
    name: String,
    rows: Vec<Vec<String>>,
    cut: bool,
}

/// Một trang tính: tên, bảng, và có bị cắt bớt không.
pub type Page = (String, Sheet, bool);

pub fn tables(made: &[u8]) -> Result<Vec<Page>, Trouble> {
    let raw: Vec<Raw> = serde_json::from_slice(made).map_err(|e| Trouble::Broken(e.to_string()))?;
    Ok(raw.into_iter().map(|r| (r.name, Sheet::plain(r.rows), r.cut)).collect())
}

/// Chờ tới khi xong, nên chỉ gọi ở luồng nền.
pub fn turn(mut tool: Command, path: &Path, bytes: Vec<u8>) -> Result<Vec<u8>, Trouble> {
    let broken = |why: std::io::Error| Trouble::Broken(why.to_string());
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    x_agents_core::os::quiet(&mut tool);
    let mut child = tool
        .arg(end)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Trouble::Broken(t!("The Office plugin does not start: {e}")))?;
    let (into, mut out, mut err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    // Ba đường cùng lúc: chờ lần lượt thì hai bên có thể đứng đợi nhau.
    let feed = std::thread::spawn(move || into.map(|mut to| to.write_all(&bytes)));
    let read = std::thread::spawn(move || {
        let mut all = Vec::new();
        out.as_mut().map(|o| o.read_to_end(&mut all)).transpose().map(|_| all)
    });
    let said = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = err.as_mut().map(|e| e.take(4096).read_to_end(&mut all));
        String::from_utf8_lossy(&all).trim().to_owned()
    });
    let since = Instant::now();
    let status = loop {
        match child.try_wait().map_err(broken)? {
            Some(status) => break status,
            None if since.elapsed() > PATIENCE => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Trouble::Broken(t!("It took too long.").into()));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let _ = feed.join();
    let (made, why) = (read.join(), said.join().unwrap_or_default());
    match status.code() {
        Some(0) => made.unwrap_or_else(|_| Ok(Vec::new())).map_err(broken),
        Some(LOCKED) => Err(Trouble::Locked),
        // Hỏng giữa chừng thì dòng đầu là đủ biết, phần sau là dấu vết cho người viết phần mềm.
        _ => Err(Trouble::Broken(why.lines().next().unwrap_or_default().to_owned())),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn fake(script: &str) -> Result<Vec<u8>, Trouble> {
        let mut tool = Command::new("sh");
        tool.args(["-c", script]);
        turn(tool, Path::new("a.DOCX"), vec![b'x'; 1 << 20])
    }

    #[test]
    fn passes_the_file_through_and_understands_the_answer() {
        assert_eq!(fake("cat").ok().map(|b| b.len()), Some(1 << 20));
        assert_eq!(fake("echo $0").ok(), Some(b"docx\n".to_vec()), "đuôi file viết thường");
        assert!(matches!(fake("exit 3"), Err(Trouble::Locked)));
        let Err(Trouble::Broken(why)) = fake("echo hong >&2; echo thua >&2; exit 1") else { panic!() };
        assert_eq!(why, "hong");
        let pages = tables(r#"[{"name":"A","rows":[["1"],["2","3"]],"cut":true}]"#.as_bytes());
        assert!(pages.is_ok_and(|p| p.len() == 1 && p[0].0 == "A" && p[0].2));
    }
}
