//! Ô không phải terminal: xem file, thay đổi, trình duyệt.

use super::*;
use crate::ask::ask;
use crate::layout::{Extra, LOCAL};
use crate::ui::organisms::changes_pane::{ChangesEvent, ChangesPane};
use crate::ui::organisms::file_pane::{FileEvent, FilePane, exists};
use crate::ui::organisms::history_pane::{HistoryEvent, HistoryPane};
use crate::ui::organisms::search_pane::{SearchEvent, SearchPane};
use crate::ui::organisms::tree_pane::TreePane;
use crate::ui::organisms::web_pane::{WebEvent, WebPane};
use std::collections::HashSet;
use x_agents_core::web::{Action, Aim, WebState, WebTab};
use x_agents_lang::t;

#[derive(Clone)]
pub(crate) enum ExtraView {
    File(Entity<FilePane>),
    Changes(Entity<ChangesPane>),
    Web(Entity<WebPane>),
    Search(Entity<SearchPane>),
    History(Entity<HistoryPane>),
}

impl ExtraView {
    pub fn focus(&self, cx: &App) -> FocusHandle {
        match self {
            ExtraView::File(v) => v.read(cx).focus.clone(),
            ExtraView::Changes(v) => v.read(cx).focus.clone(),
            ExtraView::Web(v) => v.read(cx).focus.clone(),
            ExtraView::Search(v) => v.read(cx).input.read(cx).focus.clone(),
            ExtraView::History(v) => v.read(cx).focus.clone(),
        }
    }

    pub fn is_file(&self) -> bool {
        matches!(self, ExtraView::File(_))
    }

    pub fn element(&self) -> AnyView {
        match self {
            ExtraView::File(v) => v.clone().into(),
            ExtraView::Changes(v) => v.clone().into(),
            ExtraView::Web(v) => v.clone().into(),
            ExtraView::Search(v) => v.clone().into(),
            ExtraView::History(v) => v.clone().into(),
        }
    }

    pub fn set_visible(&self, visible: bool, cx: &mut Context<Root>) {
        match self {
            ExtraView::File(v) => v.update(cx, |v, _| v.visible = visible),
            ExtraView::Changes(v) => v.update(cx, |v, _| v.visible = visible),
            ExtraView::Web(v) => v.update(cx, |v, cx| v.set_visible(visible, cx)),
            ExtraView::Search(v) => v.update(cx, |v, cx| v.set_visible(visible, cx)),
            ExtraView::History(v) => v.update(cx, |v, _| v.visible = visible),
        }
    }
}

/// Menu của một file được mở từ đâu: mỗi nơi có thêm việc riêng.
pub(crate) enum Source {
    Tree(WeakEntity<TreePane>),
    /// Có ô thay đổi khi file này bỏ thay đổi được.
    Changes(Option<WeakEntity<ChangesPane>>),
    Other,
}

pub(crate) fn is_extra(id: TermId) -> bool {
    id & LOCAL != 0
}

thread_local! {
    /// Trang vừa đóng ở đây mà trình duyệt chưa kịp đóng: đừng thêm lại.
    static CLOSING: RefCell<HashSet<String>> = RefCell::default();
}

/// Số cho một trang mới. App tự đặt để có tab ngay, không phải chờ trình duyệt.
fn fresh_page() -> String {
    use std::hash::{BuildHasher, RandomState};
    format!("W{:010x}", RandomState::new().hash_one(0) & 0xff_ffff_ffff)
}

fn page_name(tab: &WebTab) -> String {
    match (tab.title.as_str(), tab.url.as_str()) {
        ("", "" | "about:blank") => t!("New tab").into(),
        ("", url) => url.split("://").last().unwrap_or(url).trim_end_matches('/').to_owned(),
        (title, _) => title.to_owned(),
    }
}

impl Root {
    pub(crate) fn show_extra(&mut self, extra: Extra, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_menu(window, cx);
        // File ở máy nào thì mở trong chỗ làm việc đang xem của máy đó.
        let Some(place) = self.layout.selected.clone() else {
            return self.say(t!("Choose or create a worktree first."), cx);
        };
        self.layout.show_extra(&place, extra);
        self.changed(window, cx);
    }

    // ── Trang web ──

    /// Mở trình duyệt ở chỗ đang xem: có plugin thì là một tab web mới, không thì khung xem Chrome.
    pub(crate) fn show_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        if !self.has_pages(machine, cx) {
            return self.show_extra(Extra::Web, window, cx);
        }
        self.close_tab_menu(window, cx);
        self.open_page(None, None, true, window, cx);
    }

    /// Máy đó dùng plugin Trình duyệt, nên mỗi trang là một tab.
    pub(crate) fn has_pages(&self, machine: u16, cx: &App) -> bool {
        let own = machine == 0 && crate::plugins::has(crate::plugins::BROWSER, cx);
        own || self.webs.get(&machine).is_some_and(|w| w.frames.is_some())
    }

    /// `after`: đứng ngay sau ô này. `show`: chuyển sang nó luôn.
    pub(crate) fn open_page(
        &mut self,
        url: Option<String>,
        after: Option<TermId>,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let beside = after.and_then(|id| self.layout.extras.get(&id)).map(|(place, _)| place.clone());
        let Some(place) = beside.or(self.layout.selected.clone()) else {
            return self.say(t!("Choose or create a worktree first."), cx);
        };
        let extra = Extra::Page { id: fresh_page() };
        let id = match (show, after) {
            (true, None) => self.layout.show_extra(&place, extra),
            _ => self.layout.add_behind(&place, extra, after),
        };
        if show {
            self.layout.reveal(id);
        }
        self.ensure_extra(id, window, cx);
        if let Some((ExtraView::Web(pane), _)) = self.extras.get(&id) {
            let pane = pane.clone();
            match url {
                Some(url) => pane.update(cx, |p, cx| p.open(url, cx)),
                // Tab trống thì để sẵn con trỏ ở ô địa chỉ.
                None => window.defer(cx, move |window, cx| {
                    pane.update(cx, |p, cx| p.focus_address(window, cx));
                }),
            }
        }
        self.changed(window, cx);
    }

    /// Trang trong ô này, theo tin mới nhất của trình duyệt.
    pub(crate) fn page_tab(&self, id: TermId) -> Option<&WebTab> {
        let (place, Extra::Page { id }) = self.layout.extras.get(&id)? else { return None };
        let web = self.webs.get(&machine_of_path(place))?;
        web.tabs.iter().chain(&web.kept).find(|t| t.id == *id)
    }

    pub(crate) fn mute_page(&mut self, id: TermId, cx: &mut Context<Self>) {
        self.ensure_pane(id, |pane, cx| pane.quietly(Action::Mute, cx), cx);
    }

    fn ensure_pane(
        &mut self,
        id: TermId,
        then: impl FnOnce(&mut WebPane, &mut Context<WebPane>),
        cx: &mut Context<Self>,
    ) {
        if let Some((ExtraView::Web(pane), _)) = self.extras.get(&id) {
            pane.clone().update(cx, then);
        }
    }

    /// Đóng ô thì đóng luôn trang của nó.
    pub(crate) fn drop_page(&mut self, id: TermId) {
        let Some((place, Extra::Page { id })) = self.layout.extras.get(&id).cloned() else { return };
        CLOSING.with_borrow_mut(|c| c.insert(id.clone()));
        if let Some(client) = self.client_on(machine_of_path(&place)) {
            let aim = Aim { tab: Some(id.clone()), ..Aim::default() };
            client.call_then(Request::Web { action: Action::CloseTab, aim }, |_| {});
        }
        self.closed.push(tabs::Closed::page(place, id));
    }

    /// Khớp hàng tab với những trang đang mở: agent mở trang thì có thêm tab, trang tự đóng thì tab đi theo.
    fn sync_pages(&mut self, machine: u16, was: &WebState, now: &WebState) -> bool {
        if now.frames.is_none() {
            return false;
        }
        let mut moved = false;
        // Khung xem Chrome cũ thành tab web, giờ đã có trình duyệt thật.
        for (place, extra) in self.layout.extras.values_mut() {
            if *extra == Extra::Web && machine_of_path(place) == machine {
                *extra = Extra::Page { id: fresh_page() };
                moved = true;
            }
        }
        if moved {
            let stale: Vec<_> =
                self.extras.iter().filter(|(_, (v, _))| matches!(v, ExtraView::Web(_))).collect();
            let stale: Vec<_> = stale.into_iter().map(|(&id, _)| id).collect();
            stale.iter().for_each(|id| drop(self.extras.remove(id)));
        }
        let there: HashSet<&String> = now.tabs.iter().map(|t| &t.id).collect();
        CLOSING.with_borrow_mut(|c| c.retain(|id| there.contains(id)));
        // Vừa mở lên thì chưa biết trang nào mất: trang trống không được nhớ lại, khung của nó sẽ tự xin.
        for gone in was.tabs.iter().filter(|t| was.running && !there.contains(&t.id)) {
            if let Some(id) = self.layout.page(&gone.id) {
                self.extras.remove(&id);
                self.layout.remove(id);
                moved = true;
            }
        }
        let known = self.places();
        for tab in &now.tabs {
            if self.layout.page(&tab.id).is_some() || CLOSING.with_borrow(|c| c.contains(&tab.id)) {
                continue;
            }
            let opener = self.layout.page(&tab.more.opener);
            let near = opener.and_then(|id| self.layout.extras.get(&id)).map(|(p, _)| p.clone());
            let own = Some(tab.more.place.clone()).filter(|p| known.contains(p));
            let here = self.layout.selected.clone().filter(|p| machine_of_path(p) == machine);
            let any = known.iter().find(|p| machine_of_path(p) == machine).cloned();
            let Some(place) = near.or(own).or(here).or(any) else { continue };
            // Bấm liên kết trong trang đang xem thì sang trang mới, còn lại mở ở phía sau.
            let follow = !tab.more.quiet && opener.is_some_and(|id| self.layout.focused() == Some(id));
            let id = self.layout.add_behind(&place, Extra::Page { id: tab.id.clone() }, opener);
            if follow {
                self.layout.reveal(id);
            }
            moved = true;
        }
        moved
    }

    pub(crate) fn ensure_extra(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        if self.extras.contains_key(&id) {
            return;
        }
        let Some((place, extra)) = self.layout.extras.get(&id).cloned() else { return };
        let machine = machine_of_path(&place);
        let Some(client) = self.client_on(machine).cloned() else { return };
        let mut kept = Vec::new();
        let view = match extra {
            Extra::File { path } => {
                let shown = path.clone();
                let view = cx.new(|cx| FilePane::new(path, client, cx));
                kept.push(cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                    FileEvent::Open(path) => {
                        this.show_extra(Extra::File { path: path.clone() }, window, cx);
                    }
                    FileEvent::Say(text) => this.say(text.clone(), cx),
                    FileEvent::Menu(menu) => this.code_menu(&shown, menu, window, cx),
                }));
                ExtraView::File(view)
            }
            Extra::Changes => {
                let here = place.clone();
                let view = cx.new(|cx| ChangesPane::new(place, client, cx));
                kept.push(cx.subscribe_in(&view, window, move |this, pane, event, window, cx| match event {
                    ChangesEvent::Open(path) => {
                        this.show_extra(Extra::File { path: path.clone() }, window, cx);
                    }
                    ChangesEvent::Menu { path, exists, at } => {
                        let pane = pane.read(cx).can_discard(path).then(|| pane.downgrade());
                        let from = Source::Changes(pane);
                        this.file_menu(here.clone(), path.clone(), false, *exists, from, *at, window, cx);
                    }
                    ChangesEvent::Code(path, menu) => this.code_menu(&here.join(path), menu, window, cx),
                    ChangesEvent::Discard(paths) => {
                        let (pane, paths) = (pane.downgrade(), paths.clone());
                        this.show_dialog(Kind::Discard { pane, paths }, window, cx);
                    }
                    ChangesEvent::Abort(working) => {
                        let (pane, working) = (pane.downgrade(), *working);
                        this.show_dialog(Kind::Abort { pane, working }, window, cx);
                    }
                }));
                ExtraView::Changes(view)
            }
            Extra::Search => {
                let here = place.clone();
                let view = cx.new(|cx| SearchPane::new(place, client, cx));
                kept.push(cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                    SearchEvent::Open(path, line) => this.open_line(here.join(path), Some(*line), window, cx),
                    SearchEvent::Menu { path, at } => {
                        this.file_menu(
                            here.clone(),
                            path.clone(),
                            false,
                            true,
                            Source::Other,
                            *at,
                            window,
                            cx,
                        );
                    }
                }));
                ExtraView::Search(view)
            }
            Extra::History { file } => {
                let here = place.clone();
                let view = cx.new(|cx| HistoryPane::new(place, file, client, cx));
                kept.push(cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                    HistoryEvent::Menu { entry, at } => this.commit_menu(entry, *at, window, cx),
                    HistoryEvent::File { path, at } => {
                        this.file_menu(
                            here.clone(),
                            path.clone(),
                            false,
                            true,
                            Source::Other,
                            *at,
                            window,
                            cx,
                        );
                    }
                    HistoryEvent::Code(path, menu) => this.code_menu(&here.join(path), menu, window, cx),
                }));
                ExtraView::History(view)
            }
            Extra::Web | Extra::Page { .. } => {
                let page = if let Extra::Page { id } = extra { Some(id) } else { None };
                let state = self.webs.get(&machine).cloned();
                let view = cx.new(|cx| WebPane::new(client, machine != 0, page, place, state, cx));
                // Tên tab lấy từ tên trang.
                kept.push(cx.observe(&view, |_, _, cx| cx.notify()));
                kept.push(cx.subscribe_in(&view, window, move |this, pane, event, window, cx| match event {
                    WebEvent::Menu(menu) => this.web_menu(id, pane, menu.clone(), window, cx),
                    WebEvent::More(at) => this.web_more(pane, *at, window, cx),
                    WebEvent::Install => this.open_plugins(window, cx),
                    WebEvent::Tell(text) => this.insert_text(window, cx, |_| format!("{} ", text.trim_end())),
                }));
                ExtraView::Web(view)
            }
        };
        let focus = view.focus(cx);
        kept.push(cx.on_focus_in(&focus, window, move |this, window, cx| {
            if this.layout.focused() != Some(id) {
                this.layout.reveal(id);
                this.changed(window, cx);
            }
        }));
        self.extras.insert(id, (view, kept));
    }

    /// Ô khuất thì ngừng hỏi và ngừng nhận hình.
    pub(crate) fn mark_visible(&mut self, visible: &[TermId], cx: &mut Context<Self>) {
        for (id, (view, _)) in &self.extras {
            view.set_visible(visible.contains(id), cx);
        }
    }

    pub(crate) fn extra_name(&self, id: TermId, cx: &App) -> Option<String> {
        Some(match &self.layout.extras.get(&id)?.1 {
            Extra::File { path } => folder_name(path),
            Extra::Changes => t!("Changes").into(),
            Extra::Search => t!("Search").into(),
            Extra::History { file: None } => t!("History").into(),
            Extra::History { file: Some(file) } => t!("History of {}", folder_name(Path::new(file))),
            Extra::Page { .. } => self.page_tab(id).map_or_else(|| t!("New tab").into(), page_name),
            Extra::Web => match self.extras.get(&id) {
                Some((ExtraView::Web(view), _)) => view.read(cx).title(),
                _ => t!("Browser").into(),
            },
        })
    }

    fn web_panes(&self, machine: u16) -> Vec<Entity<WebPane>> {
        let mine =
            |id: &TermId| self.layout.extras.get(id).is_some_and(|(p, _)| machine_of_path(p) == machine);
        self.extras
            .iter()
            .filter(|(id, _)| mine(id))
            .filter_map(|(_, (view, _))| if let ExtraView::Web(v) = view { Some(v.clone()) } else { None })
            .collect()
    }

    /// Bản cũ còn chạy thì đóng, khung nào đang mở thì mở lại bằng bản mới với đủ tab cũ.
    pub(crate) fn plugin_changed(&mut self, news: &crate::plugins::Changed, cx: &mut Context<Self>) {
        if news.id != crate::plugins::BROWSER {
            return;
        }
        let Some(client) = self.client_on(0).cloned() else { return };
        let panes = if news.gone { Vec::new() } else { self.web_panes(0) };
        cx.spawn(async move |_, cx| {
            let _ = ask(&client, Request::Web { action: Action::Quit, aim: Aim::default() }).await;
            for pane in panes {
                pane.update(cx, |pane, cx| pane.wake(cx));
            }
        })
        .detach();
    }

    pub(crate) fn web_changed(
        &mut self,
        machine: u16,
        state: WebState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if machine == 0 {
            crate::plugins::set_running(state.running && state.frames.is_some(), cx);
        }
        let was = self.webs.remove(&machine).unwrap_or_default();
        // Trình duyệt tắt thì tab vẫn nằm đó: giữ tên và biểu tượng cho dễ nhận.
        let tabs = if state.running { state.tabs.clone() } else { was.tabs.clone() };
        self.webs.insert(machine, WebState { tabs, ..state.clone() });
        // Bố cục là của chung các cửa sổ: một cửa sổ lo là đủ.
        if windows::is_first(window.window_handle().window_id()) && self.sync_pages(machine, &was, &state) {
            self.changed(window, cx);
        }
        for pane in self.web_panes(machine) {
            pane.update(cx, |pane, cx| pane.changed(state.clone(), cx));
        }
        cx.notify();
    }

    pub(crate) fn web_picture(&mut self, machine: u16, jpeg: Vec<u8>, cx: &mut Context<Self>) {
        // Cùng lúc chỉ xem được một trang của máy khác: trang vừa xin hình sau cùng.
        let panes = self.web_panes(machine).into_iter().filter(|p| p.read(cx).visible);
        let Some(pane) = panes.max_by_key(|p| p.read(cx).asked_at) else { return };
        pane.update(cx, |pane, cx| pane.receive(jpeg, cx));
    }

    /// Mở file, và đứng ở đúng dòng nếu biết.
    pub(crate) fn open_line(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_extra(Extra::File { path }, window, cx);
        let id = self.layout.focused();
        if let (Some(line), Some((ExtraView::File(view), _))) = (line, id.and_then(|id| self.extras.get(&id)))
        {
            view.clone().update(cx, |v, cx| v.go_to(line, cx));
        }
    }

    /// Ô tìm đã mở sẵn thì quay lại nó, bôi sẵn chữ cũ để gõ đè.
    pub(crate) fn find_in_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_extra(Extra::Search, window, cx);
        let id = self.layout.focused();
        if let Some((ExtraView::Search(view), _)) = id.and_then(|id| self.extras.get(&id)) {
            let input = view.read(cx).input.clone();
            input.update(cx, |i, cx| i.select_all(cx));
            window.focus(&input.read(cx).focus.clone(), cx);
        }
    }

    /// File hoặc thư mục vừa đổi tên trong cây: tab đang xem nó đi theo.
    pub(crate) fn files_moved(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in self.layout.move_files(from, to) {
            self.extras.remove(&id);
        }
        self.changed(window, cx);
    }

    /// Đóng những tab đang xem thứ vừa bị xoá.
    pub(crate) fn files_gone(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let inside = |e: &Extra| matches!(e, Extra::File { path: p } if p.starts_with(path));
        let ids: Vec<_> =
            self.layout.extras.iter().filter(|(_, (_, e))| inside(e)).map(|(&id, _)| id).collect();
        for id in ids {
            self.close(id, window, cx);
        }
    }

    /// Bấm vào một đường dẫn in trong terminal.
    pub(crate) fn open_path_from(
        &mut self,
        term: TermId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(info) = self.terms.get(&term) else { return };
        let Some(client) = self.client_on(machine_of_term(term)).cloned() else { return };
        let text = text.trim_end_matches(['.', ',', ':', ';']);
        // Tách phần `:dòng:cột` ở cuối.
        let (mut name, mut line) = (text, None);
        while let Some((rest, number)) = name.rsplit_once(':') {
            if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
                break;
            }
            line = number.parse::<u32>().ok();
            name = rest;
        }
        let scope = x_agents_core::scope::Scope { machine: machine_of_term(term) };
        let place = self.place_for(info);
        let tries: Vec<PathBuf> = if name.starts_with('/') {
            vec![scope.path(Path::new(name))]
        } else {
            let name =
                name.strip_prefix("a/").or(name.strip_prefix("b/")).map_or(vec![name], |r| vec![name, r]);
            // `./a` và `a` là một, đừng mở hai tab.
            let clean = |p: PathBuf| p.components().collect::<PathBuf>();
            name.iter().flat_map(|n| [clean(info.cwd.join(n)), clean(place.join(n))]).collect()
        };
        let shown = name.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            for path in tries {
                if exists(&client, &path).await {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.open_line(path, line, window, cx);
                    });
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| this.say(t!("File not found: {shown}."), cx));
        })
        .detach();
    }

    /// Tìm file theo chữ đang gõ trong menu.
    pub(crate) fn find_files(&mut self, cx: &mut Context<Self>) {
        let (Some(menu), Some(place)) = (&mut self.menu, self.layout.selected.clone()) else { return };
        let query = menu.search.read(cx).text().trim().to_owned();
        if query.chars().count() < 2 || query.contains("://") {
            menu.files.clear();
            return;
        }
        let Some(client) = self.client_on(machine_of_path(&place)).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let request = Request::FileFind { place, query: query.clone() };
            let Ok(Reply::Files { files }) = ask(&client, request).await else { return };
            let _ = this.update(cx, |this, cx| {
                // Kết quả về trễ của chữ cũ thì bỏ.
                if let Some(menu) = this.menu.as_mut().filter(|m| m.search.read(cx).text().trim() == query) {
                    menu.files = files;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
