//! Đặt terminal vào tab và ô, chuyển chỗ, giữ con trỏ đúng nơi.

use super::extras::is_extra;
use super::*;

impl Root {
    /// Nhận danh sách mới của một máy, xếp theo thứ tự của người dùng.
    pub(crate) fn set_projects_of(&mut self, machine: u16, projects: Vec<Project>) {
        self.projects.retain(|p| machine_of_project(&p.id) != machine);
        self.projects.extend(projects);
        self.sort_projects();
        self.refresh_clean();
    }

    pub(crate) fn sort_projects(&mut self) {
        self.projects.sort_by_key(|p| self.layout.rank(&p.id));
    }

    pub(crate) fn place_for(&self, term: &TermInfo) -> PathBuf {
        place_of(&self.projects, &term.cwd).unwrap_or(&term.cwd).to_owned()
    }

    /// Khớp bố cục với danh sách terminal, rồi đưa con trỏ về đúng ô.
    pub(crate) fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Đang chờ mở terminal thì khoan: câu trả lời sẽ cho biết đặt nó vào đâu.
        if windows::opening() == 0 {
            let places = self.terms.values().map(|t| (t.id, self.place_for(t))).collect();
            // Máy chưa nối được thì chưa biết gì về terminal của nó: giữ nguyên chỗ, đừng dọn.
            let away: Vec<u16> = self.hosts.iter().filter(|h| h.client().is_none()).map(|h| h.id).collect();
            let quiet = |id| self.terms.get(&id).and_then(|t| t.role.as_ref()).is_some_and(bots::is_quiet);
            self.layout.reconcile(places, |id| away.contains(&machine_of_term(id)), quiet);
        }
        let known = self.places();
        let away = |p: &PathBuf| {
            self.client_on(machine_of_path(p)).is_none() && self.host(machine_of_path(p)).is_some()
        };
        if !self.layout.selected.as_ref().is_some_and(|s| known.contains(s) || away(s)) {
            let next = self.free_place(None, window);
            self.layout.select(next);
        }
        self.changed(window, cx);
    }

    /// Gọi sau mọi thay đổi bố cục: chuẩn bị ô đang hiện, nhả ô khuất lâu, lưu lại.
    pub(crate) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::links::set_click(self.layout.link_click);
        tokens::set_mono(&self.layout.font);
        crate::links::set_pace(self.layout.scroll.times());
        crate::ui::organisms::web_pane::set_scale(window.scale_factor());
        self.yield_place(window, cx);
        self.follow_loads(window, cx);
        self.note_steps();
        let visible = self.layout.current().map(Place::shown).unwrap_or_default();
        for &id in &visible {
            if is_extra(id) {
                self.ensure_extra(id, window, cx);
            } else if self.terms.get(&id).is_some_and(|t| t.chat.is_some()) {
                self.ensure_chat(id, window, cx);
            } else {
                self.ensure_view(id, window, cx);
            }
        }
        self.mark_visible(&visible, cx);
        // Vừa chuyển sang xem terminal nào thì terminal đó vừa khung ở đây.
        for (view, _) in
            visible.iter().filter(|id| !self.on_screen.contains(id)).filter_map(|id| self.views.get(id))
        {
            view.update(cx, |v, cx| v.fit_here(cx));
        }
        self.on_screen.clone_from(&visible);
        self.ensure_tree(window, cx);
        self.tend_starter(window, cx);
        self.recent.retain(|id| !visible.contains(id) && self.views.contains_key(id));
        for &id in visible.iter().rev() {
            self.recent.insert(0, id);
        }
        for id in self.recent.split_off(self.recent.len().min(visible.len() + KEEP_WARM)) {
            self.views.remove(&id);
            self.send(Request::TermDetach { term: id });
        }
        // Đang gõ tìm kiếm thì đừng giật con trỏ đi.
        if self.dialog.is_none()
            && self.menu.is_none()
            && self.settings.is_none()
            && self.clean.is_none()
            && self.plugins.is_none()
            && self.jump.is_none()
            && self.renaming.is_none()
            && !self.tree.as_ref().is_some_and(|t| t.view.read(cx).is_editing())
            && !self.past.as_ref().is_some_and(|p| p.view.read(cx).is_typing(window, cx))
            && !self.find.as_ref().is_some_and(|f| f.input.read(cx).focus.is_focused(window))
            && !self.search.read(cx).focus.is_focused(window)
        {
            self.focus_terminal(window, cx);
        }
        self.save_layout(window);
        self.share(visible, window, cx);
        self.warm_shell(cx);
        window.set_window_title(&self.title());
        cx.notify();
    }

    pub(super) fn save_layout(&mut self, window: &Window) {
        // Nhiều cửa sổ thì một cửa sổ lưu, nó đã có đủ phần chung.
        let mine = windows::is_first(window.window_handle().window_id());
        if mine && self.layout != self.saved && self.client_on(0).is_some() {
            self.saved = self.layout.clone();
            let path = self.paths.layout();
            if let Err(e) = serde_json::to_vec_pretty(&self.saved)
                .map_err(Into::into)
                .and_then(|b| write_atomic(&path, &b))
            {
                eprintln!("Could not save the layout: {e}");
            }
        }
    }

    /// Nhờ daemon khởi động sẵn một shell ở chỗ đang xem, để bấm "+" là có ngay.
    fn warm_shell(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.layout.selected.clone() else { return };
        let Some(client) = self.client_on(machine_of_path(&place)).cloned() else { return };
        let near = self.layout.focused().and_then(|id| self.terms.get(&id));
        let (cols, rows) = near.map_or((100, 30), |t| (t.cols, t.rows));
        self.warming = Some(cx.spawn(async move |_, cx| {
            // Lướt qua nhiều worktree thì chỉ chỗ dừng lại mới đáng.
            cx.background_executor().timer(Duration::from_millis(500)).await;
            client.call_then(Request::TermPrepare { cwd: place, cols, rows }, |_| {});
        }));
    }

    pub(crate) fn ensure_view(&mut self, id: TermId, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client_on(machine_of_term(id)).cloned();
        let (Some(client), Some(info)) = (client, self.terms.get(&id)) else { return };
        if self.views.contains_key(&id) {
            return;
        }
        let (size, exited, font) = ((info.cols, info.rows), !info.alive, self.layout.font_size);
        let place = self.place_for(info);
        let view = cx.new(|cx| TermView::new((id, place), size, exited, font, client, window, cx));
        let focus = view.read(cx).focus.clone();
        let subscriptions = [
            cx.on_focus(&focus, window, move |this, window, cx| {
                this.calling.remove(&id);
                if this.layout.focused() != Some(id) {
                    this.layout.reveal(id);
                    this.changed(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                TermEvent::Dismiss => this.send(Request::TermClose { term: id }),
                TermEvent::Menu { at, link } => this.terminal_menu(id, *at, link.clone(), window, cx),
                TermEvent::Link { at, target, how } => {
                    this.follow(id, *at, target.clone(), *how, window, cx);
                }
                TermEvent::Files(files) => this.drop_files(id, files.clone(), cx),
                TermEvent::Picture(image) => this.drop_picture(id, image.clone(), cx),
                TermEvent::FitAll => {
                    for (view, _) in this.views.values() {
                        // Ô vừa bấm đang được giữ để xử lý sự kiện này, nên làm ngay sau đó.
                        let view = view.clone();
                        cx.defer(move |cx| view.update(cx, |v, cx| v.fit_here(cx)));
                    }
                }
            }),
        ];
        self.views.insert(id, (view, subscriptions));
    }

    pub(crate) fn focus_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.load_panel.as_ref().map(|p| &p.focus);
        let page = page.or(self.plugins.as_ref().map(|p| &p.focus));
        let page = page.or(self.clean.as_ref().map(|p| &p.focus)).or(self.welcome.as_ref().map(|p| &p.focus));
        if let Some(focus) = page {
            return window.focus(focus, cx);
        }
        let focus = self
            .layout
            .focused()
            .and_then(|id| {
                let term = self.views.get(&id).map(|(v, _)| v.read(cx).focus.clone());
                let term = term.or_else(|| self.chats.get(&id).map(|(p, _)| p.read(cx).focus(cx)));
                term.or_else(|| self.extras.get(&id).map(|(v, _)| v.focus(cx)))
            })
            .unwrap_or_else(|| self.start.clone());
        // Đang bôi chữ trong tin nhắn thì để yên con trỏ ở đó.
        let reading = self.layout.focused().and_then(|id| self.chats.get(&id));
        if reading.is_some_and(|(p, _)| p.read(cx).is_focused(window, cx)) {
            return;
        }
        if !focus.contains_focused(window, cx) || focus == self.start {
            window.focus(&focus, cx);
        }
    }

    pub(crate) fn term_gone(&mut self, term: TermId, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_closed(term);
        if self.find.as_ref().is_some_and(|f| f.term == term) {
            self.find = None;
        }
        self.terms.remove(&term);
        self.opened.remove(&term);
        self.calling.remove(&term);
        self.views.remove(&term);
        self.chats.remove(&term);
        self.layout.remove(term);
        self.changed(window, cx);
    }

    /// Mọi chỗ làm việc theo thứ tự hiện ở cột trái.
    pub(crate) fn places(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = Vec::new();
        for p in &self.projects {
            if p.git {
                all.extend(p.worktrees.iter().filter(|w| !w.missing).map(|w| w.path.clone()));
            } else {
                all.push(p.path.clone());
            }
        }
        all.extend(self.elsewhere());
        all
    }

    /// Thư mục có terminal nhưng không thuộc dự án nào.
    pub(crate) fn elsewhere(&self) -> Vec<PathBuf> {
        self.layout.places.keys().filter(|p| self.is_stray(p)).cloned().collect()
    }

    pub(crate) fn is_stray(&self, path: &Path) -> bool {
        place_of(&self.projects, path).is_none_or(|p| p != path)
    }

    pub(crate) fn title(&self) -> String {
        let Some(place) = &self.layout.selected else { return "x-agents".into() };
        for p in &self.projects {
            if let Some(w) = p.worktrees.iter().find(|w| w.path == *place) {
                return format!("{} · {}", p.name, branch_name(w));
            }
        }
        folder_name(place)
    }

    pub(crate) fn select(&mut self, place: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        self.settings = None;
        (self.clean, self.plugins) = (None, None);
        self.peek = false;
        self.layout.select(Some(place));
        self.changed(window, cx);
    }

    pub(crate) fn move_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.layout.current_mut() {
            let group = place.group_mut();
            group.active = turn(group.active, group.tabs.len(), by);
            self.changed(window, cx);
        }
    }

    pub(crate) fn move_pane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.layout.current() else { return };
        // Đi qua mọi ô đang nhìn thấy, kể cả ở khung bên cạnh.
        let mut all = place.shown();
        if let Some(tab) = place.tab().filter(|t| t.zoomed && !place.is_split() && all.len() == 1) {
            all = tab.pane.terms();
        }
        let Some(now) = all.iter().position(|&id| Some(id) == self.layout.focused()) else { return };
        self.layout.reveal(all[turn(now, all.len(), by)]);
        self.changed(window, cx);
    }

    pub(crate) fn move_place(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let me = window.window_handle().window_id();
        let all: Vec<PathBuf> =
            self.places().into_iter().filter(|p| windows::showing(p, me).is_none()).collect();
        if all.is_empty() {
            return;
        }
        let now = all.iter().position(|p| Some(p) == self.layout.selected.as_ref()).unwrap_or(0);
        self.select(all[turn(now, all.len(), by)].clone(), window, cx);
    }

    pub(crate) fn zoom(&mut self, to: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.set_font_size(to);
        self.use_sizes(window, cx);
        self.changed(window, cx);
    }

    /// Phóng phần để đọc: file, chat, thay đổi.
    pub(crate) fn zoom_reading(&mut self, to: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.set_reading(to);
        self.use_sizes(window, cx);
        self.changed(window, cx);
    }

    /// Phóng thứ đang dùng: terminal, file hay chat; con trỏ ở ngoài các ô thì là cả app.
    /// `by` là 1, -1, hoặc 0 để về cỡ gốc.
    pub(crate) fn zoom_here(&mut self, by: i8, window: &mut Window, cx: &mut Context<Self>) {
        let step = f32::from(by);
        let here = |focus: FocusHandle, window: &Window, cx: &App| focus.contains_focused(window, cx);
        let id = self.layout.focused();
        let term = id.and_then(|id| self.views.get(&id)).map(|(v, _)| v.read(cx).focus.clone());
        if term.is_some_and(|f| here(f, window, cx)) {
            self.zoom(if by == 0 { FONT } else { self.layout.font_size + step }, window, cx);
            return self.say(t!("Terminal text: {}", self.layout.font_size), cx);
        }
        let chat = id.and_then(|id| self.chats.get(&id)).map(|(p, _)| p.read(cx).focus(cx));
        let mut read = chat.is_some_and(|f| here(f, window, cx));
        if let Some((view, _)) = id.and_then(|id| self.extras.get(&id))
            && !matches!(view, ExtraView::Web(_))
            && here(view.focus(cx), window, cx)
        {
            // Ảnh và PDF có mức phóng riêng của chúng.
            if let ExtraView::File(view) = view
                && view.clone().update(cx, |v, cx| v.zoom_by(by, cx))
            {
                return;
            }
            read = true;
        }
        if read {
            self.zoom_reading(if by == 0 { 1. } else { self.layout.reading + step / 10. }, window, cx);
            return self.say(t!("Files and chats: {}%", (self.layout.reading * 100.).round()), cx);
        }
        self.zoom_app(by, window, cx);
    }

    pub(crate) fn zoom_app(&mut self, by: i8, window: &mut Window, cx: &mut Context<Self>) {
        self.scale(if by == 0 { 1. } else { self.layout.scale + f32::from(by) / 10. }, window, cx);
        self.say(t!("Whole app: {}%", (self.layout.scale * 100.).round()), cx);
    }

    /// Phóng cả giao diện. Chữ trong terminal giữ nguyên, nó có cỡ riêng.
    pub(crate) fn scale(&mut self, to: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.set_scale(to);
        self.use_sizes(window, cx);
        self.changed(window, cx);
    }

    pub(crate) fn use_sizes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scale, font) = (self.layout.scale, self.layout.font_size);
        tokens::set_zoom(scale, self.layout.reading);
        window.set_rem_size(px(16. * scale));
        // Ba nút của macOS không to theo, nhưng vẫn phải nằm giữa thanh trên.
        #[cfg(target_os = "macos")]
        window.set_traffic_light_position(point(px(14.), (tokens::bar() - px(14.)) / 2.));
        for (pane, _) in self.chats.values() {
            pane.update(cx, |_, cx| cx.notify());
        }
        for (view, _) in self.views.values() {
            view.update(cx, |v, cx| v.set_font_size(font, cx));
        }
        window.refresh();
    }

    /// Bề rộng cửa sổ tính theo cỡ thiết kế: phóng giao diện to lên cũng như cửa sổ hẹp lại.
    pub(crate) fn room(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width) / self.layout.scale
    }

    /// Không đủ chỗ cho cột dự án đứng cạnh vùng làm việc.
    pub(crate) fn narrow(&self, window: &Window) -> bool {
        self.room(window) < 720.
    }

    pub(crate) fn side_open(&self, window: &Window) -> bool {
        self.layout.sidebar && !self.narrow(window)
    }

    pub(crate) fn tree_fits(&self, window: &Window) -> bool {
        let side = if self.side_open(window) { self.layout.side_width } else { 0. };
        self.room(window) - side - self.layout.tree_width >= 450.
    }

    /// Cây thư mục đang chiếm hẳn một cột bên phải, chứ không đè lên trên.
    pub(crate) fn tree_docked(&self, window: &Window) -> bool {
        self.side_view().is_some() && self.tree_fits(window)
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.peek = !self.peek;
        } else {
            self.peek = false;
            self.layout.sidebar = !self.layout.sidebar;
        }
        self.changed(window, cx);
    }

    /// Cột dự án trượt ra trên cửa sổ hẹp; bấm ra ngoài là đóng.
    pub(crate) fn drawer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(tokens::veil())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, w, cx| this.toggle_sidebar(w, cx)))
            .child(
                div()
                    .h_full()
                    .w(tokens::px(self.layout.side_width))
                    .bg(tokens::frame())
                    .border_r_1()
                    .border_color(tokens::line())
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.render_sidebar(window, cx)),
            )
    }

    pub(crate) fn agent_in(&self, id: TermId) -> Option<agents::Kind> {
        let agent = self.terms.get(&id)?.agent.as_ref()?;
        agents::KINDS.into_iter().find(|k| k.name() == agent.kind)
    }

    /// Tiêu đề do chương trình tự đặt. Nhiều shell đặt "tên@máy: thư mục": dài mà không nói gì mới, bỏ qua.
    pub(crate) fn own_title(&self, id: TermId) -> Option<String> {
        let title = self.terms.get(&id)?.title.trim();
        let prompt = title.split_once(':').is_some_and(|(who, _)| who.contains('@') && !who.contains(' '));
        (!title.is_empty() && !prompt).then(|| short_title(title).to_owned())
    }

    pub(crate) fn term_name(&self, id: TermId) -> String {
        let Some(info) = self.terms.get(&id) else { return "…".into() };
        // Việc đang làm nói được nhiều hơn tên agent: mở ba Claude thì ba tab phải khác nhau.
        let task = info.agent.as_ref().map(|a| a.task.trim()).unwrap_or_default();
        if !task.is_empty() {
            return task.lines().next().unwrap_or_default().to_owned();
        }
        if let Some(title) = self.own_title(id) {
            return title;
        }
        if let Some(kind) = self.agent_in(id) {
            return kind.label().into();
        }
        match &info.command {
            Some(line) => self.commands.of(line).map_or_else(|| line.clone(), |k| k.label().into()),
            None => "shell".into(),
        }
    }
}

/// Windows đặt tên cửa sổ là cả đường dẫn của shell, đang chạy lệnh thì thêm lệnh vào sau.
fn short_title(title: &str) -> &str {
    let Some(at) = title.to_ascii_lowercase().find(".exe") else { return title };
    let Some(name) = title[..at].rfind('\\').map(|i| &title[i + 1..at]) else { return title };
    let running = title[at + 4..].trim_start_matches([' ', '-', '"']);
    if running.is_empty() { name } else { running }
}

#[cfg(test)]
mod tests {
    use super::short_title;

    #[test]
    fn windows_titles_lose_their_path() {
        for (long, short) in [
            (r"C:\WINDOWS\system32\cmd.exe", "cmd"),
            (r"Administrator: C:\Program Files\PowerShell\7\pwsh.exe", "pwsh"),
            (r"C:\WINDOWS\system32\cmd.exe - npm run dev", "npm run dev"),
            ("npm run dev", "npm run dev"),
            ("sửa setup.exe", "sửa setup.exe"),
        ] {
            assert_eq!(short_title(long), short);
        }
    }
}
