//! Bắt đầu một dự án: tải từ git, tạo mới, hoặc cho git theo dõi một thư mục đã có. Và xem máy có những agent nào.

use crate::agents::{Commands, KINDS, Kind};
use crate::git::git;
use crate::os;
use crate::sync::{Net, network};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use x_agents_lang::t;

type Result<T> = std::result::Result<T, String>;

/// Kho lớn qua mạng yếu có thể mất rất lâu; người dùng dừng được bất cứ lúc nào.
const LONGEST: Duration = Duration::from_secs(4 * 3600);

/// Địa chỉ người dùng gõ. `chu/kho` là viết tắt của GitHub.
fn address(typed: &str) -> Result<String> {
    let typed = typed.trim().trim_end_matches('/');
    let typed = typed.strip_prefix("git clone ").map_or(typed, str::trim);
    if typed.is_empty() {
        return Err(t!("Paste a repository address first.").into());
    }
    // Bắt đầu bằng `-` thì git tưởng là tuỳ chọn; `ext::` thì git chạy hẳn một lệnh.
    if typed.starts_with('-') || typed.contains("::") || typed.contains(char::is_whitespace) {
        return Err(t!("The repository address is not valid.").into());
    }
    let mut parts = typed.split('/');
    let word = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && p.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c))
        })
    };
    let short = word(parts.next()) && word(parts.next()) && parts.next().is_none();
    if short { Ok(format!("https://github.com/{typed}.git")) } else { Ok(typed.to_owned()) }
}

/// Tên thư mục mà `git clone` sẽ đặt.
pub fn name_of(typed: &str) -> Option<String> {
    let url = address(typed).ok()?;
    let last = url.rsplit(['/', ':', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    is_name(name).then(|| name.to_owned())
}

/// Trông như địa chỉ một kho, chứ không phải một trang web bất kỳ.
pub fn is_repo(typed: &str) -> bool {
    let Some(path) = typed.trim().strip_prefix("https://") else { return name_of(typed).is_some() };
    let mut parts = path.trim_end_matches('/').split('/');
    let host = parts.next().unwrap_or_default();
    let known = ["github.com", "gitlab.com", "bitbucket.org", "codeberg.org"].contains(&host);
    path.ends_with(".git") || (known && parts.count() == 2 && name_of(typed).is_some())
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-', ' '])
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.contains(char::is_control)
}

/// Chỗ trống để đặt dự án mới vào.
fn room(into: &Path, name: &str) -> Result<PathBuf> {
    if !is_name(name) {
        return Err(t!("A folder cannot be named \"{name}\"."));
    }
    std::fs::create_dir_all(into).map_err(|e| t!("Could not create {}: {e}", into.display()))?;
    let target = into.join(name);
    if target.symlink_metadata().is_ok() {
        return Err(t!("{} already exists. Choose another name, or open that folder.", target.display()));
    }
    Ok(target)
}

/// Tải kho về `into`. `tell` nhận tiến độ. Hỏng hay bị dừng thì không để lại gì.
pub fn clone(into: &Path, typed: &str, stop: &AtomicBool, tell: &(dyn Fn(String) + Sync)) -> Result<PathBuf> {
    let url = address(typed)?;
    let name = name_of(typed).ok_or(t!("Could not guess a folder name from this address."))?;
    let target = room(into, &name)?;
    let to = target.display().to_string();
    let told = |line: &str| {
        if let Some(text) = progress(line) {
            tell(text);
        }
    };
    let net = Net { longest: LONGEST, stop: Some(stop), told: Some(&told) };
    match network(into, &["clone", "--progress", "--", &url, &to], &net) {
        Ok(_) => Ok(target),
        Err(why) => {
            // Git tự dọn khi lỗi, nhưng bị giết ngang thì không kịp. Thư mục này vừa do chính lệnh trên tạo ra.
            let _ = std::fs::remove_dir_all(&target);
            Err(explain(why))
        }
    }
}

/// Những lỗi hay gặp lúc tải kho, nói theo hoàn cảnh này.
fn explain(why: String) -> String {
    let has = |words: &[&str]| words.iter().any(|w| why.contains(w));
    if has(&[t!("not signed in")]) {
        // GitHub trả lời y như nhau cho kho không có và kho riêng tư.
        return t!("Could not access this repository. Check the address; if it is private, run \
         `git clone` with it once in a terminal to sign in, then try again.")
        .into();
    }
    if has(&["does not exist", "not found", "does not appear to be a git repository"]) {
        return t!("There is no repository at this address.").into();
    }
    why
}

/// "Receiving objects:  45% (1/2), 3.2 MiB | 1.1 MiB/s" → "Downloading 45% · 1.1 MiB/s".
fn progress(line: &str) -> Option<String> {
    let (what, rest) = line.trim().split_once(':')?;
    let what = match what.trim_start_matches("remote: ") {
        "Receiving objects" => t!("Downloading"),
        "Resolving deltas" => t!("Joining"),
        "Updating files" => t!("Checking out"),
        _ => return None,
    };
    let percent = rest.trim().split_once('%')?.0;
    let speed = rest.split_once('|').map(|(_, s)| s.split(',').next().unwrap_or(s).trim());
    Some(match speed {
        Some(speed) if !speed.is_empty() => format!("{what} {percent}% · {speed}"),
        _ => format!("{what} {percent}%"),
    })
}

/// Thư mục mới. Có git thì commit luôn một file README, vì chưa có commit nào thì chưa tạo được worktree.
pub fn create(into: &Path, name: &str, with_git: bool) -> Result<PathBuf> {
    let name = name.trim();
    let target = room(into, name)?;
    std::fs::create_dir(&target).map_err(|e| t!("Could not create {}: {e}", target.display()))?;
    if with_git {
        start_git(&target)?;
        std::fs::write(target.join("README.md"), format!("# {name}\n")).map_err(|e| e.to_string())?;
        git(&target, ["add", "README.md"])?;
        // Máy chưa khai tên với git thì commit không được. Dự án vẫn dùng bình thường, nên không coi là hỏng.
        let _ = git(&target, ["commit", "-q", "-m", t!("Setting up")]);
    }
    Ok(target)
}

/// Cho git theo dõi thư mục. Không commit gì: file nào vào git là việc của người dùng.
pub fn start_git(place: &Path) -> Result<()> {
    let named = git(place, ["config", "--get", "init.defaultBranch"]).is_ok();
    let args: &[&str] = if named { &["init", "-q"] } else { &["init", "-q", "-b", "main"] };
    git(place, args).map(drop)
}

/// Agent gọi được trên máy này, và có git không. Lệnh người dùng tự đặt (alias, hàm trong shell) thì không dò ra,
/// nên chỉ nói về lệnh gốc.
pub fn found(path: &str) -> (Vec<Kind>, bool) {
    let has = |name: &str| os::find_program(name, path).is_some();
    let agents = KINDS.into_iter().filter(|k| has(Commands::default().get(*k))).collect();
    (agents, has("git"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    fn room_for(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("x-agents-begin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_addresses_people_paste() {
        let name = |t: &str| name_of(t).unwrap_or_default();
        assert_eq!(address("stablyai/orca").unwrap(), "https://github.com/stablyai/orca.git");
        assert_eq!(address("git clone https://a.b/c/d.git").unwrap(), "https://a.b/c/d.git");
        assert_eq!(name("https://github.com/stablyai/orca/"), "orca");
        assert_eq!(name("git@github.com:toan/web.git"), "web");
        assert_eq!(name("/tmp/kho.git"), "kho");
        for bad in
            ["", " ", "--upload-pack=touch /tmp/x", "-x", "ext::sh -c id", "a b", "https://a.b/..", ".."]
        {
            assert!(name_of(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn tells_a_repo_from_a_page() {
        assert!(is_repo("https://github.com/stablyai/orca") && is_repo("git@github.com:toan/web.git"));
        assert!(
            !is_repo("https://github.com/stablyai/orca/issues/3") && !is_repo("https://vnexpress.net/a/b")
        );
    }

    #[test]
    fn progress_is_short() {
        let line = "Receiving objects:  45% (45/100), 3.20 MiB | 1.10 MiB/s, done.";
        assert_eq!(progress(line).unwrap(), "Downloading 45% · 1.10 MiB/s");
        assert_eq!(progress("Resolving deltas: 100% (3/3), done.").unwrap(), "Joining 100%");
        assert!(progress("Cloning into 'x'...").is_none());
    }

    #[test]
    fn makes_and_copies_projects() {
        let dir = room_for("tao");
        let made = create(&dir.join("moi"), "web", true).unwrap();
        assert!(made.join(".git").is_dir() && made.join("README.md").is_file());
        assert!(create(&dir.join("moi"), "web", true).unwrap_err().contains("already exists"));
        assert!(create(&dir, "../ra-ngoai", false).is_err());
        let _ = git(&made, ["-c", "user.name=a", "-c", "user.email=a@a", "commit", "-qm", "a"]);

        let said = Mutex::new(Vec::new());
        let on = AtomicBool::new(false);
        let from = made.display().to_string();
        let tell = |t| said.lock().unwrap().push(t);
        let copy = clone(&dir.join("ban-sao"), &from, &on, &tell).unwrap();
        assert!(copy.ends_with("ban-sao/web") && copy.join("README.md").is_file());

        // Địa chỉ sai: nói rõ, và không để lại thư mục rỗng.
        let gone = dir.join("khong-co").display().to_string();
        assert!(
            clone(&dir, &gone, &on, &tell).unwrap_err().contains("There is no repository")
                && !dir.join("khong-co").exists()
        );
        on.store(true, Ordering::Relaxed);
        let why = clone(&dir.join("dung"), &from, &on, &tell).unwrap_err();
        assert!(why.contains("Stopped") && !dir.join("dung/web").exists(), "{why}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn starts_git_without_touching_files() {
        let dir = room_for("git");
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        start_git(&dir).unwrap();
        let said = String::from_utf8(git(&dir, ["status", "--porcelain"]).unwrap()).unwrap();
        assert_eq!(said, "?? a.txt\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
