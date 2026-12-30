//! Trang Ổ đĩa: quét, xem, chọn và xoá. Mọi việc nặng nằm ở daemon của máy đang xem, nên máy ở xa cũng dùng được.

use super::clean::bytes;
use super::*;
use crate::ask::ask;
use x_agents_core::disk::apps::App;
use x_agents_core::disk::{Finds, Group, How, Junk, Light, Look, Part, Place, ProjectUse, Tidy, Volume};
use x_agents_core::status::now;
use x_agents_lang::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tab {
    Overview,
    Junk,
    Apps,
    Projects,
    Trees,
    Big,
}

/// Những thứ đang chờ gỡ hoặc xoá: vẫn hiện là đang chọn, nhưng không bấm được nữa.
#[derive(Clone, Default)]
pub(crate) struct Leaving {
    pub paths: HashSet<PathBuf>,
    /// Mã những app đang gỡ ngay lúc này; các app còn lại đang xếp hàng.
    pub now: HashSet<String>,
}

/// Một lượt gỡ app. Mỗi phần tử của `queue` là một lần hỏi máy đó.
struct Round {
    machine: u16,
    queue: std::collections::VecDeque<Vec<(String, Vec<PathBuf>)>>,
    failed: Vec<(PathBuf, String)>,
    whole: u64,
    sizes: HashMap<PathBuf, u64>,
    store: bool,
}

/// Gộp danh sách file lớn theo cách nào.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    App,
    Sort,
    Nothing,
}

pub(crate) struct Disk {
    pub tab: Tab,
    pub machine: u16,
    /// `None` là chưa hỏi xong lần đầu.
    pub look: Option<Look>,
    pub finds: Finds,
    /// `None` là chưa tính xong.
    pub projects: Option<Vec<ProjectUse>>,
    /// `None` là chưa liệt kê xong.
    pub apps: Option<Vec<App>>,
    /// Hình thật của app, theo đường dẫn của nó.
    pub faces: HashMap<PathBuf, Arc<Image>>,
    /// Chỉ xem app không mở lâu hơn chừng này giây; `u64::MAX` là chỉ file sót.
    pub unused: u64,
    pub measuring: HashSet<Tab>,
    /// Nhóm rác và dự án đang mở ra xem.
    pub open: HashSet<String>,
    pub picked: HashSet<PathBuf>,
    /// Lọc file lớn: từ bao nhiêu byte, và không đụng tới bao nhiêu giây.
    pub least: u64,
    pub idle: u64,
    pub by: By,
    /// Chỉ xem app mang tên này, khi tới từ mục File lớn.
    pub named: Option<String>,
    pub leaving: Leaving,
    /// Đã bấm xoá hẳn một lần, chờ bấm lần nữa.
    pub sure: bool,
    pub removing: bool,
    /// Lần xoá vừa rồi: lấy lại bao nhiêu, còn lại cái gì.
    pub result: Option<String>,
    pub error: Option<String>,
    /// Lịch tự dọn của máy đang xem; daemon bản cũ thì không có.
    pub tidy: Option<Tidy>,
    at: Option<PathBuf>,
    /// Đã nhờ xem lại những chỗ mới đổi.
    asked: bool,
    /// Vừa gỡ app: số cũ chắc chắn sai, dù mới quét.
    stale: bool,
    _poll: Option<Task<()>>,
}

/// Một dòng xoá được, đến từ đâu cũng vẽ và chọn như nhau.
pub(crate) struct Item<'a> {
    pub name: String,
    pub about: String,
    pub path: &'a Path,
    /// Trống là không xoá được.
    pub paths: &'a [PathBuf],
    pub bytes: u64,
    pub touched: u64,
    /// Vì sao không xoá được, hoặc sẽ mất gì.
    pub note: Option<&'a str>,
    /// App của nó đang mở, sẽ phải đóng.
    pub open: bool,
    /// Nên dọn: chọn sẵn.
    pub ready: bool,
}

/// Một nhóm rác.
pub(crate) struct Heap<'a> {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub items: Vec<Item<'a>>,
}

fn heaps() -> Vec<(Group, &'static str, &'static str, &'static str)> {
    vec![
        (
            Group::Apps,
            "app",
            t!("App caches"),
            t!("Apps recreate them when needed. The next launch may be a little slower."),
        ),
        (
            Group::Tools,
            "cong-cu",
            t!("Developer tool downloads"),
            t!("The next install has to download them again."),
        ),
        (
            Group::Logs,
            "nhat-ky",
            t!("Logs and crash reports"),
            t!("Only useful for finding out why an app failed."),
        ),
        (
            Group::System,
            "he-thong",
            t!("System caches"),
            t!("Shared by the whole machine. The system will ask for administrator rights once."),
        ),
        (Group::Trash, "rac", t!("Trash"), t!("Things you already threw away that still take up space.")),
        (
            Group::Installers,
            "bo-cai",
            t!("Downloaded installers"),
            t!("Older than a week, in your Downloads folder."),
        ),
        (
            Group::Models,
            "to",
            t!("AI models and virtual machines"),
            t!("Very large, but slow to download again or holding data."),
        ),
        (Group::Backups, "sao-luu", t!("Phone backups"), t!("Make sure you have another copy.")),
    ]
}

fn of_junk(j: &Junk) -> Item<'_> {
    Item {
        name: j.name.clone(),
        about: String::new(),
        path: &j.path,
        paths: &j.paths,
        bytes: j.bytes,
        touched: j.touched,
        note: j.kept.as_deref().or(j.note.as_deref()),
        open: j.open.is_some(),
        ready: j.is_ready(),
    }
}

impl Disk {
    pub fn new(tab: Tab, machine: u16) -> Self {
        Self {
            tab,
            machine,
            look: None,
            finds: Finds::default(),
            projects: None,
            apps: None,
            faces: HashMap::new(),
            unused: 0,
            measuring: HashSet::new(),
            open: HashSet::new(),
            picked: HashSet::new(),
            least: 0,
            idle: 0,
            by: By::App,
            named: None,
            leaving: Leaving::default(),
            sure: false,
            removing: false,
            result: None,
            error: None,
            tidy: None,
            at: None,
            asked: false,
            stale: false,
            _poll: None,
        }
    }

    pub fn is_scanned(&self) -> bool {
        self.look.as_ref().is_some_and(|l| l.root.is_some() && !l.busy)
    }

    /// Mọi thứ rác của máy, nhóm nặng nhất đứng đầu trong hai phần: dọn thoải mái, rồi tới phần cần xem kỹ.
    pub fn heaps(&self) -> Vec<Heap<'_>> {
        let light = self.finds.light.iter().map(|l| Item {
            name: l.path.strip_prefix(&l.repo).unwrap_or(&l.path).display().to_string(),
            about: folder_name(&l.repo),
            path: &l.path,
            paths: if l.kept.is_none() { std::slice::from_ref(&l.path) } else { &[] },
            bytes: l.bytes,
            touched: l.touched,
            note: l.kept.as_deref(),
            open: false,
            ready: is_idle(l),
        });
        let mut all = vec![Heap {
            key: "du-an",
            name: t!("Project dependencies and builds"),
            about: t!("Source code is not touched. Projects idle for more than 7 days are \
             preselected; they need an install or a build before you use them again."),
            items: light.collect(),
        }];
        all.extend(heaps().iter().map(|&(group, key, name, about)| Heap {
            key,
            name,
            about,
            items: self.finds.junk.iter().filter(|j| j.group == group).map(of_junk).collect(),
        }));
        all.retain(|h| !h.items.is_empty());
        all.sort_by_key(|h| (!h.items.iter().any(|i| i.ready), std::cmp::Reverse(h.bytes())));
        all
    }

    /// Tổng những thứ nên dọn.
    pub fn ready_bytes(&self) -> u64 {
        self.heaps().iter().flat_map(|h| &h.items).filter(|i| i.ready).map(|i| i.bytes).sum()
    }

    fn ready_paths(&self) -> HashSet<PathBuf> {
        let heaps = self.heaps();
        let ready = heaps.iter().flat_map(|h| &h.items).filter(|i| i.ready);
        ready.flat_map(|i| i.paths.to_vec()).collect()
    }

    pub fn has(&self, paths: &[PathBuf]) -> bool {
        paths.first().is_some_and(|p| self.picked.contains(p) || self.is_leaving(p))
    }

    pub fn is_leaving(&self, path: &Path) -> bool {
        self.leaving.paths.contains(path)
    }

    /// Các app hợp với bộ lọc đang chọn.
    pub fn shown_apps(&self) -> impl Iterator<Item = &App> {
        let old = now().saturating_sub(self.unused);
        let named = self.named.as_ref().map(|n| x_agents_core::fold::fold(n));
        let fits = move |a: &&App| {
            named.as_ref().is_none_or(|n| {
                let own = x_agents_core::fold::fold(&a.name);
                own.contains(n) || n.contains(&own)
            })
        };
        self.apps.iter().flatten().filter(fits).filter(move |a| match self.unused {
            0 => true,
            u64::MAX => a.path.is_none(),
            _ => a.path.is_some() && a.used > 0 && a.used < old,
        })
    }

    fn app_paths(&self) -> impl Iterator<Item = (&PathBuf, u64)> {
        self.apps.iter().flatten().flat_map(|a| {
            a.path.iter().map(|p| (p, a.bytes)).chain(a.pieces.iter().map(|p| (&p.path, p.bytes)))
        })
    }

    /// Những app sẽ phải đóng nếu làm theo các mục đang chọn.
    pub fn to_close(&self) -> Vec<String> {
        let mut names: Vec<String> = match self.tab {
            Tab::Junk => {
                let all = self.finds.junk.iter().filter(|j| self.has(&j.paths));
                all.filter_map(|j| j.open.clone()).collect()
            }
            Tab::Apps => {
                let all = self.apps.iter().flatten().filter(|a| a.open);
                all.filter(|a| a.path.as_ref().is_some_and(|p| self.picked.contains(p)))
                    .map(|a| a.name.clone())
                    .collect()
            }
            _ => Vec::new(),
        };
        names.sort();
        names.dedup();
        names
    }

    fn places(&self) -> impl Iterator<Item = &Place> {
        self.projects.iter().flatten().flat_map(|p| &p.places)
    }

    /// Những file xoá được từ đây.
    pub fn big(&self) -> impl Iterator<Item = &Part> {
        self.big_all().filter(|b| b.locked.is_none())
    }

    /// Máy kia có cho biết file nào của app nào không.
    pub fn knows_owners(&self) -> bool {
        self.finds.big.iter().any(|b| b.fate.is_some())
    }

    /// Cả những file của app và của hệ thống, chỉ để xem.
    pub fn big_all(&self) -> impl Iterator<Item = &Part> {
        let old = now().saturating_sub(self.idle);
        let fits = move |b: &&Part| b.bytes >= self.least && (self.idle == 0 || b.touched < old);
        self.finds.big.iter().filter(fits)
    }

    /// Dung lượng của những mục đang chọn trong tab này.
    pub fn picked_bytes(&self) -> u64 {
        let of = |path: &Path, bytes: u64| if self.picked.contains(path) { bytes } else { 0 };
        match self.tab {
            Tab::Junk => {
                let heaps = self.heaps();
                heaps.iter().flat_map(|h| &h.items).filter(|i| self.has(i.paths)).map(|i| i.bytes).sum()
            }
            Tab::Apps => self.app_paths().filter(|(p, _)| self.picked.contains(*p)).map(|(_, b)| b).sum(),
            Tab::Projects => self.places().filter(|p| self.has(&p.paths)).map(|p| p.bytes).sum(),
            Tab::Big => self.big().map(|p| of(&p.path, p.bytes)).sum(),
            _ => self.look.iter().flat_map(|l| &l.parts).map(|p| of(&p.path, p.bytes)).sum(),
        }
    }
}

impl Heap<'_> {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }
}

/// "C:/…": máy đó chạy Windows.
pub(crate) fn is_windows(path: &Path) -> bool {
    x_agents_core::scope::plain(path).to_string_lossy().chars().nth(1) == Some(':')
}

pub(crate) fn is_idle(light: &Light) -> bool {
    light.is_idle(now())
}

impl Root {
    fn disk_mut(&mut self) -> Option<&mut Disk> {
        self.clean.as_mut().map(|p| &mut p.disk)
    }

    pub(crate) fn show_disk_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        if disk.tab == tab {
            return;
        }
        (disk.tab, disk.sure, disk.result) = (tab, false, None);
        disk.picked.clear();
        disk.named = None;
        match tab {
            Tab::Junk => {
                self.pick_ready(cx);
                self.tidy(None, cx);
            }
            Tab::Projects | Tab::Apps => self.measure_tab(tab, false, cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn new_disk(&self, tab: Tab, machine: u16) -> Disk {
        let mut disk = Disk::new(tab, machine);
        if let Some(leaving) = self.leaving.get(&machine) {
            (disk.leaving, disk.removing) = (leaving.clone(), true);
        }
        disk
    }

    fn set_leaving(&mut self, machine: u16, leaving: Option<Leaving>) {
        if let Some(disk) = self.disk_mut().filter(|d| d.machine == machine) {
            (disk.removing, disk.leaving) = (leaving.is_some(), leaving.clone().unwrap_or_default());
        }
        match leaving {
            Some(leaving) => self.leaving.insert(machine, leaving),
            None => self.leaving.remove(&machine),
        };
    }

    /// Từ một file lớn tới app của nó, để gỡ.
    pub(crate) fn show_app(&mut self, name: String, cx: &mut Context<Self>) {
        self.show_disk_tab(Tab::Apps, cx);
        if let Some(disk) = self.disk_mut() {
            (disk.named, disk.unused) = (Some(name), 0);
        }
    }

    pub(crate) fn show_all_apps(&mut self, cx: &mut Context<Self>) {
        if let Some(disk) = self.disk_mut() {
            disk.named = None;
        }
        cx.notify();
    }

    pub(crate) fn sort_big(&mut self, by: By, cx: &mut Context<Self>) {
        if let Some(disk) = self.disk_mut() {
            disk.by = by;
        }
        cx.notify();
    }

    pub(crate) fn show_disk_of(&mut self, machine: u16, cx: &mut Context<Self>) {
        let Some((tab, old)) = self.disk_mut().map(|d| (d.tab, d.machine)) else { return };
        if old != machine {
            let disk = self.new_disk(tab, machine);
            if let Some(page) = &mut self.clean {
                page.disk = disk;
            }
            self.poll_disk(cx);
            self.measure_again(false, cx);
        }
    }

    /// Tính mục Dự án hoặc Ứng dụng; chỉ khi đang xem mục đó. `again` là tính lại dù đã có số.
    pub(crate) fn measure_tab(&mut self, tab: Tab, again: bool, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| d.tab == tab) else { return };
        let (request, has) = match tab {
            Tab::Projects => (Request::DiskProjects, disk.projects.is_some()),
            Tab::Apps => (Request::DiskApps, disk.apps.is_some()),
            _ => return,
        };
        if (has && !again) || disk.measuring.contains(&tab) {
            return;
        }
        let machine = disk.machine;
        let Some(client) = self.client_on(machine).cloned() else { return };
        if let Some(disk) = self.disk_mut() {
            disk.measuring.insert(tab);
        }
        cx.spawn(async move |this, cx| {
            // Danh sách lần trước hiện ra ngay, số mới tính xong thì thay vào.
            if !has && let Ok(Reply::DiskLast { kept }) = ask(&client, Request::DiskLast).await {
                let _ = this.update(cx, |this, cx| {
                    let Some(disk) = this.disk_mut().filter(|d| d.machine == machine) else { return };
                    disk.apps = disk.apps.take().or(kept.apps);
                    disk.projects = disk.projects.take().or(kept.projects);
                    cx.notify();
                });
            }
            let said = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                let Some(disk) = this.disk_mut().filter(|d| d.machine == machine) else { return };
                disk.measuring.remove(&tab);
                match said {
                    Ok(Reply::DiskProjects { projects }) => disk.projects = Some(projects),
                    Ok(Reply::DiskApps { apps }) => {
                        disk.apps = Some(apps);
                        #[cfg(unix)]
                        this.load_faces(cx);
                    }
                    Ok(_) => {}
                    Err(why) => disk.result = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Hình thật của từng app. App ở máy khác thì không đọc được, vẫn dùng chữ cái.
    #[cfg(unix)]
    fn load_faces(&mut self, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| d.machine == 0) else { return };
        let all: Vec<PathBuf> = disk.apps.iter().flatten().filter_map(|a| a.path.clone()).collect();
        let work = cx.background_spawn(async move {
            let face = |p: PathBuf| {
                let png = x_agents_core::disk::face::face(&p)?;
                Some((p, Arc::new(Image::from_bytes(ImageFormat::Png, png))))
            };
            all.into_iter().filter_map(face).collect::<HashMap<_, _>>()
        });
        cx.spawn(async move |this, cx| {
            let faces = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(disk) = this.disk_mut() {
                    disk.faces = faces;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Tính lại mục đang xem.
    pub(super) fn measure_again(&mut self, again: bool, cx: &mut Context<Self>) {
        if let Some(tab) = self.disk_mut().map(|d| d.tab) {
            self.measure_tab(tab, again, cx);
        }
    }

    pub(crate) fn filter_apps(&mut self, unused: u64, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        (disk.unused, disk.sure) = (unused, false);
        disk.picked.clear();
        cx.notify();
    }

    /// Gỡ các app đang chọn cùng những phần đi kèm.
    pub(crate) fn remove_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| !d.removing && !d.picked.is_empty()) else { return };
        if !disk.sure {
            disk.sure = true;
            return cx.notify();
        }
        let sizes: HashMap<PathBuf, u64> = disk.app_paths().map(|(p, b)| (p.clone(), b)).collect();
        let apps: Vec<(String, Vec<PathBuf>)> = (disk.apps.iter().flatten())
            .map(|a| {
                let all = a.path.iter().chain(a.pieces.iter().map(|p| &p.path));
                (a.id.clone(), all.filter(|p| disk.picked.contains(*p)).cloned().collect())
            })
            .filter(|(_, paths): &(_, Vec<_>)| !paths.is_empty())
            .collect();
        let store = apps.iter().any(|(id, _)| id.starts_with("s:"));
        let (machine, whole) = (disk.machine, disk.picked_bytes());
        let paths = std::mem::take(&mut disk.picked);
        (disk.sure, disk.result) = (false, None);
        // Windows gọi trình gỡ của từng app, nên hỏi từng cái để cái nào xong thì biến mất ngay. Máy Mac thì gộp
        // một lần, để chỉ phải hỏi mật khẩu một lần.
        let queue = match apps.iter().any(|(_, p)| p.iter().any(|p| is_windows(p))) {
            true => apps.into_iter().map(|a| vec![a]).collect(),
            false => [apps].into(),
        };
        self.set_leaving(machine, Some(Leaving { paths, now: HashSet::new() }));
        self.next_app(Round { machine, queue, failed: Vec::new(), whole, sizes, store }, window, cx);
    }

    fn next_app(&mut self, mut round: Round, window: &mut Window, cx: &mut Context<Self>) {
        let machine = round.machine;
        let Some(apps) = round.queue.pop_front() else {
            self.set_leaving(machine, None);
            let store = round.store;
            let say = move |done| {
                if store {
                    t!("Uninstalled {done}. Data of Microsoft Store apps is gone for \
                     good, the rest is in the Trash.")
                } else {
                    t!("Uninstalled {done}. Everything is in the Trash; empty it to \
                     free the space.")
                }
            };
            self.removed(machine, Ok(round.failed), round.whole, &round.sizes, say, cx);
            return self.check_again(cx);
        };
        let mut leaving = self.leaving.get(&machine).cloned().unwrap_or_default();
        leaving.now = apps.iter().map(|(id, _)| id.clone()).collect();
        self.set_leaving(machine, Some(leaving.clone()));
        cx.notify();
        let request = Request::AppsRemove { apps: apps.clone() };
        self.ask_on(machine, request, window, cx, move |this, result, window, cx| {
            let left = match result {
                Ok(Reply::DiskLeft { failed }) => failed,
                Ok(_) => Vec::new(),
                Err(why) => {
                    apps.iter().filter_map(|(_, p)| Some((p.first()?.clone(), why.clone()))).collect()
                }
            };
            for (id, paths) in &apps {
                leaving.paths.retain(|p| !paths.contains(p));
                let gone = !paths.iter().any(|p| left.iter().any(|(l, _)| l == p));
                if let Some(disk) = this.disk_mut().filter(|d| gone && d.machine == machine) {
                    let whole = |a: &App| a.path.as_ref().is_none_or(|p| paths.contains(p));
                    disk.apps.iter_mut().for_each(|all| all.retain(|a| a.id != *id || !whole(a)));
                }
            }
            round.failed.extend(left);
            this.set_leaving(machine, Some(leaving));
            this.next_app(round, window, cx);
        });
    }

    /// Báo kết quả một lần xoá rồi xem lại các con số.
    fn removed(
        &mut self,
        machine: u16,
        result: Result<Vec<(PathBuf, String)>, String>,
        whole: u64,
        sizes: &HashMap<PathBuf, u64>,
        say: impl Fn(String) -> String,
        cx: &mut Context<Self>,
    ) {
        // Trong lúc chờ, người dùng có thể đã chuyển sang xem máy khác.
        let Some(disk) = self.disk_mut().filter(|d| d.machine == machine) else { return cx.notify() };
        match result {
            Ok(failed) => {
                let left: u64 = failed.iter().filter_map(|(p, _)| sizes.get(p)).sum();
                let done = whole.saturating_sub(left);
                let mut said = if done > 0 || failed.is_empty() {
                    say(bytes(done))
                } else {
                    t!("Nothing could be deleted.").into()
                };
                // Cùng một lý do thì chỉ nói một lần.
                let mut whys: Vec<(&String, Vec<String>)> = Vec::new();
                for (path, why) in &failed {
                    match whys.iter_mut().find(|(w, _)| *w == why) {
                        Some((_, names)) => names.push(folder_name(path)),
                        None => whys.push((why, vec![folder_name(path)])),
                    }
                }
                for (why, names) in whys.iter().take(5) {
                    let more =
                        if names.len() > 3 { t!(" and {} more", names.len() - 3) } else { String::new() };
                    let names: Vec<_> = names.iter().take(3).map(String::as_str).collect();
                    said += &t!("\nLeft over: {}{more}: {why}.", names.join(", "));
                }
                disk.result = Some(said);
            }
            Err(why) => disk.result = Some(why),
        }
        self.poll_disk(cx);
        self.measure_again(true, cx);
        // Phần xoá thật còn chạy phía sau: lát nữa xem lại thì chỗ trống mới đúng.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| this.poll_disk(cx));
        })
        .detach();
        cx.notify();
    }

    /// Mở thẳng tới một dự án, từ menu chuột phải.
    pub(crate) fn open_project_use(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.projects.iter().find(|p| p.id == id).map_or(0, |p| machine_of_path(&p.path));
        self.open_clean(Tab::Projects, window, cx);
        self.show_disk_of(machine, cx);
        if let Some(disk) = self.disk_mut() {
            disk.open.insert(id.to_owned());
        }
    }

    pub(crate) fn toggle_disk(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        if !disk.open.remove(key) {
            disk.open.insert(key.to_owned());
        }
        cx.notify();
    }

    /// Chọn hoặc bỏ chọn cả loạt.
    pub(crate) fn pick_paths(&mut self, paths: Vec<PathBuf>, on: bool, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| !d.removing) else { return };
        for path in paths {
            if on {
                disk.picked.insert(path);
            } else {
                disk.picked.remove(&path);
            }
        }
        (disk.sure, disk.result) = (false, None);
        cx.notify();
    }

    /// Phiên AI cũ hơn 30 ngày của mọi dự án.
    pub(crate) fn pick_old_talks(&mut self, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        let old: Vec<PathBuf> = disk.places().filter(|p| p.old).flat_map(|p| p.paths.clone()).collect();
        self.pick_paths(old, true, cx);
    }

    /// Hỏi, hoặc đổi, lịch tự dọn.
    pub(crate) fn tidy(&mut self, days: Option<u32>, cx: &mut Context<Self>) {
        let Some(machine) = self.disk_mut().map(|d| d.machine) else { return };
        let Some(client) = self.client_on(machine).cloned() else { return };
        let request = days.map_or(Request::TidyGet, |days| Request::TidySet { days });
        cx.spawn(async move |this, cx| {
            let said = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                let Some(disk) = this.disk_mut().filter(|d| d.machine == machine) else { return };
                match said {
                    Ok(Reply::Tidy { tidy }) => disk.tidy = Some(tidy),
                    Err(why) if days.is_some() => disk.result = Some(why),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Nhờ máy đó xem lại những chỗ đã đổi, trong lúc vẫn hiện số cũ.
    fn check_again(&mut self, cx: &mut Context<Self>) {
        if let Some(disk) = self.disk_mut() {
            (disk.asked, disk.stale) = (false, true);
        }
        self.poll_disk(cx);
    }

    /// Hỏi mãi cho tới khi quét xong. Bắt đầu lại thì vòng cũ tự dừng.
    pub(crate) fn poll_disk(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.disk_mut().map(|d| d.machine) else { return };
        if self.disk_mut().is_some_and(|d| d.tidy.is_none()) {
            self.tidy(None, cx);
        }
        let Some(client) = self.client_on(machine).cloned() else { return };
        let poll = cx.spawn(async move |this, cx| {
            // Danh sách đang hiện là của lần quét nào; quét xong lần khác mới phải lấy lại.
            let mut shown = None;
            loop {
                let Ok(at) = this.update(cx, |this, _| this.disk_mut().and_then(|d| d.at.clone())) else {
                    return;
                };
                let look = ask(&client, Request::DiskLook { path: at }).await;
                let finds = match &look {
                    Ok(Reply::Disk { look })
                        if look.root.is_some() && !look.busy && shown != Some(look.at) =>
                    {
                        shown = Some(look.at);
                        ask(&client, Request::DiskFinds).await.ok()
                    }
                    _ => None,
                };
                let next = this.update(cx, |this, cx| {
                    if let Ok(Reply::Disk { look }) = &look {
                        this.volumes.insert(machine, look.volume);
                    }
                    let Some(disk) = this.disk_mut() else { return (false, false) };
                    match look {
                        Ok(Reply::Disk { look }) => {
                            disk.at = look.root.as_ref().map(|_| look.here.clone()).filter(|_| !look.busy);
                            disk.look = Some(look);
                        }
                        Ok(_) => {}
                        Err(why) => disk.error = Some(why),
                    }
                    if let Some(Reply::DiskFinds { finds }) = finds {
                        // Người dùng chưa tự chọn gì thì chọn sẵn lại theo số mới.
                        let ready = disk.ready_paths();
                        let own = disk.picked != ready && disk.finds != Finds::default();
                        disk.finds = finds;
                        if disk.tab == Tab::Junk && !own {
                            this.pick_ready(cx);
                        }
                    }
                    cx.notify();
                    let Some(disk) = this.disk_mut() else { return (false, false) };
                    let Some(look) = &disk.look else { return (false, false) };
                    // Số lấy từ sổ ra: nhờ xem lại một lần. Bản cũ không có sổ thì thôi.
                    let old = !look.busy
                        && look.root.is_some()
                        && look.at.is_some_and(|at| disk.stale || at + 60 < now());
                    let ask = old && !std::mem::replace(&mut disk.asked, true);
                    disk.stale &= !ask;
                    (look.busy || look.checking || ask, ask)
                });
                match next {
                    Ok((_, true)) => drop(ask(&client, Request::DiskRefresh).await),
                    Ok((true, _)) => {}
                    _ => return,
                }
                cx.background_executor().timer(Duration::from_millis(250)).await;
            }
        });
        if let Some(disk) = self.disk_mut() {
            disk._poll = Some(poll);
        }
    }

    /// `root` trống là cả máy.
    pub(crate) fn scan_disk(&mut self, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        let (tab, machine) = (disk.tab, disk.machine);
        let mut fresh = self.new_disk(tab, machine);
        // Vừa bảo quét lại hết rồi.
        fresh.asked = true;
        if let Some(page) = &mut self.clean {
            page.disk = fresh;
        }
        self.ask_on(machine, Request::DiskScan { root }, window, cx, |this, result, _, cx| {
            match (result, this.disk_mut()) {
                (Err(why), Some(disk)) => disk.error = Some(why),
                _ => this.poll_disk(cx),
            }
            cx.notify();
        });
        cx.notify();
    }

    /// Chọn thư mục khác để quét, chỉ có trên máy này.
    pub(crate) fn scan_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("Scan").into()),
        };
        let picked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let _ =
                this.update_in(cx, |this, window, cx| this.scan_disk(paths.into_iter().next(), window, cx));
        })
        .detach();
    }

    pub(crate) fn open_disk_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        disk.at = Some(path);
        disk.picked.clear();
        disk.sure = false;
        self.poll_disk(cx);
    }

    pub(crate) fn pick_disk(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| !d.removing) else { return };
        if !disk.picked.remove(path) {
            disk.picked.insert(path.to_owned());
        }
        (disk.sure, disk.result) = (false, None);
        cx.notify();
    }

    /// Mọi thứ nên dọn.
    pub(crate) fn pick_ready(&mut self, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        (disk.picked, disk.sure) = (disk.ready_paths(), false);
        cx.notify();
    }

    pub(crate) fn filter_big(&mut self, least: u64, idle: u64, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut() else { return };
        (disk.least, disk.idle, disk.sure) = (least, idle, false);
        // Mục bị lọc khỏi mắt thì không được nằm lại trong danh sách xoá.
        let seen: HashSet<PathBuf> = disk.big().map(|b| b.path.clone()).collect();
        disk.picked.retain(|p| seen.contains(p));
        cx.notify();
    }

    pub(crate) fn remove_disk(&mut self, how: How, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk_mut().filter(|d| !d.removing && !d.picked.is_empty()) else { return };
        if how != How::Trash && !disk.sure {
            disk.sure = true;
            return cx.notify();
        }
        let (machine, whole) = (disk.machine, disk.picked_bytes());
        // Một dòng có thể gồm nhiều file: chia đều để biết còn sót bao nhiêu.
        let share = |paths: &[PathBuf], bytes: u64| {
            let each = bytes / paths.len().max(1) as u64;
            paths.iter().map(|p| (p.clone(), each)).collect::<Vec<_>>()
        };
        let sizes: HashMap<PathBuf, u64> = (disk.heaps().iter().flat_map(|h| &h.items))
            .flat_map(|i| share(i.paths, i.bytes))
            .chain(disk.places().flat_map(|p| share(&p.paths, p.bytes)))
            .chain(disk.finds.big.iter().map(|b| (b.path.clone(), b.bytes)))
            .chain(disk.look.iter().flat_map(|l| &l.parts).map(|p| (p.path.clone(), p.bytes)))
            .collect();
        let paths: Vec<PathBuf> = disk.picked.drain().collect();
        (disk.sure, disk.result) = (false, None);
        let leaving = Leaving { paths: paths.iter().cloned().collect(), now: HashSet::new() };
        self.set_leaving(machine, Some(leaving));
        cx.notify();
        self.ask_on(machine, Request::DiskRemove { paths, how }, window, cx, move |this, result, _, cx| {
            let say = |done: String| match how {
                How::Trash => t!("Moved {done} to the Trash. Empty it to free the space."),
                How::Clean => t!("Cleaned {done}."),
                How::Forever => t!("Deleted {done}."),
            };
            let result = result.map(|said| match said {
                Reply::DiskLeft { failed } => failed,
                _ => Vec::new(),
            });
            this.set_leaving(machine, None);
            this.removed(machine, result, whole, &sizes, say, cx);
        });
    }

    /// Xem ổ còn bao nhiêu, lúc mới nối và mỗi 10 phút, để nhắc khi sắp đầy.
    pub(crate) fn watch_volume(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let ask = Request::DiskLook { path: None };
        self.ask_on(machine, ask, window, cx, move |this, result, window, cx| {
            // Daemon bản cũ không biết trả lời thì thôi.
            let Ok(Reply::Disk { look }) = result else { return };
            if this.volumes.insert(machine, look.volume) != Some(look.volume) {
                cx.notify();
            }
            let again = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(600)).await;
                let _ = this.update_in(cx, |this, window, cx| this.watch_volume(machine, window, cx));
            });
            this.volume_watch.insert(machine, again);
        });
    }

    pub(crate) fn low_volume(&self, machine: u16) -> Option<Volume> {
        self.volumes.get(&machine).copied().filter(Volume::is_low)
    }
}
