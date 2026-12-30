//! Sổ của các bot trên đĩa, và thư mục nhà của từng bot.

use super::*;
use crate::paths::{Paths, write_atomic};
use std::io;
use std::path::Path;
use x_agents_lang::t;

/// Nhà của các bot: `~/.x-agents/bots`.
pub fn root(paths: &Paths) -> PathBuf {
    paths.home.join("bots")
}

fn book(paths: &Paths) -> PathBuf {
    paths.home.join("bots.json")
}

/// Sổ hỏng thì giữ lại bản hỏng để cứu, chứ không ghi đè bằng sổ trắng.
pub fn load(paths: &Paths) -> State {
    let file = book(paths);
    let mut state = match std::fs::read(&file) {
        Ok(bytes) => serde_json::from_slice::<State>(&bytes).unwrap_or_else(|e| {
            eprintln!("Could not read {}: {e}", file.display());
            let _ = std::fs::rename(&file, file.with_extension("json.hong"));
            State::default()
        }),
        Err(_) => State::default(),
    };
    state.next = state.next.max(1);
    state.event = state.event.max(1);
    if state.at_once == 0 {
        state.at_once = 4;
    }
    if state.depth == 0 {
        state.depth = 1;
    }
    tell_homes(paths, &state);
    state
}

/// Bot làm việc cho dự án nào thì dùng tài khoản GitHub, GitLab của dự án đó.
fn tell_homes(paths: &Paths, state: &State) {
    let homes = state.bots.iter().filter_map(|b| Some((root(paths).join(&b.folder), b.project.clone()?)));
    crate::forges::set_homes(homes.collect());
}

pub fn save(paths: &Paths, state: &State) -> io::Result<()> {
    tell_homes(paths, state);
    write_atomic(&book(paths), &serde_json::to_vec(state)?)
}

/// Tên thư mục từ tên bot, không trùng với thư mục nào đã có.
pub fn folder_for(root: &Path, name: &str) -> String {
    let flat = crate::fold::fold(name);
    let mut out = String::new();
    for c in flat.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let base = out.trim_matches('-').chars().take(40).collect::<String>();
    let base = if base.is_empty() { "bot".to_owned() } else { base };
    let free = |n: &String| root.join(n).symlink_metadata().is_err();
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(free).unwrap_or(base)
}

/// `soul`: lời dặn sẵn của mẫu. Việc của bot theo lời chủ thì nằm trong cài đặt và luôn được nạp kèm.
pub fn build_home(home: &Path, soul: &str, skills: &[(&str, &str)]) -> Result<(), String> {
    let fail = |e: io::Error| t!("Could not create {}: {e}", home.display());
    std::fs::create_dir_all(home.join("memory/journal")).map_err(fail)?;
    std::fs::create_dir_all(home.join("skills")).map_err(fail)?;
    let file = home.join("SOUL.md");
    if !file.exists() {
        let text = if soul.is_empty() { String::new() } else { format!("{soul}\n") };
        std::fs::write(file, text).map_err(fail)?;
    }
    let memory = home.join("MEMORY.md");
    if !memory.exists() {
        std::fs::write(memory, "").map_err(fail)?;
    }
    for (name, text) in skills {
        let dir = home.join("skills").join(name);
        std::fs::create_dir_all(&dir).map_err(fail)?;
        std::fs::write(dir.join("SKILL.md"), text).map_err(fail)?;
    }
    Ok(())
}

/// Đọc ghi chú để nạp vào cuộc chat.
pub fn notes(home: &Path) -> words::Notes {
    let read = |name: &str| std::fs::read_to_string(home.join(name)).unwrap_or_default();
    let mut skills: Vec<(String, String)> = std::fs::read_dir(home.join("skills"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let text = std::fs::read_to_string(e.path().join("SKILL.md")).ok()?;
            let about = text.lines().find_map(|l| l.strip_prefix("description:")).unwrap_or_default();
            Some((e.file_name().to_string_lossy().into_owned(), about.trim().to_owned()))
        })
        .collect();
    skills.sort();
    words::Notes { soul: read("SOUL.md"), memory: read("MEMORY.md"), skills }
}

/// Mã bí mật nằm riêng, chỉ chủ máy đọc được.
pub fn secret(paths: &Paths, bot: BotId) -> PathBuf {
    paths.home.join("bot-khoa").join(format!("{bot}"))
}

pub fn keep_secret(paths: &Paths, bot: BotId, token: &str) -> io::Result<()> {
    let file = secret(paths, bot);
    if token.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let dir = file.parent().unwrap_or(&file);
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    write_atomic(&file, token.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn read_secret(paths: &Paths, bot: BotId) -> Option<String> {
    std::fs::read_to_string(secret(paths, bot)).ok().filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_book_is_kept_and_names_become_folders() {
        let dir = std::env::temp_dir().join(format!("x-agents-bots-so-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::at(&dir);
        std::fs::write(book(&paths), "{hỏng").unwrap();
        assert_eq!(load(&paths).bots.len(), 0);
        assert!(dir.join("bots.json.hong").exists());
        assert_eq!(folder_for(&dir, "Trực CI & Đêm!"), "truc-ci-dem");
        std::fs::create_dir(dir.join("bot")).unwrap();
        assert_eq!(folder_for(&dir, "🦑"), "bot-2");
        keep_secret(&paths, 3, "bi-mat").unwrap();
        assert_eq!(read_secret(&paths, 3).as_deref(), Some("bi-mat"));
        keep_secret(&paths, 3, "").unwrap();
        assert_eq!(read_secret(&paths, 3), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
