//! Mở, đóng và thực hiện các hộp thoại.

use super::*;
use begin::typed_path;
use x_agents_lang::t;

impl Root {
    pub(crate) fn show_dialog(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.dialog = Some(Dialog { kind, focus, busy: false, error: None, browse: None, over: None });
        cx.notify();
    }

    pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = None;
        self.focus_terminal(window, cx);
        cx.notify();
    }

    pub(crate) fn cancel_dialog(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog { kind: Kind::CloneProject { machine, into, .. }, busy: true, .. }) = &self.dialog
        {
            let into = typed_path(*machine, into.read(cx).text().trim());
            self.send(Request::ProjectCloneStop { into });
        }
        self.close_dialog(window, cx);
    }

    pub(crate) fn confirm_dialog(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        // Xoá mà có thứ sẽ mất thì phải bấm nút, Enter theo quán tính không tính.
        if let Some(Dialog { kind: Kind::RemoveWorktree { check: Some(check), .. }, .. }) = &self.dialog
            && !check.is_safe()
        {
            return;
        }
        if matches!(&self.dialog, Some(Dialog { kind: Kind::Abort { .. } | Kind::Switch { .. }, .. })) {
            return;
        }
        self.run_dialog(window, cx);
    }

    pub(crate) fn next_field(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        // Ô duy nhất thì Tab không đi đâu.
        let all = match self.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::NewWorktree { branch, base, setup, .. }) => vec![branch, base, setup],
            Some(Kind::CloneProject { url, into, .. }) => vec![url, into],
            Some(Kind::CreateProject { title, into, .. }) => vec![title, into],
            _ => return,
        };
        let all: Vec<_> = all.into_iter().map(|i| i.read(cx).focus.clone()).collect();
        let next = all.iter().position(|f| f.is_focused(window)).map_or(0, |i| (i + 1) % all.len());
        window.focus(&all[next], cx);
    }

    pub(crate) fn run_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.dialog else { return };
        if dialog.busy {
            return;
        }
        let trimmed = |i: &Entity<TextInput>, cx: &App| i.read(cx).text().trim().to_owned();
        let mut keep = None;
        let request = match &dialog.kind {
            Kind::NewWorktree { project, branch, base, .. } => {
                let (branch, base) = (trimmed(branch, cx), trimmed(base, cx));
                if branch.is_empty() {
                    dialog.error = Some(t!("Enter a branch name first.").into());
                    return cx.notify();
                }
                let base = Some(base).filter(|b| !b.is_empty());
                Request::WorktreeCreate { project: project.clone(), branch, base }
            }
            Kind::RemoveWorktree { check: None, .. } => return,
            Kind::RemoveWorktree { project, path, check: Some(check), .. } => Request::WorktreeRemove {
                project: project.clone(),
                path: path.clone(),
                // Chỉ ép khi người dùng đã thấy danh sách sẽ mất.
                force: !check.is_safe(),
            },
            Kind::ForgetProject { project, .. } => Request::ProjectForget { project: project.clone() },
            Kind::Restart { machine, .. } => {
                let machine = *machine;
                self.close_dialog(window, cx);
                return self.ask_on(machine, Request::Shutdown { force: true }, window, cx, |_, _, _, _| {});
            }
            Kind::Discard { pane, paths } => {
                let (pane, paths) = (pane.clone(), paths.clone());
                self.close_dialog(window, cx);
                let _ = pane.update(cx, |pane, cx| pane.discard(paths, cx));
                return;
            }
            Kind::Switch { place, branch, .. } => {
                let (place, branch) = (place.clone(), branch.clone());
                self.close_dialog(window, cx);
                return self.switch(place, branch, false, window, cx);
            }
            Kind::Abort { pane, .. } => {
                let pane = pane.clone();
                self.close_dialog(window, cx);
                let _ = pane.update(cx, |pane, cx| pane.abort(cx));
                return;
            }
            Kind::AddRemote { machine, path, .. } => {
                let typed = path.read(cx).text().trim().to_owned();
                if typed.is_empty() {
                    dialog.error = Some(t!("Enter a folder path first.").into());
                    return cx.notify();
                }
                Request::ProjectAdd { path: typed_path(*machine, &typed) }
            }
            Kind::LinkFolders { machine, project, path, .. } => {
                let typed = trimmed(path, cx);
                if typed.is_empty() {
                    dialog.error = Some(t!("Enter a folder path first.").into());
                    return cx.notify();
                }
                Request::ProjectLink { project: project.clone(), path: typed_path(*machine, &typed) }
            }
            Kind::CloneProject { machine, url, into, .. } => {
                let (url, into) = (trimmed(url, cx), trimmed(into, cx));
                if url.is_empty() || into.is_empty() {
                    dialog.error = Some(t!("Enter the repository address and a location first.").into());
                    return cx.notify();
                }
                keep = (*machine == 0).then(|| into.clone());
                Request::ProjectClone { into: typed_path(*machine, &into), url }
            }
            Kind::CreateProject { machine, title, into, git, .. } => {
                let (title, into) = (trimmed(title, cx), trimmed(into, cx));
                if title.is_empty() || into.is_empty() {
                    dialog.error = Some(t!("Name the project and choose a location first.").into());
                    return cx.notify();
                }
                keep = (*machine == 0).then(|| into.clone());
                Request::ProjectCreate { into: typed_path(*machine, &into), title, git: *git }
            }
            Kind::ClosePlace { terms, .. } => {
                let terms = terms.clone();
                self.close_dialog(window, cx);
                return self.close_now(terms, window, cx);
            }
            Kind::CloseTerminal { term, .. } => Request::TermClose { term: *term },
        };
        let (mut owner, mut first, mut remember) = (None, None, None);
        if let Kind::NewWorktree { project, setup, .. } = &dialog.kind {
            let setup = setup.read(cx).text().trim().to_owned();
            owner = Some(project.clone());
            first = Some(setup.clone()).filter(|s| !s.is_empty());
            // Nhớ cho lần sau.
            if self.projects.iter().any(|p| p.id == *project && p.setup != setup) {
                let project = project.clone();
                remember = Some(Request::ProjectSetup { project, setup });
            }
        }
        dialog.busy = true;
        dialog.error = None;
        cx.notify();
        if let Some(request) = remember {
            self.send(request);
        }
        self.ask(request, window, cx, move |this, result, window, cx| match result {
            Ok(Reply::Worktree { worktree }) => {
                this.close_dialog(window, cx);
                this.layout.select(Some(worktree.path.clone()));
                // Thêm luôn, không chờ danh sách mới từ daemon.
                if let Some(p) = this.projects.iter_mut().find(|p| Some(&p.id) == owner.as_ref())
                    && !p.worktrees.iter().any(|w| w.path == worktree.path)
                {
                    p.worktrees.push(worktree);
                }
                // Tạo worktree là để làm việc ngay trong đó.
                this.open(Slot::Tab, first, window, cx);
            }
            Ok(Reply::Project { project }) => {
                // Đóng hộp thoại giữa chừng thì việc vẫn chạy tiếp, đừng đóng nhầm hộp thoại khác.
                if this.dialog.as_ref().is_some_and(|d| d.busy) {
                    this.close_dialog(window, cx);
                }
                if keep.is_some() {
                    this.layout.into = keep;
                }
                this.project_added(project, window, cx);
            }
            Ok(_) => this.close_dialog(window, cx),
            Err(e) => {
                let mut again = None;
                if let Some(dialog) = this.dialog.as_mut().filter(|d| d.busy) {
                    dialog.busy = false;
                    dialog.error = Some(e);
                    if let Kind::RemoveWorktree { project, path, check, .. } = &mut dialog.kind {
                        // Tình hình vừa đổi so với lúc kiểm tra: xem lại từ đầu.
                        *check = None;
                        again = Some((project.clone(), path.clone()));
                    }
                }
                if let Some((project, path)) = again {
                    this.check_worktree(project, path, window, cx);
                }
                cx.notify();
            }
        });
    }
}
