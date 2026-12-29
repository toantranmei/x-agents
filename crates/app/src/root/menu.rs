//! Menu tab mới: chọn, tìm, mở agent và mở thứ bên ngoài.

use super::*;
use crate::layout::Extra;
use crate::ui::organisms::settings::Section;
use x_agents_core::accounts::Account;
use x_agents_core::ports::Port;
use x_agents_core::sessions::Session;
use x_agents_lang::t;

impl Root {
    pub(crate) fn open_tab_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        // Vừa thêm tài khoản trong cấu hình shell thì lần mở menu này đã thấy.
        let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        self.find_agents(machine, window, cx);
        let search = cx.new(|cx| TextInput::new(t!("Find a tab, type an address or a command…"), cx).bare());
        let prompt = cx.new(|cx| TextInput::new(t!("Prompt (optional)"), cx));
        let changes = [&search, &prompt].map(|input| {
            cx.subscribe(input, |this, _, _: &Changed, cx| {
                if let Some(menu) = this.menu.as_mut().filter(|m| m.side.is_none()) {
                    menu.index = 0;
                }
                this.find_files(cx);
                cx.notify();
            })
        });
        window.focus(&search.read(cx).focus.clone(), cx);
        let at = point(at.x - px(12.), tokens::bar());
        self.menu = Some(TabMenu {
            at,
            search,
            prompt,
            index: 0,
            side: None,
            sessions: Vec::new(),
            ports: Vec::new(),
            files: Vec::new(),
            _changes: changes,
        });
        if let Some(place) = self.layout.selected.clone() {
            self.ask(Request::Ports { place }, window, cx, |this, result, _, cx| {
                if let (Some(menu), Ok(Reply::Ports { ports })) = (&mut this.menu, result) {
                    menu.ports = ports;
                    cx.notify();
                }
            });
        }
        self.ask_sessions(window, cx, |this, all, _, cx| {
            let open: Vec<_> =
                this.terms.values().filter_map(|t| t.agent.as_ref()?.session.clone()).collect();
            if let Some(menu) = &mut this.menu {
                menu.sessions = all.into_iter().filter(|s| !open.contains(&s.id)).collect();
                cx.notify();
            }
        });
        cx.notify();
    }

    /// Phiên agent cũ của chỗ đang xem.
    pub(crate) fn ask_sessions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<Session>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(cwd) = self.layout.selected.clone() else { return };
        self.ask(self.sessions_request(cwd, false), window, cx, |this, result, window, cx| {
            let all = if let Ok(Reply::Sessions { sessions }) = result { sessions } else { Vec::new() };
            then(this, all, window, cx);
        });
    }

    pub(crate) fn sessions_request(&self, cwd: PathBuf, all: bool) -> Request {
        let own = |kind: agents::Kind| {
            Some(self.commands.get(kind))
                .filter(|c| !c.is_empty())
                .unwrap_or(kind.default_command())
                .to_owned()
        };
        Request::AgentSessions {
            cwd,
            claude: own(agents::Kind::Claude),
            codex: own(agents::Kind::Codex),
            all,
        }
    }

    pub(crate) fn close_tab_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.focus_terminal(window, cx);
        cx.notify();
    }

    pub(crate) fn tab_menu_items(&self, cx: &App) -> Vec<Item> {
        let Some(menu) = &self.menu else { return Vec::new() };
        let place = |id: TermId| {
            let path = self.layout.everywhere().find(|(_, p)| p.terms().any(|t| t == id))?.0;
            let tree = self.projects.iter().flat_map(|p| &p.worktrees).find(|w| w.path == *path);
            Some(tree.map_or_else(|| folder_name(path), branch_name))
        };
        let tabs: Vec<_> =
            self.terms.keys().map(|&id| (id, self.term_name(id), place(id).unwrap_or_default())).collect();
        let shown: Vec<_> = self.commands.shown().collect();
        launcher::items(
            menu.search.read(cx).text(),
            (&shown, &self.other_accounts()),
            &self.quick,
            &menu.sessions,
            &menu.ports,
            &menu.files,
            &tabs,
        )
    }

    pub(crate) fn tab_menu_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.tab_menu_items(cx).len();
        let Some(menu) = &mut self.menu else { return };
        if let Some(side) = &mut menu.side {
            // Trong bảng bên cạnh, mũi tên chọn model.
            let now = side.model.map_or(0, |i| i + 1);
            let next = turn(now, side.models.len() + 1, by).checked_sub(1);
            return self.pick_model(next, cx);
        }
        menu.index = turn(menu.index, count, by);
        cx.notify();
    }

    pub(crate) fn tab_menu_hover(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.as_mut().filter(|m| m.side.is_none() && m.index != index) {
            menu.index = index;
            cx.notify();
        }
    }

    pub(crate) fn tab_menu_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match &self.menu {
            Some(TabMenu { side: Some(side), .. }) => {
                let (kind, account) = (side.kind, side.account.clone());
                self.toggle_side(kind, account, window, cx);
            }
            _ => self.close_tab_menu(window, cx),
        }
    }

    pub(crate) fn tab_menu_confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        if menu.side.is_some() {
            return self.launch_side(window, cx);
        }
        let index = menu.index;
        if let Some(item) = self.tab_menu_items(cx).into_iter().nth(index) {
            self.tab_menu_pick(item, window, cx);
        }
    }

    /// Tab: mở bảng tuỳ chọn của agent đang sáng.
    pub(crate) fn tab_menu_next(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.menu.as_ref().filter(|m| m.side.is_none()).map(|m| m.index);
        match index.and_then(|i| self.tab_menu_items(cx).into_iter().nth(i)) {
            Some(Item::Agent(kind)) => self.toggle_side(kind, None, window, cx),
            Some(Item::Account(account)) => self.toggle_side(account.kind, Some(account), window, cx),
            _ => {}
        }
    }

    pub(crate) fn toggle_side(
        &mut self,
        kind: agents::Kind,
        account: Option<Account>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.menu else { return };
        let close = menu.side.as_ref().is_some_and(|s| s.kind == kind && s.account == account);
        menu.side =
            (!close).then(|| Side { kind, account, models: kind.models(), model: None, effort: None });
        let input = if close { &menu.search } else { &menu.prompt };
        let focus = input.read(cx).focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn pick_model(&mut self, model: Option<usize>, cx: &mut Context<Self>) {
        if let Some(side) = self.menu.as_mut().and_then(|m| m.side.as_mut()) {
            side.model = model;
            // Mỗi model có các mức riêng: mức cũ không dùng được thì về mặc định.
            let levels = side.kind.efforts_for(model.and_then(|i| side.models.get(i)));
            side.effort = side.effort.take().filter(|e| levels.contains(e));
            cx.notify();
        }
    }

    pub(crate) fn pick_effort(&mut self, effort: Option<String>, cx: &mut Context<Self>) {
        if let Some(side) = self.menu.as_mut().and_then(|m| m.side.as_mut()) {
            side.effort = effort;
            cx.notify();
        }
    }

    fn side_command<'a>(&'a self, side: &'a Side) -> &'a str {
        side.account.as_ref().map_or(self.commands.get(side.kind), |a| &a.command)
    }

    pub(crate) fn launch_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(TabMenu { side: Some(side), prompt, .. }) = &self.menu else { return };
        let model = side.model.and_then(|i| side.models.get(i)).map(|m| m.id.as_str());
        let line =
            side.kind.launch(self.side_command(side), model, side.effort.as_deref(), prompt.read(cx).text());
        self.tab_menu_run(Some(line), window, cx);
    }

    /// Mở thứ này bằng chat, bất kể Cài đặt đang chọn gì.
    pub(crate) fn tab_menu_chat(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let opening = match item {
            Item::Agent(kind) => chat::Opening::new(*kind, self.commands.get(*kind)),
            Item::Account(account) => chat::Opening::new(account.kind, &account.command),
            Item::Session(session) => chat::Opening::resume(session),
            _ => return,
        };
        self.close_tab_menu(window, cx);
        self.open_chat(Slot::Tab, opening, window, cx);
    }

    /// Mở chat với model, mức suy nghĩ và câu đầu tiên đã chọn ở bảng bên cạnh.
    pub(crate) fn chat_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(TabMenu { side: Some(side), prompt, .. }) = &self.menu else { return };
        let opening = chat::Opening {
            model: side.model.and_then(|i| side.models.get(i)).map(|m| m.id.clone()),
            effort: side.effort.clone(),
            prompt: prompt.read(cx).text().to_owned(),
            ..chat::Opening::new(side.kind, self.side_command(side))
        };
        self.close_tab_menu(window, cx);
        self.open_chat(Slot::Tab, opening, window, cx);
    }

    pub(crate) fn tab_menu_pick(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            Item::Agent(kind) => {
                self.close_tab_menu(window, cx);
                self.open_agent(kind, window, cx);
            }
            Item::Account(account) => {
                self.close_tab_menu(window, cx);
                self.open_account(&account, window, cx);
            }
            Item::Quick(quick) => {
                self.close_tab_menu(window, cx);
                let name = Some(quick.label().to_owned());
                self.open_named(Slot::Tab, Some(quick.line), name, window, cx);
            }
            Item::Port(Port { port, .. }) => {
                let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
                self.open_port(machine, port, window, cx);
            }
            Item::File(path) => {
                if let Some(place) = self.layout.selected.clone() {
                    self.show_extra(Extra::File { path: place.join(path) }, window, cx);
                }
            }
            Item::Session(session) => {
                self.close_tab_menu(window, cx);
                self.open_session(Slot::Tab, &session, window, cx);
            }
            Item::Run(line) => self.tab_menu_run(Some(line), window, cx),
            Item::Url(url) => self.open_browser(Some(url), window, cx),
            Item::Settings => self.open_settings_at(Section::Agent, window, cx),
            Item::Tab(id, ..) => {
                self.menu = None;
                self.layout.reveal(id);
                self.changed(window, cx);
            }
        }
    }

    pub(crate) fn tab_menu_run(&mut self, line: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_menu(window, cx);
        self.open(Slot::Tab, line, window, cx);
    }

    /// Chạy một việc ngoài app; hỏng thì báo ở thanh dưới.
    pub(crate) fn outside(
        &mut self,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_tab_menu(window, cx);
        let done = cx.background_spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            if let Err(e) = done.await {
                let _ = this.update(cx, |this, cx| this.say(e, cx));
            }
        })
        .detach();
    }

    pub(crate) fn open_browser(&mut self, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.outside(move || launcher::open_chrome(url.as_deref()), window, cx);
    }

    pub(crate) fn open_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.outside(launcher::open_simulator, window, cx);
    }

    pub(crate) fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_menu(window, cx);
        let Some(place) = self.layout.selected.clone() else { return };
        if machine_of_path(&place) != 0 {
            return self.say(t!("Notes cannot be created on another machine yet."), cx);
        }
        match launcher::new_note(&place) {
            Ok(path) => {
                cx.open_with_system(&launcher::native(&path));
                self.say(t!("Created {}", path.display()), cx);
            }
            Err(e) => self.say(e, cx),
        }
    }
}
