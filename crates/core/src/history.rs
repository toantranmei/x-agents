//! Lịch sử commit, và đổi nhánh của một worktree.

use crate::git::{EMPTY_TREE, command, git, git_line, is_head};
use crate::proto::{Change, ChangeKind};
use serde::{Deserialize, Serialize};
use std::path::Path;
use x_agents_lang::t;

type Result<T> = std::result::Result<T, String>;

/// Một dòng trong danh sách.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub hash: String,
    pub subject: String,
    pub author: String,
    /// Giây Unix lúc commit được viết.
    pub at: u64,
    /// Ngày giờ đó theo đồng hồ của máy: `24/12/2026 22:57`.
    pub day: String,
    /// Nhánh và nhãn đang trỏ vào đây; nhánh đang mở đứng đầu.
    pub refs: Vec<String>,
    /// Có nhiều hơn một cha, tức là một lần trộn.
    pub merge: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub author: String,
    pub email: String,
    /// Trọn lời mô tả.
    pub message: String,
    /// So với cha đầu tiên.
    pub changes: Vec<Change>,
}

pub const PAGE: usize = 200;

/// Mới nhất trước, bỏ qua `skip` cái đầu. Có `path` thì chỉ những lần đụng tới nó.
pub fn log(place: &Path, path: Option<&str>, skip: usize) -> Result<Vec<Entry>> {
    if !is_head(place) {
        return Ok(Vec::new());
    }
    let (skip, count) = (format!("--skip={skip}"), format!("--max-count={PAGE}"));
    let mut args = vec!["--literal-pathspecs", "log", "-z", &skip, &count];
    args.extend(["--decorate=short", "--date=format-local:%d/%m/%Y %H:%M"]);
    args.extend(["--format=%H%x1f%P%x1f%an%x1f%at%x1f%ad%x1f%D%x1f%s"]);
    if let Some(path) = path {
        // Đi qua cả những lần đổi tên; git chỉ làm được vậy với một file.
        if !place.join(path).is_dir() {
            args.push("--follow");
        }
        args.extend(["--", path]);
    }
    let out = git(place, args)?;
    Ok(out.split(|b| *b == 0).filter_map(|line| entry(&String::from_utf8_lossy(line))).collect())
}

fn entry(line: &str) -> Option<Entry> {
    // Với `--follow`, git chèn dòng trống trước vài mục.
    let mut parts = line.trim_start_matches('\n').splitn(7, '\x1f');
    let mut next = || parts.next();
    let (hash, parents, author, at) = (next()?, next()?, next()?, next()?);
    let (day, refs, subject) = (next()?, next()?, next()?);
    let refs = refs.split(", ").filter(|r| !r.is_empty() && *r != "HEAD" && !r.ends_with("/HEAD"));
    Some(Entry {
        hash: hash.into(),
        subject: subject.into(),
        author: author.into(),
        at: at.parse().unwrap_or(0),
        day: day.into(),
        refs: refs.map(|r| r.trim_start_matches("HEAD -> ").trim_start_matches("tag: ").into()).collect(),
        merge: parents.contains(' '),
    })
}

fn known(hash: &str) -> Result<&str> {
    let good = (7..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit());
    good.then_some(hash).ok_or_else(|| t!("Unexpected commit hash: {hash}"))
}

/// Cha đầu tiên, hoặc cây trống với commit đầu của kho.
fn before(place: &Path, hash: &str) -> String {
    let parent = format!("{hash}^1");
    git_line(place, ["rev-parse", "--verify", "--quiet", &parent]).unwrap_or_else(|_| EMPTY_TREE.into())
}

pub fn detail(place: &Path, hash: &str) -> Result<Detail> {
    let hash = known(hash)?;
    let about = git(place, ["show", "--no-patch", "--format=%an%x1f%ae%x1f%B", hash])?;
    let about = String::from_utf8_lossy(&about).into_owned();
    let mut parts = about.splitn(3, '\x1f');
    let mut next = || parts.next().unwrap_or_default().trim_end().to_owned();
    let (author, email, message) = (next(), next(), next());
    let base = before(place, hash);
    let both = |how: &str| git(place, ["diff", how, "-z", "-M", "--no-ext-diff", &base, hash]);
    let (names, counts) = (both("--name-status")?, both("--numstat")?);
    let mut changes = Vec::new();
    let mut parts = names.split(|b| *b == 0).filter(|p| !p.is_empty());
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    while let (Some(mark), Some(path)) = (parts.next(), parts.next()) {
        let (kind, mut path, mut old) = match mark[0] {
            b'A' => (ChangeKind::Added, text(path), None),
            b'D' => (ChangeKind::Deleted, text(path), None),
            b'R' | b'C' => (ChangeKind::Renamed, text(path), None),
            _ => (ChangeKind::Modified, text(path), None),
        };
        if kind == ChangeKind::Renamed {
            let Some(new) = parts.next() else { break };
            (old, path) = (Some(path), text(new));
        }
        changes.push(Change { path, old, kind, added: 0, removed: 0, loose: false });
    }
    // Hai lệnh liệt kê cùng một thứ tự.
    let mut parts = counts.split(|b| *b == 0).filter(|p| !p.is_empty());
    for change in &mut changes {
        let Some(line) = parts.next() else { break };
        let line = text(line);
        let mut numbers = line.splitn(3, '\t');
        let mut number = || numbers.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        (change.added, change.removed) = (number(), number());
        // Đổi tên thì tên cũ và tên mới nằm ở hai mục sau.
        if line.ends_with('\t') {
            parts.nth(1);
        }
    }
    Ok(Detail { author, email, message, changes })
}

const MOST_DIFF: usize = 4 * 1024 * 1024;
const MOST_FILE: usize = 2 * 1024 * 1024;

/// Diff của một file trong commit, và nội dung file sau commit đó để tô màu cho đúng.
pub fn diff(place: &Path, hash: &str, path: &str, old: Option<&str>) -> Result<(String, Option<String>)> {
    let hash = known(hash)?;
    let base = before(place, hash);
    let args = ["--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "-M", &base, hash, "--", path];
    let out = git(place, args.into_iter().chain(old))?;
    let mut text = String::from_utf8_lossy(&out[..out.len().min(MOST_DIFF)]).into_owned();
    if out.len() > MOST_DIFF {
        text += t!("\n(truncated)");
    }
    // Đứng ở thư mục con thì đường dẫn trong commit vẫn tính từ gốc kho.
    let after = git(place, ["cat-file", "blob", &format!("{hash}:{path}")]).ok();
    let after = after.filter(|b| b.len() <= MOST_FILE).and_then(|b| String::from_utf8(b).ok());
    Ok((text, after))
}

/// Nhánh chỉ có trên mạng, viết cả tên remote: `origin/sua-loi`.
pub fn far_branches(repo: &Path, near: &[String]) -> Result<Vec<String>> {
    let format = "--format=%(refname:short)%09%(symref)";
    let out = git(repo, ["for-each-ref", "--sort=-committerdate", format, "refs/remotes"])?;
    let near: std::collections::HashSet<&str> = near.iter().map(String::as_str).collect();
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        // `origin/HEAD` chỉ là tên khác của một nhánh.
        .filter(|(name, other)| {
            other.is_empty() && name.split_once('/').is_some_and(|(_, short)| !near.contains(short))
        })
        .map(|(name, _)| name.to_owned())
        .collect())
}

/// Đưa worktree này sang nhánh khác. Nhánh chỉ có trên mạng thì tạo bản ở máy và nối với nó.
/// Git tự từ chối khi việc đang làm dở sẽ bị đè, nên không mất gì.
pub fn switch(place: &Path, branch: &str, create: bool) -> Result<()> {
    let branch = branch.trim();
    git(place, ["check-ref-format", "--branch", branch])
        .map_err(|_| t!("Invalid branch name: \"{branch}\""))?;
    let has = |kind: &str| {
        let full = format!("refs/{kind}/{branch}");
        git(place, ["show-ref", "--verify", "--quiet", &full]).is_ok()
    };
    let how: &[&str] = match (has("heads"), create) {
        (true, true) => return Err(t!("The branch \"{branch}\" already exists")),
        (true, false) => &["switch", "--no-guess"],
        (false, true) => &["switch", "--no-track", "--create"],
        (false, false) if has("remotes") => &["switch", "--track"],
        (false, false) => return Err(t!("The branch \"{branch}\" is gone")),
    };
    let out = command(place).args(how).arg(branch).output().map_err(|e| t!("Could not run git: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(why(&String::from_utf8_lossy(&out.stderr), branch))
}

/// Lý do git không đổi nhánh, nói bằng tiếng người.
fn why(error: &str, branch: &str) -> String {
    if error.contains("would be overwritten") || error.contains("would be removed") {
        let files: Vec<&str> = error.lines().filter_map(|l| l.strip_prefix('\t')).collect();
        let more = if files.len() > 5 { t!(" and {} more files", files.len() - 5) } else { String::new() };
        let some = files[..files.len().min(5)].join(", ");
        return t!("Switching to {branch} would overwrite your uncommitted work: \
             {some}{more}. Commit or discard it first.");
    }
    for mark in ["already used by worktree at '", "already checked out at '"] {
        if let Some((_, at)) = error.split_once(mark) {
            let at = at.split('\'').next().unwrap_or_default();
            return t!("The branch {branch} is open in {at}. A branch can only be open in one place.");
        }
    }
    if error.contains("while merging") || error.contains("while rebasing") {
        return t!("A merge or rebase is in progress. Finish or abort it first.").into();
    }
    error.trim().trim_start_matches("fatal: ").trim_start_matches("error: ").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("x-agents-ls-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let repo = Self(crate::os::real(&dir).unwrap());
            repo.run(&["init", "-q", "-b", "main"]);
            repo
        }

        fn run(&self, args: &[&str]) {
            let who = ["-c", "user.name=Toàn", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
            git(&self.0, who.iter().chain(args)).unwrap();
        }

        fn commit(&self, file: &str, text: &str, message: &str) {
            std::fs::write(self.0.join(file), text).unwrap();
            self.run(&["add", "-A"]);
            self.run(&["commit", "-qm", message]);
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_commits_and_their_files() {
        let r = Repo::new("doc");
        assert_eq!(log(&r.0, None, 0).unwrap(), []);
        r.commit("a.txt", "một\nhai\nba\nbốn\nnăm\n", "đầu tiên\n\nthân bài");
        std::fs::rename(r.0.join("a.txt"), r.0.join("á [1].txt")).unwrap();
        r.commit("b.txt", "b\n", "đổi tên");
        r.run(&["tag", "v1"]);
        let all = log(&r.0, None, 0).unwrap();
        assert_eq!(all.iter().map(|e| e.subject.as_str()).collect::<Vec<_>>(), ["đổi tên", "đầu tiên"]);
        assert_eq!(all[0].refs, ["main", "v1"]);
        assert_eq!((all[0].author.as_str(), all[0].merge), ("Toàn", false));
        assert_eq!(log(&r.0, None, 1).unwrap().len(), 1);
        // Theo được file qua lần đổi tên, kể cả tên có dấu đặc biệt.
        assert_eq!(log(&r.0, Some("á [1].txt"), 0).unwrap().len(), 2);
        assert_eq!(log(&r.0, Some("b.txt"), 0).unwrap().len(), 1);

        let top = detail(&r.0, &all[0].hash).unwrap();
        let seen: Vec<_> = top.changes.iter().map(|c| (c.path.as_str(), c.kind, c.added)).collect();
        assert_eq!(seen, [("b.txt", ChangeKind::Added, 1), ("á [1].txt", ChangeKind::Renamed, 0)]);
        assert_eq!(top.changes[1].old.as_deref(), Some("a.txt"));
        let first = detail(&r.0, &all[1].hash).unwrap();
        assert_eq!((first.message.as_str(), first.changes[0].added), ("đầu tiên\n\nthân bài", 5));
        let (text, after) = diff(&r.0, &all[1].hash, "a.txt", None).unwrap();
        assert!(text.contains("+năm") && after.unwrap().starts_with("một"));
        assert!(detail(&r.0, "--output=/tmp/x").is_err());
    }

    #[test]
    fn a_merge_shows_what_it_brought_in() {
        let r = Repo::new("tron");
        r.commit("a", "a", "a");
        r.run(&["switch", "-qc", "phu"]);
        r.commit("b", "b", "b");
        r.run(&["switch", "-q", "main"]);
        r.commit("c", "c", "c");
        r.run(&["merge", "-q", "--no-ff", "-m", "trộn", "phu"]);
        let top = log(&r.0, None, 0).unwrap().remove(0);
        assert!(top.merge);
        let files = detail(&r.0, &top.hash).unwrap().changes;
        assert_eq!(files.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn switches_without_losing_work() {
        let r = Repo::new("nhanh");
        r.commit("a", "a", "a");
        switch(&r.0, "sửa/lỗi", true).unwrap();
        r.commit("a", "khác", "b");
        switch(&r.0, "main", false).unwrap();
        assert!(switch(&r.0, "main", true).unwrap_err().contains("already exists"));
        assert!(switch(&r.0, "không-có", false).is_err());
        assert!(switch(&r.0, "-f", false).is_err());
        std::fs::write(r.0.join("a"), "working").unwrap();
        let error = switch(&r.0, "sửa/lỗi", false).unwrap_err();
        assert!(error.contains("uncommitted work: a."), "{error}");
        assert_eq!(std::fs::read_to_string(r.0.join("a")).unwrap(), "working");
        r.run(&["checkout", "-q", "a"]);

        let wt = r.0.join("wt");
        r.run(&["worktree", "add", "-q", wt.to_str().unwrap(), "sửa/lỗi"]);
        assert!(switch(&r.0, "sửa/lỗi", false).unwrap_err().contains("is open in"));

        // Nhánh chỉ có trên mạng.
        let far = Repo::new("xa");
        far.run(&["remote", "add", "origin", r.0.to_str().unwrap()]);
        far.run(&["fetch", "-q", "origin"]);
        far.run(&["reset", "-q", "--hard", "origin/main"]);
        let near = crate::git::branches(&far.0).unwrap();
        assert_eq!(far_branches(&far.0, &near).unwrap(), ["origin/sửa/lỗi"]);
        switch(&far.0, "origin/sửa/lỗi", false).unwrap();
        assert_eq!(git_line(&far.0, ["branch", "--show-current"]).unwrap(), "sửa/lỗi");
    }
}
