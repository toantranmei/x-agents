//! Dọn worktree: xem cái nào nặng, cái nào bỏ không lâu ngày, rồi xoá nhiều cái cùng lúc.

use super::disk::{Disk, Tab};
use super::*;
use crate::ask::ask;
use x_agents_core::git::Weight;
use x_agents_core::proto::RemovalCheck;
use x_agents_lang::t;

pub(crate) struct Candidate {
    pub project: String,
    pub project_name: String,
    pub path: PathBuf,
    pub name: String,
    /// `None` khi còn đang xem.
    pub check: Option<Result<RemovalCheck, String>>,
    pub weight: Option<Weight>,
    pub picked: bool,
}

impl Candidate {
    pub fn safe(&self) -> bool {
        matches!(&self.check, Some(Ok(check)) if check.is_safe())
    }
}

pub(crate) struct CleanPage {
    pub focus: FocusHandle,
    pub disk: Disk,
    pub all: Vec<Candidate>,
    /// Đã bấm xoá một lần, chờ bấm lần nữa.
    pub sure: bool,
    /// Đang xoá: còn bao nhiêu cái.
    pub deleting: usize,
    _looking: Vec<Task<()>>,
}

/// Lâu hơn mức này không ai đụng tới thì coi là cũ.
pub(crate) const OLD: u64 = 14 * 86400;

impl Root {
    pub(crate) fn open_clean(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        (self.settings, self.plugins) = (None, None);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut all = Vec::new();
        for p in &self.projects {
            for w in p.worktrees.iter().filter(|w| !w.main) {
                all.push(Candidate {
                    project: p.id.clone(),
                    project_name: p.name.clone(),
                    path: w.path.clone(),
                    name: branch_name(w),
                    check: None,
                    weight: None,
                    picked: false,
                });
            }
        }
        // Mỗi máy một hàng riêng: máy ở xa chậm thì không bắt máy này chờ.
        let looking =
            self.hosts.iter().filter_map(|h| Some((h.id, h.client()?.clone()))).map(|(id, client)| {
                let mine = all.iter().filter(|c| machine_of_path(&c.path) == id);
                look(client, mine.map(|c| (c.project.clone(), c.path.clone())).collect(), cx)
            });
        let looking = looking.collect();
        let here = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        let here = if self.client_on(here).is_some() { here } else { 0 };
        let disk = self.new_disk(tab, here);
        self.clean = Some(CleanPage { focus, disk, all, sure: false, deleting: 0, _looking: looking });
        self.poll_disk(cx);
        self.measure_again(false, cx);
        cx.notify();
    }

    pub(crate) fn close_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Trả bộ nhớ của lượt quét, ở mọi máy đã xem.
        for client in self.hosts.iter().filter_map(Host::client) {
            client.call_then(Request::DiskClose, |_| {});
        }
        self.clean = None;
        self.changed(window, cx);
    }

    fn candidate(&mut self, path: &Path) -> Option<&mut Candidate> {
        self.clean.as_mut()?.all.iter_mut().find(|c| c.path == path)
    }

    pub(crate) fn pick_clean(&mut self, wanted: impl Fn(&Candidate) -> bool, cx: &mut Context<Self>) {
        let Some(page) = &mut self.clean else { return };
        page.sure = false;
        for c in &mut page.all {
            c.picked = c.safe() && wanted(c);
        }
        cx.notify();
    }

    /// Danh sách worktree vừa đổi: bỏ những cái không còn.
    pub(crate) fn refresh_clean(&mut self) {
        let Some(page) = &mut self.clean else { return };
        page.all.retain(|c| self.projects.iter().flat_map(|p| &p.worktrees).any(|w| w.path == c.path));
    }

    pub(crate) fn delete_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.clean.as_mut().filter(|p| p.deleting == 0) else { return };
        let picked: Vec<_> = page
            .all
            .iter()
            .filter(|c| c.picked && c.safe())
            .map(|c| (c.project.clone(), c.path.clone()))
            .collect();
        if picked.is_empty() {
            return;
        }
        if !page.sure {
            page.sure = true;
            return cx.notify();
        }
        page.sure = false;
        page.deleting = picked.len();
        cx.notify();
        for (project, path) in picked {
            // Không ép: có gì vừa thay đổi từ lúc kiểm tra thì daemon tự từ chối.
            let request = Request::WorktreeRemove { project, path: path.clone(), force: false };
            self.ask(request, window, cx, move |this, result, window, cx| {
                if let (Some(c), Err(e)) = (this.candidate(&path), result) {
                    c.check = Some(Err(e));
                    c.picked = false;
                }
                if let Some(page) = &mut this.clean {
                    page.deleting = page.deleting.saturating_sub(1);
                }
                this.reload_projects(machine_of_path(&path), window, cx);
                cx.notify();
            });
        }
    }
}

fn look(client: Arc<Client>, mine: Vec<(String, PathBuf)>, cx: &mut Context<Root>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        // Độ an toàn biết nhanh, nên hỏi hết trước; dung lượng phải đi hết thư mục nên để sau.
        for (project, path) in &mine {
            let request = Request::WorktreeCheck { project: project.clone(), path: path.clone() };
            let check = match ask(&client, request).await {
                Ok(Reply::Removal { check }) => Ok(check),
                Ok(_) => Err(t!("Unexpected reply from the daemon").into()),
                Err(e) => Err(e),
            };
            let done = this.update(cx, |this, cx| {
                if let Some(c) = this.candidate(path) {
                    c.check = Some(check);
                    cx.notify();
                }
            });
            if done.is_err() {
                return;
            }
        }
        for (project, path) in mine {
            let request = Request::WorktreeWeigh { project, path: path.clone() };
            let Ok(Reply::Weight { weight }) = ask(&client, request).await else { continue };
            let _ = this.update(cx, |this, cx| {
                if let Some(c) = this.candidate(&path) {
                    c.weight = Some(weight);
                }
                if let Some(page) = &mut this.clean {
                    // Nặng nhất lên đầu, chưa biết thì ở cuối.
                    page.all.sort_by_key(|c| std::cmp::Reverse(c.weight.as_ref().map(|w| w.bytes)));
                }
                cx.notify();
            });
        }
    })
}

pub(crate) fn bytes(n: u64) -> String {
    let n = n as f64;
    match n {
        ..1e6 => format!("{:.0} KB", n / 1e3),
        ..1e9 => format!("{:.0} MB", n / 1e6),
        _ => format!("{:.1} GB", n / 1e9).replace('.', t!(".")),
    }
}
