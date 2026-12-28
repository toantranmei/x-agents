//! Kéo về, đẩy lên, và bỏ thay đổi mà vẫn lấy lại được.
//!
//! Không bao giờ force push. Nhánh tách từ nhánh gốc thì đẩy lên tên của chính nó, không lên nhánh gốc.

use crate::git::{command, git, git_line, is_head, literal, worktrees};
use crate::proto::{Remote, Working};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use x_agents_lang::t;

type Result<T> = std::result::Result<T, String>;

/// Hook trước khi đẩy có thể chạy cả bộ test, nên phải rộng tay.
const LONGEST: Duration = Duration::from_secs(600);
const KEEP_DISCARDED: Duration = Duration::from_secs(30 * 24 * 3600);
/// Dòng lệnh có giới hạn độ dài.
const BATCH: usize = 200;

/// Nhánh trên remote ứng với nhánh đang mở.
struct Target {
    remote: String,
    branch: String,
    /// Đẩy lên thì ghi nhớ luôn nơi theo dõi.
    track: bool,
}

impl Target {
    fn reference(&self) -> String {
        format!("refs/remotes/{}/{}", self.remote, self.branch)
    }

    fn name(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}

fn config(place: &Path, key: &str) -> Option<String> {
    git_line(place, ["config", "--get", key]).ok().filter(|v| !v.is_empty())
}

fn current_branch(place: &Path) -> Option<String> {
    git_line(place, ["symbolic-ref", "--short", "-q", "HEAD"]).ok().filter(|b| !b.is_empty())
}

fn is_trunk(place: &Path, remote: &str, branch: &str) -> bool {
    let head = git_line(place, ["symbolic-ref", "--short", "-q", &format!("refs/remotes/{remote}/HEAD")]);
    matches!(branch, "main" | "master") || head.is_ok_and(|h| h == format!("{remote}/{branch}"))
}

fn target(place: &Path, branch: &str) -> Option<Target> {
    let remotes = git_line(place, ["remote"]).ok()?;
    let remotes: Vec<&str> = remotes.lines().collect();
    let real = |name: &String| remotes.contains(&name.as_str());
    // Kéo từ một nơi, đẩy lên fork của mình ở nơi khác.
    let own = config(place, &format!("branch.{branch}.pushRemote"))
        .or_else(|| config(place, "remote.pushDefault"))
        .filter(real);
    let from = config(place, &format!("branch.{branch}.remote")).filter(real);
    let merge = config(place, &format!("branch.{branch}.merge"))
        .and_then(|m| m.strip_prefix("refs/heads/").map(str::to_owned));
    if own.is_none()
        && let (Some(remote), Some(merge)) = (&from, &merge)
        && (merge == branch || !is_trunk(place, remote, merge))
    {
        return Some(Target { remote: remote.clone(), branch: merge.clone(), track: false });
    }
    let track = own.is_none();
    let remote = own
        .or(from)
        .or_else(|| remotes.contains(&"origin").then(|| "origin".to_owned()))
        .or_else(|| remotes.first().map(|r| (*r).to_owned()))?;
    Some(Target { remote, branch: branch.to_owned(), track })
}

fn git_path(place: &Path, name: &str) -> Option<PathBuf> {
    git_line(place, ["rev-parse", "--git-path", name]).ok().map(|p| place.join(p))
}

pub fn working(place: &Path) -> Option<Working> {
    let has = |name| git_path(place, name).is_some_and(|p| p.exists());
    if has("rebase-merge") || has("rebase-apply") {
        return Some(Working::Rebase);
    }
    has("MERGE_HEAD").then_some(Working::Merge)
}

/// Nhánh đang mở so với remote, theo lần xem mạng gần nhất. Không dùng mạng.
pub fn look(place: &Path) -> Result<Remote> {
    let branch = current_branch(place);
    let mut out = Remote { branch: branch.clone(), working: working(place), ..Remote::default() };
    let fetched = git_path(place, "FETCH_HEAD").and_then(|p| p.metadata().ok()?.modified().ok());
    out.fetched = fetched.and_then(|t| Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs()));
    let Some(target) = branch.and_then(|b| target(place, &b)) else { return Ok(out) };
    out.target = Some(target.name());
    if !is_head(place) {
        return Ok(out);
    }
    let theirs = target.reference();
    out.published = git(place, ["show-ref", "--verify", "--quiet", &theirs]).is_ok();
    if out.published {
        let counts = git_line(place, ["rev-list", "--left-right", "--count", &format!("HEAD...{theirs}")])?;
        let mut counts = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
        (out.ahead, out.behind) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
    } else {
        let mine = git_line(place, ["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
        out.ahead = mine.parse().unwrap_or(0);
    }
    Ok(out)
}

fn need_target(place: &Path) -> Result<(String, Target)> {
    let branch = current_branch(place).ok_or(t!("You are on a detached commit, not on a branch."))?;
    let target = target(place, &branch)
        .ok_or(t!("This project has no remote. Add one with: git remote add origin <address>"))?;
    Ok((branch, target))
}

fn not_while_working(place: &Path) -> Result<()> {
    match working(place) {
        None => Ok(()),
        Some(Working::Merge) => Err(t!("The last merge is not finished. Commit or abort it first.").into()),
        Some(Working::Rebase) => {
            Err(t!("A rebase is in progress. Finish it in a terminal or abort it first.").into())
        }
    }
}

pub fn fetch(place: &Path) -> Result<()> {
    let (_, target) = need_target(place)?;
    network(place, &["fetch", "--prune", "--", &target.remote], &PLAIN).map(drop)
}

pub fn pull(place: &Path) -> Result<String> {
    not_while_working(place)?;
    let (branch, target) = need_target(place)?;
    network(place, &["fetch", "--prune", "--", &target.remote], &PLAIN)?;
    let now = look(place)?;
    let name = target.name();
    if !now.published {
        return Err(t!("{name} is not on the remote yet, so there is nothing to pull."));
    }
    if now.behind == 0 {
        return Ok(t!("Up to date with {name}."));
    }
    let theirs = target.reference();
    let done = t!("Pulled {} commits from {name}.", now.behind);
    if now.ahead == 0 {
        return git(place, ["merge", "--ff-only", &theirs]).map(|_| done).map_err(|e| explain(&e));
    }
    if config(place, "pull.ff").is_some_and(|v| v == "only") {
        return Err(t!("Both sides have new commits and you set pull.ff=only. Please merge {name} \
             in a terminal."));
    }
    // Theo cách bạn đã đặt cho `git pull`; chưa đặt thì trộn, vì nó không viết lại commit nào.
    let rebase = config(place, &format!("branch.{branch}.rebase")).or_else(|| config(place, "pull.rebase"));
    let rebase = rebase.filter(|v| !matches!(v.to_lowercase().as_str(), "false" | "no" | "off" | "0"));
    let result = match rebase.as_deref() {
        Some("merges" | "m") => git(place, ["rebase", "--rebase-merges", &theirs]),
        Some(_) => git(place, ["rebase", &theirs]),
        None => {
            let message = t!("Merge {name} into {branch}");
            git(place, ["merge", "--no-edit", "-m", &message, theirs.trim_start_matches("refs/")])
        }
    };
    match result {
        Ok(_) => Ok(done),
        Err(_) if working(place) == Some(Working::Merge) => {
            Err(t!("Some files conflict; they are marked ! in the list. Fix them and commit, \
             or abort to go back.")
            .into())
        }
        Err(_) if working(place) == Some(Working::Rebase) => {
            Err(t!("Some files conflict. Fix them and run `git rebase --continue` in a \
             terminal, or abort to go back.")
            .into())
        }
        Err(e) => Err(explain(&e)),
    }
}

/// Trả lại câu báo xong; dòng thứ hai, nếu có, là trang tạo pull request mà máy chủ gợi ý.
pub fn push(place: &Path) -> Result<String> {
    not_while_working(place)?;
    let (_, target) = need_target(place)?;
    let refspec = format!("HEAD:refs/heads/{}", target.branch);
    let mut args = vec!["push"];
    if target.track {
        args.push("--set-upstream");
    }
    args.extend(["--", &target.remote, &refspec]);
    let said = network(place, &args, &PLAIN)?;
    let done = t!("Pushed to {}.", target.name());
    Ok(match review_page(&said) {
        Some(url) => format!("{done}\n{url}"),
        None => done,
    })
}

fn review_page(said: &str) -> Option<String> {
    let lines = said.lines().filter_map(|l| l.trim().strip_prefix("remote:"));
    let mut links = lines.flat_map(str::split_whitespace).filter(|w| w.starts_with("https://"));
    links
        .find(|l| ["/pull/new/", "merge_requests/new", "/pull-requests/new"].iter().any(|p| l.contains(p)))
        .map(str::to_owned)
}

/// Đưa mọi thứ về trước lần trộn hay rebase đang dở.
pub fn abort(place: &Path) -> Result<()> {
    match working(place) {
        Some(Working::Merge) => git(place, ["merge", "--abort"]).map(drop),
        Some(Working::Rebase) => git(place, ["rebase", "--abort"]).map(drop),
        None => Err(t!("Nothing is in progress anymore.").into()),
    }
}

/// Cách chạy một lệnh git có dùng mạng.
pub(crate) struct Net<'a> {
    /// Quá lâu thì dừng.
    pub longest: Duration,
    /// Người dùng bảo thôi.
    pub stop: Option<&'a AtomicBool>,
    /// Nhận từng dòng tiến độ.
    pub told: Option<&'a (dyn Fn(&str) + Sync)>,
}

const PLAIN: Net = Net { longest: LONGEST, stop: None, told: None };

/// Chạy lệnh git có dùng mạng. Dừng thì dừng cả những tiến trình nó mở ra.
pub(crate) fn network(place: &Path, args: &[&str], net: &Net) -> Result<String> {
    let mut cmd = command(place);
    cmd.args(args).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| t!("Could not run git: {e}"))?;
    let pipe = child.stderr.take().ok_or(t!("Could not read what git said"))?;
    if let Some(told) = net.told {
        return std::thread::scope(|scope| {
            let reader = scope.spawn(move || listen(pipe, told));
            let status = wait(&mut child, net);
            let said = reader.join().unwrap_or_default();
            if status?.success() { Ok(said) } else { Err(explain(&said)) }
        });
    }
    let reader = std::thread::spawn(move || {
        let (mut pipe, mut said) = (pipe, Vec::new());
        let _ = pipe.read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    });
    let status = wait(&mut child, net)?;
    // Tiến trình nền do git để lại có thể còn giữ ống, nhưng lệnh lỗi thì không để lại gì.
    if status.success() && !args.contains(&"push") {
        return Ok(String::new());
    }
    let said = reader.join().unwrap_or_default();
    if status.success() { Ok(said) } else { Err(explain(&said)) }
}

fn wait(child: &mut std::process::Child, net: &Net) -> Result<std::process::ExitStatus> {
    let start = Instant::now();
    let why = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status);
        }
        if net.stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
            break t!("Stopped.").to_owned();
        }
        if start.elapsed() > net.longest {
            break t!("Git ran for more than {} minutes and was stopped.", net.longest.as_secs() / 60);
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    #[cfg(unix)]
    // SAFETY: nhóm này do chính lệnh vừa mở tạo ra, và `child` chưa được dọn nên số chưa bị dùng lại.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGTERM);
    }
    #[cfg(windows)]
    stop_tree(child.id());
    let _ = child.kill();
    let _ = child.wait();
    Err(why)
}

/// Đọc hết lời của git. Dòng tiến độ kết thúc bằng `\r` để vẽ đè lên nhau; trả về những dòng còn lại.
fn listen(mut pipe: impl Read, told: &dyn Fn(&str)) -> String {
    let (mut said, mut line, mut room) = (String::new(), Vec::new(), [0; 4096]);
    while let Ok(n @ 1..) = pipe.read(&mut room) {
        for &byte in &room[..n] {
            match byte {
                b'\r' | b'\n' => {
                    let text = String::from_utf8_lossy(&line).into_owned();
                    told(&text);
                    if byte == b'\n' && said.len() < 64 * 1024 {
                        said.push_str(&text);
                        said.push('\n');
                    }
                    line.clear();
                }
                _ if line.len() < 8192 => line.push(byte),
                _ => {}
            }
        }
    }
    said + &String::from_utf8_lossy(&line)
}

/// Git trên Windows chạy qua vài lớp vỏ: dừng cả cây, không thì lớp trong vẫn sống.
#[cfg(windows)]
fn stop_tree(pid: u32) {
    let mut kill = std::process::Command::new("taskkill");
    crate::os::quiet(&mut kill);
    let _ = kill.args(["/T", "/F", "/PID", &pid.to_string()]).output();
}

/// Lời của git, viết lại cho những lỗi hay gặp. Địa chỉ remote có thể kèm mật khẩu nên phải che.
fn explain(said: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|w| said.contains(w));
    if has(&["(fetch first)", "(non-fast-forward)", "(stale info)"]) {
        return t!("The remote has commits this machine does not. Pull first, then push again.").into();
    }
    if has(&[
        "could not read Username",
        "could not read Password",
        "Authentication failed",
        "Permission denied (",
        "terminal prompts disabled",
        "Host key verification failed",
    ]) {
        return t!("Git on this machine is not signed in to the remote. Run `git fetch` once in a \
         terminal to sign in, then try again.")
        .into();
    }
    if has(&["Could not resolve host", "Connection timed out", "Network is unreachable"]) {
        return t!("Could not reach the remote. Check the network and try again.").into();
    }
    if has(&["would be overwritten by"]) {
        let files: Vec<_> = said.lines().filter_map(|l| l.strip_prefix('\t')).map(str::trim).collect();
        let more = if files.len() > 5 { ", …" } else { "" };
        let files = files.into_iter().take(5).collect::<Vec<_>>().join(", ");
        return t!("You are editing files that the pull would change: {files}{more}. Commit \
             or discard them, then pull again.");
    }
    if has(&["cannot rebase: You have unstaged changes", "cannot rebase: Your index contains"]) {
        return t!("Cannot rebase with uncommitted files. Commit, then pull again.").into();
    }
    // Lời của hook cũng nằm trong này, nên giữ đoạn cuối thay vì chỉ một dòng.
    let lines: Vec<_> = said.trim().lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(12)..].join("\n");
    if tail.is_empty() { t!("Git reported an error without details.").into() } else { hide_passwords(&tail) }
}

fn hide_passwords(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail.find(|c: char| c == '/' || c.is_whitespace() || c == '\'').unwrap_or(tail.len());
        rest = tail[..end].rfind('@').map_or(tail, |i| &tail[i + 1..]);
    }
    out + rest
}

#[derive(Serialize, Deserialize)]
struct Kept {
    place: PathBuf,
    paths: Vec<String>,
}

pub(crate) fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

/// Một chỗ trống trong kho cất đồ, và số của nó. Dọn luôn những thứ đã quá hạn.
pub(crate) fn keep_place(store: &Path) -> (String, PathBuf) {
    prune(store);
    let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    loop {
        let dir = store.join(stamp.to_string());
        if !dir.exists() {
            return (stamp.to_string(), dir);
        }
        stamp += 1;
    }
}

/// Đưa các file về đúng commit gần nhất; file mới thì bỏ. Bản đang có được cất vào `store` trước,
/// và số trả lại dùng để lấy lại bằng `restore`. `None` là không có gì để cất.
pub fn discard(place: &Path, paths: &[String], store: &Path) -> Result<Option<String>> {
    if paths.is_empty() {
        return Err(t!("No files selected").into());
    }
    // Đường dẫn của git tính từ gốc worktree; đứng ở thư mục con thì sẽ trỏ nhầm file.
    if !worktrees(place)?.iter().any(|w| crate::os::real(place).is_ok_and(|p| p == w.path)) {
        return Err(t!("This is not the root of a worktree").into());
    }
    let clashing = git(place, ["diff", "--name-only", "--diff-filter=U", "-z"])?;
    let clashing: HashSet<_> = clashing.split(|b| *b == 0).map(String::from_utf8_lossy).collect();
    for path in paths {
        if !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(t!("Unexpected path: {path}"));
        }
        if clashing.contains(path.as_str()) {
            return Err(t!("{path} has a conflict. Fix it, or abort this merge."));
        }
        if std::fs::symlink_metadata(place.join(path)).is_ok_and(|m| m.is_dir()) {
            return Err(t!("{path} is a separate git repository inside this one, so it was not touched."));
        }
    }
    let mut committed = HashSet::new();
    if is_head(place) {
        for some in paths.chunks(BATCH) {
            let list = ["ls-tree", "-z", "--name-only", "--full-tree", "HEAD", "--"].map(str::to_owned);
            let found = git(place, list.into_iter().chain(some.iter().cloned()))?;
            let found = found.split(|b| *b == 0).filter(|p| !p.is_empty());
            committed.extend(found.map(|p| String::from_utf8_lossy(p).into_owned()));
        }
    }

    // Cất hết đã rồi mới đụng tới file nào.
    let (id, dir) = keep_place(store);
    let mut kept = Vec::new();
    for path in paths {
        let from = place.join(path);
        if std::fs::symlink_metadata(&from).is_ok() {
            copy(&from, &dir.join("files").join(path))
                .map_err(|e| t!("Could not save a copy of {path}, so nothing was discarded: {e}"))?;
            kept.push(path.clone());
        }
    }
    let id = (!kept.is_empty()).then_some(id);
    if id.is_some() {
        let about =
            serde_json::to_vec(&Kept { place: place.to_owned(), paths: kept }).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("about.json"), about).map_err(|e| e.to_string())?;
    }

    let (old, new): (Vec<_>, Vec<_>) = paths.iter().partition(|p| committed.contains(p.as_str()));
    for some in old.chunks(BATCH) {
        let base = ["restore", "--source=HEAD", "--staged", "--worktree", "--"].map(str::to_owned);
        git(place, base.into_iter().chain(some.iter().map(|p| literal(p))))?;
    }
    for some in new.chunks(BATCH) {
        let base = ["rm", "--cached", "--force", "--quiet", "--ignore-unmatch", "--"].map(str::to_owned);
        git(place, base.into_iter().chain(some.iter().map(|p| literal(p))))?;
    }
    for path in new {
        match std::fs::remove_file(place.join(path)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(t!("Could not discard {path}: {e}"));
            }
            _ => {}
        }
    }
    Ok(id)
}

/// Trả lại những file vừa bỏ. File nào đã đổi tiếp từ lúc đó thì không đè lên.
pub fn restore(place: &Path, id: &str, store: &Path) -> Result<usize> {
    let dir = store.join(id);
    let about = safe_id(id).then(|| std::fs::read(dir.join("about.json")).ok()).flatten();
    let kept: Kept = about
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(t!("There is no saved copy left to restore."))?;
    if kept.place != place {
        return Err(t!("The saved copy belongs to another place.").into());
    }
    for some in kept.paths.chunks(BATCH) {
        let base = ["status", "--porcelain", "-z", "--untracked-files=all", "--"].map(str::to_owned);
        if !git(place, base.into_iter().chain(some.iter().map(|p| literal(p))))?.is_empty() {
            return Err(t!(
                "Some files changed again, so they were not overwritten. The old copy is at {}",
                dir.display()
            ));
        }
    }
    for path in &kept.paths {
        copy(&dir.join("files").join(path), &place.join(path))
            .map_err(|e| t!("Could not put {path} back: {e}. The old copy is at {}", dir.display()))?;
    }
    Ok(kept.paths.len())
}

/// Chép một file, giữ nguyên quyền chạy và liên kết.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Đích có thể đang là liên kết: ghi thẳng vào sẽ sửa nhầm file ở đầu kia.
    match std::fs::remove_file(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    if from.symlink_metadata()?.is_symlink() {
        return crate::os::symlink(&std::fs::read_link(from)?, to);
    }
    std::fs::copy(from, to).map(drop)
}

fn prune(store: &Path) {
    let oldest =
        SystemTime::now().checked_sub(KEEP_DISCARDED).and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let Some(oldest) = oldest else { return };
    for entry in std::fs::read_dir(store).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if safe_id(&name) && name.parse().is_ok_and(|at: u128| at < oldest.as_millis()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{changes, commit, create};
    use crate::proto::ChangeKind;

    struct Rig {
        dir: PathBuf,
        mine: PathBuf,
        other: PathBuf,
    }

    impl Rig {
        /// Một remote và hai bản clone, như hai người cùng làm.
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("x-agents-remote-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let dir = crate::os::real(&dir).unwrap();
            git(&dir, ["init", "-q", "--bare", "-b", "main", "chung.git"]).unwrap();
            let rig = Self { mine: dir.join("mình"), other: dir.join("bạn"), dir };
            for place in [&rig.mine, &rig.other] {
                git(&rig.dir, ["clone", "-q", "chung.git", place.to_str().unwrap()]).unwrap();
                for (k, v) in [("user.name", "t"), ("user.email", "t@t"), ("commit.gpgsign", "false")] {
                    git(place, ["config", k, v]).unwrap();
                }
            }
            git(&rig.mine, ["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
            rig.save(&rig.mine, "a.txt", "một\nhai\nba\n");
            push(&rig.mine).unwrap();
            git(&rig.other, ["pull", "-q", "origin", "main"]).unwrap();
            rig
        }

        fn save(&self, place: &Path, name: &str, text: &str) {
            std::fs::write(place.join(name), text).unwrap();
            commit(place, &[name.to_owned()], &format!("sửa {name}")).unwrap();
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn read(place: &Path, name: &str) -> String {
        std::fs::read_to_string(place.join(name)).unwrap()
    }

    #[test]
    fn pushes_and_pulls_between_two_people() {
        let rig = Rig::new("hai");
        let now = look(&rig.mine).unwrap();
        assert_eq!(
            (now.target.as_deref(), now.published, now.ahead, now.behind),
            (Some("origin/main"), true, 0, 0)
        );

        rig.save(&rig.other, "b.txt", "của bạn\n");
        push(&rig.other).unwrap();
        rig.save(&rig.mine, "c.txt", "của mình\n");
        assert_eq!(look(&rig.mine).unwrap().ahead, 1);
        // Không bao giờ đè lên việc của người khác.
        assert!(push(&rig.mine).unwrap_err().contains("Pull first"));
        assert!(pull(&rig.mine).unwrap().contains("1 commit"));
        assert_eq!(read(&rig.mine, "b.txt"), "của bạn\n");
        push(&rig.mine).unwrap();
        assert!(pull(&rig.other).unwrap().contains("2 commit"));
        assert!(pull(&rig.other).unwrap().contains("Up to date"));
    }

    #[test]
    fn a_branch_cut_from_main_never_lands_on_main() {
        let rig = Rig::new("nhanh");
        // Tạo bằng tay kiểu này thì git ghi nhánh mới theo dõi origin/main.
        git(&rig.mine, ["checkout", "-q", "-b", "viec-moi", "--track", "origin/main"]).unwrap();
        rig.save(&rig.mine, "moi.txt", "x\n");
        let now = look(&rig.mine).unwrap();
        assert_eq!((now.target.as_deref(), now.published, now.ahead), (Some("origin/viec-moi"), false, 1));
        push(&rig.mine).unwrap();
        let log =
            |name: &str| git_line(&rig.dir.join("chung.git"), ["log", "-1", "--format=%s", name]).unwrap();
        assert_eq!((log("viec-moi").as_str(), log("main").as_str()), ("sửa moi.txt", "sửa a.txt"));
        assert!(look(&rig.mine).unwrap().published);
        // Tên trên mạng khác tên ở máy, do bạn tự đặt, thì theo ý bạn.
        git(&rig.mine, ["push", "-q", "-u", "origin", "HEAD:toan/khac"]).unwrap();
        assert_eq!(look(&rig.mine).unwrap().target.as_deref(), Some("origin/toan/khac"));
    }

    #[test]
    fn a_clash_can_be_backed_out_or_committed() {
        let rig = Rig::new("trung");
        rig.save(&rig.other, "a.txt", "MỘT bạn\nhai\nba\n");
        push(&rig.other).unwrap();
        rig.save(&rig.mine, "a.txt", "MỘT mình\nhai\nba\n");
        assert!(pull(&rig.mine).unwrap_err().contains("conflict"));
        assert_eq!(look(&rig.mine).unwrap().working, Some(Working::Merge));
        assert_eq!(changes(&rig.mine).unwrap()[0].kind, ChangeKind::Conflict);
        assert!(
            discard(&rig.mine, &["a.txt".into()], &rig.dir.join("cat")).unwrap_err().contains("conflict")
        );
        assert!(push(&rig.mine).unwrap_err().contains("not finished"));
        abort(&rig.mine).unwrap();
        assert_eq!((read(&rig.mine, "a.txt").as_str(), working(&rig.mine)), ("MỘT mình\nhai\nba\n", None));

        std::fs::write(rig.mine.join("riêng.env"), "BÍ MẬT").unwrap();
        assert!(pull(&rig.mine).is_err());
        let loose = |c: &crate::proto::Change| (c.path.clone(), c.loose);
        let all: Vec<_> = changes(&rig.mine).unwrap().iter().map(loose).collect();
        assert_eq!(all, [("a.txt".into(), false), ("riêng.env".into(), true)]);
        assert!(commit(&rig.mine, &["a.txt".into()], "").unwrap_err().contains("conflict markers"));
        std::fs::write(rig.mine.join("a.txt"), "MỘT cả hai\nhai\nba\n").unwrap();
        commit(&rig.mine, &["a.txt".into()], "").unwrap();
        assert_eq!(working(&rig.mine), None);
        assert_eq!(changes(&rig.mine).unwrap()[0].path, "riêng.env");
        push(&rig.mine).unwrap();
        pull(&rig.other).unwrap();
        assert_eq!(read(&rig.other, "a.txt"), "MỘT cả hai\nhai\nba\n");
    }

    #[test]
    fn pulling_leaves_unsaved_work_alone() {
        let rig = Rig::new("do-dang");
        rig.save(&rig.other, "a.txt", "bạn\n");
        push(&rig.other).unwrap();
        std::fs::write(rig.mine.join("a.txt"), "đang viết\n").unwrap();
        let said = pull(&rig.mine).unwrap_err();
        assert!(said.contains("a.txt") && said.contains("Commit"), "{said}");
        assert_eq!(read(&rig.mine, "a.txt"), "đang viết\n");
    }

    #[test]
    fn follows_the_rebase_setting() {
        let rig = Rig::new("rebase");
        git(&rig.mine, ["config", "pull.rebase", "true"]).unwrap();
        rig.save(&rig.other, "b.txt", "b\n");
        push(&rig.other).unwrap();
        rig.save(&rig.mine, "c.txt", "c\n");
        pull(&rig.mine).unwrap();
        assert_eq!(git_line(&rig.mine, ["rev-list", "--merges", "--count", "HEAD"]).unwrap(), "0");
        assert_eq!(look(&rig.mine).unwrap().ahead, 1);
    }

    #[test]
    fn says_so_when_there_is_nowhere_to_push() {
        let rig = Rig::new("khong");
        git(&rig.mine, ["remote", "remove", "origin"]).unwrap();
        assert_eq!(look(&rig.mine).unwrap().target, None);
        assert!(push(&rig.mine).unwrap_err().contains("remote"));
        git(&rig.other, ["checkout", "-q", "--detach"]).unwrap();
        assert_eq!(look(&rig.other).unwrap().branch, None);
        assert!(push(&rig.other).unwrap_err().contains("detached commit"));
    }

    #[test]
    fn discarded_work_can_come_back() {
        let rig = Rig::new("bo");
        let (place, store) = (&rig.mine, rig.dir.join("cat"));
        rig.save(place, "xoá.txt", "còn\n");
        std::fs::create_dir(place.join("sâu")).unwrap();
        std::fs::write(place.join("a.txt"), "đã sửa\n").unwrap();
        std::fs::write(place.join("sâu/mới [1].txt"), "mới\n").unwrap();
        std::fs::write(place.join("sâu/mới 1.txt"), "đừng đụng\n").unwrap();
        std::fs::write(place.join("đã-add.txt"), "add\n").unwrap();
        git(place, ["add", "đã-add.txt"]).unwrap();
        std::fs::remove_file(place.join("xoá.txt")).unwrap();
        let paths = ["a.txt", "sâu/mới [1].txt", "đã-add.txt", "xoá.txt"].map(str::to_owned);
        let id = discard(place, &paths, &store).unwrap().unwrap();
        // Chỉ đúng những file được chọn; `[1]` không bị hiểu là mẫu.
        let left: Vec<_> = changes(place).unwrap().into_iter().map(|c| c.path).collect();
        assert_eq!(left, ["sâu/mới 1.txt"]);
        assert_eq!(
            (read(place, "a.txt").as_str(), read(place, "xoá.txt").as_str()),
            ("một\nhai\nba\n", "còn\n")
        );

        assert_eq!(restore(place, &id, &store).unwrap(), 3);
        assert_eq!(
            (read(place, "a.txt").as_str(), read(place, "sâu/mới [1].txt").as_str()),
            ("đã sửa\n", "mới\n")
        );
        // Lần nữa thì đã có thay đổi, không được đè.
        assert!(restore(place, &id, &store).unwrap_err().contains("not overwritten"));
        assert!(restore(&rig.other, &id, &store).is_err());
        assert!(restore(place, "../x", &store).is_err());
    }

    #[test]
    fn discard_never_reaches_outside_or_into_another_repo() {
        let rig = Rig::new("ngoai");
        let store = rig.dir.join("cat");
        std::fs::write(rig.dir.join("ngoài"), "x").unwrap();
        for path in ["../ngoài", "/etc/hosts", ""] {
            assert!(discard(&rig.mine, &[path.to_owned()], &store).is_err(), "{path}");
        }
        let inner = create(&rig.mine, &rig.mine.join("wt"), "trong", None).unwrap();
        std::fs::write(inner.path.join("a.txt"), "việc dở").unwrap();
        assert!(discard(&rig.mine, &["wt/trong".into(), "wt/trong/".into()], &store).is_err());
        assert_eq!(read(&inner.path, "a.txt"), "việc dở");
        // Liên kết thì bỏ chính nó, không bỏ file ở đầu kia.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(rig.dir.join("ngoài"), rig.mine.join("nối")).unwrap();
            let id = discard(&rig.mine, &["nối".into()], &store).unwrap().unwrap();
            assert!(rig.dir.join("ngoài").exists() && rig.mine.join("nối").symlink_metadata().is_err());
            restore(&rig.mine, &id, &store).unwrap();
            assert!(rig.mine.join("nối").symlink_metadata().unwrap().is_symlink());
        }
    }

    #[test]
    fn reads_what_the_server_says() {
        let said = "remote: \nremote: Create a pull request for 'x' on GitHub by visiting:\n\
                    remote:      https://github.com/a/b/pull/new/x\nremote: \n";
        assert_eq!(review_page(said).as_deref(), Some("https://github.com/a/b/pull/new/x"));
        assert_eq!(
            hide_passwords("lỗi 'https://toan:bi-mat@h.com/a@b' và git@h.com:x và http://h.com/y"),
            "lỗi 'https://h.com/a@b' và git@h.com:x và http://h.com/y"
        );
        assert!(
            explain("git@github.com: Permission denied (publickey).\nfatal: x").contains("not signed in")
        );
    }
}
