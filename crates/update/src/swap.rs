//! Đưa bản mới vào chỗ bản cũ, và trả lại nếu bản mới không chạy nổi.
//!
//! Mọi file mới được dựng xong xuôi ở chỗ khác rồi mới đổi tên vào, nên mất điện giữa chừng cũng không để lại
//! một bản nửa cũ nửa mới. Chương trình đang chạy không bị ảnh hưởng: nó vẫn giữ file cũ cho tới khi thoát.

use crate::{News, Place, Res, SHEET, at, digest, fail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Nằm trong thư mục nhà của x-agents.
const FOLDER: &str = "cap-nhat";
const OLD: &str = "ban-cu";
const TRIAL: &str = "dang-thu.json";
/// Bản đã thử mà không chạy nổi, đừng cài lại.
const BAD: &str = "ban-hong.txt";
/// Mở lần thứ mấy mà vẫn chưa ổn thì trả lại bản cũ.
const TRIES: u32 = 3;

/// Bản vừa cài, chưa chắc đã chạy tốt.
#[derive(Serialize, Deserialize)]
struct Trial {
    root: PathBuf,
    /// Bản cũ được cất ở đâu.
    old: PathBuf,
    from: String,
    to: String,
    /// Từng file đã thay; `true` là trước đó có file cũ. Trống với `x-agents.app` vì đổi cả gói một lần.
    files: Vec<(String, bool)>,
    starts: u32,
}

pub(crate) fn folder(home: &Path) -> Res<PathBuf> {
    let folder = home.join(FOLDER);
    fs::create_dir_all(&folder).map_err(at(&folder))?;
    Ok(folder)
}

pub(crate) fn is_bad(home: &Path, version: &str) -> bool {
    fs::read_to_string(home.join(FOLDER).join(BAD)).is_ok_and(|v| v.trim() == version)
}

/// Mỗi lúc chỉ một chương trình được đụng vào bản cài.
pub(crate) fn alone(home: &Path) -> Res<fs::File> {
    let path = folder(home)?.join("khoa");
    let file =
        fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(at(&path))?;
    file.try_lock().map_err(|_| t!("Another update is already running."))?;
    Ok(file)
}

fn write(path: &Path, bytes: &[u8], run: bool) -> Res<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(at(parent))?;
    }
    let file = fs::File::create(path).map_err(at(path))?;
    std::io::Write::write_all(&mut &file, bytes).map_err(at(path))?;
    file.sync_all().map_err(at(path))?;
    mark_runnable(path, run)
}

#[cfg(unix)]
fn mark_runnable(path: &Path, run: bool) -> Res<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if run { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(at(path))
}

#[cfg(windows)]
fn mark_runnable(_: &Path, _: bool) -> Res<()> {
    Ok(())
}

/// Đổi tên; khác ổ đĩa thì chép rồi xoá.
fn shift(from: &Path, to: &Path) -> Res<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(at(parent))?;
    }
    fs::rename(from, to).or_else(|_| fs::copy(from, to).and_then(|_| fs::remove_file(from))).map_err(at(to))
}

/// Bỏ bản cũ. File nào còn đang chạy thì Windows không cho xoá, lần sau bỏ tiếp.
fn clear(path: &Path) {
    if path.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            clear(&entry.path());
        }
        let _ = fs::remove_dir(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// Chỗ trống để cất bản cũ. Bản cũ hơn nữa mà còn đang chạy thì để yên nó, cất sang chỗ bên cạnh.
fn shelf(folder: &Path) -> PathBuf {
    let mut place = folder.join(OLD);
    for n in 1.. {
        clear(&place);
        if !place.exists() {
            break;
        }
        place = folder.join(format!("{OLD}-{n}"));
    }
    place
}

/// Cài `news` vào `place`. `fresh` cho nội dung của những file khác với bản đang có, theo dấu của chúng.
pub fn install(
    place: &Place,
    home: &Path,
    news: &News,
    sealed: &[u8],
    mut fresh: impl FnMut(&str) -> Res<Vec<u8>>,
) -> Res<()> {
    let _alone = alone(home)?;
    let folder = folder(home)?;
    let old = shelf(&folder);
    let mut trial = Trial {
        root: place.root.clone(),
        old: old.clone(),
        from: place.version().unwrap_or_default(),
        to: news.version.clone(),
        files: Vec::new(),
        starts: 0,
    };
    let pieces = news.pieces()?;
    if place.is_bundle() {
        let name =
            place.root.file_name().ok_or(t!("Unexpected install location"))?.to_string_lossy().into_owned();
        let next = place.root.with_file_name(format!(".{name}.moi"));
        clear(&next);
        for piece in pieces {
            let (now, to) = (place.root.join(&piece.path), next.join(&piece.path));
            // Chép trên cùng ổ APFS là tức thì và không tốn chỗ.
            match fs::read(&now).ok().filter(|b| digest(b) == piece.sha256) {
                Some(bytes) => write(&to, &bytes, piece.run)?,
                None => write(&to, &fresh(&piece.sha256)?, piece.run)?,
            }
        }
        prove(&next, pieces, &folder, &news.version).inspect_err(|_| clear(&next))?;
        exchange(&next, &place.root).inspect_err(|_| clear(&next))?;
        if fs::rename(&next, &old).is_err() {
            // Thư mục nhà ở ổ khác: giữ bản cũ ngay cạnh.
            trial.old = next;
        }
        return save(&folder, &trial);
    }
    let next = folder.join("moi");
    clear(&next);
    let mut changed: Vec<&str> = Vec::new();
    for piece in pieces {
        let now = fs::read(place.root.join(&piece.path)).ok();
        if now.is_none_or(|b| digest(&b) != piece.sha256) {
            write(&next.join(&piece.path), &fresh(&piece.sha256)?, piece.run)?;
            changed.push(&piece.path);
        }
    }
    prove(&next, pieces, &folder, &news.version)?;
    write(&next.join(SHEET), sealed, false)?;
    changed.push(SHEET);
    let done = changed.iter().try_for_each(|path| {
        let now = place.root.join(path);
        let had = now.exists();
        if had {
            shift(&now, &old.join(path))?;
        }
        trial.files.push(((*path).to_owned(), had));
        shift(&next.join(path), &now)
    });
    if let Err(why) = done {
        undo(&trial);
        return Err(why);
    }
    clear(&next);
    save(&folder, &trial)
}

/// Chạy thử từng chương trình mới ngay tại chỗ dựng. File hỏng, thiếu thư viện hay sai dấu ký của hệ điều hành
/// thì lộ ra ở đây, khi bản đang dùng còn nguyên.
fn prove(next: &Path, pieces: &[crate::Piece], folder: &Path, version: &str) -> Res<()> {
    for piece in pieces.iter().filter(|p| p.run) {
        let exe = next.join(&piece.path);
        if !exe.is_file() {
            continue;
        }
        let mut command = std::process::Command::new(&exe);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let done = command.arg("--build").stdin(std::process::Stdio::null()).output();
        let why = match done {
            Ok(out) if out.status.success() => continue,
            Ok(out) => format!("{} {}", out.status, String::from_utf8_lossy(&out.stderr).trim()),
            Err(e) => e.to_string(),
        };
        let _ = fs::write(folder.join(BAD), version);
        return Err(t!(
            "Version {version} does not run on this machine, so it was not installed: \
             {} {why}",
            piece.path
        ));
    }
    Ok(())
}

fn save(folder: &Path, trial: &Trial) -> Res<()> {
    let path = folder.join(TRIAL);
    // Cài lần đầu, hoặc cài đè đúng bản đang có: không có bản nào để quay về, "trả lại" lúc này là xoá mất app.
    if trial.from.is_empty() || trial.from == trial.to {
        let _ = fs::remove_file(&path);
        clear(&trial.old);
        return Ok(());
    }
    write(&path, &serde_json::to_vec(trial).map_err(fail)?, false)
}

fn undo(trial: &Trial) {
    for (path, had) in trial.files.iter().rev() {
        let now = trial.root.join(path);
        // Đang chạy thì không xoá được nhưng vẫn đổi tên được.
        let aside = trial.old.join(format!("{path}.hong"));
        let _ = shift(&now, &aside);
        if *had {
            let _ = shift(&trial.old.join(path), &now);
        }
    }
}

/// Đổi chỗ hai gói trong một bước, không có lúc nào thiếu `x-agents.app`.
#[cfg(target_os = "macos")]
fn exchange(new: &Path, now: &Path) -> Res<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(fail);
    let (from, to) = (c(new)?, c(now)?);
    // SAFETY: hai chuỗi kết thúc bằng 0 và sống qua lời gọi.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(());
    }
    step_by_step(new, now)
}

#[cfg(not(target_os = "macos"))]
fn exchange(new: &Path, now: &Path) -> Res<()> {
    step_by_step(new, now)
}

/// Ổ đĩa không hỗ trợ đổi chỗ một bước.
fn step_by_step(new: &Path, now: &Path) -> Res<()> {
    let aside = now.with_extension("cu");
    clear(&aside);
    fs::rename(now, &aside).map_err(at(now))?;
    if let Err(e) = fs::rename(new, now) {
        let _ = fs::rename(&aside, now);
        return Err(at(now)(e));
    }
    fs::rename(&aside, new).map_err(at(new))
}

#[derive(Debug, PartialEq)]
pub enum Start {
    Normal,
    /// Bản này hỏng, bản cũ đã về chỗ: mở lại bản cũ đi.
    PutBack,
}

fn trial(home: &Path) -> Option<Trial> {
    serde_json::from_slice(&fs::read(home.join(FOLDER).join(TRIAL)).ok()?).ok()
}

/// Gọi ngay khi app vừa mở, trước mọi thứ khác.
pub fn note_start(home: &Path) -> Start {
    let Some(mut now) = trial(home) else { return Start::Normal };
    now.starts += 1;
    if now.starts >= TRIES && put_back(home).is_ok() {
        return Start::PutBack;
    }
    let _ = save(&home.join(FOLDER), &now);
    Start::Normal
}

/// Bản `running` đang chạy ổn: nếu nó là bản vừa cài thì bỏ bản cũ. App cũ gọi trong lúc chờ mở lại thì
/// không tính.
pub fn fine(home: &Path, running: &str) {
    let Some(trial) = trial(home).filter(|t| t.to == running) else { return };
    let _ = fs::remove_file(home.join(FOLDER).join(TRIAL));
    clear(&trial.old);
}

/// Trả lại bản trước, và nhớ đừng cài lại bản này.
pub fn put_back(home: &Path) -> Res<()> {
    let folder = folder(home)?;
    let trial = trial(home).ok_or(t!("There is no old version to go back to."))?;
    if trial.files.is_empty() {
        exchange(&trial.old, &trial.root)?;
    } else {
        undo(&trial);
    }
    fs::write(folder.join(BAD), &trial.to).map_err(fail)?;
    fs::remove_file(folder.join(TRIAL)).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::news::{Asset, Piece, system};
    use std::collections::BTreeMap;

    fn news(version: &str, files: &[(&str, &str)]) -> News {
        let piece = |(path, text): &(&str, &str)| Piece {
            path: (*path).into(),
            sha256: digest(text.as_bytes()),
            size: text.len() as u64,
            run: cfg!(unix) && text.starts_with("#!"),
            whole: Asset { name: String::new(), size: 0 },
            patches: BTreeMap::new(),
        };
        let files = [(system().to_owned(), files.iter().map(piece).collect())].into();
        News { version: version.into(), notes: String::new(), files }
    }

    fn check(name: &str, mark: &str) {
        let dir = std::env::temp_dir().join(format!("x-agents-doi-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (home, place) = (dir.join("nha"), Place { root: dir.join(name) });
        let read = |path: &str| fs::read_to_string(place.root.join(path)).unwrap_or_default();
        let put = |version: &str, text: &str, extra: &str| {
            let files = [(mark, version), ("bin/chinh", text), (extra, "thêm")];
            let mut asked = Vec::new();
            let done = install(&place, &home, &news(version, &files), b"to khai", |sum| {
                asked.push(sum.to_owned());
                let found = files.iter().find(|(_, t)| digest(t.as_bytes()) == sum);
                found.map(|(_, t)| t.as_bytes().to_vec()).ok_or("none".into())
            });
            (done, asked.len())
        };
        fs::create_dir_all(&place.root).unwrap();
        assert_eq!(put("0.1.0", "một", "phu"), (Ok(()), 3));
        // Bản đầu tiên có sập bao nhiêu lần cũng phải còn đó: chẳng có gì để thay.
        assert_eq!([(); 4].map(|()| note_start(&home)), [(); 4].map(|()| Start::Normal));
        assert_eq!((read(mark), read("bin/chinh")), ("0.1.0".into(), "một".into()));
        assert!(put_back(&home).is_err());
        // Chỉ hỏi những file đã đổi.
        assert_eq!(put("0.2.0", "hai", "phu"), (Ok(()), 2));
        assert_eq!((read(mark), read("bin/chinh")), ("0.2.0".into(), "hai".into()));
        // Bản cũ đang chạy nốt thì không nói thay cho bản mới được.
        fine(&home, "0.1.0");
        // Hai lần mở đầu có thể chỉ là xui, lần ba thì trả bản cũ.
        assert_eq!([(); 3].map(|()| note_start(&home)), [Start::Normal, Start::Normal, Start::PutBack]);
        assert_eq!((read(mark), read("bin/chinh")), ("0.1.0".into(), "một".into()));
        assert!(is_bad(&home, "0.2.0") && note_start(&home) == Start::Normal);
        // Thiếu dữ liệu giữa chừng thì bản đang có vẫn nguyên.
        let broken =
            install(&place, &home, &news("0.3.0", &[(mark, "0.3.0"), ("bin/chinh", "ba")]), b"", |_| {
                Err("mất mạng".into())
            });
        assert!(broken.is_err());
        assert_eq!((read(mark), read("bin/chinh")), ("0.1.0".into(), "một".into()));
        if cfg!(unix) {
            assert!(put("0.3.2", "#!/bin/sh\nexit 3\n", "phu").0.unwrap_err().contains("0.3.2"));
            assert!(is_bad(&home, "0.3.2") && read("bin/chinh") == "một");
        }
        assert_eq!(put("0.3.1", "bốn", "khac").0, Ok(()));
        fine(&home, "0.3.1");
        assert!(put_back(&home).is_err());
        assert_eq!((read("bin/chinh"), read("khac")), ("bốn".into(), "thêm".into()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_changes_and_comes_back() {
        check("thu-muc", "ban.txt");
    }

    #[test]
    fn a_bundle_changes_and_comes_back() {
        check("x-agents.app", "Contents/Resources/ban.txt");
    }
}
