//! Cài đặt: lưu ngay khi đổi, không có nút Lưu.

use super::*;
use crate::shortcuts;
use crate::ui::organisms::settings::Section;
use crate::ui::organisms::settings::{List, PairRow};
use x_agents_core::agents::Kind as Agent;
use x_agents_core::guide::Guide;
use x_agents_lang::t;

impl Root {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(Section::Look, window, cx);
    }

    /// Esc: đang tìm thì xoá chữ tìm trước, rồi mới rời trang.
    pub(crate) fn leave_settings(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.settings.as_ref().map(|p| p.search.clone());
        match search.filter(|s| !s.read(cx).text().is_empty()) {
            Some(search) => search.update(cx, |s, cx| s.set("", cx)),
            None => self.close_settings(window, cx),
        }
    }

    pub(crate) fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        page.section = section;
        page.recording = None;
        let (search, focus) = (page.search.clone(), page.focus.clone());
        search.update(cx, |s, cx| s.set("", cx));
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn open_settings_at(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        (self.clean, self.plugins) = (None, None);
        let mut changes = Vec::new();
        let agents = agents::KINDS.map(|kind| {
            let input = cx.new(|cx| TextInput::new(t!("hidden from the menu"), cx));
            input.update(cx, |i, cx| i.set(self.commands.get(kind), cx));
            changes.push(cx.subscribe(&input, |this, _, _: &Changed, cx| this.save_agents(cx)));
            input
        });
        let search = cx.new(|cx| TextInput::new(t!("Search settings"), cx).bare());
        changes.push(cx.subscribe(&search, |_, _, _: &Changed, cx| cx.notify()));
        let shell = cx.new(|cx| {
            TextInput::new(
                if cfg!(windows) {
                    t!("pwsh, cmd, wsl or C:/Program Files/Git/bin/bash.exe")
                } else {
                    t!("bash, fish or /bin/bash")
                },
                cx,
            )
        });
        changes.push(cx.subscribe_in(&shell, window, |this, input, _: &Changed, window, cx| {
            let name = input.read(cx).text().trim().to_owned();
            // Đang gõ dở hoặc vừa xoá trống thì giữ shell cũ.
            if !name.is_empty() {
                this.save_shell(name, window, cx);
            }
        }));
        let quick = self
            .quick
            .clone()
            .into_iter()
            .map(|q| self.pair_row(List::Quick, [&q.name, &q.line], cx))
            .collect();
        // Máy ghép bằng mã có danh sách riêng ở trên.
        let machines = self.hosts.iter().filter_map(|h| h.remote.clone()).filter(|m| m.key().is_none());
        let machines: Vec<Machine> = machines.collect();
        let machines = machines
            .into_iter()
            .map(|m| PairRow {
                id: m.id,
                fast: m.fast,
                ..self.pair_row(List::Machines, [&m.name, &m.host], cx)
            })
            .collect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.settings = Some(SettingsPage {
            focus,
            section,
            search,
            agents,
            shell,
            custom: false,
            system_shell: String::new(),
            quick,
            machines,
            code: cx.new(|cx| TextInput::new(t!("code on the other machine, e.g. 7KX4P-9QTM2"), cx)),
            home: home::Home::new(cx),
            error: None,
            awake: None,
            guides: Vec::new(),
            tools: Vec::new(),
            logins: Vec::new(),
            ties: HashMap::new(),
            leaving: None,
            login_error: None,
            #[cfg(target_os = "macos")]
            behind: None,
            recording: None,
            key_error: None,
            _changes: changes,
        });
        self.ask(Request::SettingsGet, window, cx, |this, result, _, cx| {
            let Some(page) = &mut this.settings else { return };
            match result {
                Ok(Reply::Settings { shell, system_shell, awake }) => {
                    page.awake = Some(awake);
                    page.system_shell = system_shell;
                    page.custom = !shell.is_empty();
                    page.shell.clone().update(cx, |i, cx| i.set(&shell, cx));
                }
                Ok(_) => {}
                Err(_) => page.error = Some(t!("Restart the background process to choose a shell.").into()),
            }
            cx.notify();
        });
        self.look_at_tools(window, cx);
        self.look_at_logins(window, cx);
        self.look_for_newest(cx);
        #[cfg(target_os = "macos")]
        self.look_behind(window, cx);
        cx.notify();
    }

    /// Máy nào đang nối thì hỏi: có những chương trình nào, và agent nào đã được dạy lệnh `x-agents`.
    pub(crate) fn look_at_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for machine in self.hosts.iter().filter(|h| h.client().is_some()).map(|h| h.id).collect::<Vec<_>>() {
            // Máy chạy bản cũ không hiểu câu hỏi: không hiện máy đó.
            self.ask_on(machine, Request::GuidesGet, window, cx, move |this, result, _, cx| {
                if let Ok(Reply::Guides { guides }) = result {
                    this.keep_guides(machine, guides, cx);
                }
            });
            self.ask_on(machine, Request::ToolsFind, window, cx, move |this, result, _, cx| {
                if let (Some(page), Ok(Reply::Tools { tools })) = (&mut this.settings, result) {
                    page.tools.retain(|(m, _)| *m != machine);
                    page.tools.push((machine, tools));
                    page.tools.sort_by_key(|(m, _)| *m);
                    cx.notify();
                }
            });
        }
    }

    /// Chạy lệnh cài hay đăng nhập trong một terminal của máy đó, để bạn thấy nó làm gì và trả lời nếu nó hỏi.
    pub(crate) fn run_for_tool(
        &mut self,
        machine: u16,
        name: String,
        line: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.layout.selected.clone().filter(|p| machine_of_path(p) == machine);
        let some =
            || self.projects.iter().find(|p| machine_of_path(&p.path) == machine).map(|p| p.path.clone());
        let Some(place) = here.or_else(some) else {
            cx.write_to_clipboard(ClipboardItem::new_string(line));
            return self.say(t!("Copied. Paste it into a terminal on that machine."), cx);
        };
        self.select(place, window, cx);
        self.open_named(Slot::Tab, Some(line), Some(name), window, cx);
    }

    fn keep_guides(&mut self, machine: u16, guides: Vec<Guide>, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        page.guides.retain(|(m, _)| *m != machine);
        page.guides.push((machine, guides));
        page.guides.sort_by_key(|(m, _)| *m);
        cx.notify();
    }

    pub(crate) fn set_guide(
        &mut self,
        machine: u16,
        kind: Agent,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_on(machine, Request::GuideSet { kind, on }, window, cx, move |this, result, _, cx| {
            match result {
                Ok(Reply::Guides { guides }) => this.keep_guides(machine, guides, cx),
                Ok(_) => {}
                Err(e) => this.say(e, cx),
            }
        });
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        self.settings = None;
        self.changed(window, cx);
    }

    /// Gọi khi rời trang cài đặt, để không nối tới địa chỉ mới gõ được một nửa.
    pub(crate) fn save_machines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let mut next = self.last_machine();
        let mut all = Vec::new();
        for row in &page.machines {
            let [name, host] = row.inputs.each_ref().map(|i| i.read(cx).text().trim().to_owned());
            if host.is_empty() {
                continue;
            }
            // Đổi địa chỉ là một máy khác, nên cần số mới.
            let same = |h: &&Host| h.id == row.id && h.remote.as_ref().is_some_and(|m| m.host == host);
            let id = self.hosts.iter().find(same).map(|h| h.id).unwrap_or_else(|| {
                next += 1;
                next
            });
            let name = if name.is_empty() { host.clone() } else { name };
            all.push(Machine { id, name, host, fast: row.fast });
        }
        all.extend(self.hosts.iter().filter_map(|h| h.remote.clone()).filter(|m| m.key().is_some()));
        if all == self.hosts.iter().filter_map(|h| h.remote.clone()).collect::<Vec<_>>() {
            return;
        }
        if let Err(e) = save_json(&self.paths.machines(), &all) {
            self.say(t!("Could not save the settings: {e}"), cx);
        }
        self.machines_changed(all, window, cx);
    }

    pub(crate) fn next_setting(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let pairs = |rows: &'_ [PairRow]| rows.iter().flat_map(|r| r.inputs.clone()).collect::<Vec<_>>();
        // Chỉ đi qua những ô đang thấy, ô tìm kiếm đứng đầu.
        let mut inputs = vec![page.search.clone()];
        match page.section {
            Section::Terminal => {
                inputs.extend(page.custom.then(|| page.shell.clone()));
                inputs.extend(pairs(&page.quick));
            }
            Section::Agent => inputs.extend(page.agents.clone()),
            Section::Remote => {
                inputs.push(page.code.clone());
                inputs.extend(pairs(&page.machines));
            }
            _ => {}
        }
        let all: Vec<FocusHandle> = inputs.iter().map(|i| i.read(cx).focus.clone()).collect();
        let next = all.iter().position(|f| f.is_focused(window)).map_or(0, |i| (i + 1) % all.len());
        window.focus(&all[next], cx);
    }

    fn pair_row(&mut self, list: List, values: [&str; 2], cx: &mut Context<Self>) -> PairRow {
        let hints = match list {
            List::Quick => [t!("name, e.g. Run web"), t!("command, e.g. pnpm dev")],
            List::Machines => [t!("name, e.g. Home"), t!("SSH address, e.g. me@home-pc")],
        };
        let inputs = [0, 1].map(|i| {
            let input = cx.new(|cx| TextInput::new(hints[i], cx));
            input.update(cx, |input, cx| input.set(values[i], cx));
            input
        });
        let changes = inputs
            .each_ref()
            .map(|input| cx.subscribe(input, move |this, _, _: &Changed, cx| this.save_pairs(list, cx)));
        PairRow { id: 0, fast: false, inputs, _changes: changes }
    }

    pub(crate) fn add_pair(&mut self, list: List, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.pair_row(list, ["", ""], cx);
        let focus = row.inputs[0].read(cx).focus.clone();
        if let Some(page) = &mut self.settings {
            page.list(list).push(row);
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_fast(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.settings.as_mut().and_then(|p| p.machines.get_mut(index)) {
            row.fast = !row.fast;
            cx.notify();
        }
    }

    pub(crate) fn remove_pair(&mut self, list: List, index: usize, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.settings {
            page.list(list).remove(index);
            self.save_pairs(list, cx);
            cx.notify();
        }
    }

    fn save_pairs(&mut self, list: List, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let rows: Vec<[String; 2]> = page
            .list(list)
            .iter()
            .map(|row| row.inputs.each_ref().map(|i| i.read(cx).text().trim().to_owned()))
            .collect();
        let saved = match list {
            List::Quick => {
                let all = rows.into_iter().map(|[name, line]| Quick { name, line });
                self.quick = all.filter(|q| !q.line.is_empty()).collect();
                save_json(&self.paths.quick(), &self.quick)
            }
            // Gõ dở mà nối ngay thì sai địa chỉ: để tới lúc đóng trang.
            List::Machines => return,
        };
        if let Err(e) = saved {
            self.say(t!("Could not save the settings: {e}"), cx);
        }
    }

    pub(crate) fn set_awake(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(Request::AwakeSet { on }, window, cx, move |this, result, _, cx| {
            match (&mut this.settings, result) {
                (Some(page), Ok(_)) => page.awake = Some(on),
                (_, Err(e)) => this.say(e, cx),
                _ => {}
            }
            cx.notify();
        });
    }

    pub(crate) fn pick_theme(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.theme = id.into();
        self.use_theme(window, cx);
        self.changed(window, cx);
    }

    /// Chờ người dùng bấm phím mới cho một việc.
    pub(crate) fn record_key(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        // Bắt trước mọi phím tắt khác, không thì bấm ⌘W để ghi lại sẽ đóng luôn thứ gì đó.
        let catch = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let stroke = event.keystroke.clone();
            let _ = this.update(cx, |this, cx| this.key_recorded(id, &stroke, cx));
        });
        let Some(page) = &mut self.settings else { return };
        window.focus(&page.focus, cx);
        page.key_error = None;
        page.recording = Some((id, catch));
        cx.notify();
    }

    fn key_recorded(&mut self, id: &'static str, stroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        if stroke.is_modifier_key() {
            return;
        }
        let plain = !stroke.modifiers.modified();
        if plain && stroke.key == "escape" {
            page.recording = None;
        } else if plain && stroke.key == "backspace" {
            page.recording = None;
            self.save_key(id, Some(String::new()), cx);
        } else {
            match shortcuts::record(id, stroke) {
                Ok(keys) => {
                    page.recording = None;
                    self.save_key(id, Some(keys), cx);
                }
                // Vẫn chờ phím khác.
                Err(why) => page.key_error = Some((id, why)),
            }
        }
        cx.notify();
    }

    /// `None` là về mặc định.
    pub(crate) fn save_key(&mut self, id: &'static str, keys: Option<String>, cx: &mut Context<Self>) {
        let mut all = shortcuts::changed();
        let default = shortcuts::find(id).map(shortcuts::Shortcut::default_keys);
        match keys.filter(|k| Some(k.as_str()) != default) {
            Some(keys) => all.insert(id.into(), keys),
            None => all.remove(id),
        };
        if let Err(e) = save_json(&self.paths.keys(), &all) {
            self.say(t!("Could not save the shortcuts: {e}"), cx);
        }
        shortcuts::set_changed(all);
        if let Some(page) = &mut self.settings {
            page.key_error = None;
        }
        crate::bind_all(cx);
        cx.notify();
    }

    fn save_agents(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.settings else { return };
        let [claude, codex, cursor] = page.agents.each_ref().map(|i| i.read(cx).text().trim().to_owned());
        self.commands = Commands { claude, codex, cursor };
        if let Err(e) = save_json(&self.paths.agents(), &self.commands) {
            self.say(t!("Could not save the settings: {e}"), cx);
        }
    }

    pub(crate) fn use_custom_shell(&mut self, custom: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        page.custom = custom;
        page.error = None;
        let input = page.shell.clone();
        if custom {
            window.focus(&input.read(cx).focus.clone(), cx);
            let name = input.read(cx).text().trim().to_owned();
            if !name.is_empty() {
                self.save_shell(name, window, cx);
            }
        } else {
            self.save_shell(String::new(), window, cx);
        }
        cx.notify();
    }

    fn save_shell(&mut self, shell: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(Request::ShellSet { shell }, window, cx, |this, result, _, cx| {
            if let Some(page) = &mut this.settings {
                page.error = result.err();
                cx.notify();
            }
        });
    }

    /// Thay daemon cũ bằng bản mới. Còn terminal đang chạy thì hỏi trước.
    pub(crate) fn restart_daemon(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        if machine == 0 {
            return self.renew_daemon(window, cx);
        }
        let theirs = self.terms.values().filter(|t| t.alive && machine_of_term(t.id) == machine);
        match theirs.count() {
            0 => self.ask_on(machine, Request::Shutdown { force: true }, window, cx, |_, _, _, _| {}),
            terms => self.show_dialog(Kind::Restart { machine, terms }, window, cx),
        }
    }
}

pub(super) fn save_json(path: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    serde_json::to_vec_pretty(value).map_err(std::io::Error::from).and_then(|b| write_atomic(path, &b))
}
