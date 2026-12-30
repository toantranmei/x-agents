//! Thứ nằm quanh vùng làm việc: cây thư mục bên phải, hạn mức agent ở thanh dưới, bộ màu.

use super::*;
use crate::layout::Extra;
use crate::theme;
use crate::ui::organisms::past_pane::{PastEvent, PastPane};
use crate::ui::organisms::settings::Section;
use crate::ui::organisms::tree_pane::{TreeEvent, TreePane};
use x_agents_core::scope::plain;
use x_agents_core::usage::Account;
use x_agents_lang::t;

pub(crate) struct Tree {
    place: PathBuf,
    pub view: Entity<TreePane>,
    _events: Subscription,
}

pub(crate) struct Past {
    place: PathBuf,
    pub view: Entity<PastPane>,
    _events: Subscription,
}

impl Root {
    /// Thứ đang hiện ở cột bên phải.
    pub(crate) fn side_view(&self) -> Option<AnyView> {
        let tree = self.tree.as_ref().map(|t| AnyView::from(t.view.clone()));
        tree.or_else(|| self.past.as_ref().map(|p| p.view.clone().into()))
    }

    pub(crate) fn toggle_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_column(false, window, cx);
    }

    /// Bấm nút của thứ đang hiện thì đóng cột, nút còn lại thì đổi sang nó.
    pub(crate) fn toggle_column(&mut self, past: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.tree = !(self.layout.tree && self.layout.past == past);
        self.layout.past = past;
        self.changed(window, cx);
    }

    /// Cây luôn theo chỗ đang xem.
    pub(crate) fn ensure_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_past(window, cx);
        let place = self.layout.selected.clone().filter(|_| self.layout.tree && !self.layout.past);
        if self.tree.as_ref().map(|t| &t.place) == place.as_ref() {
            if let Some(tree) = &self.tree {
                let linked = self.linked_at(&tree.place);
                tree.view.clone().update(cx, |t, cx| t.set_linked(linked, cx));
            }
            return;
        }
        self.tree = None;
        let Some(place) = place else { return };
        let Some(client) = self.client_on(machine_of_path(&place)).cloned() else { return };
        let open = self.layout.opened.get(&place).cloned().unwrap_or_default();
        let view = cx.new(|cx| TreePane::new(place.clone(), self.linked_at(&place), open, client, cx));
        let at = place.clone();
        let events = cx.subscribe_in(&view, window, move |this, tree, event, window, cx| match event {
            TreeEvent::Open(path) => this.show_extra(Extra::File { path: at.join(path) }, window, cx),
            TreeEvent::Insert(path) => this.insert_path(path, window, cx),
            TreeEvent::Bring(place, dir, files) => {
                let tree = tree.downgrade();
                let done = move |_: &mut Root, cx: &mut Context<Root>| {
                    let _ = tree.update(cx, |t, cx| t.reload(cx));
                };
                this.bring_files(place.clone(), dir.clone(), files.clone(), done, cx);
            }
            TreeEvent::Link => this.link_folders(None, window, cx),
            TreeEvent::Menu { path, at: spot, .. } if this.linked_at(&at).contains(path) => {
                this.linked_menu(at.clone(), PathBuf::from(path), tree.downgrade(), *spot, window, cx);
            }
            TreeEvent::Menu { path, dir, at: spot } => {
                let from = extras::Source::Tree(tree.downgrade());
                this.file_menu(at.clone(), path.clone(), *dir, true, from, *spot, window, cx);
            }
            TreeEvent::Opened(open) => {
                this.layout.opened.insert(at.clone(), open.clone());
                this.layout.opened.retain(|_, open| !open.is_empty());
                this.changed(window, cx);
            }
            TreeEvent::Moved(from, to) => this.files_moved(&at.join(from), &at.join(to), window, cx),
            TreeEvent::Gone(path) => this.files_gone(&at.join(path), window, cx),
        });
        self.tree = Some(Tree { place, view, _events: events });
    }

    /// Thư mục ngoài của dự án đang mở ở `place`, viết như cây thư mục cần.
    fn linked_at(&self, place: &Path) -> Vec<String> {
        let here = |p: &&Project| p.path == place || p.worktrees.iter().any(|w| w.path == place);
        let project = self.projects.iter().find(here);
        project.map_or(Vec::new(), |p| {
            p.folders.iter().map(|f| x_agents_core::os::slashed(f).display().to_string()).collect()
        })
    }

    fn ensure_past(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.layout.selected.clone().filter(|_| self.layout.tree && self.layout.past);
        if self.past.as_ref().map(|p| &p.place) == place.as_ref() {
            return;
        }
        self.past = None;
        let Some(place) = place else { return };
        let machine = machine_of_path(&place);
        let Some(client) = self.client_on(machine).cloned() else { return };
        let every = Duration::from_secs(if machine == 0 { 10 } else { 60 });
        let request = self.sessions_request(place.clone(), true);
        let view = cx.new(|cx| PastPane::new(request, every, client, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            PastEvent::Open(session, true) => {
                this.open_chat(Slot::Tab, chat::Opening::resume(session), window, cx);
            }
            PastEvent::Open(session, false) => this.open_session(Slot::Tab, session, window, cx),
            PastEvent::Held(session) => this.lifted = Some(session.clone()),
        });
        self.past = Some(Past { place, view, _events: events });
    }

    /// Gõ đường dẫn vào terminal: agent thì kèm `@` để nó tự đọc file.
    pub(crate) fn insert_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = plain(Path::new(path)).to_string_lossy();
        let path = path.as_ref();
        let quoted = if path.chars().all(|c| c.is_alphanumeric() || "/._-".contains(c)) {
            path.to_owned()
        } else {
            format!("'{}'", path.replace('\'', r"'\''"))
        };
        self.insert_text(window, cx, |agent| {
            if agent && quoted == path { format!("@{path} ") } else { format!("{quoted} ") }
        });
    }

    /// Gõ chữ vào terminal đang dùng. Tab này không có terminal nào thì tìm cái vừa xem gần nhất
    /// ở cùng chỗ, ưu tiên agent, rồi chuyển sang đó.
    pub(crate) fn insert_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        text: impl FnOnce(bool) -> String,
    ) {
        let Some(place) = self.layout.current() else { return };
        let term = |id: &TermId| self.terms.get(id).is_some_and(|t| t.alive);
        let here = place.shown();
        let near = self.layout.focused().into_iter().chain(here).find(term);
        let all: Vec<TermId> = place.terms().filter(term).collect();
        let mut recent: Vec<TermId> = self.recent.iter().copied().filter(|id| all.contains(id)).collect();
        recent.extend(&all);
        let agent = recent.iter().find(|&&id| self.agent_in(id).is_some());
        let Some(id) = near.or_else(|| agent.or(recent.first()).copied()) else {
            return self.say(t!("There is no terminal here to type into."), cx);
        };
        let text = text(self.agent_in(id).is_some());
        self.layout.reveal(id);
        self.changed(window, cx);
        if let Some((pane, _)) = self.chats.get(&id) {
            return pane.clone().update(cx, |p, cx| p.insert(&text, window, cx));
        }
        if let Some((view, _)) = self.views.get(&id) {
            view.clone().update(cx, |v, cx| v.insert(&text, window, cx));
        }
    }

    /// Hỏi lại hạn mức của những máy đang có agent.
    pub(crate) fn ask_usage(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_on(machine, Request::Usage, window, cx, move |this, result, window, cx| {
            if let Ok(Reply::Usage { accounts }) = result {
                if this.usage.get(&machine) != Some(&accounts) {
                    this.usage.insert(machine, accounts);
                    cx.notify();
                }
                this.ask_live_quotas(machine, window, cx);
            }
        });
    }

    /// Mỗi loại agent một tài khoản: đúng tài khoản của ô đang chọn, không thì cái dùng gần nhất.
    pub(crate) fn quotas(&self, machine: u16) -> Vec<(agents::Kind, &Account)> {
        let focused = self.layout.focused().and_then(|id| self.terms.get(&id)?.agent.as_ref());
        let all = self.usage.get(&machine).map(Vec::as_slice).unwrap_or_default();
        let of = |kind: agents::Kind| {
            let mut mine = all.iter().filter(|a| a.kind == kind.name());
            let home = focused.filter(|a| a.kind == kind.name()).map(|a| &a.home);
            let first = mine.clone().next()?;
            Some((
                kind,
                match home {
                    // Chưa có số của tài khoản này thì thôi, đừng đưa số của tài khoản khác ra.
                    Some(home) => mine.find(|a| a.home == *home)?,
                    None => first,
                },
            ))
        };
        agents::KINDS.into_iter().filter_map(of).collect()
    }

    /// Tên người dùng đặt cho tài khoản này, không có thì là tên agent.
    pub(crate) fn account_name(&self, machine: u16, account: &Account) -> String {
        let kind = agents::KINDS.into_iter().find(|k| k.name() == account.kind);
        let known = self.found.get(&machine).map(|f| &f.accounts).into_iter().flatten();
        let own = known.into_iter().find(|a| a.kind.name() == account.kind && a.home == account.home);
        own.filter(|_| account.home.is_some())
            .map(|a| a.name.clone())
            .unwrap_or_else(|| kind.map_or(account.kind.clone(), |k| k.label().into()))
    }

    /// `None` là theo hệ điều hành.
    pub(crate) fn use_language(&mut self, code: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = x_agents_lang::choose(&self.paths.home, code) {
            self.say(t!("Could not save the settings: {e}"), cx);
        }
        // Những chữ đã đặt sẵn từ trước thì phải đặt lại; menu của hệ điều hành cũng vậy.
        crate::bind_all(cx);
        self.search.update(cx, |s, _| s.set_placeholder(t!("Search")));
        if let Some(own) = self.hosts.iter_mut().find(|h| h.id == 0) {
            own.name = t!("This machine").into();
        }
        if self.settings.is_some() {
            self.open_settings_at(Section::Look, window, cx);
        }
        cx.refresh_windows();
    }

    pub(crate) fn use_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let light = matches!(window.appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight);
        theme::choose(&self.layout.theme, light);
        let colors = theme::now().terminal();
        // App vẽ terminal bằng chính bảng này; daemon thì trả lời khi agent hỏi nền sáng hay tối.
        x_agents_core::screen::set_colors(colors.clone());
        for client in self.hosts.iter().filter_map(Host::client) {
            client.call_then(Request::ColorsSet { colors: colors.clone() }, |_| {});
        }
        cx.refresh_windows();
    }
}

/// Tên ngắn của khung giờ, và phần còn lại.
/// "2 giờ 10 phút" nữa.
pub(crate) fn until(at: u64) -> String {
    let minutes = at.saturating_sub(x_agents_core::status::now()).div_ceil(60);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => t!("{m} min"),
        (0, h, 0) => t!("{h} h"),
        (0, h, m) => t!("{h} h {m} min"),
        (d, 0, _) => t!("{d} d"),
        (d, h, _) => t!("{d} d {h} h"),
    }
}
