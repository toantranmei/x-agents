//! Việc người dùng làm: mở, đóng, chia terminal; thêm dự án; worktree.

use super::*;
use x_agents_lang::t;

impl Root {
    pub(crate) fn open(
        &mut self,
        slot: Slot,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_named(slot, command, None, window, cx);
    }

    /// Đặt terminal vừa mở vào chỗ người dùng muốn; chỗ đó không còn thì thành một tab thường.
    pub(crate) fn put(&mut self, slot: Slot, place: &Path, id: TermId, name: Option<String>) {
        if matches!(slot, Slot::Split(at, axis) if self.layout.split(at, axis, id)) {
            return;
        }
        self.layout.add_tab(place, id).name = name;
        if let Slot::At(spot) = slot {
            let what = if matches!(spot, Spot::Beside { .. }) { Carried::Pane(id) } else { Carried::Tab(id) };
            self.layout.drop_at(what, spot);
        }
    }

    /// Như `open`, tab mới mang sẵn tên `name`.
    pub(crate) fn open_named(
        &mut self,
        slot: Slot,
        command: Option<String>,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.layout.selected.clone() else {
            return self.say(t!("Add a project first."), cx);
        };
        // Lấy cỡ của ô đang xem cho gần đúng ngay từ đầu; vẽ xong app sẽ xin đúng cỡ.
        let near = self.layout.focused().and_then(|id| self.terms.get(&id));
        let (cols, rows) = near.map_or((100, 30), |t| (t.cols, t.rows));
        self.settings = None;
        windows::set_opening(windows::opening() + 1);
        let request = Request::TermOpen { cwd: place, command, cols, rows };
        self.ask(request, window, cx, move |this, result, window, cx| {
            windows::set_opening(windows::opening().saturating_sub(1));
            match result {
                Ok(Reply::Term { term }) => {
                    let place = this.place_for(&term);
                    let id = term.id;
                    this.terms.entry(id).or_insert(term);
                    this.put(slot, &place, id, name);
                }
                Ok(_) => {}
                Err(e) => this.say(e, cx),
            }
            this.settle(window, cx);
        });
    }

    pub(crate) fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let slot = self.layout.focused().map_or(Slot::Tab, |at| Slot::Split(at, axis));
        self.open(slot, None, window, cx);
    }

    /// Đóng, hỏi lại nếu bên trong đang chạy gì đó.
    pub(crate) fn close(&mut self, term: TermId, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.extras.contains_key(&term) {
            if let Some((view, _)) = self.extras.remove(&term) {
                view.set_visible(false, cx);
            }
            self.drop_page(term);
            self.layout.remove(term);
            return self.changed(window, cx);
        }
        self.ask(Request::TermBusy { term }, window, cx, move |this, result, window, cx| match result {
            Ok(Reply::Busy { program: Some(program) }) => {
                this.show_dialog(Kind::CloseTerminal { term, program }, window, cx);
                let shown = this.layout.current().is_some_and(|p| p.shown().contains(&term));
                let over = this.views.get(&term).filter(|_| shown).map(|(v, _)| v.read(cx).bounds());
                if let Some(dialog) = &mut this.dialog {
                    dialog.over = over.filter(|b| b.size.width > gpui::px(1.));
                }
            }
            _ => this.send(Request::TermClose { term }),
        });
    }

    /// Đóng hết tab của một thư mục ngoài dự án: hết tab thì thư mục tự rời cột trái.
    pub(crate) fn close_place(&mut self, place: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let terms: Vec<TermId> = self.layout.terms_at(place).collect();
        let working = |t: &&TermId| {
            matches!(self.attention(**t), Some(News::Running | News::Waiting | News::Monitoring))
        };
        let busy = terms.iter().filter(working).count();
        self.show_dialog(Kind::ClosePlace { name: folder_name(place), terms, busy }, window, cx);
    }

    pub(crate) fn close_now(&mut self, terms: Vec<TermId>, window: &mut Window, cx: &mut Context<Self>) {
        for term in terms {
            if self.layout.extras.contains_key(&term) {
                self.close(term, window, cx);
            } else {
                self.send(Request::TermClose { term });
            }
        }
    }

    pub(crate) fn reload_projects(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_on(machine, Request::ProjectList, window, cx, move |this, result, window, cx| {
            if let Ok(Reply::Projects { projects }) = result {
                this.set_projects_of(machine, projects);
                this.settle(window, cx);
            }
        });
    }

    pub(crate) fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t!("Add project").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.say(
                            t!("Could not open the folder picker: {e}. For now, use: \
                             x-agents add <folder>"),
                            cx,
                        );
                    });
                    return;
                }
                _ => return,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.add_folder(path, window, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn project_added(&mut self, project: Project, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.select(Some(project.path.clone()));
        if !self.projects.iter().any(|p| p.id == project.id) {
            self.projects.push(project);
        }
        if self.welcome.is_some() {
            self.leave_welcome(window, cx);
        }
        self.settle(window, cx);
    }

    /// Hộp chọn thư mục chỉ thấy máy này, nên máy khác thì gõ đường dẫn.
    pub(crate) fn add_remote(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.host(machine).map(|h| h.name.clone()) else { return };
        let path = cx.new(|cx| TextInput::new(t!("~/projects/web or D:\\projects\\web"), cx));
        let first = path.read(cx).focus.clone();
        self.show_dialog(Kind::AddRemote { machine, name, path: path.clone() }, window, cx);
        self.browse(machine, path, None, window, cx);
        window.focus(&first, cx);
    }

    /// Thư mục ngoài của một dự án; `None` là dự án đang xem.
    pub(crate) fn link_folders(
        &mut self,
        project: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = match project {
            Some(id) => self.projects.iter().find(|p| p.id == id),
            None => self.selected_project(),
        };
        let Some(p) = found else { return };
        let (project, name, folders) = (p.id.clone(), p.name.clone(), p.folders.clone());
        let machine = machine_of_path(&p.path);
        let hint =
            if machine == 0 { t!("~/projects/design") } else { t!("~/projects/web or D:\\projects\\web") };
        let path = cx.new(|cx| TextInput::new(hint, cx));
        let first = path.read(cx).focus.clone();
        self.show_dialog(Kind::LinkFolders { machine, project, name, folders, path }, window, cx);
        window.focus(&first, cx);
    }

    pub(crate) fn add_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(Request::ProjectAdd { path }, window, cx, |this, result, window, cx| match result {
            Ok(Reply::Project { project }) => this.project_added(project, window, cx),
            Ok(_) => {}
            Err(e) => this.say(e, cx),
        });
    }

    pub(crate) fn selected_project(&self) -> Option<&Project> {
        let place = self.layout.selected.as_ref()?;
        self.projects.iter().find(|p| p.path == *place || p.worktrees.iter().any(|w| w.path == *place))
    }

    pub(crate) fn new_worktree(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.iter().find(|p| p.id == project) else { return };
        if !project.git {
            return self.say(t!("{} does not use git, so it cannot have worktrees.", project.name), cx);
        }
        let (id, project_name) = (project.id.clone(), project.name.clone());
        let branch = cx.new(|cx| TextInput::new(t!("branch-name"), cx));
        let base = cx.new(|cx| TextInput::new(t!("default branch"), cx));
        let setup = cx.new(|cx| TextInput::new(t!("for example: pnpm install"), cx));
        setup.update(cx, |i, cx| i.set(&project.setup, cx));
        let changes = [&branch, &base].map(|input| cx.subscribe(input, |_, _, _: &Changed, cx| cx.notify()));
        let first = branch.read(cx).focus.clone();
        let kind = Kind::NewWorktree {
            project: id.clone(),
            project_name,
            branch,
            base,
            setup,
            branches: Vec::new(),
            _changes: changes,
        };
        self.show_dialog(kind, window, cx);
        window.focus(&first, cx);
        self.ask(Request::BranchList { project: id }, window, cx, |this, result, _, cx| {
            let Some(Dialog { kind: Kind::NewWorktree { base, branches: slot, .. }, error, .. }) =
                &mut this.dialog
            else {
                return;
            };
            match result {
                Ok(Reply::Branches { branches, default, .. }) => {
                    *slot = branches;
                    if let Some(default) = default {
                        base.clone().update(cx, |b, cx| {
                            if b.text().is_empty() {
                                b.set(&default, cx);
                            }
                        });
                    }
                }
                Ok(_) => {}
                Err(e) => *error = Some(e),
            }
            cx.notify();
        });
    }

    pub(crate) fn remove_worktree(
        &mut self,
        project: &str,
        tree: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, path) = (project.to_owned(), tree.path.clone());
        let name = branch_name(tree);
        let kind = Kind::RemoveWorktree { project: project.clone(), path: path.clone(), name, check: None };
        self.show_dialog(kind, window, cx);
        self.check_worktree(project, path, window, cx);
    }

    pub(crate) fn check_worktree(
        &mut self,
        project: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = Request::WorktreeCheck { project, path: path.clone() };
        self.ask(request, window, cx, move |this, result, _, cx| {
            if let Some(Dialog { kind: Kind::RemoveWorktree { path: at, check, .. }, error, .. }) =
                &mut this.dialog
                && *at == path
            {
                match result {
                    Ok(Reply::Removal { check: found }) => *check = Some(found),
                    Ok(_) => {}
                    Err(e) => *error = Some(e),
                }
                cx.notify();
            }
        });
    }

    /// Enter trong ô tìm: mở chỗ đầu tiên khớp.
    pub(crate) fn pick_first(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = x_agents_core::fold::fold(self.search.read(cx).text().trim());
        let first = self.projects.iter().find_map(|p| {
            let trees = shown_trees(p, &wanted)?;
            if p.git {
                trees.iter().find(|w| !w.missing).map(|w| w.path.clone())
            } else {
                Some(p.path.clone())
            }
        });
        if let Some(place) = first {
            self.search.update(cx, |s, cx| s.set("", cx));
            window.focus(&self.focus, cx);
            self.select(place, window, cx);
        }
    }
}
