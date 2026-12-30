//! Bắt đầu: màn chào lần đầu, thêm dự án theo mọi cách, và danh sách việc khi chưa mở tab nào.

use super::*;
use x_agents_core::accounts::Account;
use x_agents_core::agents::Kind as Agent;
use x_agents_core::scope::{Scope, plain};
use x_agents_core::sessions::Session;
use x_agents_lang::t;

/// Một việc làm được khi vùng làm việc đang trống.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Start {
    Agent(Agent),
    /// Cùng agent, tài khoản khác.
    Account(Account),
    Terminal,
    Web,
    Changes,
    Worktree(String),
    /// Cho git theo dõi thư mục thường.
    Git(String),
    Session(Session),
    Folder(u16),
    Clone(u16),
    Create(u16),
}

/// Phần riêng của vùng làm việc trống: các phiên cũ ở đó, và dòng đang chọn bằng phím.
#[derive(Default)]
pub(crate) struct Starter {
    place: Option<PathBuf>,
    pub sessions: Vec<Session>,
    pub index: Option<usize>,
}

/// Agent và git có trên một máy.
pub(crate) struct Found {
    pub agents: Vec<Agent>,
    pub git: bool,
    pub accounts: Vec<Account>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Agent,
    Look,
    Notice,
    Project,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Agent, Step::Look, Step::Notice, Step::Project];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Màn chào đang ở bước nào.
pub(crate) struct Welcome {
    pub step: Step,
    pub awake: bool,
    pub focus: FocusHandle,
}

/// Lệnh cài chính thức của từng hãng.
pub(crate) fn install_line(kind: Agent, windows: bool) -> &'static str {
    match (kind, windows) {
        (Agent::Claude, false) => "curl -fsSL https://claude.ai/install.sh | bash",
        (Agent::Claude, true) => {
            r#"powershell -ExecutionPolicy ByPass -c "irm https://claude.ai/install.ps1 | iex""#
        }
        (Agent::Codex, false) => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        (Agent::Codex, true) => {
            r#"powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex""#
        }
        (Agent::Cursor, false) => "curl https://cursor.com/install -fsS | bash",
        (Agent::Cursor, true) => {
            r#"powershell -ExecutionPolicy ByPass -c "irm 'https://cursor.com/install?win32=true' | iex""#
        }
    }
}

/// Đường dẫn gõ tay thành đường dẫn đầy đủ; gõ tắt thì tính từ thư mục nhà của máy đó.
pub(crate) fn typed_path(machine: u16, typed: &str) -> PathBuf {
    let drive = matches!(typed.as_bytes(), [l, b':', ..] if l.is_ascii_alphabetic());
    let full = if drive || typed.starts_with(['/', '~']) { typed.to_owned() } else { format!("~/{typed}") };
    if machine == 0 {
        return PathBuf::from(full);
    }
    let full = if full.starts_with('/') { full } else { format!("/{full}") };
    Scope { machine }.path(Path::new(&full))
}

impl Root {
    /// Agent dùng khi bấm phím "Mở agent": agent đã chọn, không thì agent đầu tiên trong menu.
    pub(crate) fn main_agent(&self) -> Option<Agent> {
        let mut shown = self.commands.shown();
        self.layout.agent.filter(|k| !self.commands.get(*k).is_empty()).or_else(|| shown.next())
    }

    /// Có gọi được agent này không. Chưa dò xong, hoặc bạn tự đặt lệnh khác, thì coi như có.
    pub(crate) fn has_agent(&self, machine: u16, kind: Agent) -> bool {
        self.commands.get(kind) != kind.default_command()
            || self.found.get(&machine).is_none_or(|f| f.agents.contains(&kind))
    }

    /// Các tài khoản khác trên máy đang xem, trừ cái đã là lệnh chính trong Cài đặt.
    pub(crate) fn other_accounts(&self) -> Vec<Account> {
        let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        let all = self.found.get(&machine).map(|f| &f.accounts).into_iter().flatten();
        all.filter(|a| self.commands.get(a.kind) != a.command).cloned().collect()
    }

    /// Tên tài khoản mà agent trong terminal này đang dùng, khi khác mặc định.
    pub(crate) fn account_of(&self, term: &TermInfo) -> Option<String> {
        let agent = term.agent.as_ref()?;
        let mut known = self.found.get(&machine_of_term(term.id)).map(|f| &f.accounts).into_iter().flatten();
        let Some(home) = agent.home.as_ref() else {
            // Chưa kịp báo thư mục: lệnh vừa gõ đã nói là tài khoản nào.
            let line = term.command.as_deref().filter(|_| !agent.hooked)?;
            let name = line.split_whitespace().next()?;
            return known.find(|a| a.name == name && a.home.is_some()).map(|a| a.name.clone());
        };
        let own = known.into_iter().find(|a| a.kind.name() == agent.kind && a.home.as_ref() == Some(home));
        let folder = || home.file_name().map(|n| n.to_string_lossy().trim_start_matches('.').to_owned());
        own.map(|a| a.name.clone()).or_else(folder)
    }

    pub(crate) fn open_account(&mut self, account: &Account, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.chat {
            self.open_chat(Slot::Tab, chat::Opening::new(account.kind, &account.command), window, cx);
        } else {
            self.open(Slot::Tab, Some(account.command.clone()), window, cx);
        }
    }

    pub(crate) fn find_agents(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_on(machine, Request::AgentsFind, window, cx, move |this, result, _, cx| {
            if let Ok(Reply::Agents { found, git, accounts }) = result {
                this.found.insert(machine, Found { agents: found, git, accounts });
                cx.notify();
            }
        });
    }

    /// Gọi sau mỗi lần đổi bố cục: vùng làm việc vừa trống ở một chỗ mới thì tìm các phiên cũ của chỗ đó.
    pub(crate) fn tend_starter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.current().is_some_and(|p| p.tab().is_some()) {
            // Đóng hết tab rồi quay lại đây thì tìm lại, vì vừa có thêm phiên.
            self.starter = Starter::default();
            return;
        }
        let place = self.layout.selected.clone();
        if self.starter.place == place {
            return;
        }
        self.starter = Starter { place: place.clone(), ..Starter::default() };
        let Some(place) = place else { return };
        if self.client_on(machine_of_path(&place)).is_none() {
            // Máy đó chưa nối xong: để lần sau hỏi lại.
            self.starter.place = None;
            return;
        }
        self.find_agents(machine_of_path(&place), window, cx);
        self.ask_sessions(window, cx, move |this, mut all, _, cx| {
            if this.starter.place.as_ref() == Some(&place) {
                all.truncate(4);
                this.starter.sessions = all;
                cx.notify();
            }
        });
    }

    pub(crate) fn starts(&self) -> Vec<Start> {
        let Some(place) = &self.layout.selected else {
            return vec![Start::Folder(0), Start::Clone(0), Start::Create(0)];
        };
        let (main, machine) = (self.main_agent(), machine_of_path(place));
        let rest = self.commands.shown().filter(|k| Some(*k) != main);
        // Agent chưa cài thì nhường chỗ cho những thứ dùng được ngay.
        let (here, lacking): (Vec<_>, Vec<_>) = rest.partition(|k| self.has_agent(machine, *k));
        let accounts = self.other_accounts();
        let own = |k: Agent| {
            let its = accounts.iter().filter(move |a| a.kind == k).cloned().map(Start::Account);
            std::iter::once(Start::Agent(k)).chain(its)
        };
        let mut all: Vec<Start> = main.into_iter().chain(here).flat_map(own).collect();
        all.extend([Start::Terminal, Start::Web]);
        let project = self.projects.iter();
        let mut project =
            project.filter(|p| p.path == *place || p.worktrees.iter().any(|w| w.path == *place));
        if let Some(project) = project.next().filter(|p| p.problem.is_none()) {
            let id = project.id.clone();
            all.extend(if project.git {
                vec![Start::Changes, Start::Worktree(id)]
            } else {
                vec![Start::Git(id)]
            });
        }
        all.extend(lacking.into_iter().map(Start::Agent));
        all.extend(self.starter.sessions.iter().cloned().map(Start::Session));
        all
    }

    pub(crate) fn start(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        match start {
            Start::Agent(kind) => {
                let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
                // Chưa cài thì mở ra chỉ thấy "không có lệnh này": chỉ cách cài còn hơn.
                if self.has_agent(machine, kind) {
                    self.open_agent(kind, window, cx);
                } else {
                    self.install_agent(kind, window, cx);
                }
            }
            Start::Account(account) => self.open_account(&account, window, cx),
            Start::Terminal => self.open(Slot::Tab, None, window, cx),
            Start::Web => self.show_web(window, cx),
            Start::Changes => self.show_extra(Extra::Changes, window, cx),
            Start::Worktree(project) => self.new_worktree(&project, window, cx),
            Start::Git(project) => {
                self.ask(Request::ProjectGit { project }, window, cx, |this, result, _, cx| match result {
                    Ok(_) => this.say(
                        t!("Git now tracks this folder. After the first commit you can \
                         create worktrees."),
                        cx,
                    ),
                    Err(e) => this.say(e, cx),
                });
            }
            Start::Session(session) => self.open_session(Slot::Tab, &session, window, cx),
            Start::Folder(0) => self.add_project(window, cx),
            Start::Folder(machine) => self.add_remote(machine, window, cx),
            Start::Clone(machine) => self.clone_project(machine, window, cx),
            Start::Create(machine) => self.create_project(machine, window, cx),
        }
    }

    /// Mở theo cách còn lại, không phải cách đang chọn trong Cài đặt.
    pub(crate) fn start_other(&mut self, kind: Agent, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.commands.get(kind).to_owned();
        if self.layout.chat {
            self.open(Slot::Tab, Some(command), window, cx);
        } else {
            self.open_chat(Slot::Tab, chat::Opening::new(kind, &command), window, cx);
        }
    }

    /// Chạy lệnh cài trong một terminal để bạn thấy nó làm gì và trả lời nếu nó hỏi.
    pub(crate) fn install_agent(&mut self, kind: Agent, window: &mut Window, cx: &mut Context<Self>) {
        let windows = self.layout.selected.as_ref().map_or(cfg!(windows), |p| far::is_windows(p));
        let name = Some(t!("Install {}", kind.label()));
        let line = install_line(kind, windows).to_owned();
        self.open_named(Slot::Tab, Some(line), name, window, cx);
    }

    pub(crate) fn step_start(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.starts().len();
        let first = if by > 0 { len.saturating_sub(1) } else { 0 };
        self.starter.index = Some(turn(self.starter.index.unwrap_or(first), len, by));
        cx.notify();
    }

    pub(crate) fn confirm_start(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.starter.index;
        if let Some(start) = index.and_then(|i| self.starts().into_iter().nth(i)) {
            self.start(start, window, cx);
        }
    }

    /// Menu của nút "+" cạnh chữ Dự án: mọi cách thêm dự án vào một máy.
    pub(crate) fn add_menu(
        &mut self,
        machine: u16,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::ui::atoms::icon;
        let go = |start: Start| {
            move |this: &mut Self, w: &mut Window, cx: &mut Context<Self>| this.start(start.clone(), w, cx)
        };
        let menu = ContextMenu::new(at, cx)
            .item(icon::FOLDER, t!("Open a folder…"), go(Start::Folder(machine)))
            .hint((machine == 0).then(|| crate::shortcuts::hint("them-du-an")).flatten())
            .item(icon::CLOUD, t!("Clone from Git…"), go(Start::Clone(machine)))
            .item(icon::FOLDER_NEW, t!("Create a new project…"), go(Start::Create(machine)));
        self.show_context(menu, window, cx);
    }

    /// Nơi để dự án mới: chỗ dùng lần trước, không thì cạnh dự án gần nhất của máy đó.
    fn usual_folder(&self, machine: u16) -> String {
        let last = self.projects.iter().rev().find(|p| machine_of_path(&p.path) == machine);
        let beside = || last.and_then(|p| p.path.parent()).map(|p| plain(p).display().to_string());
        let own = self.layout.into.clone().filter(|_| machine == 0);
        let full = own.or_else(beside).unwrap_or_else(|| "~/Projects".into());
        // Viết gọn phần thư mục nhà.
        let home = x_agents_core::os::home().filter(|_| machine == 0);
        match home.and_then(|h| Path::new(&full).strip_prefix(h).ok().map(Path::to_owned)) {
            Some(rest) if rest.as_os_str().is_empty() => "~".into(),
            Some(rest) => format!("~/{}", rest.display()),
            None => full,
        }
    }

    fn folder_input(&self, machine: u16, cx: &mut Context<Self>) -> Entity<TextInput> {
        let into = cx.new(|cx| TextInput::new("~/Projects", cx));
        let usual = self.usual_folder(machine);
        into.update(cx, |i, cx| i.set(&usual, cx));
        into
    }

    pub(crate) fn clone_project(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let url = cx.new(|cx| TextInput::new(t!("https://github.com/owner/repo or owner/repo"), cx));
        // Vừa chép địa chỉ ở trình duyệt thì điền sẵn.
        let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let copied = copied.trim();
        let link =
            copied.starts_with("https://") || copied.starts_with("git@") || copied.starts_with("ssh://");
        if link && copied.len() < 300 && x_agents_core::begin::is_repo(copied) {
            url.update(cx, |i, cx| i.set(copied, cx));
        }
        let into = self.folder_input(machine, cx);
        let changes = [&url, &into].map(|i| cx.subscribe(i, |_, _, _: &Changed, cx| cx.notify()));
        let first = url.read(cx).focus.clone();
        let kind = Kind::CloneProject { machine, url, into, said: None, _changes: changes };
        self.show_dialog(kind, window, cx);
        window.focus(&first, cx);
    }

    pub(crate) fn create_project(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.new(|cx| TextInput::new(t!("project-name"), cx));
        let into = self.folder_input(machine, cx);
        let changes = [&title, &into].map(|i| cx.subscribe(i, |_, _, _: &Changed, cx| cx.notify()));
        let first = title.read(cx).focus.clone();
        let git = self.found.get(&machine).is_none_or(|f| f.git);
        let kind = Kind::CreateProject { machine, title, into, git, _changes: changes };
        self.show_dialog(kind, window, cx);
        window.focus(&first, cx);
    }

    /// Hộp chọn thư mục của hệ điều hành cho ô "Đặt trong".
    pub(crate) fn pick_folder(
        &mut self,
        input: Entity<TextInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("Choose").into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.first()
            {
                let text = x_agents_core::os::slashed(path).display().to_string();
                let _ = cx.update(|_, cx| input.update(cx, |i, cx| i.set(&text, cx)));
            }
        })
        .detach();
    }

    /// Tiến độ tải kho, cho hộp thoại đang mở.
    pub(crate) fn clone_told(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(Dialog { kind: Kind::CloneProject { said, .. }, busy: true, .. }) = &mut self.dialog {
            *said = Some(text);
            cx.notify();
        }
    }

    /// Lần đầu mở app thì chào. Đã có dự án nghĩa là dùng từ trước, khỏi chào.
    pub(crate) fn greet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.welcomed || self.welcome.is_some() {
            return;
        }
        if self.projects.is_empty() && windows::is_first(window.window_handle().window_id()) {
            self.open_welcome(window, cx);
        } else if !self.projects.is_empty() {
            self.layout.welcomed = true;
        }
    }

    pub(crate) fn open_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        (self.clean, self.plugins) = (None, None);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.welcome = Some(Welcome { step: Step::Agent, awake: false, focus });
        self.find_agents(0, window, cx);
        self.ask_on(0, Request::SettingsGet, window, cx, |this, result, _, cx| {
            if let (Some(page), Ok(Reply::Settings { awake, .. })) = (&mut this.welcome, result) {
                page.awake = awake;
                cx.notify();
            }
        });
        cx.notify();
    }

    /// Tiến hoặc lùi một bước; hết bước thì vào app.
    pub(crate) fn welcome_step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.welcome else { return };
        match Step::ALL.get(page.step.index().wrapping_add_signed(by)) {
            Some(step) => page.step = *step,
            None if by > 0 => return self.leave_welcome(window, cx),
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn leave_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Không chọn gì thì lấy agent đầu tiên có trên máy.
        if self.layout.agent.is_none() {
            self.layout.agent = self.found.get(&0).and_then(|f| f.agents.first().copied());
        }
        self.welcome = None;
        self.layout.welcomed = true;
        self.changed(window, cx);
    }

    pub(crate) fn welcome_awake(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.welcome {
            page.awake = on;
        }
        self.set_awake(on, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::typed_path;
    use std::path::Path;
    use x_agents_core::scope::{machine_of_path, plain};

    #[test]
    fn typed_folders_land_where_people_mean() {
        let far = |t: &str| plain(&typed_path(3, t)).display().to_string();
        assert_eq!(typed_path(0, "Codes"), Path::new("~/Codes"));
        assert_eq!(typed_path(0, "D:/Codes"), Path::new("D:/Codes"));
        assert_eq!(far("~/Codes"), "/~/Codes");
        assert_eq!(far("/srv"), "/srv");
        assert_eq!(far("D:/Codes"), "D:/Codes");
        assert_eq!(machine_of_path(&typed_path(3, "Codes")), 3);
    }
}
