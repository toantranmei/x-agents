//! Tạo, đổi tên, xoá file trong một chỗ làm việc. Không bao giờ đè lên thứ đang có, và xoá thì cất 30 ngày.

use crate::sync::{keep_place, safe_id};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use x_agents_lang::t;

type Result<T> = std::result::Result<T, String>;

/// Chỉ nhận đường dẫn nằm trong chỗ làm việc, và không đụng tới `.git`.
fn inside(place: &Path, path: &str) -> Result<PathBuf> {
    let parts = || Path::new(path).components();
    if parts().next().is_none() || !parts().all(|c| matches!(c, Component::Normal(_))) {
        return Err(t!("This name cannot be used: {path}"));
    }
    if parts().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")) {
        return Err(t!("This belongs to git; editing it here could break the repository.").into());
    }
    Ok(place.join(path))
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn parent(path: &Path) -> Result<()> {
    let parent = path.parent().unwrap_or(path);
    std::fs::create_dir_all(parent).map_err(|e| t!("Could not create {}: {e}", parent.display()))
}

/// Tạo file trống hoặc thư mục. Tên có dấu `/` thì tạo luôn các thư mục ở giữa.
pub fn make(place: &Path, path: &str, dir: bool) -> Result<()> {
    let full = inside(place, path)?;
    if exists(&full) {
        return Err(t!("{path} already exists"));
    }
    parent(&full)?;
    let made = if dir {
        std::fs::create_dir(&full)
    } else {
        std::fs::File::options().write(true).create_new(true).open(&full).map(drop)
    };
    made.map_err(|e| t!("Could not create {path}: {e}"))
}

pub fn rename(place: &Path, from: &str, to: &str) -> Result<()> {
    let (old, new) = (inside(place, from)?, inside(place, to)?);
    if !exists(&old) {
        return Err(t!("{from} is gone"));
    }
    if new != old && new.starts_with(&old) {
        return Err(t!("A folder cannot be moved into itself.").into());
    }
    // Ổ của Mac coi `a` và `A` là một, nên đổi hoa thường thì "đã có" chính là nó.
    if exists(&new) && !same(&old, &new) {
        return Err(t!("{to} already exists"));
    }
    parent(&new)?;
    std::fs::rename(&old, &new).map_err(|e| t!("Could not rename {from}: {e}"))
}

/// Đưa thứ ở ngoài vào thư mục `dir`, không đè lên gì: trùng tên thì thành `tên (1)`.
pub fn bring(place: &Path, dir: &str, from: &[PathBuf], take: bool) -> Result<()> {
    let into = if dir.is_empty() { place.to_owned() } else { inside(place, dir)? };
    for source in from {
        let name = source.file_name().ok_or_else(|| t!("This name cannot be used: {}", source.display()))?;
        if into.starts_with(source) {
            return Err(t!("A folder cannot be moved into itself.").into());
        }
        let (stem, end) = match (source.is_dir(), Path::new(name).extension()) {
            (false, Some(end)) => (
                Path::new(name).file_stem().unwrap_or(name).to_string_lossy().into_owned(),
                format!(".{}", end.to_string_lossy()),
            ),
            _ => (name.to_string_lossy().into_owned(), String::new()),
        };
        let numbered = (1..).map(|n| into.join(format!("{stem} ({n}){end}")));
        let to = std::iter::once(into.join(name)).chain(numbered).find(|p| !exists(p)).unwrap_or_default();
        parent(&to)?;
        let done = if take { relocate(source, &to) } else { crate::git::copy_tree(source, &to) };
        done.map_err(|e| t!("Could not copy {}: {e}", source.display()))?;
    }
    Ok(())
}

fn same(a: &Path, b: &Path) -> bool {
    // Hai tên nối cứng của một file cũng cùng số, nhưng khác hẳn chữ.
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    crate::os::same_file(a, b) && low(a) == low(b)
}

#[derive(Serialize, Deserialize)]
struct Gone {
    place: PathBuf,
    gone: String,
}

/// Dời vào `store`, trả về số để lấy lại bằng `bring_back`.
pub fn trash(place: &Path, path: &str, store: &Path) -> Result<String> {
    let full = inside(place, path)?;
    if !exists(&full) {
        return Err(t!("{path} is gone"));
    }
    let (id, dir) = keep_place(store);
    let fail = |e: std::io::Error| t!("Could not delete {path}: {e}");
    std::fs::create_dir_all(&dir).map_err(fail)?;
    let about = Gone { place: place.to_owned(), gone: path.to_owned() };
    std::fs::write(dir.join("about.json"), serde_json::to_vec(&about).map_err(|e| e.to_string())?)
        .map_err(fail)?;
    let moved = relocate(&full, &dir.join("gone"));
    if moved.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    moved.map_err(fail).map(|()| id)
}

/// Trả lại thứ vừa xoá về chỗ cũ, trả về đường dẫn của nó.
pub fn bring_back(place: &Path, id: &str, store: &Path) -> Result<String> {
    let dir = store.join(id);
    let about = safe_id(id).then(|| std::fs::read(dir.join("about.json")).ok()).flatten();
    let about: Gone = about
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(t!("There is no saved copy left to restore."))?;
    if about.place != place {
        return Err(t!("The saved copy belongs to another place.").into());
    }
    let full = inside(place, &about.gone)?;
    if exists(&full) {
        return Err(t!("A new {} already exists. The old copy is at {}", about.gone, dir.display()));
    }
    parent(&full)?;
    relocate(&dir.join("gone"), &full)
        .map_err(|e| t!("Could not put {} back: {e}. The old copy is at {}", about.gone, dir.display()))?;
    let _ = std::fs::remove_dir_all(dir);
    Ok(about.gone)
}

/// Đổi tên thì tức thì. Khác ổ đĩa thì phải chép sang rồi mới bỏ bản cũ.
fn relocate(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        done => return done,
    }
    crate::git::copy_tree(from, to).inspect_err(|_| drop(std::fs::remove_dir_all(to)))?;
    if from.symlink_metadata()?.is_dir() { std::fs::remove_dir_all(from) } else { std::fs::remove_file(from) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("x-agents-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn brings_things_in_without_overwriting() {
        let (place, out) = (dir("vao"), dir("ngoai"));
        std::fs::create_dir_all(out.join("bộ/con")).unwrap();
        std::fs::write(out.join("bộ/con/a"), "1").unwrap();
        std::fs::write(out.join("ảnh.png"), "2").unwrap();
        let from = [out.join("bộ"), out.join("ảnh.png")];
        bring(&place, "", &from, false).unwrap();
        bring(&place, "", &from, true).unwrap();
        for name in ["bộ/con/a", "bộ (1)/con/a", "ảnh.png", "ảnh (1).png"] {
            assert!(place.join(name).is_file(), "{name}");
        }
        assert!(!out.join("ảnh.png").exists());
        assert!(bring(&place, "bộ", &[place.join("bộ")], false).is_err());
        assert!(bring(&place, "../x", &[], false).is_err());
    }

    #[test]
    fn makes_and_renames_without_overwriting() {
        let place = dir("doi");
        make(&place, "src/mới/a.rs", false).unwrap();
        make(&place, "tài liệu", true).unwrap();
        assert!(place.join("tài liệu").is_dir());
        std::fs::write(place.join("b.rs"), "b").unwrap();
        assert!(make(&place, "b.rs", false).unwrap_err().contains("already exists"));
        assert!(rename(&place, "src/mới/a.rs", "b.rs").unwrap_err().contains("already exists"));
        assert!(rename(&place, "src", "src/con").is_err());
        rename(&place, "b.rs", "lib/B.rs").unwrap();
        assert_eq!(std::fs::read(place.join("lib/B.rs")).unwrap(), b"b");
        rename(&place, "src", "nguồn").unwrap();
        assert!(place.join("nguồn/mới/a.rs").is_file());
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn stays_inside_and_away_from_git() {
        let place = dir("trong");
        for bad in ["", "..", "../x", "/etc/x", "a/../../x", ".git", ".git/config", "con/.GIT/HEAD"] {
            assert!(make(&place, bad, false).is_err(), "{bad}");
            assert!(trash(&place, bad, &place.join("kho")).is_err(), "{bad}");
            assert!(rename(&place, "a", bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn deleted_things_can_come_back() {
        let (place, store) = (dir("xoa"), dir("kho"));
        make(&place, "src/a.rs", false).unwrap();
        std::fs::write(place.join("src/a.rs"), "quý").unwrap();
        let id = trash(&place, "src", &store).unwrap();
        assert!(!place.join("src").exists());
        assert!(bring_back(&store, &id, &store).is_err());
        assert_eq!(bring_back(&place, &id, &store).unwrap(), "src");
        assert_eq!(std::fs::read_to_string(place.join("src/a.rs")).unwrap(), "quý");
        assert!(bring_back(&place, &id, &store).is_err());
        // Đã có thứ mới cùng tên thì không đè lên.
        let id = trash(&place, "src/a.rs", &store).unwrap();
        make(&place, "src/a.rs", false).unwrap();
        assert!(bring_back(&place, &id, &store).unwrap_err().contains("The old copy is at"));
        // Xoá liên kết không đụng tới thứ nó trỏ vào.
        std::fs::write(store.join("ngoài"), "giữ").unwrap();
        crate::os::symlink(&store.join("ngoài"), &place.join("nối")).unwrap();
        trash(&place, "nối", &store).unwrap();
        assert_eq!(std::fs::read_to_string(store.join("ngoài")).unwrap(), "giữ");
        for d in [place, store] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
