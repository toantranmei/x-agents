//! Git worktree, gọi thẳng lệnh `git` của máy.
//!
//! Nguyên tắc: không bao giờ tự xoá, không bao giờ xoá nhánh, và luôn nói trước những gì
//! sẽ mất. Quy tắc dò file `.env` học từ Orca, viết lại.

use crate::disk::known;
use crate::os;
use crate::proto::{Change, ChangeKind, RemovalCheck, Working, Worktree};
use crate::sync;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use x_agents_lang::t;

type Result<T> = std::result::Result<T, String>;

pub(crate) fn command(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    os::quiet(&mut cmd);
    cmd.arg("-C").arg(dir).stdin(Stdio::null());
    // Daemon có thể được mở từ bên trong một git hook; các biến này sẽ trỏ sai repo.
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX", "GIT_COMMON_DIR"] {
        cmd.env_remove(var);
    }
    // Thà lỗi còn hơn treo chờ mật khẩu ở nơi không ai thấy.
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    // Hook của dự án hay gọi node; app mở từ Finder thì không thấy nó.
    static PATH: OnceLock<String> = OnceLock::new();
    cmd.env("PATH", PATH.get_or_init(crate::daemon::user_path));
    crate::forges::env_at(dir).put_on(&mut cmd);
    cmd
}

pub(crate) fn git<S: AsRef<OsStr>>(dir: &Path, args: impl IntoIterator<Item = S>) -> Result<Vec<u8>> {
    let out = command(dir).args(args).output().map_err(|e| t!("Could not run git: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim().trim_start_matches("fatal: ").trim_start_matches("error: ");
    Err(if err.is_empty() { t!("git failed ({})", out.status) } else { err.to_owned() })
}

pub(crate) fn git_line<const N: usize>(dir: &Path, args: [&str; N]) -> Result<String> {
    let out = git(dir, args)?;
    Ok(String::from_utf8_lossy(&out).trim_end_matches(['\n', '\r']).to_owned())
}

fn path_from(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Thư mục chính của repo chứa `path`, kể cả khi `path` nằm trong một worktree phụ.
/// `None` nếu đây không phải repo git.
pub fn main_checkout(path: &Path) -> Result<Option<PathBuf>> {
    match git(path, ["rev-parse", "--is-bare-repository"]) {
        Err(e) if e.contains("not a git repository") => return Ok(None),
        Err(e) => return Err(e),
        Ok(out) if out.starts_with(b"true") => {
            return Err(t!("Bare repositories are not supported yet").into());
        }
        Ok(_) => {}
    }
    Ok(worktrees(path)?.into_iter().find(|w| w.main).map(|w| w.path))
}

/// Mọi worktree git biết, kể cả cái tạo bằng tay hay bằng công cụ khác.
pub fn worktrees(repo: &Path) -> Result<Vec<Worktree>> {
    let out = git(repo, ["worktree", "list", "--porcelain", "-z"])?;
    let mut list = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in out.split(|&b| b == 0) {
        let (key, value) = match line.iter().position(|&b| b == b' ') {
            Some(i) => (&line[..i], &line[i + 1..]),
            None => (line, &[][..]),
        };
        if key == b"worktree" {
            let path = path_from(value);
            current = Some(Worktree {
                missing: !path.exists(),
                path,
                branch: None,
                head: String::new(),
                main: list.is_empty(),
                locked: false,
            });
        } else if key.is_empty() {
            list.extend(current.take());
        } else if let Some(w) = &mut current {
            match key {
                b"HEAD" => w.head = String::from_utf8_lossy(value).into_owned(),
                b"branch" => {
                    let name = String::from_utf8_lossy(value);
                    w.branch = Some(name.strip_prefix("refs/heads/").unwrap_or(&name).to_owned());
                }
                b"locked" => w.locked = true,
                _ => {}
            }
        }
    }
    list.extend(current);
    Ok(list)
}

/// Nhánh ở máy, mới dùng nhất trước.
pub fn branches(repo: &Path) -> Result<Vec<String>> {
    let out =
        git(repo, ["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"])?;
    Ok(String::from_utf8_lossy(&out).lines().map(str::to_owned).collect())
}

/// Nhánh gốc để tách nhánh mới: nhánh mặc định của remote, không có thì nhánh đang mở.
pub fn default_base(repo: &Path) -> Option<String> {
    git_line(repo, ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
        .or_else(|_| git_line(repo, ["symbolic-ref", "--quiet", "--short", "HEAD"]))
        .ok()
        .filter(|s| !s.is_empty())
}

/// Tên thư mục cho một nhánh: `sửa/đăng nhập` → `sửa-đăng-nhập`.
pub fn slug(branch: &str) -> String {
    let mut out = String::new();
    for c in branch.chars() {
        if c.is_alphanumeric() || matches!(c, '.' | '_') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches(['-', '.']).to_owned();
    if out.is_empty() { "worktree".into() } else { out }
}

/// Tạo worktree trong `parent`. Nhánh đã có thì mở nó, chưa có thì tách từ `base`.
pub fn create(repo: &Path, parent: &Path, branch: &str, base: Option<&str>) -> Result<Worktree> {
    let branch = branch.trim();
    git(repo, ["check-ref-format", "--branch", branch])
        .map_err(|_| t!("Invalid branch name: \"{branch}\""))?;
    let full = format!("refs/heads/{branch}");
    let exists = git(repo, ["show-ref", "--verify", "--quiet", &full]).is_ok();
    if exists && let Some(w) = worktrees(repo)?.iter().find(|w| w.branch.as_deref() == Some(branch)) {
        return Err(t!("Branch \"{branch}\" is open in {}", w.path.display()));
    }
    std::fs::create_dir_all(parent).map_err(|e| t!("Could not create {}: {e}", parent.display()))?;
    let name = slug(branch);
    let path = (1..)
        .map(|n| parent.join(if n == 1 { name.clone() } else { format!("{name}-{n}") }))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .expect("there is always a free name");

    let mut args: Vec<&OsStr> = Vec::new();
    // Nhiều luồng ghi file nhanh hơn trên SSD; tôn trọng cấu hình riêng nếu bạn đã đặt.
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8));
    let workers = format!("checkout.workers={cores}");
    if git(repo, ["config", "--get", "checkout.workers"]).is_err() {
        args.extend(["-c", &workers].map(OsStr::new));
    }
    args.extend(["worktree", "add"].map(OsStr::new));
    let fallback;
    if exists {
        args.extend([path.as_os_str(), OsStr::new(branch)]);
    } else {
        fallback = default_base(repo);
        // --no-track: nhánh mới không được đẩy nhầm lên nhánh gốc.
        args.extend(["--no-track", "-b", branch].map(OsStr::new));
        args.push(path.as_os_str());
        if let Some(base) = base.map(str::trim).filter(|b| !b.is_empty()).or(fallback.as_deref()) {
            if base.starts_with('-') {
                return Err(t!("Invalid base branch: \"{base}\""));
            }
            args.push(OsStr::new(base));
        }
    }
    git(repo, args).map_err(|e| match is_head(repo) {
        true => e,
        false => {
            t!("The project has no commits yet. Make the first commit before creating worktrees.").into()
        }
    })?;
    copy_local_files(repo, &path);
    let real = os::real(&path).unwrap_or_else(|_| path.clone());
    worktrees(repo)?
        .into_iter()
        .find(|w| w.path == path || w.path == real)
        .ok_or_else(|| t!("Git says it created the worktree, but it cannot be found").into())
}

/// Chép file cần để chạy mà git bỏ qua. Danh sách lấy từ `.worktreeinclude`; không có file đó
/// thì chép `.env*` ở thư mục gốc. Trên APFS và Btrfs, bản chép không tốn thêm chỗ.
fn copy_local_files(repo: &Path, target: &Path) {
    let wanted: Vec<PathBuf> = match std::fs::read_to_string(repo.join(".worktreeinclude")) {
        Ok(text) => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| PathBuf::from(l.trim_start_matches('/').trim_end_matches('/')))
            .collect(),
        Err(_) => std::fs::read_dir(repo)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".env"))
            .map(|e| PathBuf::from(e.file_name()))
            .collect(),
    };
    for rel in wanted {
        // Không cho `../` lọt ra ngoài repo.
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            continue;
        }
        let ignored = git(repo, [OsStr::new("check-ignore"), OsStr::new("-q"), rel.as_os_str()]);
        if ignored.is_ok()
            && let Err(e) = copy_some(&repo.join(&rel), &target.join(&rel), &is_worktree)
        {
            eprintln!("Could not copy {}: {e}", rel.display());
        }
    }
}

/// Worktree nằm trong repo, như `.claude/worktrees/x` do Claude tạo: `.git` của nó là một file trỏ về dữ liệu chung.
/// Chép nó đi thì hai thư mục cùng ghi vào một nhánh.
fn is_worktree(dir: &Path) -> bool {
    dir.join(".git").is_file()
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_some(from, to, &|_| false)
}

/// Thư mục mà `skip` trả về đúng thì bỏ qua.
fn copy_some(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    let kind = match std::fs::symlink_metadata(from) {
        Ok(meta) => meta.file_type(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if std::fs::symlink_metadata(to).is_ok() && !kind.is_dir() {
        return Ok(()); // Bản đã commit được ưu tiên.
    }
    if kind.is_dir() && skip(from) {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_some(&entry.path(), &to.join(entry.file_name()), skip)?;
        }
    } else if kind.is_symlink() {
        os::symlink(&std::fs::read_link(from)?, to)?;
    } else if kind.is_file() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

fn find(repo: &Path, path: &Path) -> Result<Worktree> {
    worktrees(repo)?
        .into_iter()
        .find(|w| w.path == path)
        .ok_or_else(|| t!("{} is not a worktree of this project", path.display()))
}

/// Những gì sẽ mất nếu xoá worktree. Phần `terminals` do daemon điền.
pub fn check_removal(repo: &Path, path: &Path) -> Result<RemovalCheck> {
    let w = find(repo, path)?;
    if w.main {
        return Err(t!("This is the main folder of the project and cannot be deleted").into());
    }
    let mut check = RemovalCheck { locked: w.locked, ..RemovalCheck::default() };
    if w.missing {
        return Ok(check);
    }
    // Thư mục còn mà git không đọc được: file `.git` bên trong mất hay trỏ sai chỗ. Vẫn phải cho xoá, chỉ là nói rõ.
    let status = match git(path, ["status", "--porcelain=v1", "-z", "--untracked-files=normal"]) {
        Ok(status) if is_home_of(repo, path) => status,
        Ok(_) => {
            check.broken = Some(t!("the .git file inside no longer points to this project").into());
            return Ok(check);
        }
        Err(e) => {
            check.broken = Some(e.lines().next().unwrap_or_default().to_owned());
            return Ok(check);
        }
    };
    let mut records = status.split(|&b| b == 0).filter(|r| r.len() > 3);
    while let Some(record) = records.next() {
        check.changed.push(String::from_utf8_lossy(&record[3..]).into_owned());
        // Đổi tên có thêm một mục là tên cũ.
        if matches!(record[0], b'R' | b'C') {
            records.next();
        }
    }
    let count = |args: &[&str]| -> Result<usize> {
        let out = git(path, args)?;
        String::from_utf8_lossy(&out)
            .trim()
            .parse()
            .map_err(|_| t!("git returned an unexpected number").to_owned())
    };
    match &w.branch {
        Some(branch) => {
            let exclude = format!("--exclude={branch}");
            check.unpushed = count(&[
                "rev-list",
                "--count",
                "HEAD",
                "--not",
                &exclude,
                "--branches",
                "--remotes",
                "--tags",
            ])?;
        }
        None => {
            check.orphaned =
                count(&["rev-list", "--count", "HEAD", "--not", "--branches", "--remotes", "--tags"])?;
        }
    }
    let ignored = git(
        path,
        [
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "--no-empty-directory",
        ],
    )?;
    let main = worktrees(repo)?.into_iter().find(|w| w.main).map(|w| w.path);
    for rel in ignored.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let rel_path = path_from(rel);
        if known::is_inside(path, &rel_path) {
            continue;
        }
        let saved = main.as_ref().is_some_and(|m| same_content(&path.join(&rel_path), &m.join(&rel_path)));
        if !saved {
            check.local_files.push(String::from_utf8_lossy(rel).into_owned());
        }
    }
    Ok(check)
}

/// Có bản y hệt ở thư mục chính không. Không chắc thì coi là không, để hỏi bạn.
fn same_content(a: &Path, b: &Path) -> bool {
    const MAX: u64 = 4 * 1024 * 1024;
    let (Ok(ma), Ok(mb)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) else {
        return false;
    };
    if ma.is_symlink() {
        return true; // Xoá liên kết không mất nội dung.
    }
    if ma.is_dir() && mb.is_dir() {
        let Ok(mut entries) = std::fs::read_dir(a) else { return false };
        let mut seen = 0;
        return entries.all(|e| {
            seen += 1;
            seen <= 1000 && e.is_ok_and(|e| same_content(&e.path(), &b.join(e.file_name())))
        });
    }
    ma.is_file()
        && mb.is_file()
        && ma.len() == mb.len()
        && ma.len() <= MAX
        && matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

/// Git ở `path` có đúng là của kho `repo` không. Mất file `.git` thì git leo lên thư mục cha và trả lời cho kho khác.
fn is_home_of(repo: &Path, path: &Path) -> bool {
    let common = |at: &Path| {
        let out = git(at, ["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
        os::real(&path_from(out.trim_ascii())).ok()
    };
    path.join(".git").exists() && common(repo).is_some_and(|own| common(path) == Some(own))
}

/// Xoá thư mục worktree. Nhánh luôn được giữ. Bên gọi phải kiểm tra trước, và dừng hết chương trình bên trong.
/// `ours` là nơi x-agents đặt worktree.
///
/// Làm theo thứ tự để hỏng ở đâu cũng thử lại được: dời thư mục đi, bảo git quên nó, rồi mới xoá file. Git tự xoá thì
/// chỉ cần một file bị giữ là bỏ dở giữa chừng, và lần sau nó báo đây không còn là worktree.
pub fn remove(repo: &Path, path: &Path, ours: &Path) -> Result<()> {
    let w = match find(repo, path) {
        Ok(w) => w,
        // Lần trước git đã quên nó mà thư mục còn sót lại.
        Err(_) if path.starts_with(ours) && path != ours && path.is_dir() => return raze(path),
        Err(e) => return Err(e),
    };
    if w.main {
        return Err(t!("This is the main folder of the project and cannot be deleted").into());
    }
    if path.symlink_metadata().is_err() {
        return unregister(repo, path, w.locked);
    }
    let aside = aside(path);
    // Trình diệt virus hay bộ đánh chỉ mục có thể giữ thư mục trong chốc lát.
    let moved = [0, 100, 400, 1500].into_iter().any(|wait| {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        std::fs::rename(path, &aside).is_ok()
    });
    if !moved {
        // Dời không được thì xoá thẳng. Còn sót thì để nguyên trong danh sách, để bạn thử lại.
        raze(path)?;
        return unregister(repo, path, w.locked);
    }
    if let Err(e) = unregister(repo, path, w.locked) {
        // Git không chịu bỏ thì trả lại y như cũ.
        let _ = std::fs::rename(&aside, path);
        return Err(e);
    }
    if path.starts_with(ours) {
        // Hàng chục nghìn file mất vài giây: làm sau lưng. Lỡ tắt giữa chừng thì `sweep` dọn nốt.
        std::thread::spawn(move || crate::disk::raze(&aside));
        return Ok(());
    }
    // Nằm cạnh mã nguồn của bạn thì phải xoá xong mới báo, không bỏ lại thư mục lạ.
    raze(&aside)
}

fn raze(path: &Path) -> Result<()> {
    crate::disk::raze(path).map_err(|e| {
        let who = crate::load::inside(path);
        let names: Vec<_> = who.iter().map(|p| p.name.as_str()).collect();
        let who = match names[..] {
            [] => t!("Another program may have a file open in there, such as a code editor \
                 or Explorer.")
            .into(),
            _ => t!("In use by: {}.", names.join(", ")),
        };
        t!("Could not fully delete {}: {e}. {who} Close it, then delete again.", path.display())
    })
}

/// Bảo git quên worktree mà thư mục không còn ở đó nữa.
fn unregister(repo: &Path, path: &Path, locked: bool) -> Result<()> {
    let mut args = vec![OsStr::new("worktree"), OsStr::new("remove"), OsStr::new("--force")];
    if locked {
        args.push(OsStr::new("--force")); // Git đòi hai lần cho worktree bị khoá.
    }
    args.push(path.as_os_str());
    let Err(e) = git(repo, args) else { return Ok(()) };
    // Ghi chép của git về nó bị hỏng: tìm đúng mục đó trong `.git/worktrees` rồi bỏ. Không dùng `prune`, vì nó bỏ luôn
    // cả những worktree nằm trên ổ đang rút ra.
    let common = git(repo, ["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let all = path_from(common.trim_ascii()).join("worktrees");
    let own = std::fs::read_dir(all).into_iter().flatten().flatten().map(|e| e.path()).find(|dir| {
        let to = std::fs::read_to_string(dir.join("gitdir")).unwrap_or_default();
        os::slashed(Path::new(to.trim())) == path.join(".git")
    });
    let done = own.is_some_and(|dir| std::fs::remove_dir_all(dir).is_ok());
    if done { Ok(()) } else { Err(e) }
}

const ASIDE: &str = ".dang-xoa-";

/// Nằm cạnh thư mục cũ để đổi tên không phải chép sang ổ khác.
fn aside(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    path.with_file_name(format!("{ASIDE}{now}-{name}"))
}

/// Dọn nốt thứ đang xoá dở khi daemon bị tắt giữa chừng. `parent` là nơi x-agents đặt worktree.
pub fn sweep(parent: &Path) {
    let folders = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path());
    for dir in folders(parent).flat_map(|project| folders(&project).collect::<Vec<_>>()) {
        if dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with(ASIDE)) {
            let _ = crate::disk::raze(&dir);
        }
    }
}

/// Đường dẫn nào trong `names` bị git bỏ qua. Không phải kho git thì không có cái nào.
///
/// Hỏi hai lượt. Lượt đầu chỉ so với luật, không đọc danh sách file của git: ở kho 50 nghìn file nhanh hơn trăm
/// lần. Lượt sau hỏi kỹ vài cái vừa khớp, vì file đã được git theo dõi thì không tính là bỏ qua.
pub fn ignored(place: &Path, names: &[String]) -> HashSet<String> {
    let maybe = check_ignore(place, names, &["--no-index"]);
    if maybe.is_empty() {
        return HashSet::new();
    }
    check_ignore(place, &maybe, &[]).into_iter().collect()
}

fn check_ignore(place: &Path, names: &[String], more: &[&str]) -> Vec<String> {
    let child = command(place)
        .args(["check-ignore", "-z", "--stdin"])
        .args(more)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return Vec::new() };
    let input = names.join("\0");
    // Ghi ở luồng riêng: danh sách dài thì git vừa đọc vừa trả lời.
    let writer = child.stdin.take().map(|mut stdin| {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(input.as_bytes());
        })
    });
    let out = child.wait_with_output().map(|o| o.stdout).unwrap_or_default();
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    out.split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect()
}

/// Worktree nặng bao nhiêu và bỏ không bao lâu.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Weight {
    pub bytes: u64,
    /// Phần thật sự được trả lại khi xoá: file còn nối cứng hay nhân bản ở chỗ khác thì xoá không ra chỗ trống.
    #[serde(default)]
    pub frees: u64,
    /// Giây Unix lần cuối có file nào đổi, không tính trong `.git`.
    pub touched: u64,
    /// Mọi commit đã nằm trong nhánh chính.
    pub merged: bool,
}

pub(crate) fn touched(meta: &std::fs::Metadata) -> u64 {
    let since = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    since.map_or(0, |t| t.as_secs())
}

pub fn weigh(repo: &Path, path: &Path) -> Result<Weight> {
    find(repo, path)?;
    let (mut weight, mut open) = (Weight::default(), vec![path.to_owned()]);
    // File nối cứng: có bao nhiêu tên cả thảy, đã gặp bao nhiêu tên trong này, nặng bao nhiêu.
    let mut linked: HashMap<(u64, u64), (u64, u64, u64)> = HashMap::new();
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            // `metadata` của mục không đi theo liên kết, nên không đếm nhầm thứ ở ngoài.
            let Ok(meta) = entry.metadata() else { continue };
            let bytes = os::weigh_file(&meta);
            match os::hidden_id(&meta) {
                Some(id) => {
                    let names = os::names_of(&meta);
                    let seen = linked.entry(id).or_insert((names, 0, bytes));
                    seen.1 += 1;
                }
                None => {
                    weight.bytes += bytes;
                    weight.frees += if meta.is_file() { os::own_bytes(&entry.path(), bytes) } else { bytes };
                }
            }
            if meta.is_dir() {
                open.push(entry.path());
            } else {
                weight.touched = weight.touched.max(touched(&meta));
            }
        }
    }
    for (names, seen, bytes) in linked.into_values() {
        weight.bytes += bytes;
        weight.frees += if seen >= names { bytes } else { 0 };
    }
    weight.merged = default_base(repo).is_some_and(|base| is_merged(path, &base));
    Ok(weight)
}

/// Mọi thay đổi của nhánh đã có trong `base`, kể cả khi được gộp kiểu squash: trộn thử mà ra đúng cây của `base`
/// nghĩa là nhánh không còn gì mới. Git trước 2.38 không trộn thử được thì coi như chưa.
fn is_merged(path: &Path, base: &str) -> bool {
    let ok = |args: &[&str]| command(path).args(args).output().ok().filter(|o| o.status.success());
    if ok(&["merge-base", "--is-ancestor", "HEAD", base]).is_some() {
        return true;
    }
    let tree = |out: std::process::Output| String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let mixed = ok(&["merge-tree", "--write-tree", base, "HEAD"]).map(tree);
    mixed.is_some() && mixed == ok(&["rev-parse", &format!("{base}^{{tree}}")]).map(tree)
}

/// File được git theo dõi nằm trong các thư mục này.
pub(crate) fn tracked_under<'a>(repo: &Path, dirs: impl Iterator<Item = &'a str>) -> Result<Vec<String>> {
    // `:(literal)`: tên có dấu `*` hay `[` thì vẫn là chính nó.
    let specs: Vec<String> = dirs.map(|d| format!(":(top,literal){d}")).collect();
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let args = ["ls-files", "-z", "--"].into_iter().chain(specs.iter().map(String::as_str));
    let out = git(repo, args)?;
    Ok(out
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect())
}

/// Mọi file git biết hoặc sẽ biết, bỏ những file nằm trong `.gitignore`.
pub fn files(place: &Path) -> Result<Vec<String>> {
    let out = git(place, ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"])?;
    let names = out.split(|b| *b == 0).filter(|n| !n.is_empty());
    Ok(names.map(|n| String::from_utf8_lossy(n).into_owned()).collect())
}

pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// So với đâu: commit hiện tại, hoặc cây trống khi repo chưa có commit nào.
fn head(place: &Path) -> &'static str {
    if is_head(place) { "HEAD" } else { EMPTY_TREE }
}

/// Repo đã có commit nào chưa.
pub(crate) fn is_head(place: &Path) -> bool {
    git(place, ["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
}

/// Đúng đường dẫn này, tính từ gốc, không hiểu dấu `*` hay `[` là mẫu.
pub(crate) fn literal(path: &str) -> String {
    format!(":(top,literal){path}")
}

/// Đổi nhiều file hơn mức này thì đếm dòng cả kho, vì đưa từng tên cho git lại chậm hơn.
const MOST_NAMED: usize = 200;

/// Những gì đã đổi so với commit gần nhất, kể cả file mới chưa theo dõi.
pub fn changes(place: &Path) -> Result<Vec<Change>> {
    let status = git(place, ["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let mut all = Vec::new();
    let mut known = HashMap::new();
    let mut parts = status.split(|b| *b == 0).filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        let (Some(mark), Some(name)) = (entry.get(..2), entry.get(3..)) else { continue };
        let moved = mark.contains(&b'R') || mark.contains(&b'C');
        let old = moved.then(|| parts.next()).flatten().map(|o| String::from_utf8_lossy(o).into_owned());
        let kind = match (mark[0], mark[1]) {
            (b'?', _) => ChangeKind::Added,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => ChangeKind::Conflict,
            (b'D', _) | (_, b'D') => ChangeKind::Deleted,
            (b'A', _) => ChangeKind::Added,
            _ if moved => ChangeKind::Renamed,
            _ => ChangeKind::Modified,
        };
        let path = String::from_utf8_lossy(name).into_owned();
        let loose = matches!(mark[0], b' ' | b'?');
        if mark[0] != b'?' {
            known.insert(path.clone(), all.len());
        }
        all.push(Change { path, old, kind, added: 0, removed: 0, loose });
    }
    // Đếm dòng cũng phải soát cả kho nếu không nói rõ file nào, nên chỉ hỏi đúng những file vừa thấy đổi.
    if known.is_empty() {
        return Ok(all);
    }
    let mut args: Vec<String> =
        ["diff", "--numstat", "-z", "--no-renames", "--no-ext-diff", head(place), "--"]
            .map(String::from)
            .into();
    if known.len() <= MOST_NAMED {
        args.extend(known.keys().map(|p| literal(p)));
    }
    for line in git(place, args)?.split(|b| *b == 0) {
        let line = String::from_utf8_lossy(line);
        let mut parts = line.splitn(3, '\t');
        if let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
            && let Some(&i) = known.get(path)
        {
            // File nhị phân ghi dấu gạch thay cho số.
            (all[i].added, all[i].removed) = (added.parse().unwrap_or(0), removed.parse().unwrap_or(0));
        }
    }
    Ok(all)
}

/// Phần khác của một file, dạng unified diff.
pub fn diff(place: &Path, path: &str, old: Option<&str>) -> Result<String> {
    let base = ["diff", "--no-color", "--no-ext-diff", "-M", head(place), "--", path];
    let out = git(place, base.into_iter().chain(old))?;
    // Không khác gì: hoặc đúng là không đổi, hoặc file mới mà git chưa biết tới.
    let known = !out.is_empty() || git(place, ["ls-files", "--error-unmatch", "--", path]).is_ok();
    let out = if known {
        out
    } else {
        // `--no-index` trả mã 1 khi có khác, nên không dùng `git()` được.
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(place).args([
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-index",
            "--",
            "/dev/null",
            path,
        ]);
        cmd.stdin(Stdio::null()).output().map_err(|e| e.to_string())?.stdout
    };
    const MOST: usize = 4 * 1024 * 1024;
    let text = String::from_utf8_lossy(&out[..out.len().min(MOST)]).into_owned();
    Ok(if out.len() > MOST { text + t!("\n(truncated)") } else { text })
}

/// Commit đúng những file này, không đụng tới thứ khác dù đã `git add`.
/// Đang trộn dở thì commit này kết thúc lần trộn, và bỏ trống lời mô tả là dùng lời git viết sẵn.
pub fn commit(place: &Path, paths: &[String], message: &str) -> Result<String> {
    let working = sync::working(place);
    if working == Some(Working::Rebase) {
        return Err(
            t!("A rebase is in progress. Finish it with `git rebase --continue` in a terminal.").into()
        );
    }
    let merging = working == Some(Working::Merge);
    if message.trim().is_empty() && !merging {
        return Err(t!("Enter a commit message first").into());
    }
    if paths.is_empty() && !merging {
        return Err(t!("No files selected").into());
    }
    if merging {
        let unfinished = |p: &&String| {
            let text = std::fs::read(place.join(p)).unwrap_or_default();
            text.split(|b| *b == b'\n').any(|l| l.starts_with(b"<<<<<<< ") || l.starts_with(b">>>>>>> "))
        };
        if let Some(path) = paths.iter().find(unfinished) {
            return Err(t!("{path} still has conflict markers (<<<<<<<). Fix them, then commit."));
        }
    }
    let literal = |p: &String| literal(p);
    let add = ["add", "-A", "--"].map(str::to_owned);
    if !paths.is_empty() {
        git(place, add.into_iter().chain(paths.iter().map(literal)))?;
    }
    // Git không cho commit riêng vài file khi đang trộn.
    let commit: Vec<String> = match (merging, message.trim()) {
        (true, "") => ["commit", "--no-edit"].map(str::to_owned).into(),
        (true, _) => ["commit", "-m", message].map(str::to_owned).into(),
        (false, _) => {
            let only = ["commit", "-m", message, "--only", "--"].map(str::to_owned);
            only.into_iter().chain(paths.iter().map(literal)).collect()
        }
    };
    git(place, commit).map_err(|e| {
        if e.contains("tell me who you are") {
            let how = t!("git config --global user.name \"Your Name\" && git config --global \
                 user.email you@example.com");
            return t!("Git on this machine does not know who you are. Run once in a terminal: {how}");
        }
        if e.contains("unmerged files") {
            return t!("Some conflicted files are not fixed or not selected.").into();
        }
        e
    })?;
    git_line(place, ["log", "-1", "--format=%h %s"])
}

#[cfg(test)]
mod tests {
    use super::*;

    pub struct Temp(pub PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("x-agents-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(os::real(&dir).unwrap())
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run(dir: &Path, args: &[&str]) {
        let id = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        git(dir, id.iter().chain(args)).unwrap();
    }

    fn repo(t: &Temp) -> PathBuf {
        let r = t.0.join("dự án");
        std::fs::create_dir(&r).unwrap();
        run(&r, &["init", "-q", "-b", "main"]);
        std::fs::write(r.join(".gitignore"), ".env*\nnode_modules\nsecret\n").unwrap();
        std::fs::write(r.join("a.txt"), "a").unwrap();
        std::fs::write(r.join("package.json"), "{}").unwrap();
        run(&r, &["add", "."]);
        run(&r, &["commit", "-qm", "first"]);
        std::fs::write(r.join(".env"), "KEY=1").unwrap();
        r
    }

    #[test]
    fn creates_lists_and_adopts() {
        let t = Temp::new("create");
        let r = repo(&t);
        let parent = t.0.join("wt");
        let w = create(&r, &parent, "sửa/đăng nhập".replace(' ', "-").as_str(), None).unwrap();
        assert_eq!(w.path, parent.join("sửa-đăng-nhập"));
        assert_eq!(std::fs::read_to_string(w.path.join(".env")).unwrap(), "KEY=1");
        // Tạo bằng tay ở chỗ khác vẫn hiện ra.
        let hand = t.0.join("bằng tay");
        run(&r, &["worktree", "add", "-q", "-b", "tay", hand.to_str().unwrap()]);
        let list = worktrees(&r).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[0].main && !list[1].main);
        assert!(list.iter().any(|w| w.path == hand && w.branch.as_deref() == Some("tay")));
        // Từ trong worktree phụ vẫn tìm ra thư mục chính.
        assert_eq!(main_checkout(&w.path).unwrap(), Some(r.clone()));
        assert_eq!(main_checkout(&t.0).unwrap(), None);
        // Nhánh đang mở thì báo rõ chỗ.
        assert!(create(&r, &parent, "tay", None).unwrap_err().contains("bằng tay"));
        assert!(create(&r, &parent, "-x", None).is_err());
        assert!(create(&r, &parent, "a b", None).is_err());
        assert!(create(&r, &parent, "new", Some("--force")).is_err());
        // Nhánh có sẵn thì mở lại, trùng tên thư mục thì thêm số.
        run(&r, &["branch", "sửa-đăng-nhập"]);
        assert_eq!(create(&r, &parent, "sửa-đăng-nhập", None).unwrap().path, parent.join("sửa-đăng-nhập-2"));
    }

    #[test]
    fn warns_about_everything_that_would_be_lost() {
        let t = Temp::new("remove");
        let r = repo(&t);
        let w = create(&r, &t.0.join("wt"), "thử", None).unwrap().path;
        std::fs::create_dir(w.join("node_modules")).unwrap();
        std::fs::write(w.join("node_modules/x.js"), "x").unwrap();
        assert_eq!(check_removal(&r, &w).unwrap(), RemovalCheck::default());

        std::fs::write(w.join("a.txt"), "đã sửa").unwrap();
        std::fs::write(w.join("mới.txt"), "").unwrap();
        std::fs::write(w.join(".env"), "KEY=khác").unwrap();
        std::fs::write(w.join("secret"), "s").unwrap();
        let c = check_removal(&r, &w).unwrap();
        assert_eq!(c.changed, ["a.txt", "mới.txt"]);
        assert_eq!(c.local_files, [".env", "secret"]);
        assert!(!c.is_safe());

        run(&w, &["add", "."]);
        run(&w, &["commit", "-qm", "việc"]);
        assert_eq!(check_removal(&r, &w).unwrap().unpushed, 1);
        run(&w, &["checkout", "-q", "--detach"]);
        run(&w, &["commit", "-q", "--allow-empty", "-m", "rời"]);
        assert_eq!(check_removal(&r, &w).unwrap().orphaned, 1);

        run(&r, &["worktree", "lock", w.to_str().unwrap()]);
        assert!(check_removal(&r, &w).unwrap().locked);
        remove(&r, &w, Path::new("/khong-co")).unwrap();
        assert!(!w.exists());
        // Nhánh còn nguyên sau khi xoá.
        assert!(branches(&r).unwrap().contains(&"thử".to_owned()));
        assert!(remove(&r, &r, &r).is_err());
        assert!(check_removal(&r, &r).is_err());
        assert!(remove(&r, &t.0, &r).is_err());
    }

    #[test]
    fn clears_a_worktree_whose_folder_is_gone() {
        let t = Temp::new("missing");
        let r = repo(&t);
        let w = create(&r, &t.0.join("wt"), "mất", None).unwrap().path;
        std::fs::remove_dir_all(&w).unwrap();
        assert!(worktrees(&r).unwrap()[1].missing);
        assert!(check_removal(&r, &w).unwrap().is_safe());
        remove(&r, &w, Path::new("/khong-co")).unwrap();
        assert_eq!(worktrees(&r).unwrap().len(), 1);
    }

    /// Các kiểu worktree hỏng mà `git worktree remove --force` từ chối.
    #[test]
    fn removes_worktrees_git_gave_up_on() {
        let t = Temp::new("hong");
        let r = repo(&t);
        let ours = t.0.join("ours");
        for (name, wreck) in [
            ("mat-git", "rm .git"),
            ("tro-sai", "echo 'gitdir: /khong/co' > .git"),
            ("mat-ghi-chep", "rm -r \"$(git rev-parse --git-dir)\"/HEAD"),
            ("mat-thu-muc", "rm -r ../mat-thu-muc"),
        ] {
            let w = create(&r, &ours, name, None).unwrap().path;
            std::fs::write(w.join("viec"), "x").unwrap();
            let ok = Command::new("sh").args(["-ec", wreck]).current_dir(&w).status().unwrap();
            assert!(ok.success(), "{name}");
            // Ghi chép mất hẳn thì git không còn liệt kê nó, nên không có gì để kiểm tra.
            if let Ok(check) = check_removal(&r, &w) {
                assert!(check.broken.is_some() || !w.exists(), "{name}: {check:?}");
            }
            remove(&r, &w, &ours).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!w.exists(), "{name}");
            assert!(worktrees(&r).unwrap().iter().all(|x| x.path != w), "{name}");
            // Nhánh vẫn còn, và mở lại được ngay ở worktree mới.
            let again = create(&r, &ours, name, None).unwrap().path;
            remove(&r, &again, &ours).unwrap();
        }
    }

    #[test]
    fn removes_its_own_worktrees_at_once_and_sweeps_leftovers() {
        let t = Temp::new("nhanh");
        let r = repo(&t);
        let (ours, parent) = (t.0.join("wt"), t.0.join("wt/du-an"));
        let w = create(&r, &parent, "một", None).unwrap().path;
        run(&r, &["worktree", "lock", w.to_str().unwrap()]);
        remove(&r, &w, &ours).unwrap();
        assert!(!w.exists());
        assert_eq!(worktrees(&r).unwrap().len(), 1);
        // Tạo lại đúng tên đó ngay được, dù phần xoá thật có thể chưa xong.
        assert_eq!(create(&r, &parent, "một", None).unwrap().path, w);
        std::fs::create_dir_all(parent.join(format!("{ASIDE}1-cũ/sâu"))).unwrap();
        for _ in 0..50 {
            sweep(&ours);
            if std::fs::read_dir(&parent).unwrap().count() == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 1);
        assert!(w.exists());
    }

    #[test]
    fn tracked_files_are_never_ignored() {
        let t = Temp::new("bo-qua");
        let r = repo(&t);
        std::fs::write(r.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(r.join("giữ.log"), "").unwrap();
        std::fs::write(r.join("bỏ.log"), "").unwrap();
        run(&r, &["add", "-f", "giữ.log"]);
        let names = ["giữ.log", "bỏ.log", "a.txt"].map(String::from);
        assert_eq!(ignored(&r, &names), HashSet::from(["bỏ.log".to_owned()]));
        assert!(ignored(&t.0, &names).is_empty());
    }

    #[test]
    fn copies_what_worktreeinclude_lists_and_nothing_outside() {
        let t = Temp::new("include");
        let r = repo(&t);
        std::fs::create_dir(r.join("secret")).unwrap();
        std::fs::write(r.join("secret/k"), "k").unwrap();
        std::fs::write(t.0.join("ngoài"), "x").unwrap();
        std::fs::write(r.join(".worktreeinclude"), "# ghi chú\n/secret/\n../ngoài\nkhông-có\n").unwrap();
        let w = create(&r, &t.0.join("wt"), "inc", None).unwrap().path;
        assert!(w.join("secret/k").exists());
        assert!(!w.join(".env").exists());
        assert!(!t.0.join("wt/ngoài").exists());
    }

    #[test]
    fn worktrees_inside_the_repo_are_not_copied() {
        let t = Temp::new("nested");
        let r = repo(&t);
        std::fs::write(r.join(".gitignore"), ".claude\n").unwrap();
        std::fs::write(r.join(".worktreeinclude"), ".claude\n").unwrap();
        run(&r, &["worktree", "add", "-q", ".claude/worktrees/agent", "-b", "agent"]);
        std::fs::write(r.join(".claude/settings.json"), "{}").unwrap();
        let w = create(&r, &t.0.join("wt"), "moi", None).unwrap().path;
        assert!(w.join(".claude/settings.json").exists());
        assert!(!w.join(".claude/worktrees/agent").exists());
        // Mọi worktree đều thấy được, kể cả cái do agent tự tạo.
        assert!(worktrees(&r).unwrap().iter().any(|w| w.branch.as_deref() == Some("agent")));
    }

    #[test]
    fn commits_only_what_was_picked() {
        let dir = std::env::temp_dir().join(format!("x-agents-commit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sâu")).unwrap();
        let run = |args: &[&str]| git(&dir, args.iter().copied()).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.name", "t"]);
        run(&["config", "user.email", "t@t"]);
        run(&["config", "commit.gpgsign", "false"]);
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        // Repo chưa có commit nào.
        write("a.txt", "một\n");
        assert_eq!(changes(&dir).unwrap()[0].kind, ChangeKind::Added);
        assert!(diff(&dir, "a.txt", None).unwrap().contains("+một"));
        commit(&dir, &["a.txt".into()], "first").unwrap();

        write("a.txt", "một\nhai\n");
        write("b.txt", "x\n");
        write("sâu/c [1].txt", "y\n");
        run(&["add", "b.txt"]);
        let all = changes(&dir).unwrap();
        let a = all.iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.kind, a.added, a.removed, all.len()), (ChangeKind::Modified, 1, 0, 3));
        assert!(diff(&dir, "a.txt", None).unwrap().contains("+hai"));
        assert!(diff(&dir, "sâu/c [1].txt", None).unwrap().contains("+y"));
        assert!(commit(&dir, &["a.txt".into()], " ").is_err());
        let done = commit(&dir, &["a.txt".into(), "sâu/c [1].txt".into()], "việc này").unwrap();
        assert!(done.ends_with("việc này"));
        // `b.txt` đã add từ trước nhưng không được chọn.
        let left = changes(&dir).unwrap();
        assert_eq!(left.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["b.txt"]);
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        commit(&dir, &["a.txt".into()], "xoá").unwrap();
        assert_eq!(changes(&dir).unwrap().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_name_alone_proves_nothing() {
        let t = Temp::new("ten-goi");
        let r = repo(&t);
        std::fs::write(r.join(".gitignore"), "vendor\nbuild\nbin\n").unwrap();
        run(&r, &["commit", "-qam", "bỏ qua"]);
        let w = create(&r, &t.0.join("wt"), "du-lieu", None).unwrap();
        for (path, text) in [("vendor/data.sqlite", "quý"), ("build/ghi.db", "quý"), ("bin/lenh", "tự viết")]
        {
            let path = w.path.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let check = check_removal(&r, &w.path).unwrap();
        assert_eq!(check.local_files, ["bin/", "build/", "vendor/"]);
    }

    #[test]
    fn knows_a_squashed_branch_and_what_really_comes_back() {
        let t = Temp::new("squash");
        let r = repo(&t);
        let w = create(&r, &t.0.join("wt"), "viec", None).unwrap();
        for n in ["một", "hai"] {
            std::fs::write(w.path.join("a.txt"), n).unwrap();
            run(&w.path, &["commit", "-qam", n]);
        }
        assert!(!weigh(&r, &w.path).unwrap().merged);
        run(&r, &["merge", "--squash", "-q", "viec"]);
        run(&r, &["commit", "-qm", "gộp"]);
        std::fs::write(r.join("khac.txt"), "nhánh chính đi tiếp").unwrap();
        run(&r, &["add", "."]);
        run(&r, &["commit", "-qm", "tiếp"]);
        assert!(weigh(&r, &w.path).unwrap().merged);
        if cfg!(unix) {
            // Như pnpm: file nằm trong kho chung, worktree chỉ thêm một cái tên.
            let store = t.0.join("kho");
            std::fs::write(&store, vec![1u8; 1 << 20]).unwrap();
            let before = weigh(&r, &w.path).unwrap();
            std::fs::hard_link(&store, w.path.join("thu-vien")).unwrap();
            let after = weigh(&r, &w.path).unwrap();
            assert!(after.bytes >= before.bytes + (1 << 20) && after.frees == before.frees);
        }
    }
}
