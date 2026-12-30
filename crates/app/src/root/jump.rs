//! Bảng nhảy nhanh: một ô gõ để tới agent, worktree, tab, file, hoặc làm một việc.

use super::*;
use crate::ask::ask;
use crate::layout::Extra;
use crate::shortcuts::{self, Shortcut};
use x_agents_core::status::State;
use x_agents_lang::t;

#[derive(Clone)]
pub(crate) enum Goal {
    Term(TermId),
    Place(PathBuf),
    /// Tính từ chỗ đang xem.
    File(PathBuf),
    Do(&'static Shortcut),
    /// Bot của máy nào.
    Bot(u16, u32),
    Room(u16, u32),
    /// Đổi chỗ đang xem sang nhánh này.
    Switch {
        branch: String,
        create: bool,
    },
}

/// Nhánh để chọn, khi bảng được mở để đổi nhánh.
#[derive(Default)]
pub(crate) struct Branches {
    near: Vec<String>,
    far: Vec<String>,
    loaded: bool,
}

pub(crate) struct Target {
    pub goal: Goal,
    pub name: String,
    /// Nó ở đâu, hoặc phím tắt của nó.
    pub side: String,
}

pub(crate) struct Palette {
    pub input: Entity<TextInput>,
    pub index: usize,
    pub files: Vec<PathBuf>,
    pub scroll: UniformListScrollHandle,
    /// Có là đang chọn nhánh, không phải nhảy đi đâu.
    branches: Option<Branches>,
    _changes: Subscription,
}

impl Palette {
    pub fn is_waiting(&self) -> bool {
        self.branches.as_ref().is_some_and(|b| !b.loaded)
    }
}

const MOST: usize = 50;

impl Root {
    pub(crate) fn open_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(t!("Go to an agent, worktree, tab or file, or type a command…"), None, window, cx);
    }

    /// Mở bảng để chọn nhánh cho chỗ đang xem.
    pub(crate) fn open_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected_project().filter(|p| p.git).map(|p| p.id.clone()) else {
            return self.say(t!("This place does not use git, so it has no branches."), cx);
        };
        self.open_palette(
            t!("Switch to which branch? Type a new name to create one"),
            Some(Branches::default()),
            window,
            cx,
        );
        self.ask(Request::BranchList { project }, window, cx, |this, result, _, cx| {
            let Some(branches) = this.jump.as_mut().and_then(|j| j.branches.as_mut()) else { return };
            branches.loaded = true;
            match result {
                Ok(Reply::Branches { branches: near, remote, .. }) => {
                    (branches.near, branches.far) = (near, remote);
                }
                Ok(_) => {}
                Err(e) => this.say(e, cx),
            }
            cx.notify();
        });
    }

    fn open_palette(
        &mut self,
        hint: &'static str,
        branches: Option<Branches>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| TextInput::new(hint, cx).bare());
        let changes = cx.subscribe(&input, |this, _, _: &Changed, cx| {
            if let Some(jump) = &mut this.jump {
                jump.index = 0;
                jump.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
            }
            this.jump_files(cx);
            cx.notify();
        });
        window.focus(&input.read(cx).focus.clone(), cx);
        let scroll = UniformListScrollHandle::new();
        self.jump = Some(Palette { input, index: 0, files: Vec::new(), scroll, branches, _changes: changes });
        cx.notify();
    }

    pub(crate) fn close_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.jump = None;
        self.focus_terminal(window, cx);
        cx.notify();
    }

    fn jump_files(&mut self, cx: &mut Context<Self>) {
        let (Some(jump), Some(place)) = (&mut self.jump, self.layout.selected.clone()) else { return };
        let query = jump.input.read(cx).text().trim().to_owned();
        if jump.branches.is_some() {
            return;
        }
        if query.chars().count() < 2 {
            jump.files.clear();
            return;
        }
        let Some(client) = self.client_on(machine_of_path(&place)).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let request = Request::FileFind { place, query: query.clone() };
            let Ok(Reply::Files { files }) = ask(&client, request).await else { return };
            let _ = this.update(cx, |this, cx| {
                // Kết quả về trễ của chữ cũ thì bỏ.
                if let Some(jump) = this.jump.as_mut().filter(|j| j.input.read(cx).text().trim() == query) {
                    jump.files = files;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Tên chỗ làm việc để người đọc nhận ra: "dự án · nhánh".
    pub(crate) fn place_name(&self, path: &Path) -> String {
        let of = |p: &Project| p.worktrees.iter().find(|w| w.path == path).map(branch_name);
        match self.projects.iter().find_map(|p| Some((p, of(p)?))) {
            Some((p, branch)) => format!("{} · {branch}", p.name),
            None => self
                .projects
                .iter()
                .find(|p| p.path == path)
                .map_or_else(|| folder_name(path), |p| p.name.clone()),
        }
    }

    pub(crate) fn targets(&self, cx: &App) -> Vec<Target> {
        let Some(jump) = &self.jump else { return Vec::new() };
        if let Some(branches) = &jump.branches {
            return self.branch_targets(branches, jump.input.read(cx).text().trim());
        }
        let typed = fold(jump.input.read(cx).text().trim());
        let mut all = Vec::new();
        for (path, place) in self.layout.everywhere() {
            for id in place.terms() {
                let (name, side) = (self.jump_name(id, cx), self.place_name(path));
                all.push(Target { goal: Goal::Term(id), name, side });
            }
        }
        // Agent cần bạn đứng đầu, rồi tới agent vừa xong, đang làm, đang rảnh, cuối cùng là terminal thường.
        all.sort_by_key(|t| if let Goal::Term(id) = t.goal { self.jump_rank(id) } else { 9 });
        for (&machine, known) in &self.bots {
            let bots = known.view.state.bots.iter().map(|b| (Goal::Bot(machine, b.id), &b.name, t!("bot")));
            let rooms =
                known.view.state.rooms.iter().map(|r| (Goal::Room(machine, r.id), &r.name, t!("group")));
            all.extend(bots.chain(rooms).map(|(goal, name, side)| Target {
                goal,
                name: name.clone(),
                side: side.into(),
            }));
        }
        for p in &self.projects {
            let trees = p.worktrees.iter().map(|w| w.path.clone());
            for path in trees.chain((!p.git).then(|| p.path.clone())) {
                let name = self.place_name(&path);
                all.push(Target { goal: Goal::Place(path), name, side: t!("workspace").into() });
            }
        }
        let words: Vec<&str> = typed.split_whitespace().collect();
        let deeds = shortcuts::ALL.iter().filter(|s| s.id != "nhay").map(|s| Target {
            goal: Goal::Do(s),
            name: (s.label)().into(),
            side: shortcuts::hint(s.id).unwrap_or_default(),
        });
        all.extend(deeds);
        if words.is_empty() {
            all.truncate(MOST);
            return all;
        }
        all.retain(|t| {
            let text = fold(&format!("{} {}", t.name, t.side));
            words.iter().all(|w| text.contains(w))
        });
        // Khớp ngay đầu tên thì đưa lên; `sort_by_key` giữ thứ tự cũ cho phần còn lại.
        all.sort_by_key(|t| !fold(&t.name).starts_with(words[0]));
        all.extend(jump.files.iter().map(|path| Target {
            goal: Goal::File(path.clone()),
            name: folder_name(path),
            side: path.parent().map(|d| plain(d).display().to_string()).unwrap_or_default(),
        }));
        all.truncate(MOST);
        all
    }

    fn branch_targets(&self, branches: &Branches, typed: &str) -> Vec<Target> {
        let low = fold(typed);
        let words: Vec<&str> = low.split_whitespace().collect();
        let fits = |name: &&String| {
            let name = fold(name);
            words.iter().all(|w| name.contains(w))
        };
        let here = self.layout.selected.as_ref();
        let trees = || self.selected_project().into_iter().flat_map(|p| &p.worktrees);
        let near = branches.near.iter().filter(fits).map(|name| {
            let side = match trees().find(|w| w.branch.as_ref() == Some(name)) {
                Some(w) if Some(&w.path) == here => t!("you are here").into(),
                // Mỗi nhánh chỉ mở được ở một chỗ, nên chọn nó là tới chỗ đó.
                Some(w) => {
                    let goal = Goal::Place(w.path.clone());
                    let side = t!("open in {}", folder_name(&w.path));
                    return Target { goal, name: name.clone(), side };
                }
                None => String::new(),
            };
            Target { goal: Goal::Switch { branch: name.clone(), create: false }, name: name.clone(), side }
        });
        let far = branches.far.iter().filter(fits).map(|name| Target {
            goal: Goal::Switch { branch: name.clone(), create: false },
            name: name.clone(),
            side: t!("remote").into(),
        });
        let mut all: Vec<Target> = near.chain(far).take(MOST).collect();
        // Gõ đúng hẳn tên thì nó đứng đầu.
        all.sort_by_key(|t| t.name != typed);
        if branches.loaded && !typed.is_empty() && !branches.near.iter().any(|b| b == typed) {
            all.push(Target {
                goal: Goal::Switch { branch: typed.to_owned(), create: true },
                name: t!("Create branch {typed}"),
                side: t!("from the current commit").into(),
            });
        }
        all
    }

    /// Agent đang làm dở trong chỗ này thì hỏi lại: file sẽ đổi ngay dưới tay nó.
    fn ask_switch(&mut self, branch: String, create: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.layout.selected.clone() else { return };
        let now = self.projects.iter().flat_map(|p| &p.worktrees).find(|w| w.path == place);
        if now.and_then(|w| w.branch.as_ref()) == Some(&branch) {
            return;
        }
        let working = |t: &&TermInfo| {
            t.agent.as_ref().is_some_and(|a| a.state == State::Running) && self.place_for(t) == place
        };
        let agents = self.terms.values().filter(working).count();
        if agents > 0 && !create {
            return self.show_dialog(Kind::Switch { place, branch, agents }, window, cx);
        }
        self.switch(place, branch, create, window, cx);
    }

    pub(crate) fn switch(
        &mut self,
        place: PathBuf,
        branch: String,
        create: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(Request::BranchSwitch { place, branch, create }, window, cx, |this, result, _, cx| {
            if let Err(e) = result {
                this.say(e, cx);
            }
        });
    }

    /// Tên như ở hàng tab, kể cả tên bạn tự đặt.
    pub(crate) fn jump_name(&self, id: TermId, cx: &App) -> String {
        if let Some(name) = self.extra_name(id, cx) {
            return name;
        }
        let mut tabs = self.layout.all_tabs();
        let named = tabs.find(|t| t.focus == id).and_then(|t| t.name.clone());
        named.unwrap_or_else(|| self.term_name(id))
    }

    fn jump_rank(&self, id: TermId) -> u8 {
        let Some(agent) = self.terms.get(&id).and_then(|t| t.agent.as_ref()) else { return 5 };
        match agent.state {
            State::Waiting => 0,
            State::Failed => 1,
            State::Done if self.calling.contains(&id) => 2,
            State::Running | State::Monitoring => 3,
            _ => 4,
        }
    }

    pub(crate) fn jump_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.targets(cx).len();
        if let Some(jump) = &mut self.jump {
            jump.index = turn(jump.index, count, by);
            jump.scroll.scroll_to_item(jump.index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub(crate) fn jump_hover(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(jump) = self.jump.as_mut().filter(|j| j.index != index) {
            jump.index = index;
            cx.notify();
        }
    }

    pub(crate) fn jump_confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.jump.as_ref().map_or(0, |j| j.index);
        if let Some(target) = self.targets(cx).into_iter().nth(index) {
            self.jump_to(target.goal, window, cx);
        }
    }

    pub(crate) fn jump_to(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        self.close_jump(window, cx);
        match goal {
            Goal::Term(id) => self.go_to(id, window, cx),
            Goal::Place(path) => self.select(path, window, cx),
            Goal::Bot(machine, id) => self.open_bot(machine, id, window, cx),
            Goal::Room(machine, id) => self.open_room(machine, id, window, cx),
            Goal::File(path) => {
                if let Some(place) = self.layout.selected.clone() {
                    self.show_extra(Extra::File { path: place.join(path) }, window, cx);
                }
            }
            Goal::Switch { branch, create } => self.ask_switch(branch, create, window, cx),
            // Bảng phải đóng hẳn đã: đang mở thì mọi phím tắt đều bị khoá.
            Goal::Do(shortcut) => {
                let action = (shortcut.action)();
                cx.defer_in(window, move |_, window, cx| window.dispatch_action(action, cx));
            }
        }
    }
}
