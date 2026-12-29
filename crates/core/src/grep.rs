//! Tìm chữ trong mọi file của một chỗ làm việc. Đọc thẳng file bằng nhiều luồng, bỏ những gì git bỏ qua.

use regex::bytes::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use x_agents_lang::t;

/// Cần tìm gì.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub text: String,
    /// Phân biệt hoa thường.
    pub exact: bool,
    /// `text` là biểu thức chính quy.
    pub pattern: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// Tính từ chỗ làm việc.
    pub path: String,
    pub spots: Vec<Spot>,
}

/// Một dòng có chỗ khớp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub line: u32,
    /// Dòng đó, bỏ thụt đầu dòng; dài quá thì chỉ lấy quanh chỗ khớp.
    pub text: String,
    /// Phần khớp trong `text`, tính theo byte.
    pub marks: Vec<(usize, usize)>,
}

/// Nhiều hơn thế này thì không ai đọc hết: gõ thêm chữ để lọc.
const MOST_LINES: usize = 2000;
/// File lớn hơn thế này gần như chắc là dữ liệu, không phải mã.
const BIGGEST: u64 = 16 * 1024 * 1024;
const LONGEST: usize = 240;

/// Kết quả xếp theo đường dẫn, và có còn chỗ khớp chưa kể ra không.
///
/// `asker` là ô đang hỏi: nó hỏi câu mới thì câu cũ dừng ngay, khỏi giành máy với câu mới.
pub fn grep(place: &Path, query: &Query, asker: u64) -> Result<(Vec<Found>, bool), String> {
    let stop = take_turn(asker);
    if query.text.is_empty() {
        return Ok((Vec::new(), false));
    }
    let text = if query.pattern { query.text.clone() } else { regex::escape(&query.text) };
    let wanted =
        RegexBuilder::new(&text).case_insensitive(!query.exact).multi_line(true).build().map_err(|e| {
            let why = e.to_string();
            let why = why.lines().last().unwrap_or_default();
            t!("The search pattern is not valid: {}", why.trim_start_matches("error: "))
        })?;
    let names = crate::files::names(place, true);
    let (next, count) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8));
    let mut all: Vec<(usize, Found)> = std::thread::scope(|scope| {
        let work = || {
            // Mỗi luồng một bản: bộ nhớ tạm của biểu thức không phải tranh nhau.
            let (wanted, mut bytes, mut mine) = (wanted.clone(), Vec::new(), Vec::new());
            while !stop.load(Relaxed) && count.load(Relaxed) <= MOST_LINES {
                let i = next.fetch_add(1, Relaxed);
                let Some((path, _)) = names.get(i) else { break };
                if !read(&place.join(path), &mut bytes) {
                    continue;
                }
                let spots = spots(&bytes, &wanted);
                if !spots.is_empty() {
                    count.fetch_add(spots.len(), Relaxed);
                    mine.push((i, Found { path: path.clone(), spots }));
                }
            }
            mine
        };
        let threads: Vec<_> = (0..cores).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    if stop.load(Relaxed) {
        return Err(t!("Replaced by a newer search").into());
    }
    all.sort_unstable_by(|a, b| a.1.path.cmp(&b.1.path));
    let (mut out, mut room, mut more) = (Vec::new(), MOST_LINES, false);
    for (_, mut found) in all {
        more |= found.spots.len() > room;
        found.spots.truncate(room);
        room -= found.spots.len();
        if !found.spots.is_empty() {
            out.push(found);
        }
    }
    Ok((out, more))
}

/// Như `grep`, rồi tìm tiếp trong các thư mục ngoài đi kèm. File ở ngoài mang đường dẫn đầy đủ.
pub fn grep_with(
    place: &Path,
    folders: &[PathBuf],
    query: &Query,
    asker: u64,
) -> Result<(Vec<Found>, bool), String> {
    let (mut all, mut more) = grep(place, query, asker)?;
    for folder in folders {
        let used: usize = all.iter().map(|f| f.spots.len()).sum();
        if used >= MOST_LINES {
            return Ok((all, true));
        }
        let (found, over) = grep(folder, query, asker)?;
        more |= over;
        all.extend(found.into_iter().map(|f| Found { path: join(folder, &f.path), ..f }));
    }
    Ok((all, more))
}

fn join(folder: &Path, path: &str) -> String {
    crate::os::slashed(&folder.join(path)).display().to_string()
}

/// Dừng câu trước của `asker`, trả về cờ dừng của câu này.
fn take_turn(asker: u64) -> Arc<AtomicBool> {
    static ASKING: Mutex<Option<HashMap<u64, Arc<AtomicBool>>>> = Mutex::new(None);
    let mut asking = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    let asking = asking.get_or_insert_default();
    // Câu đã xong thì không ai ngoài bảng này còn giữ cờ của nó.
    asking.retain(|_, flag| Arc::strong_count(flag) > 1);
    let mine = Arc::new(AtomicBool::new(false));
    if let Some(old) = asking.insert(asker, mine.clone()) {
        old.store(true, Relaxed);
    }
    mine
}

/// `false` khi không phải file chữ, hoặc không đọc được.
fn read(path: &Path, bytes: &mut Vec<u8>) -> bool {
    bytes.clear();
    // Không đi theo liên kết: file thật đã có trong danh sách, và liên kết có thể trỏ ra ngoài.
    let Ok(meta) = path.symlink_metadata() else { return false };
    if !meta.is_file() || meta.len() == 0 || meta.len() > BIGGEST {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let binary = |part: &[u8]| memchr::memchr(0, part).is_some();
    if (&mut file).take(8 * 1024).read_to_end(bytes).is_err() || binary(bytes) {
        return false;
    }
    file.read_to_end(bytes).is_ok()
}

fn spots(bytes: &[u8], wanted: &Regex) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    let (mut number, mut counted, mut from) = (1u32, 0, 0);
    while let Some(first) = wanted.find_at(bytes, from) {
        let start = memchr::memrchr(b'\n', &bytes[..first.start()]).map_or(0, |i| i + 1);
        let end = memchr::memchr(b'\n', &bytes[first.start()..]).map_or(bytes.len(), |i| first.start() + i);
        number += memchr::memchr_iter(b'\n', &bytes[counted..start]).count() as u32;
        counted = start;
        let line = &bytes[start..end];
        let marks: Vec<Range<usize>> =
            wanted.find_iter(line).map(|m| m.range()).filter(|r| !r.is_empty()).take(50).collect();
        // Mẫu khớp với chỗ trống, hoặc khớp vắt qua dòng thì dòng này có thể không có gì để tô.
        if !marks.is_empty() || !first.is_empty() {
            out.push(spot(number, line, &marks));
            if out.len() > MOST_LINES {
                break;
            }
        }
        from = end + 1;
        if from >= bytes.len() {
            break;
        }
    }
    out
}

fn spot(line: u32, bytes: &[u8], marks: &[Range<usize>]) -> Spot {
    let Ok(text) = std::str::from_utf8(bytes) else {
        // Bảng mã khác: vẫn cho thấy dòng, chỉ không tô được chính xác.
        let text = String::from_utf8_lossy(bytes).trim().chars().take(LONGEST).collect();
        return Spot { line, text, marks: Vec::new() };
    };
    let text = text.trim_end();
    let mut from = text.len() - text.trim_start().len();
    let first = marks.first().map_or(from, |m| m.start);
    // Chỗ khớp nằm xa đầu dòng thì bỏ bớt phía trước để nó luôn nhìn thấy.
    let far = first > from + 100;
    if far {
        from = text.floor_char_boundary(first - 40);
    }
    let to = text.floor_char_boundary((from + LONGEST).min(text.len()));
    let lead = if far { "…" } else { "" };
    let shift = |at: usize| at.clamp(from, to) - from + lead.len();
    Spot {
        line,
        text: format!("{lead}{}", &text[from.min(to)..to]),
        marks: marks.iter().map(|m| (shift(m.start), shift(m.end))).filter(|(a, b)| a < b).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(text: &str, wanted: &str, exact: bool) -> Vec<Spot> {
        spots(text.as_bytes(), &RegexBuilder::new(wanted).case_insensitive(!exact).build().unwrap())
    }

    #[test]
    fn finds_lines_and_marks_them() {
        let text = "một\n  Giỏ hàng, giỏ khác\r\n\nba GIỎ\n";
        let all = look(text, "giỏ", false);
        assert_eq!(all.iter().map(|s| s.line).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(all[0].text, "Giỏ hàng, giỏ khác");
        let marked: Vec<_> = all[0].marks.iter().map(|&(a, b)| &all[0].text[a..b]).collect();
        assert_eq!(marked, ["Giỏ", "giỏ"]);
        assert_eq!(look(text, "giỏ", true).len(), 1);
        assert_eq!(look("a\nb", "^", false), []);
        assert_eq!(look("x", "x", false).len(), 1);
    }

    #[test]
    fn long_lines_keep_the_match_in_view() {
        let text = format!("{}đích{}", "ạ".repeat(500), "ọ".repeat(500));
        let all = look(&text, "đích", false);
        let (a, b) = all[0].marks[0];
        assert_eq!(&all[0].text[a..b], "đích");
        assert!(all[0].text.len() < 300);
    }

    #[test]
    fn searches_a_folder_without_git() {
        let dir = std::env::temp_dir().join(format!("x-agents-grep-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/b.rs"), "fn tính() {}\n").unwrap();
        std::fs::write(dir.join("a.txt"), "tính (tiền)\n").unwrap();
        std::fs::write(dir.join("x.bin"), b"\0t\xc3\xadnh").unwrap();
        let ask = |text: &str, pattern| {
            let (found, _) = grep(&dir, &Query { text: text.into(), exact: false, pattern }, 1)?;
            Ok::<_, String>(found.into_iter().map(|f| f.path).collect::<Vec<_>>())
        };
        assert_eq!(ask("TÍNH", false).unwrap(), ["a.txt", "src/b.rs"]);
        assert_eq!(ask("(tiền)", false).unwrap(), ["a.txt"]);
        assert_eq!(ask(r"^fn \w+", true).unwrap(), ["src/b.rs"]);
        assert!(ask("(", true).unwrap_err().contains("search pattern"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_question_stops_the_old_one() {
        let (old, other) = (take_turn(77), take_turn(78));
        let new = take_turn(77);
        assert!(old.load(Relaxed) && !new.load(Relaxed) && !other.load(Relaxed));
    }
}
