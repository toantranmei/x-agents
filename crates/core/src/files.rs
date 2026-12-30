//! Đọc và tìm file trong một chỗ làm việc, cho khung xem trước.

use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use x_agents_lang::t;

/// Một lần đọc không quá mức này; file lớn thì đọc nhiều lần.
pub const CHUNK: u64 = 8 * 1024 * 1024;

/// Đổi mỗi khi nội dung file đổi.
pub fn stamp(path: &Path) -> Result<(u64, u64), String> {
    let meta = path.metadata().map_err(|e| t!("Could not read {}: {}", path.display(), told(&e)))?;
    if meta.is_dir() {
        return Err(t!("{} is a folder", path.display()));
    }
    let time = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    Ok((time.map_or(0, |d| d.as_nanos() as u64) ^ meta.len(), meta.len()))
}

pub fn read(path: &Path, from: u64, most: Option<u64>) -> Result<Vec<u8>, String> {
    let fail = |e: std::io::Error| t!("Could not read {}: {}", path.display(), told(&e));
    let mut file = std::fs::File::open(path).map_err(fail)?;
    file.seek(SeekFrom::Start(from)).map_err(fail)?;
    let mut out = Vec::new();
    file.take(most.unwrap_or(CHUNK).clamp(1, CHUNK)).read_to_end(&mut out).map_err(fail)?;
    Ok(out)
}

/// Báo lỗi khi `path` thật ra nằm ngoài `within`, ví dụ là một liên kết trỏ đi nơi khác.
pub fn must_be_in(path: &Path, within: &Path) -> Result<(), String> {
    let real = |p: &Path| p.canonicalize().map_err(|e| t!("Could not read {}: {}", path.display(), told(&e)));
    match real(path)?.starts_with(real(within)?) {
        true => Ok(()),
        false => Err(t!("{} is outside this project", path.display())),
    }
}

/// File có mọi mẩu chữ của `query` trong đường dẫn; khớp ở tên file thì đứng trước.
pub fn find(place: &Path, query: &str, limit: usize) -> Vec<PathBuf> {
    let words: Vec<String> = query.split_whitespace().map(crate::fold::fold).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let names = names(place, false);
    let mut found: Vec<(bool, usize, &str)> = names
        .iter()
        .filter(|(_, low)| words.iter().all(|w| low.contains(w)))
        .map(|(path, low)| {
            let name = low.rsplit('/').next().unwrap_or(low);
            (!words.iter().all(|w| name.contains(w)), path.len(), path.as_str())
        })
        .collect();
    found.sort_unstable();
    found.into_iter().take(limit).map(|(.., p)| PathBuf::from(p)).collect()
}

/// Như `find`, rồi tìm tiếp trong các thư mục ngoài đi kèm. File ở ngoài thì trả về đường dẫn đầy đủ.
pub fn find_with(place: &Path, folders: &[PathBuf], query: &str, limit: usize) -> Vec<PathBuf> {
    let mut out = find(place, query, limit);
    for folder in folders {
        let room = (limit - out.len()).max(3);
        out.extend(find(folder, query, room).into_iter().map(|p| folder.join(p)));
    }
    out
}

/// Một chữ in trong terminal, đã biết là file nào.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub path: PathBuf,
    pub folder: bool,
    /// Cách đọc nào trong số đã hỏi.
    pub which: usize,
}

/// Cách đọc đầu tiên trỏ tới thứ có thật. Tên không bắt đầu từ gốc thì tính từ `stands`, rồi từng thư mục cha
/// tới `place`: `git pull` ở thư mục con vẫn in đường dẫn tính từ gốc. Vẫn không có thì tìm trong cả `place`,
/// nếu chỉ một file có đuôi đường dẫn như thế.
pub fn spot(stands: &[PathBuf], place: &Path, names: &[String]) -> Option<Spot> {
    let mut bases: Vec<&Path> = Vec::new();
    for stand in stands {
        let up = stand.ancestors().take_while(|a| a.starts_with(place));
        bases.extend(std::iter::once(stand.as_path()).chain(up));
    }
    bases.push(place);
    let mut seen = std::collections::HashSet::new();
    bases.retain(|b| seen.insert(*b));
    let real = |path: PathBuf, which| {
        let folder = path.metadata().ok()?.is_dir();
        Some(Spot { path: tidy(&path), folder, which })
    };
    for (which, name) in names.iter().enumerate() {
        let Some(name) = local(name) else { continue };
        let found = match rooted(&name) {
            Some(path) => real(path, which),
            None => {
                // `git diff` thêm `a/` và `b/` trước tên.
                let bare = name.strip_prefix("a/").or(name.strip_prefix("b/"));
                let all = std::iter::once(name.as_str()).chain(bare);
                all.flat_map(|n| bases.iter().map(move |b| b.join(n))).find_map(|p| real(p, which))
            }
        };
        if found.is_some() {
            return found;
        }
    }
    names.iter().enumerate().find_map(|(which, name)| {
        let name = local(name).filter(|n| rooted(n).is_none())?;
        // `.../ui/a.rs`, `../ui/a.rs`: phần đầu đã bị cắt hoặc tính từ chỗ khác.
        let tail = name.trim_start_matches(['.', '/']);
        if !tail.rsplit('/').next()?.trim_start_matches('.').contains('.') {
            return None;
        }
        let end = format!("/{tail}");
        let all = self::names(place, false);
        let mut same = all.iter().filter(|(path, _)| path == tail || path.ends_with(&end));
        let (only, None) = (same.next()?, same.next()) else { return None };
        real(place.join(&only.0), which)
    })
}

/// Viết lại theo cách của máy này. `None` với đường dẫn mạng: chỉ xem thử thôi cũng gửi tên người dùng đi.
fn local(name: &str) -> Option<String> {
    let name = if cfg!(windows) { name.replace('\\', "/") } else { name.to_owned() };
    (!name.is_empty() && !name.starts_with("//") && !name.starts_with("\\\\")).then_some(name)
}

fn rooted(name: &str) -> Option<PathBuf> {
    if let Some(rest) = name.strip_prefix('~') {
        let home = crate::os::home()?;
        return (rest.is_empty() || rest.starts_with('/')).then(|| home.join(rest.trim_start_matches('/')));
    }
    if cfg!(windows) {
        let bytes = name.as_bytes();
        if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
            return Some(PathBuf::from(name));
        }
        // WSL viết `/mnt/c/…`, Git Bash viết `/c/…`.
        let rest = name.strip_prefix("/mnt/").or(name.strip_prefix('/'))?;
        let (drive, rest) = rest.split_once('/')?;
        let letter = drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic();
        return letter.then(|| PathBuf::from(format!("{}:/{rest}", drive.to_uppercase())));
    }
    name.starts_with('/').then(|| PathBuf::from(name))
}

/// Bỏ `.` và `..` mà không đi theo liên kết, để so được với chỗ làm việc đang mở.
fn tidy(path: &Path) -> PathBuf {
    use std::path::Component::*;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            CurDir => {}
            ParentDir => drop(out.pop()),
            part => out.push(part),
        }
    }
    crate::os::slashed(&out)
}

/// Đường dẫn, và bản bỏ dấu viết thường của nó.
pub(crate) type Names = Arc<Vec<(String, String)>>;

struct Kept {
    place: PathBuf,
    names: Names,
    read: Instant,
    used: Instant,
}

/// Mỗi chữ gõ thêm là một lần tìm, nên giữ lại danh sách vừa đọc. Cũ quá thì vẫn dùng ngay và đọc lại sau lưng;
/// thôi gõ một lúc thì bỏ, kẻo daemon ôm vài MB không ai cần.
///
/// `strict` thì danh sách cũ quá phải đọc lại ngay, không dùng tạm bản cũ.
pub(crate) fn names(place: &Path, strict: bool) -> Names {
    const FRESH: Duration = Duration::from_secs(3);
    const IDLE: Duration = Duration::from_secs(20);
    /// Dự án và vài thư mục ngoài đi kèm nó.
    const MOST: usize = 6;
    static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
    let lock = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let read = |place: &Path| -> Names {
        let all = crate::git::files(place).unwrap_or_else(|_| walk(place));
        Arc::new(
            all.into_iter()
                .map(|p| {
                    let low = crate::fold::fold(&p);
                    (p, low)
                })
                .collect(),
        )
    };
    let now = Instant::now();
    if let Some(kept) =
        lock().iter_mut().find(|k| k.place == place && !(strict && now.duration_since(k.read) > FRESH))
    {
        kept.used = now;
        if now.duration_since(kept.read) > FRESH {
            // Đánh dấu trước để nhiều lần gõ liền nhau chỉ đọc lại một lần.
            kept.read = now;
            let place = place.to_owned();
            std::thread::spawn(move || {
                let names = read(&place);
                let mut kept = lock();
                if let Some(k) = kept.iter_mut().find(|k| k.place == place) {
                    (k.names, k.read) = (names, Instant::now());
                }
            });
        }
        return kept.names.clone();
    }
    let names = read(place);
    let mut kept = lock();
    let watched = !kept.is_empty();
    kept.retain(|k| k.place != place);
    if kept.len() >= MOST {
        kept.remove(0);
    }
    kept.push(Kept { place: place.to_owned(), names: names.clone(), read: now, used: Instant::now() });
    drop(kept);
    // Một luồng canh cho cả danh sách, hết việc thì nghỉ.
    if !watched {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(IDLE);
                let mut kept = lock();
                kept.retain(|k| k.used.elapsed() < IDLE);
                if kept.is_empty() {
                    return;
                }
            }
        });
    }
    names
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// Git bỏ qua.
    #[serde(default)]
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dir {
    /// Tính từ chỗ làm việc.
    pub path: String,
    pub entries: Vec<Entry>,
}

/// Thư mục có quá nhiều thứ thì chỉ hiện chừng này.
const MOST_ENTRIES: usize = 3000;

/// Nội dung các thư mục con `dirs` của `place`; cái nào vừa mất thì bỏ qua. `None` khi vẫn như lần có dấu
/// `unless`, và khi đó không phải gọi git.
pub fn list(place: &Path, dirs: &[String], unless: Option<u64>) -> Result<(Option<Vec<Dir>>, u64), String> {
    use std::hash::{Hash, Hasher};
    let mut out = Vec::new();
    for path in dirs {
        // Không cho đi ra ngoài chỗ làm việc.
        if Path::new(path).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            continue;
        }
        let found = match std::fs::read_dir(place.join(path)) {
            Ok(found) => found,
            Err(e) if path.is_empty() => return Err(t!("Could not open {}: {}", place.display(), told(&e))),
            Err(_) => continue,
        };
        let mut entries: Vec<Entry> = found
            .flatten()
            .filter(|e| e.file_name() != ".git" && e.file_name() != ".DS_Store")
            .take(MOST_ENTRIES)
            .map(|e| Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                // Theo liên kết: liên kết tới thư mục thì mở ra được.
                dir: e.path().is_dir(),
                ignored: false,
            })
            .collect();
        entries.sort_by_cached_key(|e| (!e.dir, natural(&crate::fold::fold(&e.name)), e.name.clone()));
        out.push(Dir { path: path.clone(), entries });
    }
    let mut hash = std::hash::DefaultHasher::new();
    for dir in &out {
        dir.path.hash(&mut hash);
        dir.entries.iter().for_each(|e| (&e.name, e.dir).hash(&mut hash));
    }
    let ignore = std::fs::metadata(place.join(".gitignore")).and_then(|m| m.modified()).ok();
    ignore.hash(&mut hash);
    let stamp = hash.finish();
    if unless == Some(stamp) {
        return Ok((None, stamp));
    }
    let join = |dir: &str, name: &str| if dir.is_empty() { name.into() } else { format!("{dir}/{name}") };
    let names = out.iter().flat_map(|d| d.entries.iter().map(|e| join(&d.path, &e.name))).collect::<Vec<_>>();
    let ignored = crate::git::ignored(place, &names);
    for dir in &mut out {
        for entry in &mut dir.entries {
            entry.ignored = ignored.contains(&join(&dir.path, &entry.name));
        }
    }
    Ok((Some(out), stamp))
}

/// Số trong tên xếp theo giá trị: `9` đứng trước `10`.
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let word = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let (text, tail) = rest.split_at(word);
        let digits = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
        // Dãy số quá dài thì mọi số như nhau, phần tên gốc sẽ phân định.
        let number = if digits == 0 { 0 } else { tail[..digits].parse().unwrap_or(u64::MAX) };
        out.push((text.to_owned(), number));
        rest = &tail[digits..];
    }
    out
}

/// Thư mục không dùng git: tự đi tìm, bỏ thư mục ẩn và thứ do máy sinh ra.
fn walk(root: &Path) -> Vec<String> {
    const SKIP: &[&str] = &["node_modules", "target", "dist", "build", "vendor", "__pycache__"];
    let (mut out, mut open) = (Vec::new(), vec![(root.to_owned(), 0)]);
    while let Some((dir, depth)) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            if kind.is_dir() && depth < 8 {
                open.push((entry.path(), depth + 1));
            } else if kind.is_file()
                && let Ok(path) = entry.path().strip_prefix(root)
            {
                out.push(path.to_string_lossy().into_owned());
            }
        }
        if out.len() > 20_000 {
            break;
        }
    }
    out
}

/// Thư mục con của một nơi bất kỳ, để chọn chỗ đặt dự án trên máy này từ máy khác.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    pub git: bool,
}

/// macOS chặn cả khi quyền của file vẫn cho: chỉ người dùng mở được, nên nói chỗ mở.
fn told(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(1) if cfg!(target_os = "macos") => {
            format!("{e}. {}", t!("macOS does not let X Agents in here, see Settings › Permissions"))
        }
        _ => e.to_string(),
    }
}

/// `at` trống là thư mục nhà. Đường dẫn trống trong kết quả là danh sách ổ đĩa của Windows.
pub fn folders(at: Option<&Path>) -> Result<(PathBuf, Option<PathBuf>, Vec<Folder>), String> {
    let here = match at {
        Some(at) if cfg!(windows) && matches!(at.to_str(), Some("" | "/")) => {
            let drives = (b'A'..=b'Z').map(|l| format!("{}:/", l as char));
            let drives = drives.filter(|d| Path::new(d).is_dir());
            let all = drives.map(|d| Folder { path: d.clone().into(), name: d, git: false }).collect();
            return Ok(("/".into(), None, all));
        }
        Some(at) => at.to_owned(),
        None => crate::os::home().ok_or(t!("The user folder was not found"))?,
    };
    let found =
        std::fs::read_dir(&here).map_err(|e| t!("Could not open {}: {}", here.display(), told(&e)))?;
    let mut all: Vec<Folder> = found
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with(['.', '$']))
        .filter(|e| e.path().is_dir())
        .take(MOST_ENTRIES)
        .map(|e| Folder {
            name: e.file_name().to_string_lossy().into_owned(),
            git: e.path().join(".git").exists(),
            path: crate::os::slashed(&e.path()),
        })
        .collect();
    all.sort_by_cached_key(|f| (crate::fold::fold(&f.name), f.name.clone()));
    let up = here.parent().map(Path::to_owned).filter(|p| !p.as_os_str().is_empty());
    let up = up.or_else(|| cfg!(windows).then(|| "/".into()));
    Ok((crate::os::slashed(&here), up, all))
}

/// Nơi để file gửi từ máy khác sang.
const RECEIVED: &str = "nhan";
const KEEP_RECEIVED: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// Ghi một khúc của file đang gửi sang, trả về đường dẫn của nó. `key` riêng cho mỗi lần gửi, nên hai file trùng tên
/// không đè nhau.
pub fn receive(home: &Path, key: &str, name: &str, from: u64, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::{Seek, Write};
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or_default().chars().take(120).collect();
    let name: String =
        name.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '-' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    let fine = !key.is_empty() && key.len() <= 40 && key.chars().all(|c| c.is_ascii_alphanumeric());
    if !fine || name.is_empty() {
        return Err(t!("This file name cannot be used").into());
    }
    let dir = home.join(RECEIVED).join(key);
    let write = || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        let mut file =
            std::fs::OpenOptions::new().create(true).write(true).truncate(from == 0).open(&path)?;
        // Khúc trước chưa tới thì ghi vào là thành file hỏng.
        if file.seek(std::io::SeekFrom::End(0))? != from {
            return Err(std::io::Error::other(t!("a piece of the incoming file is missing")));
        }
        file.write_all(bytes)?;
        Ok(path)
    };
    write().map(|p| crate::os::slashed(&p)).map_err(|e| t!("Could not receive {name}: {e}"))
}

/// File gửi sang chỉ để agent đọc một lúc, không phải chỗ cất.
pub fn sweep_received(home: &Path) {
    for entry in std::fs::read_dir(home.join(RECEIVED)).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if old.is_some_and(|age| age > KEEP_RECEIVED) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_lead_out_of_the_project() {
        let home = std::env::temp_dir().join(format!("xg-trong-{}", std::process::id()));
        let place = home.join("web");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(home.join("khoa"), "x").unwrap();
        std::fs::write(place.join("a.html"), "x").unwrap();
        std::os::unix::fs::symlink(home.join("khoa"), place.join("b.html")).unwrap();
        assert!(must_be_in(&place.join("a.html"), &place).is_ok());
        assert!(must_be_in(&place.join("b.html"), &place).is_err());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn numbers_sort_by_value() {
        let mut all = ["b", "a10", "a9.txt", "a", "2", "10", "a9", "1.5"].map(str::to_owned);
        all.sort_by_cached_key(|n| natural(n));
        assert_eq!(all, ["1.5", "2", "10", "a", "a9", "a9.txt", "a10", "b"]);
    }

    #[test]
    fn lists_only_what_is_open_and_notices_changes() {
        let dir = std::env::temp_dir().join(format!("x-agents-cay-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src/sau")).unwrap();
        for file in ["b.txt", "A.txt", "src/x.rs", "log"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        std::process::Command::new("git").arg("-C").arg(&dir).args(["init", "-q"]).status().unwrap();
        std::fs::write(dir.join(".gitignore"), "log\n").unwrap();
        let open = ["", "src", "../", "da-mat"].map(String::from);
        let (dirs, stamp) = list(&dir, &open, None).unwrap();
        let dirs = dirs.unwrap();
        let names = |i: usize| dirs[i].entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>();
        assert_eq!((dirs.len(), names(0)), (2, vec!["src", ".gitignore", "A.txt", "b.txt", "log"]));
        assert_eq!(names(1), ["sau", "x.rs"]);
        assert!(dirs[0].entries.iter().all(|e| e.ignored == (e.name == "log")));
        assert_eq!(list(&dir, &open, Some(stamp)).unwrap(), (None, stamp));
        std::fs::write(dir.join("src/y.rs"), "").unwrap();
        assert!(list(&dir, &open, Some(stamp)).unwrap().0.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finds_by_name_first_and_reads_in_parts() {
        let dir = std::env::temp_dir().join(format!("x-agents-file-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("gio-hang/node_modules")).unwrap();
        std::fs::write(dir.join("gio-hang/a.md"), "x").unwrap();
        std::fs::write(dir.join("Gio.md"), "chào").unwrap();
        std::fs::write(dir.join("gio-hang/node_modules/gio.md"), "x").unwrap();
        assert_eq!(find(&dir, "gio md", 9), ["Gio.md", "gio-hang/a.md"].map(PathBuf::from));
        assert!(find(&dir, " ", 9).is_empty());
        assert_eq!(read(&dir.join("Gio.md"), 2, None).unwrap(), "ào".as_bytes());
        let before = stamp(&dir.join("Gio.md")).unwrap();
        std::fs::write(dir.join("Gio.md"), "khác").unwrap();
        assert_ne!(stamp(&dir.join("Gio.md")).unwrap(), before);
        assert!(stamp(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_names_printed_in_a_terminal() {
        let dir = std::env::temp_dir().join(format!("x-agents-spot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for file in ["web/src/trang chủ.tsx", "web/app/[id]/page.tsx", "web/a.rs", "lib/a.rs", "lib/b.rs"] {
            let file = dir.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }
        let dir = crate::os::slashed(&dir);
        let stand = [dir.join("web/src")];
        let find = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|n| n.to_string()).collect();
            let at = spot(&stand, &dir, &names)?;
            Some((
                at.path.strip_prefix(&dir).unwrap().to_str().unwrap().replace('\\', "/"),
                at.folder,
                at.which,
            ))
        };
        let file = |name: &str, which| Some((name.to_owned(), false, which));
        assert_eq!(find(&["trang chủ.tsx"]), file("web/src/trang chủ.tsx", 0));
        // Tính từ gốc của chỗ làm việc dù đang đứng ở thư mục con.
        assert_eq!(find(&["web/app/[id]/page.tsx"]), file("web/app/[id]/page.tsx", 0));
        assert_eq!(find(&["Update(b/lib/b.rs)", "b/lib/b.rs"]), file("lib/b.rs", 1));
        assert_eq!(find(&["../a.rs"]), file("web/a.rs", 0));
        assert_eq!(find(&[".../[id]/page.tsx"]), file("web/app/[id]/page.tsx", 0));
        assert_eq!(find(&["lib"]), Some(("lib".into(), true, 0)));
        assert_eq!(find(&["khong-co.rs"]), None);
        // Hai file cùng tên thì không đoán.
        std::fs::write(dir.join("web/b.rs"), "x").unwrap();
        assert_eq!(find(&["x/b.rs"]), None);
        assert_eq!(find(&["//may/chia-se/a.rs"]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn takes_files_sent_in_pieces() {
        let home = std::env::temp_dir().join(format!("x-agents-nhan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let path = receive(&home, "a1", "../../ảnh 1.png", 0, b"abc").unwrap();
        assert!(path.starts_with(crate::os::slashed(&home)) && path.ends_with("a1/ảnh 1.png"));
        assert_eq!(receive(&home, "a1", "ảnh 1.png", 3, b"def").unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), b"abcdef");
        assert!(receive(&home, "a1", "ảnh 1.png", 9, b"x").is_err());
        assert!(receive(&home, "../a", "x", 0, b"").is_err());
        assert!(receive(&home, "a1", "..", 0, b"").is_err());
        std::fs::create_dir_all(home.join("web/.git")).unwrap();
        let (_, up, all) = folders(Some(&home)).unwrap();
        assert_eq!(
            all.iter().map(|f| (f.name.as_str(), f.git)).collect::<Vec<_>>(),
            [("nhan", false), ("web", true)]
        );
        assert!(up.is_some());
        std::fs::remove_dir_all(home).unwrap();
    }
}
