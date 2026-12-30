//! Mỗi dự án đang dùng bao nhiêu CPU, RAM, mở cổng nào. Hỏi thưa khi chỉ cần con số ở thanh dưới, hỏi dày khi đang xem.

use super::*;
use x_agents_core::load::{Cost, Load, PlaceLoad, Program};
use x_agents_lang::t;

const CALM: Duration = Duration::from_secs(15);
const CLOSE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Page {
    Load,
    Terms,
    Ports,
    Clean,
}

/// Cột đang dùng để xếp. Tên thì từ A, số thì từ lớn.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum By {
    Name,
    Cpu,
    Memory,
}

/// Nút dừng vừa bấm lần đầu, chờ bấm lại cho chắc.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Arm {
    Program(u32),
    /// Mọi chương trình không ai trông.
    Lone,
}

pub(crate) struct LoadPanel {
    pub machine: u16,
    pub page: Page,
    pub by: By,
    /// Dự án và chỗ làm việc đang gập lại.
    pub folded: HashSet<String>,
    /// Terminal đang mở phần chi tiết.
    pub opened: Option<TermId>,
    pub arming: Option<Arm>,
    pub focus: FocusHandle,
    pub scroll: ScrollHandle,
}

/// Một terminal, cuộc chat, hoặc chương trình chạy ngoài mọi terminal, gộp cả những gì nó mở ra.
pub(crate) struct Session<'a> {
    pub term: Option<TermId>,
    pub name: String,
    pub cost: Cost,
    pub ports: Vec<u16>,
    pub lead: &'a Program,
    /// Thứ nặng nhất đang chạy bên trong, khi tên terminal chưa nói lên điều đó.
    pub inner: Option<&'a str>,
}

pub(crate) struct Spot<'a> {
    pub place: &'a PlaceLoad,
    pub name: String,
    pub cost: Cost,
    pub sessions: Vec<Session<'a>>,
}

/// Một dự án và những chỗ của nó đang có chương trình chạy.
pub(crate) struct Group<'a> {
    pub project: Option<&'a Project>,
    pub name: String,
    pub cost: Cost,
    pub spots: Vec<Spot<'a>>,
}

fn sort<T>(all: &mut [T], by: By, of: impl Fn(&T) -> (&str, Cost)) {
    all.sort_by(|a, b| {
        let ((a_name, a), (b_name, b)) = (of(a), of(b));
        let number = match by {
            By::Name => std::cmp::Ordering::Equal,
            By::Cpu => b.cpu.total_cmp(&a.cpu),
            By::Memory => b.memory.cmp(&a.memory),
        };
        number.then_with(|| fold(a_name).cmp(&fold(b_name)))
    });
}

fn sessions<'a>(place: &'a PlaceLoad, by: By, title: &dyn Fn(TermId) -> String) -> Vec<Session<'a>> {
    let mut all: Vec<Session> = Vec::new();
    for p in &place.programs {
        let same = |s: &&mut Session| p.term.is_some() && s.term == p.term;
        let session = match all.iter_mut().find(same) {
            Some(session) => session,
            None => {
                let name = p.term.map_or_else(|| p.name.clone(), title);
                let (cost, ports) = (Cost::default(), Vec::new());
                all.push(Session { term: p.term, name, cost, ports, lead: p, inner: None });
                all.last_mut().expect("just added")
            }
        };
        if p.root {
            session.lead = p;
        }
        session.cost.add(p.cpu, p.memory);
        // Cổng agent mở để tự dùng thì không phải thứ người dùng tìm.
        if !p.is_agent() {
            session.ports.extend(&p.ports);
        }
    }
    for session in &mut all {
        session.ports.sort_unstable();
        session.ports.dedup();
        if session.lead.is_agent() || session.term.is_none() {
            continue;
        }
        let inside = place.programs.iter().filter(|p| !p.root && p.term == session.term);
        let inner = inside.max_by_key(|p| p.memory).map(|p| p.name.as_str());
        session.inner = inner.filter(|name| !fold(&session.name).contains(&fold(name)));
    }
    sort(&mut all, by, |s| (&s.name, s.cost));
    all
}

/// Xếp theo dự án, rồi chỗ làm việc, rồi terminal. Thứ không thuộc dự án nào nằm cuối.
pub(crate) fn groups<'a>(
    load: &'a Load,
    projects: &'a [Project],
    by: By,
    title: &dyn Fn(TermId) -> String,
) -> Vec<Group<'a>> {
    let mut all: Vec<Group> = Vec::new();
    for place in &load.places {
        let owner = projects.iter().find_map(|p| {
            let tree = p.worktrees.iter().find(|w| w.path == place.path);
            let name = tree.map(branch_name).or_else(|| (p.path == place.path).then(|| p.name.clone()))?;
            Some((p, name))
        });
        let (project, name) =
            owner.map_or_else(|| (None, folder_name(&place.path)), |(p, name)| (Some(p), name));
        let same = |g: &&mut Group| g.project.map(|p| &p.id) == project.map(|p| &p.id);
        let group = match all.iter_mut().find(same) {
            Some(group) => group,
            None => {
                let name = project.map_or_else(|| t!("Elsewhere").to_owned(), |p| p.name.clone());
                all.push(Group { project, name, cost: Cost::default(), spots: Vec::new() });
                all.last_mut().expect("just added")
            }
        };
        group.cost.add(place.cpu, place.memory);
        let cost = Cost { cpu: place.cpu, memory: place.memory };
        group.spots.push(Spot { place, name, cost, sessions: sessions(place, by, title) });
    }
    all.iter_mut().for_each(|g| sort(&mut g.spots, by, |s| (&s.name, s.cost)));
    sort(&mut all, by, |g| (&g.name, g.cost));
    all.sort_by_key(|g| g.project.is_none());
    all
}

/// RAM chia theo ai dùng: x-agents, trình duyệt, agent, chương trình của bạn.
pub(crate) fn owners(load: &Load) -> [u64; 4] {
    let all = || load.places.iter().flat_map(|p| &p.programs);
    // Máy chủ MCP và lệnh do agent mở cũng là phần của agent, nên tính cả terminal của nó.
    let run: HashSet<TermId> = all().filter(|p| p.is_agent()).filter_map(|p| p.term).collect();
    let is_agent = |p: &&Program| p.is_agent() || p.term.is_some_and(|t| run.contains(&t));
    let agents = all().filter(is_agent).map(|p| p.memory).sum::<u64>();
    let whole: u64 = all().map(|p| p.memory).sum();
    [load.own.app.memory + load.own.daemon.memory, load.own.web.memory, agents, whole - agents]
}

/// Chương trình mà thứ mở ra nó đã đóng.
pub(crate) fn lone(load: &Load) -> Vec<&Program> {
    load.places.iter().flat_map(|p| &p.programs).filter(|p| p.lone).collect()
}

/// Phần trăm của một nhân, như các bảng theo dõi hệ thống vẫn ghi.
pub(crate) fn percent(cpu: f32) -> String {
    match cpu {
        ..0.05 => "0%".into(),
        0.05..1. => "<1%".into(),
        _ => format!("{cpu:.0}%"),
    }
}

impl Root {
    fn load_machine(&self) -> u16 {
        self.load_panel
            .as_ref()
            .map_or_else(|| self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p)), |p| p.machine)
    }

    /// Hỏi lại từ đầu nếu đang hỏi nhầm máy.
    pub(crate) fn follow_loads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.load_machine();
        if self.load_watch.as_ref().is_none_or(|(asked, _)| *asked != machine) {
            self.watch_loads(window, cx);
        }
    }

    pub(crate) fn watch_loads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.load_machine();
        let watch = cx.spawn_in(window, async move |this, cx| {
            loop {
                let asked = this.update_in(cx, |this, window, _| {
                    let looking = this.load_panel.is_some();
                    // Không ai nhìn thì đừng bắt máy làm việc.
                    let client = this.client_on(machine).filter(|_| looking || window.is_window_active());
                    let (tx, rx) = async_channel::bounded(1);
                    if let Some(client) = client {
                        client.call_then(Request::Loads, move |r| drop(tx.try_send(r)));
                    }
                    (looking, rx)
                });
                let Ok((looking, rx)) = asked else { return };
                if let Ok(Ok(Reply::Loads { load })) = rx.recv().await {
                    let _ = this.update(cx, |this, cx| {
                        this.loads.insert(machine, load);
                        cx.notify();
                    });
                }
                cx.background_executor().timer(if looking { CLOSE } else { CALM }).await;
            }
        });
        self.load_watch = Some((machine, watch));
    }

    pub(crate) fn open_loads(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.load_machine();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.load_panel = Some(LoadPanel {
            machine,
            page,
            by: By::Memory,
            folded: HashSet::new(),
            opened: None,
            arming: None,
            focus,
            scroll: ScrollHandle::new(),
        });
        self.watch_loads(window, cx);
        cx.notify();
    }

    pub(crate) fn close_loads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load_panel.take().is_some() {
            self.watch_loads(window, cx);
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    /// Bấm lần đầu là hỏi lại, lần hai mới dừng.
    pub(crate) fn stop_programs(
        &mut self,
        arm: Arm,
        all: Vec<(u32, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.load_panel else { return };
        cx.notify();
        if panel.arming.replace(arm) != Some(arm) {
            return;
        }
        panel.arming = None;
        let machine = panel.machine;
        self.ask_on(machine, Request::ProgramsStop { all }, window, cx, |this, result, window, cx| {
            if let Err(e) = result {
                this.say(e, cx);
            }
            this.watch_loads(window, cx);
        });
    }

    /// Mở đúng terminal này rồi đóng bảng.
    pub(crate) fn visit(&mut self, term: TermId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_loads(window, cx);
        self.go_to(term, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{By, Cost, Group, Load, PlaceLoad, Program, groups, owners, percent};
    use x_agents_core::proto::{Project, Worktree};

    fn program(name: &str, memory: u64, term: Option<u64>, root: bool) -> Program {
        Program {
            pid: memory as u32,
            started: 0,
            name: name.into(),
            line: String::new(),
            cpu: 1.,
            memory,
            ports: if name == "node" { vec![3000] } else { vec![] },
            term,
            root,
            lone: false,
        }
    }

    #[test]
    fn groups_by_project_then_place_then_terminal() {
        let tree = |path: &str, branch: &str| Worktree {
            path: path.into(),
            branch: Some(branch.into()),
            head: String::new(),
            main: false,
            locked: false,
            missing: false,
        };
        let project = |id: &str, trees: Vec<Worktree>| Project {
            logins: Default::default(),
            id: id.into(),
            name: id.into(),
            path: trees[0].path.clone(),
            worktrees: trees,
            git: true,
            problem: None,
            setup: String::new(),
            folders: Vec::new(),
        };
        let projects = [
            project("a-nhe", vec![tree("/n", "main")]),
            project("nang", vec![tree("/w", "main"), tree("/w2", "login")]),
        ];
        let place = |path: &str, programs: Vec<Program>| PlaceLoad {
            path: path.into(),
            cpu: programs.len() as f32,
            memory: programs.iter().map(|p| p.memory).sum(),
            programs,
        };
        let work = vec![
            program("node", 5, Some(1), false),
            program("zsh", 2, Some(1), true),
            program("claude", 40, Some(2), true),
            program("mcp", 4, Some(2), false),
            program("vite", 3, None, false),
        ];
        let places = vec![
            place("/w", vec![program("zsh", 10, Some(3), true)]),
            place("/n", vec![program("zsh", 1, Some(4), true)]),
            place("/w2", work),
            place("/tmp/x", vec![program("zsh", 99, Some(5), true)]),
        ];
        let load = Load { places, ..Load::default() };
        let title = |id: u64| format!("tab-{id}");
        let names = |by| {
            let all = groups(&load, &projects, by, &title);
            all.iter().map(|g: &Group| g.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(By::Memory), ["nang", "a-nhe", "Elsewhere"]);
        assert_eq!(names(By::Name), ["a-nhe", "nang", "Elsewhere"]);
        let all = groups(&load, &projects, By::Memory, &title);
        let spot = &all[0].spots[0];
        assert_eq!(spot.name, "login");
        let look: Vec<_> = spot.sessions.iter().map(|s| (s.name.as_str(), s.cost.memory)).collect();
        assert_eq!(look, [("tab-2", 44), ("tab-1", 7), ("vite", 3)]);
        // Cổng của con cháu tính cho terminal, và dòng đại diện là shell chứ không phải con.
        assert_eq!(
            (spot.sessions[1].ports.as_slice(), spot.sessions[1].lead.name.as_str()),
            (&[3000][..], "zsh")
        );
        assert_eq!(owners(&load), [0, 0, 44, 120]);
    }

    #[test]
    fn small_numbers_stay_honest() {
        assert_eq!([0., 0.4, 12.4, 230.].map(percent), ["0%", "<1%", "12%", "230%"]);
        let mut cost = Cost::default();
        cost.add(1., 2);
        assert_eq!(cost, Cost { cpu: 1., memory: 2 });
    }
}
