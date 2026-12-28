//! Ổ đĩa đang chứa gì, và lấy lại chỗ.

pub mod apps;
#[cfg(not(windows))]
pub mod face;
mod guard;
mod junk;
pub mod known;
mod remove;
mod running;
mod scan;
mod tidy;
mod tools;
mod usage;

#[cfg(unix)]
pub(crate) use junk::weight;
pub use remove::{How, raze, sweep};
pub use tidy::Tidy;

use crate::proto::Project;
use crate::{git, os};
use apps::App;
use scan::{Node, Scan};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x_agents_lang::t;

type Res<T> = Result<T, String>;

/// Dự án không ai đụng tới lâu hơn mức này thì thư viện và bản build của nó đáng dọn.
pub const IDLE: u64 = 7 * 86400;
/// Nhỏ hơn thì không kể, cho đỡ rối.
const MB: u64 = 1_000_000;
const WORTH: u64 = MB;
/// Không ai xem nữa thì trả lại bộ nhớ.
const FORGET: Duration = Duration::from_secs(10 * 60);

/// Ổ đĩa chứa một đường dẫn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Volume {
    pub total: u64,
    pub free: u64,
}

impl Volume {
    /// Sắp hết chỗ: dưới 10%, và cũng không còn dư dả tính theo GB.
    pub fn is_low(&self) -> bool {
        self.total > 0 && self.free < self.total / 10 && self.free < 50_000_000_000
    }
}

/// Một mục trong thư mục đang xem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub path: PathBuf,
    pub bytes: u64,
    pub touched: u64,
    pub dir: bool,
    pub kind: Option<known::Kind>,
    /// Vì sao không xoá được từ đây.
    pub locked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub volume: Volume,
    /// Trống là chưa quét lần nào.
    pub root: Option<PathBuf>,
    pub busy: bool,
    pub bytes: u64,
    pub files: u64,
    /// Số thư mục hệ thống không cho đọc.
    pub refused: usize,
    /// Đang xem thư mục nào, và có gì trong đó, nặng nhất trước.
    pub here: PathBuf,
    pub here_bytes: u64,
    pub parts: Vec<Part>,
}

/// Thư viện hoặc bản build xoá được mà không mất gì.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub path: PathBuf,
    /// Dự án chứa nó.
    pub repo: PathBuf,
    pub kind: known::Kind,
    pub bytes: u64,
    /// Lần cuối mã nguồn của dự án đổi.
    pub touched: u64,
    /// Vì sao chưa nên xoá.
    pub kept: Option<String>,
}

impl Light {
    /// Dự án không ai đụng tới đủ lâu, và không có terminal nào đang mở.
    pub fn is_idle(&self, now: u64) -> bool {
        self.kept.is_none() && self.touched + IDLE < now
    }
}

/// Các nhóm rác, theo thứ tự hiện trên trang.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Kho tạm của app, tự tạo lại.
    Apps,
    /// Gói mà công cụ lập trình đã tải, tự tải lại.
    Tools,
    Logs,
    /// Dùng chung cả máy, xoá phải có quyền quản trị.
    System,
    Trash,
    Installers,
    /// Model AI, máy ảo: tải lại được nhưng lâu, hoặc có dữ liệu bên trong.
    Models,
    Backups,
}

impl Group {
    /// Xoá đi thì app tự tạo lại, không ai mất gì.
    pub fn is_safe(self) -> bool {
        matches!(self, Self::Apps | Self::Tools | Self::Logs)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Junk {
    pub group: Group,
    pub name: String,
    pub path: PathBuf,
    /// Những gì sẽ bị xoá. Trống là không xoá được từ đây.
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    pub touched: u64,
    /// Điều cần biết trước khi xoá.
    pub note: Option<String>,
    /// Vì sao không xoá được, hoặc phải làm ở đâu.
    pub kept: Option<String>,
    /// App đang mở và giữ thứ này: dọn thì phải đóng nó trước, xong mở lại.
    #[serde(default)]
    pub open: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Code,
    Git,
    Library,
    Build,
    Tree,
    Agent,
}

/// Một chỗ mà dự án để dữ liệu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub kind: Where,
    pub name: String,
    pub path: PathBuf,
    /// Những gì sẽ bị xoá. Trống là chỉ để xem.
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    /// Là các phiên đã lâu không đụng tới.
    pub old: bool,
    /// Bao nhiêu phiên, nếu là của agent.
    pub count: u32,
    pub touched: u64,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectUse {
    /// Mã dự án trong x-agents; trống là chỗ khác mà agent đã chạy.
    pub project: Option<String>,
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub places: Vec<Place>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Finds {
    pub light: Vec<Light>,
    pub big: Vec<Part>,
    #[serde(default)]
    pub junk: Vec<Junk>,
}

#[derive(Default)]
struct Seat {
    scan: Option<Arc<Scan>>,
    finds: Option<Finds>,
    asked: Option<Instant>,
    apps: Vec<App>,
    /// Những gì vừa kể ra ở mục Dự án: chỉ xoá đúng những thứ này.
    listed: HashSet<PathBuf>,
}

#[cfg(target_os = "macos")]
fn trash_as_admin(paths: &[PathBuf]) -> Res<()> {
    os::trash_as_admin(paths, &user())
}

#[cfg(not(target_os = "macos"))]
fn trash_as_admin(_: &[PathBuf]) -> Res<()> {
    Err(t!("needs administrator rights").into())
}

/// Mỗi lúc chỉ có một lượt quét.
pub struct Disks {
    /// `.x-agents`, để cất thứ đang xoá dở.
    home: PathBuf,
    seat: Arc<Mutex<Seat>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn user() -> PathBuf {
    os::home().and_then(|h| os::real(&h).ok()).unwrap_or_default()
}

/// Gốc của ổ chính.
fn whole() -> PathBuf {
    if cfg!(windows) {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        return format!("{drive}/").into();
    }
    "/".into()
}

impl Disks {
    pub fn new(home: PathBuf) -> Self {
        Self { home, seat: Arc::default() }
    }

    /// Quét từ đầu. `root` trống là cả máy. `busy` là những chỗ đang có terminal mở.
    pub fn scan(&self, root: Option<PathBuf>, busy: Vec<PathBuf>) -> Res<()> {
        let root =
            os::real(&root.unwrap_or_else(whole)).map_err(|e| t!("Could not open this folder: {e}"))?;
        let scan = Arc::new(Scan::new(root));
        let old = {
            let mut seat = lock(&self.seat);
            seat.asked = Some(Instant::now());
            seat.finds = None;
            seat.scan.replace(scan.clone())
        };
        old.iter().for_each(|s| s.stop());
        let seat = self.seat.clone();
        std::thread::Builder::new()
            .name("disk scan".into())
            .spawn(move || {
                // Để lại một nửa máy cho agent đang chạy.
                let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
                if !scan.run((cores / 2).clamp(2, 8)) {
                    return;
                }
                let finds = finds(&scan, &busy);
                {
                    let mut seat = lock(&seat);
                    if seat.scan.as_ref().is_none_or(|s| !Arc::ptr_eq(s, &scan)) {
                        return;
                    }
                    seat.finds = Some(finds);
                }
                drop(scan);
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    let mut seat = lock(&seat);
                    if seat.asked.is_none_or(|at| at.elapsed() > FORGET) {
                        *seat = Seat::default();
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Đóng trang: thôi quét, trả bộ nhớ.
    pub fn close(&self) {
        let old = std::mem::take(&mut *lock(&self.seat));
        old.scan.iter().for_each(|s| s.stop());
    }

    pub fn look(&self, path: Option<PathBuf>) -> Look {
        let (scan, ready) = {
            let mut seat = lock(&self.seat);
            seat.asked = Some(Instant::now());
            (seat.scan.clone(), seat.finds.is_some())
        };
        let Some(scan) = scan else {
            return Look { volume: os::volume(&user()).unwrap_or_default(), ..Look::default() };
        };
        let sum = scan.sum();
        let mut look = Look {
            volume: os::volume(&scan.root).unwrap_or_default(),
            root: Some(scan.root.clone()),
            busy: !ready,
            bytes: sum.bytes,
            files: sum.files,
            refused: sum.refused,
            here: scan.root.clone(),
            ..Look::default()
        };
        let user = user();
        let listed = scan.look(|nodes, _| {
            let wanted = path.unwrap_or_else(|| scan.root.clone());
            // Thư mục vừa bị xoá thì về lại gốc.
            let (id, here) = match scan::find(nodes, &scan.root, &wanted) {
                Some(id) => (id, wanted),
                None => (0, scan.root.clone()),
            };
            let mut parts: Vec<Part> = (nodes.iter().skip(1))
                .filter(|n| n.parent == id && !n.name.is_empty())
                .map(|n| part(here.join(&*n.name), n, &user))
                .collect();
            files_in(&here, &mut parts, &user);
            parts.sort_by_key(|p| std::cmp::Reverse(p.bytes));
            parts.truncate(300);
            (os::slashed(&here), nodes[id as usize].bytes, parts)
        });
        if let Some(listed) = listed {
            (look.here, look.here_bytes, look.parts) = listed;
        }
        look
    }

    pub fn finds(&self) -> Finds {
        lock(&self.seat).finds.clone().unwrap_or_default()
    }

    /// Xoá từng mục; trả về những mục không xoá được và lý do.
    pub fn remove(&self, paths: Vec<PathBuf>, how: How, held: &Held) -> Vec<(PathBuf, String)> {
        let mut failed = Vec::new();
        // Những thứ phải hỏi mật khẩu thì gom lại hỏi một lần.
        let (system, paths): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|p| how == How::Clean && self.group_of(p) == Some(Group::System));
        let apps = if how == How::Clean { running::list() } else { Vec::new() };
        let mut closed: HashMap<PathBuf, Res<()>> = HashMap::new();
        for path in paths {
            let app = self.junk_of(&path).filter(|j| j.open.is_some());
            let app = app.and_then(|j| junk::holder(&j.path, &apps));
            let ready = app.map_or(Ok(()), |app| {
                closed.entry(app.path.clone()).or_insert_with(|| running::close(app)).clone()
            });
            let done = ready.and_then(|()| {
                if tools::is_action(&path) {
                    self.group_of(&path).ok_or(t!("scan again, then retry"))?;
                    return tools::act(&path, &user());
                }
                remove::run(&path, self.may(&path, how, held)?, &self.home)
            });
            match done {
                Ok(()) => self.forget(&path),
                Err(why) => failed.push((path, why)),
            }
        }
        // Đóng cái nào thì mở lại cái đó, như lúc trước khi dọn.
        apps.iter().filter(|a| matches!(closed.get(&a.path), Some(Ok(())))).for_each(running::reopen);
        if !system.is_empty() {
            match os::delete_as_admin(&system) {
                Ok(()) => system.iter().for_each(|p| self.forget(p)),
                Err(why) => failed.extend(system.into_iter().map(|p| (p, why.clone()))),
            }
        }
        self.reweigh();
        failed
    }

    fn junk_of(&self, path: &Path) -> Option<Junk> {
        let seat = lock(&self.seat);
        let mut all = seat.finds.iter().flat_map(|f| &f.junk);
        all.find(|j| j.paths.iter().any(|p| p == path)).cloned()
    }

    fn group_of(&self, path: &Path) -> Option<Group> {
        self.junk_of(path).map(|j| j.group)
    }

    /// Đã xoá xong: bỏ khỏi mọi danh sách và trừ khỏi tổng.
    fn forget(&self, path: &Path) {
        let scan = {
            let mut seat = lock(&self.seat);
            if let Some(finds) = &mut seat.finds {
                finds.light.retain(|l| !l.path.starts_with(path));
                finds.big.retain(|b| !b.path.starts_with(path));
                finds.junk.retain_mut(|j| {
                    j.paths.retain(|p| !p.starts_with(path));
                    !j.paths.is_empty() || j.kept.is_some()
                });
            }
            seat.scan.clone()
        };
        if let Some(scan) = scan.filter(|s| s.is_done()) {
            scan.forget(path);
        }
    }

    /// Các app đang cài, và file sót của app đã gỡ. Chậm: phải cân từng app.
    pub fn apps(&self) -> Vec<App> {
        let all = apps::all(&user(), crate::status::now());
        lock(&self.seat).apps = all.clone();
        all
    }

    /// Gỡ app và những phần đi kèm đã chọn. Mọi thứ vào Thùng rác, kể cả phần phải hỏi mật khẩu.
    pub fn uninstall(&self, wanted: &[(String, Vec<PathBuf>)], held: &Held) -> Vec<(PathBuf, String)> {
        let known = lock(&self.seat).apps.clone();
        let open = running::list();
        let mut failed = Vec::new();
        let mut admin = Vec::new();
        let mut going: Vec<(&App, &Vec<PathBuf>)> = Vec::new();
        for (id, paths) in wanted {
            let Some(app) = known.iter().find(|a| a.id == *id) else {
                failed.push((id.into(), t!("reload the list, then retry").into()));
                continue;
            };
            // Chỉ đúng những gì trang này đã kể.
            if let Some(path) = app.path.as_ref().filter(|p| paths.contains(p)) {
                let ready = open.iter().find(|o| app.runs(&o.path)).map_or(Ok(()), running::close);
                if let Err(why) = ready.and_then(|()| self.drop_app(app, path, held, &mut admin)) {
                    failed.push((path.clone(), why));
                    continue;
                }
            }
            admin.extend(
                app.pieces.iter().filter(|p| p.admin && paths.contains(&p.path)).map(|p| p.path.clone()),
            );
            going.push((app, paths));
        }
        // Hỏi mật khẩu trước khi đụng tới dữ liệu: bạn bấm huỷ thì app còn, và dữ liệu của nó cũng phải còn.
        let refused = if admin.is_empty() { None } else { trash_as_admin(&admin).err() };
        if let Some(why) = &refused {
            going.retain(|(app, _)| !app.path.as_ref().is_some_and(|p| admin.contains(p)));
            failed.extend(admin.into_iter().map(|p| (p, why.clone())));
        }
        for (app, paths) in going {
            for piece in app.pieces.iter().filter(|p| !p.admin && paths.contains(&p.path)) {
                if piece.path.symlink_metadata().is_ok()
                    && let Err(why) = os::to_trash(&piece.path)
                {
                    failed.push((piece.path.clone(), why));
                }
            }
        }
        self.reweigh();
        failed
    }

    #[cfg(windows)]
    fn drop_app(&self, app: &App, _: &Path, _: &Held, _: &mut Vec<PathBuf>) -> Res<()> {
        os::uninstall(&app.id)
    }

    #[cfg(not(windows))]
    fn drop_app(&self, _: &App, path: &Path, held: &Held, admin: &mut Vec<PathBuf>) -> Res<()> {
        if held.terms.iter().any(|t| t.starts_with(path)) {
            return Err(t!("has an open terminal inside").into());
        }
        if os::to_trash(path).is_err() {
            // App từ App Store thuộc về hệ thống nên phải hỏi mật khẩu.
            admin.push(path.to_owned());
        }
        Ok(())
    }

    /// Đồ vừa bỏ vào Thùng rác thì phải hiện ở mục Thùng rác. Mục nào xoá được một phần thì cân lại.
    fn reweigh(&self) {
        let old: Vec<Junk> = lock(&self.seat).finds.iter().flat_map(|f| f.junk.clone()).collect();
        let has = lock(&self.seat).finds.is_some();
        if !has {
            return;
        }
        let trash = junk::trash(&user()).filter(|t| t.bytes >= MB);
        let mut seat = lock(&self.seat);
        let Some(finds) = &mut seat.finds else { return };
        finds.junk = old.into_iter().filter(|j| j.group != Group::Trash).chain(trash).collect();
        finds.junk.sort_by_key(|j| (j.group, std::cmp::Reverse(j.bytes)));
    }

    /// Từng dự án nặng bao nhiêu, nằm ở đâu. Chậm: phải đi hết các thư mục.
    pub fn projects(&self, projects: &[Project], live: &[String]) -> Vec<ProjectUse> {
        let all = usage::measure(projects, &user(), &self.home.join("worktrees"), live, crate::status::now());
        let listed = all.iter().flat_map(|p| &p.places).flat_map(|p| p.paths.clone()).collect();
        lock(&self.seat).listed = listed;
        all
    }

    /// Kiểm tra lại ngay trước khi xoá, vì mọi thứ có thể đã đổi từ lúc quét.
    fn may(&self, path: &Path, how: How, held: &Held) -> Res<How> {
        let found = self.junk_of(path).map(|j| (j.group, j.path));
        // Thùng rác của Windows gồm nhiều ổ, phải nhờ hệ thống dọn.
        if cfg!(windows) && matches!(found, Some((Group::Trash, _))) {
            return Ok(how);
        }
        let meta = std::fs::symlink_metadata(path).map_err(|_| t!("is no longer there"))?;
        let real = path.parent().and_then(|p| os::real(p).ok()).zip(path.file_name()).map(|(p, n)| p.join(n));
        if meta.is_symlink() || real.as_deref() != Some(path) {
            return Err(t!("is a link to another place").into());
        }
        if let Some(why) =
            held.terms.iter().any(|t| t.starts_with(path)).then_some(t!("has an open terminal inside"))
        {
            return Err(why.into());
        }
        if let Some((group, app)) = found
            && how == How::Clean
        {
            if group == Group::Apps && junk::is_open(&app) {
                return Err(junk::still_open().into());
            }
            let back = matches!(group, Group::Installers | Group::Backups);
            return Ok(if back { How::Trash } else { How::Forever });
        }
        // Ở trang Dự án: chỉ đúng những gì trang đó vừa kể.
        if how != How::Clean && lock(&self.seat).listed.contains(path) {
            let stamp = git::touched(&meta);
            if !meta.is_dir() && stamp + usage::LIVE > crate::status::now() {
                return Err(t!("changed just now, the session may be open").into());
            }
            let repo = known::kind(path).and_then(|_| repo_of(path));
            if repo.is_some_and(|r| held.terms.iter().any(|t| t.starts_with(&r))) {
                return Err(t!("the project has open terminals").into());
            }
            return Ok(how);
        }
        if how == How::Clean {
            let repo = repo_of(path).ok_or(t!("belongs to no git project"))?;
            if held.terms.iter().any(|t| t.starts_with(&repo)) {
                return Err(t!("the project has open terminals").into());
            }
            return match known::kind(path) {
                Some(_) if ignored_only(&repo, &[path.to_owned()]).contains(path) => Ok(How::Forever),
                _ => Err(t!("may not be possible to recreate").into()),
            };
        }
        if let Some(why) = guard::locked(path, &user()) {
            return Err(why.into());
        }
        if held.places.iter().any(|p| p.starts_with(path)) {
            return Err(t!("contains a project open in x-agents").into());
        }
        if how == How::Forever && meta.is_dir() && holds_repo(path) {
            return Err(t!("has a git repository inside, can only go to the Trash").into());
        }
        Ok(how)
    }
}

/// Những chỗ đang dùng.
#[derive(Default)]
pub struct Held {
    pub terms: Vec<PathBuf>,
    /// Dự án và worktree trong danh sách của x-agents.
    pub places: Vec<PathBuf>,
}

fn part(path: PathBuf, node: &Node, user: &Path) -> Part {
    let locked = guard::locked(&path, user).map(str::to_owned);
    let path = os::slashed(&path);
    Part { path, bytes: node.bytes, touched: node.touched, dir: !node.package, kind: node.kind, locked }
}

/// File không được nhớ lúc quét, nên đọc lại một thư mục khi có người xem nó.
fn files_in(dir: &Path, parts: &mut Vec<Part>, user: &Path) {
    let mut small = Part { path: dir.to_owned(), bytes: 0, touched: 0, dir: false, kind: None, locked: None };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(meta) = entry.metadata().ok().filter(std::fs::Metadata::is_file) else { continue };
        let (bytes, touched) = (os::weigh_file(&meta), git::touched(&meta));
        if bytes < WORTH {
            small.bytes += bytes;
            continue;
        }
        let path = os::slashed(&entry.path());
        let locked = guard::locked(&path, user).map(str::to_owned);
        parts.push(Part { path, bytes, touched, dir: false, kind: None, locked });
    }
    if small.bytes >= WORTH {
        small.locked = Some(t!("many small files").into());
        parts.push(small);
    }
}

fn repo_of(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).find(|p| p.join(".git").exists()).map(Path::to_owned)
}

/// Có kho git nào bên trong, nhìn sâu vài tầng là đủ thấy.
fn holds_repo(dir: &Path) -> bool {
    let mut open = vec![(dir.to_owned(), 0)];
    while let Some((dir, deep)) = open.pop() {
        if dir.join(".git").exists() {
            return true;
        }
        if deep < 6 {
            let inside = std::fs::read_dir(&dir).into_iter().flatten().flatten();
            let dirs = inside.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
            open.extend(
                dirs.filter(|e| !known::is_named(&e.file_name().to_string_lossy()))
                    .map(|e| (e.path(), deep + 1)),
            );
        }
    }
    false
}

/// Trong `paths`, những thư mục git bỏ qua hoàn toàn: không có file nào bên trong được git theo dõi.
fn ignored_only(repo: &Path, paths: &[PathBuf]) -> HashSet<PathBuf> {
    let rels: Vec<(String, &PathBuf)> = paths
        .iter()
        .filter_map(|p| Some((p.strip_prefix(repo).ok()?.to_string_lossy().replace('\\', "/"), p)))
        .collect();
    let names: Vec<String> = rels.iter().map(|(r, _)| format!("{r}/")).collect();
    let ignored = git::ignored(repo, &names);
    let Ok(tracked) = git::tracked_under(repo, rels.iter().map(|(r, _)| r.as_str())) else {
        return HashSet::new();
    };
    let clean = rels.iter().filter(|(r, _)| {
        ignored.contains(&format!("{r}/")) && !tracked.iter().any(|t| Path::new(t).starts_with(r))
    });
    clean.map(|(_, p)| (*p).clone()).collect()
}

fn finds(scan: &Scan, busy: &[PathBuf]) -> Finds {
    let user = user();
    // Hỏi Docker và Xcode mất vài giây, nên hỏi song song.
    let asked = {
        let user = user.clone();
        std::thread::spawn(move || [tools::docker(&user), tools::simulators(), tools::homebrew()].concat())
    };
    let apps = running::list();
    let raw = scan.look(|nodes, files| {
        let mut light: BTreeMap<PathBuf, Vec<Light>> = BTreeMap::new();
        for (id, node) in (0u32..).zip(nodes) {
            let Some(kind) = node.kind.filter(|_| node.bytes >= WORTH) else { continue };
            // Không có kho git thì không biết trong đó có gì là của riêng bạn.
            let Some(repo) = scan::up(nodes, id).find(|i| nodes[*i as usize].repo) else { continue };
            // Luôn viết bằng `/`, vì trang này có thể đang mở trên máy Mac.
            let at = |id| os::slashed(&scan::path_of(nodes, &scan.root, id));
            let (path, repo_path) = (at(id), at(repo));
            if !is_workplace(&repo_path, &user) {
                continue;
            }
            let touched = nodes[repo as usize].touched;
            let one = Light { path, repo: repo_path.clone(), kind, bytes: node.bytes, touched, kept: None };
            light.entry(repo_path).or_default().push(one);
        }
        let big = files.iter().map(|f| {
            let path = os::slashed(&scan::path_of(nodes, &scan.root, f.dir).join(&*f.name));
            let locked = guard::locked(&path, &user).map(str::to_owned);
            Part { path, bytes: f.bytes, touched: f.touched, dir: false, kind: None, locked }
        });
        let junk = junk::find(nodes, &scan.root, &user, &apps, crate::status::now());
        (light, big.collect::<Vec<_>>(), junk)
    });
    let Some((light, big, mut junk)) = raw else { return Finds::default() };
    if scan.root == whole() || user.starts_with(&scan.root) {
        junk.extend(asked.join().unwrap_or_default().into_iter().filter(|j| j.bytes >= MB));
        junk.sort_by_key(|j| (j.group, std::cmp::Reverse(j.bytes)));
    }
    let mut sure = Vec::new();
    for (repo, all) in light {
        let clean = ignored_only(&repo, &all.iter().map(|l| l.path.clone()).collect::<Vec<_>>());
        let open = busy.iter().any(|b| b.starts_with(&repo));
        for mut one in all.into_iter().filter(|l| clean.contains(&l.path)) {
            if open {
                one.kept = Some(t!("the project has open terminals").into());
            }
            sure.push(one);
        }
    }
    sure.sort_by_key(|l| std::cmp::Reverse(l.bytes));
    Finds { light: sure, big, junk }
}

/// Chỗ để mã nguồn. Thư mục ẩn ở nhà là của các chương trình (nvm, vscode…), xoá thư viện của chúng là hỏng.
fn is_workplace(repo: &Path, user: &Path) -> bool {
    // Ngoài thư mục nhà thì cùng luật với việc xoá file: ổ khác được, còn `/opt/homebrew` hay `/usr` thì không.
    let Ok(rel) = repo.strip_prefix(user) else {
        return guard::locked(&repo.join("x"), user).is_none();
    };
    let first = rel.iter().next().unwrap_or_default().to_string_lossy();
    let ours = (first == ".x-agents" || first == crate::paths::OLD_HOME)
        && rel.iter().nth(1).is_some_and(|n| n == "worktrees");
    ours || !(first.starts_with('.') || first == "Library" || first == "AppData" || first.is_empty())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    fn put(path: &Path, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7u8; size]).unwrap();
    }

    fn git(dir: &Path, args: &[&str]) {
        let id = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        git::git(dir, id.iter().chain(args)).unwrap();
    }

    fn wait(disks: &Disks) -> Look {
        for _ in 0..500 {
            let look = disks.look(None);
            if !look.busy {
                return look;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the scan never finished");
    }

    #[test]
    fn finds_what_can_go_and_leaves_the_rest() {
        const MB: usize = 1 << 20;
        // Phải nằm trong thư mục nhà: ngoài đó thì không gì được dọn.
        let dir = user().join(format!("x-agents-thu-o-dia-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = os::real(&dir).unwrap();
        let web = dir.join("web");
        put(&web.join("package.json"), 10);
        put(&web.join("src/a.ts"), 10);
        fs::write(web.join(".gitignore"), "node_modules\ndist\nbuild\nvendor\n").unwrap();
        git(&web, &["init", "-q"]);
        git(&web, &["add", "."]);
        git(&web, &["commit", "-qm", "first"]);
        put(&web.join("node_modules/x/i.js"), 3 * MB);
        fs::hard_link(web.join("node_modules/x/i.js"), web.join("node_modules/x/j.js")).unwrap();
        // Tên giống bản build nhưng có dữ liệu, hoặc không có bằng chứng, hoặc git vẫn theo dõi.
        put(&web.join("build/khach.sqlite"), 2 * MB);
        put(&web.join("vendor/x"), 2 * MB);
        put(&web.join("dist/a.js"), 2 * MB);
        git(&web, &["add", "-f", "dist/a.js"]);
        // Không có git thì không đoán.
        put(&dir.join("le/package.json"), 1);
        put(&dir.join("le/node_modules/a"), 2 * MB);
        put(&dir.join("phim.mp4"), 60_000_000);
        std::os::unix::fs::symlink("/usr", dir.join("lien-ket")).unwrap();

        let disks = Disks::new(dir.join(".x-agents"));
        disks.scan(Some(dir.clone()), vec![]).unwrap();
        let look = wait(&disks);
        assert!(look.volume.total > 0 && look.bytes > 60_000_000 && look.bytes < 80_000_000, "{look:?}");
        assert_eq!(look.parts[0].path, dir.join("phim.mp4"));
        assert_eq!(look.parts[1].path, web);
        let finds = disks.finds();
        let light: Vec<_> = finds.light.iter().map(|l| l.path.clone()).collect();
        assert_eq!(light, [web.join("node_modules")]);
        assert!((3 * MB as u64..4 * MB as u64).contains(&finds.light[0].bytes), "a hard link counts once");
        assert_eq!(finds.big.iter().map(|b| &b.path).collect::<Vec<_>>(), [&dir.join("phim.mp4")]);
        assert_eq!(disks.look(Some(web.join("src"))).here, web.join("src"));

        let held = Held { terms: vec![web.join("src")], places: vec![] };
        let gone = |paths: &[&Path], held: &Held| {
            let left = disks.remove(paths.iter().map(|p| p.to_path_buf()).collect(), How::Clean, held);
            left.into_iter().map(|(p, _)| p).collect::<Vec<_>>()
        };
        let modules = web.join("node_modules");
        assert_eq!(gone(&[&modules], &held), std::slice::from_ref(&modules), "wait when there is a terminal");
        let others =
            [web.join("build"), web.join("vendor"), web.join("dist"), web.join("src"), dir.join("phim.mp4")];
        let others: Vec<&Path> = others.iter().map(PathBuf::as_path).collect();
        assert_eq!(gone(&others, &Held::default()), others);
        assert!(gone(&[&modules], &Held::default()).is_empty());
        assert!(!modules.exists() && web.join("src/a.ts").exists());
        let after = disks.look(None);
        assert!(after.bytes + 3 * MB as u64 <= look.bytes && disks.finds().light.is_empty());
        for _ in 0..200 {
            if fs::read_dir(dir.join(".x-agents/dang-xoa")).unwrap().next().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(fs::read_dir(dir.join(".x-agents/dang-xoa")).unwrap().next().is_none(), "must really delete");
        fs::remove_dir_all(dir).unwrap();
    }
}
