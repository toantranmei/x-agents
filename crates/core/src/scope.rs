//! Nhiều máy trong một app: mỗi máy đánh số terminal, dự án, thư mục của riêng nó, nên phải thêm tên
//! máy vào trước khi app thấy, và bỏ ra trước khi gửi đi. Phần còn lại của app coi mọi thứ như một máy.

use crate::proto::{Event, Reply, Request, TermId};
use std::path::{Path, PathBuf};

const SHIFT: u32 = 48;
const PREFIX: &str = "/ssh:";

/// Máy số 0 là máy này, không thêm gì.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    pub machine: u16,
}

/// Yêu cầu nhắm tới máy nào, theo thứ nó nhắc tới.
pub fn machine_of(request: &Request) -> Option<u16> {
    let found = std::cell::Cell::new(None);
    request.clone().visit(
        &mut |id| found.set(Some(machine_of_term(*id))),
        &mut |path| found.set(found.get().or(Some(machine_of_path(path)))),
        &mut |project| found.set(found.get().or(Some(machine_of_project(project)))),
    );
    found.get()
}

pub fn machine_of_term(id: TermId) -> u16 {
    // Bit cao nhất dành cho ô không phải terminal của app.
    ((id >> SHIFT) & 0x7fff) as u16
}

pub fn machine_of_path(path: &Path) -> u16 {
    let name = path.to_str().and_then(|p| p.strip_prefix(PREFIX)).and_then(|p| p.split('/').next());
    name.and_then(|n| n.parse().ok()).unwrap_or(0)
}

pub fn machine_of_project(id: &str) -> u16 {
    id.split_once(':').and_then(|(n, _)| n.parse().ok()).unwrap_or(0)
}

/// Đường dẫn thật trên máy của nó, để hiện cho người đọc.
pub fn plain(path: &Path) -> &Path {
    let Some(rest) = path.to_str().and_then(|p| p.strip_prefix(PREFIX)) else { return path };
    let own = rest.find('/').map_or("/", |at| &rest[at..]);
    // `/C:/Users`: máy kia chạy Windows.
    let drive = matches!(own.as_bytes(), [b'/', letter, b':', ..] if letter.is_ascii_alphabetic());
    Path::new(if drive { &own[1..] } else { own })
}

impl Scope {
    pub fn is_local(&self) -> bool {
        self.machine == 0
    }

    pub fn term(&self, id: TermId) -> TermId {
        id | (u64::from(self.machine) << SHIFT)
    }

    pub fn path(&self, path: &Path) -> PathBuf {
        if self.is_local() {
            return path.to_owned();
        }
        let path = path.to_string_lossy();
        let gap = if path.starts_with('/') { "" } else { "/" };
        PathBuf::from(format!("{PREFIX}{}{gap}{path}", self.machine))
    }

    fn project(&self, id: &str) -> String {
        if self.is_local() { id.to_owned() } else { format!("{}:{id}", self.machine) }
    }

    /// Bỏ phần tên máy trước khi gửi.
    pub fn outgoing(&self, request: &mut Request) {
        if !self.is_local() {
            request.visit(
                &mut |id| *id = strip_term(*id),
                // Windows nối đường dẫn bằng `\`, còn máy kia có thể là Mac.
                &mut |path| *path = plain(&crate::os::slashed(path)).to_owned(),
                &mut |project| {
                    *project = project.split_once(':').map_or(project.clone(), |(_, id)| id.into())
                },
            );
        }
    }

    pub fn reply(&self, reply: &mut Reply) {
        if !self.is_local() {
            reply.visit(
                &mut |id| *id = self.term(*id),
                &mut |path| *path = self.path(path),
                &mut |project| *project = self.project(project),
            );
        }
    }

    pub fn event(&self, event: &mut Event) {
        if !self.is_local() {
            event.visit(&mut |id| *id = self.term(*id), &mut |path| *path = self.path(path));
        }
    }
}

/// Kể cả đường dẫn Windows khi máy này không phải Windows.
fn is_whole(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    matches!(bytes, [b'/' | b'\\', ..]) || matches!(bytes, [c, b':', ..] if c.is_ascii_alphabetic())
}

pub fn strip_term(id: TermId) -> TermId {
    id & ((1 << SHIFT) - 1)
}

type OnTerm<'a> = &'a mut dyn FnMut(&mut TermId);
type OnPath<'a> = &'a mut dyn FnMut(&mut PathBuf);
type OnProject<'a> = &'a mut dyn FnMut(&mut String);

// Liệt kê đủ mọi trường hợp, không dùng `_`: thêm lệnh mới mà quên ở đây thì không biên dịch được.
impl Request {
    fn visit(&mut self, term: OnTerm, path: OnPath, project: OnProject) {
        use Request::*;
        match self {
            Hello { .. }
            | Usage
            | UsageAsk { .. }
            | UsageRefill { .. }
            | DiskFinds
            | DiskRefresh
            | DiskLast
            | DiskProjects
            | DiskApps
            | DiskClose
            | AwakeSet { .. }
            | GuidesGet
            | ToolsFind
            | LoginsFind
            | LoginDo { .. }
            | GuideSet { .. }
            | TidyGet
            | TidySet { .. }
            | ColorsSet { .. }
            | TermList
            | AgentsFind
            | FilePut { .. }
            | Loads
            | ProgramsStop { .. }
            | ProjectList
            | SettingsGet
            | ShellSet { .. }
            // Đường dẫn trong này luôn thuộc máy đang nối tới, nên không có tên máy để bỏ.
            | Upgrade { .. }
            | Shutdown { .. } => {}
            Web { aim, .. } => path(&mut aim.place),
            WebStateGet | WebWatch { .. } | WebSize { .. } | WebUnwatch { .. } | WebSeen | WebSaw { .. }
            | WebInput { .. } => {}
            Bot { act, from } => {
                from.iter_mut().for_each(&mut *term);
                act.visit(term, path);
            }
            ChatOpen { cwd, .. } => path(cwd),
            Chat { term: id, .. } => term(id),
            TermOpen { cwd, .. } | TermPrepare { cwd, .. } | AgentSessions { cwd, .. } => path(cwd),
            TermAttach { term: id }
            | TermDetach { term: id }
            | TermResize { term: id, .. }
            | TermClose { term: id }
            | TermBusy { term: id }
            | TermClear { term: id }
            | TermRepair { term: id }
            | TermText { term: id, .. }
            | AgentReport { term: id, .. } => term(id),
            Folders { at } => at.iter_mut().for_each(path),
            ProjectAdd { path: p } => path(p),
            ProjectClone { into, .. } | ProjectCloneStop { into } | ProjectCreate { into, .. } => path(into),
            DiskScan { root: p } | DiskLook { path: p } => p.iter_mut().for_each(path),
            DiskRemove { paths, .. } => paths.iter_mut().for_each(path),
            AppsRemove { apps } => apps.iter_mut().flat_map(|(_, p)| p).for_each(path),
            ProjectLink { project: id, path: p } | ProjectUnlink { project: id, path: p } => {
                project(id);
                path(p);
            }
            ProjectForget { project: id }
            | ProjectSetup { project: id, .. }
            | ProjectLogin { project: id, .. }
            | ProjectTie { project: id }
            | BranchList { project: id } => {
                project(id);
            }
            WorktreeCreate { project: id, .. } | ProjectGit { project: id } => project(id),
            WorktreeCheck { project: id, path: p }
            | WorktreeWeigh { project: id, path: p }
            | WorktreeRemove { project: id, path: p, .. } => {
                project(id);
                path(p);
            }
            Ports { place }
            | DirList { place, .. }
            | Changes { place }
            | Diff { place, .. }
            | Commit { place, .. }
            | RemoteLook { place }
            | Fetch { place }
            | Pull { place }
            | Push { place }
            | Abort { place }
            | Discard { place, .. }
            | Undiscard { place, .. }
            | FileBring { place, .. }
            | FileFind { place, .. }
            | TextFind { place, .. }
            | FileMake { place, .. }
            | FileRename { place, .. }
            | FileTrash { place, .. }
            | FileUntrash { place, .. }
            | Log { place, .. }
            | CommitLook { place, .. }
            | CommitDiff { place, .. }
            | BranchSwitch { place, .. } => path(place),
            FileRead { path: p, within, .. } => {
                path(p);
                within.iter_mut().for_each(path);
            }
            PictureWhole { term: id, file } => {
                term(id);
                path(file);
            }
            FileSpot { term: id, place, .. } => {
                term(id);
                path(place);
            }
        }
    }
}

impl Reply {
    fn visit(&mut self, term: OnTerm, path: OnPath, project: OnProject) {
        use Reply::*;
        match self {
            Done
            | Hello { .. }
            | Settings { .. }
            | Guides { .. }
            | Tools { .. }
            | Logins { .. }
            | Tie { .. }
            | Tidy { .. }
            | Dirs { .. }
            | Weight { .. }
            | Usage { .. }
            | Text { .. }
            | Busy { .. }
            | Branches { .. }
            | Agents { .. }
            | Sessions { .. }
            | Ports { .. }
            | Changes { .. }
            | Remote { .. }
            | Kept { .. }
            | File { .. }
            | Log { .. }
            | CommitInfo { .. }
            | CommitDiff { .. }
            | ChatItems { .. }
            | Bytes { .. } => {}
            // Đường dẫn đầy đủ là file ở thư mục ngoài đi kèm dự án; còn lại tính từ chỗ làm việc.
            Files { files } => files.iter_mut().filter(|f| is_whole(f)).for_each(path),
            Texts { found, .. } => {
                for f in found.iter_mut().filter(|f| is_whole(Path::new(&f.path))) {
                    let mut whole = PathBuf::from(&f.path);
                    path(&mut whole);
                    f.path = whole.display().to_string();
                }
            }
            Bot { said } => said.visit(term, path),
            Web { state } => state.visit(path),
            Term { term: t } => {
                term(&mut t.id);
                path(&mut t.cwd);
            }
            Terms { terms } => {
                for t in terms {
                    term(&mut t.id);
                    path(&mut t.cwd);
                }
            }
            Project { project: p } => p.visit(path, project),
            Projects { projects } => projects.iter_mut().for_each(|p| p.visit(path, project)),
            Worktree { worktree } => path(&mut worktree.path),
            Spot { spot } => spot.iter_mut().for_each(|s| path(&mut s.path)),
            Loads { load } => load.places.iter_mut().for_each(|p| {
                path(&mut p.path);
                p.programs.iter_mut().filter_map(|p| p.term.as_mut()).for_each(&mut *term);
            }),
            Folders { here, up, all } => {
                path(here);
                up.iter_mut().for_each(&mut *path);
                all.iter_mut().for_each(|f| path(&mut f.path));
            }
            Disk { look } => {
                look.root.iter_mut().for_each(&mut *path);
                path(&mut look.here);
                look.parts.iter_mut().for_each(|p| path(&mut p.path));
            }
            DiskFinds { finds } => {
                for light in &mut finds.light {
                    path(&mut light.path);
                    path(&mut light.repo);
                }
                finds.big.iter_mut().for_each(|p| path(&mut p.path));
                for junk in &mut finds.junk {
                    path(&mut junk.path);
                    junk.paths.iter_mut().for_each(&mut *path);
                }
            }
            DiskLast { kept } => {
                for one in kept.projects.iter_mut().flatten() {
                    one.project.iter_mut().for_each(&mut *project);
                    one.path.iter_mut().for_each(&mut *path);
                    for place in &mut one.places {
                        path(&mut place.path);
                        place.paths.iter_mut().for_each(&mut *path);
                    }
                }
                for app in kept.apps.iter_mut().flatten() {
                    app.path.iter_mut().for_each(&mut *path);
                    app.pieces.iter_mut().for_each(|p| path(&mut p.path));
                }
            }
            DiskProjects { projects } => {
                for one in projects {
                    one.project.iter_mut().for_each(&mut *project);
                    one.path.iter_mut().for_each(&mut *path);
                    for place in &mut one.places {
                        path(&mut place.path);
                        place.paths.iter_mut().for_each(&mut *path);
                    }
                }
            }
            DiskApps { apps } => {
                for app in apps {
                    app.path.iter_mut().for_each(&mut *path);
                    app.pieces.iter_mut().for_each(|p| path(&mut p.path));
                }
            }
            DiskLeft { failed } => failed.iter_mut().for_each(|(p, _)| path(p)),
            Removal { check } => check.terminals.iter_mut().for_each(term),
        }
    }
}

impl crate::web::WebState {
    fn visit(&mut self, path: OnPath) {
        // Trống là chưa rõ của chỗ nào, không phải một đường dẫn.
        let places = self.tabs.iter_mut().map(|t| &mut t.more.place);
        places.filter(|p| !p.as_os_str().is_empty()).for_each(path);
    }
}

impl crate::proto::Project {
    fn visit(&mut self, path: OnPath, project: OnProject) {
        project(&mut self.id);
        path(&mut self.path);
        self.folders.iter_mut().for_each(&mut *path);
        for tree in &mut self.worktrees {
            path(&mut tree.path);
        }
    }
}

impl Event {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        use Event::*;
        match self {
            TermOpened { term: t } | TermChanged { term: t } => {
                term(&mut t.id);
                path(&mut t.cwd);
            }
            Chat { term: id, .. } => term(id),
            TermPictures { term: id, pictures } => {
                term(id);
                for picture in pictures {
                    path(&mut picture.file);
                    picture.source.iter_mut().for_each(&mut *path);
                }
            }
            TermExited { term: id, .. }
            | TermClosed { term: id }
            | TermBell { term: id }
            | TermReset { term: id, .. }
            | TermCopy { term: id, .. } => term(id),
            Cloning { into, .. } => path(into),
            WebChanged { state } => state.visit(path),
            ProjectsChanged | BotsChanged => {}
        }
    }
}

impl crate::bots::Act {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        use crate::bots::Act::*;
        match self {
            New { bot } | Set { bot } => bot.visit(term, path),
            ItemAdd { item } => item.visit(term, path),
            ItemSet(change) => change.files.iter_mut().for_each(path),
            ItemSay { files, .. } => files.iter_mut().for_each(path),
            ItemLink { links, .. } => links.iter_mut().for_each(|l| l.visit(path)),
            RoutineSave { routine } => routine.visit(term, path),
            WorkerStart { worker, .. } | Errand { worker, .. } => worker.visit(term, path),
            Bring { folder, .. } => path(folder),
            RoomSave { room } => room.members.iter_mut().filter_map(|m| m.term.as_mut()).for_each(term),
            _ => {}
        }
    }
}

impl crate::bots::Said {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        use crate::bots::Said::*;
        match self {
            Term(id) => term(id),
            View(view) => {
                path(&mut view.root);
                view.chats.iter_mut().for_each(|c| term(&mut c.term));
                let state = &mut view.state;
                state.bots.iter_mut().for_each(|b| b.visit(term, path));
                state.items.iter_mut().for_each(|i| i.visit(term, path));
                state.routines.iter_mut().for_each(|r| r.visit(term, path));
                state.workers.iter_mut().for_each(|w| w.visit(term, path));
                let seats = state.rooms.iter_mut().flat_map(|r| {
                    r.members.iter_mut().chain(r.threads.iter_mut().flat_map(|t| &mut t.members))
                });
                seats.filter_map(|m| m.term.as_mut()).for_each(&mut *term);
            }
            Errands(all) => all.iter_mut().for_each(|(w, _)| w.visit(term, path)),
            Olds(all) => all.iter_mut().for_each(|o| path(&mut o.folder)),
            Number(_) | Text(_) | Plan(_) | Done => {}
        }
    }
}

impl crate::bots::Bot {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        self.home.iter_mut().for_each(term);
        self.project.iter_mut().for_each(path);
    }
}

impl crate::bots::Item {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        self.chat.iter_mut().for_each(term);
        self.links.iter_mut().for_each(|l| l.visit(path));
        for event in &mut self.events {
            match &mut event.what {
                crate::bots::What::Said { files, .. } => files.iter_mut().for_each(&mut *path),
                crate::bots::What::Linked(link) => link.visit(path),
                _ => {}
            }
        }
    }
}

impl crate::bots::Link {
    fn visit(&mut self, path: OnPath) {
        if let Self::File(file) = self {
            path(file);
        }
    }
}

impl crate::bots::Routine {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        match &mut self.place {
            crate::bots::Place::Chat(id) => term(id),
            crate::bots::Place::Folder(folder) => path(folder),
            _ => {}
        }
        self.runs.iter_mut().filter_map(|r| r.term.as_mut()).for_each(term);
    }
}

impl crate::bots::Worker {
    fn visit(&mut self, term: OnTerm, path: OnPath) {
        self.by.iter_mut().chain(&mut self.term).for_each(term);
        if !self.place.as_os_str().is_empty() {
            path(&mut self.place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_from_another_machine_comes_back_to_it() {
        let far = Scope { machine: 3 };
        let mut event = Event::TermClosed { term: 7 };
        far.event(&mut event);
        let Event::TermClosed { term } = event else { panic!() };
        assert_ne!(term, 7);
        let mut request = Request::TermClose { term };
        assert_eq!(machine_of(&request), Some(3));
        far.outgoing(&mut request);
        assert!(matches!(request, Request::TermClose { term: 7 }));

        let path = far.path(Path::new("/home/toan/web"));
        assert_eq!(plain(&path), Path::new("/home/toan/web"));
        assert!(path.join("src").starts_with(&path));
        let mut request = Request::WorktreeCheck { project: far.project("web"), path };
        assert_eq!(machine_of(&request), Some(3));
        far.outgoing(&mut request);
        let Request::WorktreeCheck { project, path } = request else { panic!() };
        assert_eq!((project.as_str(), path.to_str().unwrap()), ("web", "/home/toan/web"));
    }

    #[test]
    fn this_machine_is_untouched() {
        // File trong dự án tính từ chỗ làm việc; file ở thư mục ngoài mang đường dẫn đầy đủ, kể cả của Windows.
        let mut files = Reply::Files { files: vec!["src/a".into(), "/ngoai/b".into(), "C:/ngoai/c".into()] };
        Scope { machine: 3 }.reply(&mut files);
        let Reply::Files { files } = files else { unreachable!() };
        assert_eq!(files, ["src/a", "/ssh:3/ngoai/b", "/ssh:3/C:/ngoai/c"].map(PathBuf::from));

        let near = Scope::default();
        assert_eq!(near.term(7), 7);
        assert_eq!(near.path(Path::new("/a")), Path::new("/a"));
        assert_eq!(machine_of(&Request::ProjectAdd { path: "/a".into() }), Some(0));
        assert_eq!(machine_of(&Request::ProjectList), None);
        assert_eq!(plain(Path::new("/a")), Path::new("/a"));
    }
}
