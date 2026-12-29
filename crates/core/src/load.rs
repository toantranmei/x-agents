//! Mỗi dự án đang dùng bao nhiêu CPU, RAM và mở cổng nào; và ai đang đứng trong một thư mục.
//!
//! Một chương trình thuộc về chỗ nào thì xét theo hai cách: nó sinh ra từ terminal nào, và nó đang đứng ở thư mục nào.
//! Cách sau bắt được cả máy chủ thử đã tách khỏi terminal và còn chạy sau khi terminal đóng.

use crate::os::{self, Seen};
use crate::ports;
use crate::proto::TermId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub cores: u32,
    /// Byte RAM của máy, và phần đang dùng nếu biết.
    pub memory: u64,
    pub used: Option<u64>,
    pub places: Vec<PlaceLoad>,
    /// Phần của chính x-agents.
    #[serde(default)]
    pub own: Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    /// Phần trăm của một nhân.
    pub cpu: f32,
    pub memory: u64,
}

impl Cost {
    pub fn add(&mut self, cpu: f32, memory: u64) {
        self.cpu += cpu;
        self.memory += memory;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// Cửa sổ, nếu máy này đang mở.
    pub app: Cost,
    /// Phần chạy nền, kể cả shell mở sẵn để dành.
    pub daemon: Cost,
    /// Trình duyệt mở bên trong x-agents.
    pub web: Cost,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaceLoad {
    pub path: PathBuf,
    /// Phần trăm của một nhân.
    pub cpu: f32,
    pub memory: u64,
    pub programs: Vec<Program>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub pid: u32,
    /// Lúc nó sinh ra, để không dừng nhầm chương trình khác vừa được cấp lại số này.
    pub started: u64,
    pub name: String,
    pub line: String,
    pub cpu: f32,
    pub memory: u64,
    pub ports: Vec<u16>,
    /// Sinh ra từ terminal hay cuộc chat này. `None` là đã tách ra, chạy một mình.
    pub term: Option<TermId>,
    /// Chính là shell của terminal, hoặc agent của cuộc chat.
    pub root: bool,
    /// Thứ mở ra nó đã đóng, giờ không ai trông. Chương trình do app khác đang mở thì không phải.
    #[serde(default)]
    pub lone: bool,
}

impl Program {
    /// Chính là agent, không phải thứ agent mở ra.
    pub fn is_agent(&self) -> bool {
        let base = |word: &str| {
            let word = word.trim_matches('"').rsplit(['/', '\\']).next().unwrap_or_default();
            word.to_ascii_lowercase()
        };
        let known = |word: &str| {
            let name = base(word);
            let name = [".exe", ".cmd", ".js"].iter().fold(name.as_str(), |n, end| n.trim_end_matches(end));
            ["claude", "codex", "cursor-agent", "gemini"].contains(&name)
        };
        // Có bản đặt tên chương trình theo số phiên bản, có bản chạy bằng node: lúc đó dòng lệnh mới nói đúng.
        crate::ports::is_agent(&self.name)
            || known(&self.name)
            || self.line.split_whitespace().take(2).any(known)
    }
}

impl PlaceLoad {
    /// Cổng web người dùng cần thấy. Agent cũng mở cổng để tự dùng, những cái đó chỉ hiện ở dòng của nó.
    pub fn ports(&self) -> Vec<u16> {
        let own = self.programs.iter().filter(|p| !p.is_agent());
        let mut all: Vec<u16> = own.flat_map(|p| p.ports.iter().copied()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

/// Chương trình đứng đầu một terminal hay một cuộc chat.
#[derive(Clone, Debug)]
pub struct Root {
    pub pid: u32,
    pub term: TermId,
    pub cwd: PathBuf,
}

type Times = HashMap<(u32, u64), u64>;

/// Nhớ lần đo trước, vì CPU là hiệu của hai lần đo.
#[derive(Default)]
pub struct Meter(Mutex<Option<(Instant, Times)>>);

fn times(all: &[Seen]) -> Times {
    all.iter().map(|p| ((p.pid, p.started), p.cpu)).collect()
}

impl Meter {
    /// `places`: mọi worktree và thư mục dự án của máy này.
    pub fn read(&self, places: &[PathBuf], roots: &[Root]) -> Load {
        let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fresh =
            |at: &Instant| (Duration::from_millis(500)..Duration::from_secs(20)).contains(&at.elapsed());
        if !last.as_ref().is_some_and(|(at, _)| fresh(at)) {
            *last = Some((Instant::now(), times(&os::programs_seen())));
            std::thread::sleep(Duration::from_millis(250));
        }
        let all = os::programs_seen();
        let now = Instant::now();
        let (before, old) = last.replace((now, times(&all))).unwrap_or((now, Times::new()));
        drop(last);
        let past = now.duration_since(before).as_secs_f32().max(0.001);
        let cpu = |p: &Seen| {
            let spent = p.cpu.saturating_sub(old.get(&(p.pid, p.started)).copied().unwrap_or(p.cpu));
            spent as f32 / 1e6 / past * 100.
        };
        let owned = owned(&all, places, roots);
        let pids: Vec<u32> = owned.iter().map(|o| o.seen.pid).collect();
        let open = ports::of(&pids);
        let mut found: BTreeMap<PathBuf, PlaceLoad> = BTreeMap::new();
        for Owned { seen, place, term, root, lone } in owned {
            let mut ports: Vec<u16> =
                open.iter().filter(|(pid, _)| *pid == seen.pid).map(|(_, p)| *p).collect();
            ports.sort_unstable();
            ports.dedup();
            let own = found.entry(place.clone()).or_default();
            own.path = place;
            own.cpu += cpu(seen);
            own.memory += seen.memory;
            own.programs.push(Program {
                pid: seen.pid,
                started: seen.started,
                name: seen.name.clone(),
                line: seen.line.chars().take(200).collect(),
                cpu: cpu(seen),
                memory: seen.memory,
                ports,
                term,
                root,
                lone,
            });
        }
        for place in found.values_mut() {
            // Có cổng đứng đầu, rồi tới nặng nhất: đó là thứ người ta đi tìm.
            place.programs.sort_by_key(|p| (p.root, p.ports.is_empty(), std::cmp::Reverse(p.memory)));
        }
        let mut own = Own::default();
        for (seen, part) in ours(&all, roots) {
            part(&mut own).add(cpu(seen), seen.memory);
        }
        let (memory, used) = os::memory();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Load { cores, memory, used, places: found.into_values().collect(), own }
    }
}

struct Owned<'a> {
    seen: &'a Seen,
    place: PathBuf,
    term: Option<TermId>,
    root: bool,
    lone: bool,
}

/// Ai sinh ra ai.
struct Family<'a>(HashMap<u32, &'a Seen>);

impl<'a> Family<'a> {
    fn of(all: &'a [Seen]) -> Self {
        Self(all.iter().map(|p| (p.pid, p)).collect())
    }

    /// Nó, cha nó, rồi ông nó…
    fn line(&self, p: &'a Seen) -> impl Iterator<Item = &'a Seen> + '_ {
        let up = |at: &&'a Seen| {
            // Cha phải sinh trước con, không thì là số được cấp lại cho chương trình khác.
            self.0.get(&at.parent).copied().filter(|up| up.pid != at.pid && up.started <= at.started)
        };
        std::iter::successors(Some(p), up).take(64)
    }
}

/// Chương trình nào thuộc chỗ nào.
fn owned<'a>(all: &'a [Seen], places: &[PathBuf], roots: &[Root]) -> Vec<Owned<'a>> {
    let place = |dir: &Path| {
        let inside = places.iter().filter(|p| dir.starts_with(p));
        inside.max_by_key(|p| p.as_os_str().len()).cloned()
    };
    let family = Family::of(all);
    let me = std::process::id();
    all.iter()
        .filter(|p| p.pid != me)
        .filter_map(|p| {
            // Đi ngược lên cha cho tới khi gặp một terminal.
            if let Some(root) = family.line(p).find_map(|up| roots.iter().find(|r| r.pid == up.pid)) {
                let home = place(&root.cwd).unwrap_or_else(|| root.cwd.clone());
                let is_root = root.pid == p.pid;
                return Some(Owned {
                    seen: p,
                    place: home,
                    term: Some(root.term),
                    root: is_root,
                    lone: false,
                });
            }
            // Con của chính daemon mà không thuộc terminal nào: shell mở sẵn, trình duyệt.
            if family.line(p).any(|up| up.pid == me) {
                return None;
            }
            let home = p.cwd.as_deref().and_then(place)?;
            // Không ai trông: cha đã mất, và mọi đời trên nó cũng đứng trong chỗ này chứ không phải app khác.
            let init = |up: &&Seen| up.pid <= 1 || up.name == "systemd" || up.name == "launchd";
            let lone = family
                .line(p)
                .take_while(|up| !init(up))
                .all(|up| up.cwd.as_deref().is_some_and(|at| place(at).is_some()));
            Some(Owned { seen: p, place: home, term: None, root: false, lone })
        })
        .collect()
}

type Part = fn(&mut Own) -> &mut Cost;

/// Những gì chính x-agents đang chạy, và tính vào phần nào.
fn ours<'a>(all: &'a [Seen], roots: &[Root]) -> Vec<(&'a Seen, Part)> {
    let family = Family::of(all);
    let me = std::process::id();
    let part = |p: &'a Seen| -> Option<Part> {
        let line: Vec<&Seen> = family.line(p).collect();
        if line.iter().any(|up| roots.iter().any(|r| r.pid == up.pid)) {
            return None;
        }
        if line.iter().any(|up| up.pid == me) {
            let web = ["electron", "chrom", "edge", "brave"];
            let is_web = |up: &&Seen| web.iter().any(|w| up.name.to_ascii_lowercase().contains(w));
            let below = line.iter().take_while(|up| up.pid != me).any(is_web);
            return Some(if below { |o| &mut o.web } else { |o| &mut o.daemon });
        }
        is_ours(p).then_some(|o: &mut Own| &mut o.app)
    };
    all.iter().filter_map(|p| Some((p, part(p)?))).collect()
}

fn is_ours(p: &Seen) -> bool {
    p.pid == std::process::id() || p.name.starts_with("x-agents")
}

impl From<&Seen> for Program {
    fn from(p: &Seen) -> Self {
        Self {
            pid: p.pid,
            started: p.started,
            name: p.name.clone(),
            line: p.line.chars().take(200).collect(),
            cpu: 0.,
            memory: p.memory,
            ports: Vec::new(),
            term: None,
            root: false,
            lone: false,
        }
    }
}

/// Mọi chương trình đang đứng trong `dir`, trừ x-agents.
pub fn inside(dir: &Path) -> Vec<Program> {
    let all = os::programs_seen();
    let here = |p: &&Seen| !is_ours(p) && p.cwd.as_ref().is_some_and(|at| at.starts_with(dir));
    all.iter().filter(here).map(Program::from).collect()
}

/// Như trên, nhưng chỉ những cái không thuộc terminal hay cuộc chat nào, kèm cổng chúng đang mở.
pub fn strays(dir: &Path, roots: &[Root]) -> Vec<Program> {
    let all = os::programs_seen();
    let lone = owned(&all, &[dir.to_owned()], roots).into_iter();
    let mut lone: Vec<Program> =
        lone.filter(|o| o.term.is_none() && !is_ours(o.seen)).map(|o| Program::from(o.seen)).collect();
    let open = ports::of(&lone.iter().map(|p| p.pid).collect::<Vec<_>>());
    for p in &mut lone {
        p.ports = open.iter().filter(|(pid, _)| *pid == p.pid).map(|(_, port)| *port).collect();
    }
    lone
}

/// Dừng các chương trình này cùng mọi thứ chúng đã mở. Xin tử tế trước, không nghe thì ép. Trả về số còn sống.
pub fn stop(wanted: &[(u32, u64)]) -> usize {
    let mut all = Vec::new();
    let seen = os::programs_seen();
    let mut left: Vec<&Seen> = seen.iter().filter(|p| wanted.contains(&(p.pid, p.started))).collect();
    while let Some(p) = left.pop() {
        if p.pid == std::process::id() || all.contains(&(p.pid, p.started)) {
            continue;
        }
        all.push((p.pid, p.started));
        left.extend(seen.iter().filter(|c| c.parent == p.pid && c.pid != p.pid && c.started >= p.started));
    }
    let alive = |all: &[(u32, u64)]| -> Vec<(u32, u64)> {
        if all.is_empty() {
            return Vec::new();
        }
        os::programs_seen().iter().map(|p| (p.pid, p.started)).filter(|p| all.contains(p)).collect()
    };
    for force in [false, true] {
        for (pid, _) in alive(&all) {
            os::end(pid, force);
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if alive(&all).is_empty() {
                return 0;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    alive(&all).len()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn seen(pid: u32, parent: u32, name: &str, cwd: &str) -> Seen {
        let cwd = (!cwd.is_empty()).then(|| cwd.into());
        let (line, started) = (name.to_owned(), u64::from(pid));
        Seen { pid, parent, started, name: name.into(), line, cpu: 0, memory: 1, cwd }
    }

    #[test]
    fn only_abandoned_programs_are_lone() {
        let me = std::process::id();
        let all = [
            seen(1, 0, "launchd", "/"),
            seen(2, 1, "node", "/du-an"),
            seen(3, 2, "esbuild", "/du-an/web"),
            // Terminal của app khác: đứng trong dự án nhưng có chủ.
            seen(4, 1, "iTerm2", "/"),
            seen(5, 4, "zsh", "/du-an"),
            seen(6, 5, "vim", "/du-an"),
            seen(me, 1, "x-agents", "/"),
            seen(me + 1, me, "zsh", "/du-an"),
            seen(me + 2, me, "chrome", "/du-an"),
            seen(me + 3, me + 2, "Electron Helper (Renderer)", "/du-an"),
        ];
        let found = owned(&all, &["/du-an".into()], &[]);
        let look: Vec<_> = found.iter().map(|o| (o.seen.pid, o.lone)).collect();
        assert_eq!(look, [(2, true), (3, true), (5, false), (6, false)]);
        let mut own = Own::default();
        ours(&all, &[]).into_iter().for_each(|(p, part)| part(&mut own).add(0., p.memory));
        assert_eq!((own.app.memory, own.daemon.memory, own.web.memory), (0, 2, 2));
    }

    #[test]
    fn knows_an_agent_by_name_or_by_line() {
        let is = |name: &str, line: &str| {
            Program { line: line.into(), ..Program::from(&seen(1, 0, name, "")) }.is_agent()
        };
        assert!(is("claude", ""));
        assert!(is("2.1.4", "claude --resume"));
        assert!(is("node", "node /opt/bin/codex.js exec"));
        assert!(is("claude.exe", ""));
        assert!(!is("node", "node server.js"));
        assert!(!is("vim", "vim -p claude.md"));
    }

    #[test]
    fn finds_who_works_in_a_folder_and_stops_them() {
        let root = std::env::temp_dir().join(format!("x-agents-tai-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("a/con"));
        std::fs::create_dir_all(&b).unwrap();
        let (a, b) = (a.canonicalize().unwrap(), b.canonicalize().unwrap());
        let run = |dir: &Path, line: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", line]).current_dir(dir).stdout(Stdio::null()).stderr(Stdio::null());
            c.spawn().unwrap()
        };
        // Một "terminal" có con chạy hết công suất và phớt lờ lời xin, và một chương trình ở thư mục con mà cha đã mất.
        let mut term = run(&a, "trap '' TERM; while :; do :; done & cd /; wait; sleep 60");
        let mut stray = run(&b, "(sleep 61; true) & exit");
        std::thread::sleep(Duration::from_millis(300));
        let meter = Meter::default();
        let roots = [Root { pid: term.id(), term: 7, cwd: a.clone() }];
        let load = meter.read(&[a.clone(), b.clone()], &roots);
        assert!(load.memory > 0 && load.cores > 0);
        let of = |p: &Path| load.places.iter().find(|l| l.path == p).unwrap();
        assert!(of(&a).cpu > 30., "{:?}", of(&a));
        assert!(of(&a).programs.iter().all(|p| p.term == Some(7)));
        assert!(of(&b).programs.iter().all(|p| p.term.is_none() && p.lone) && !of(&b).programs.is_empty());
        assert!(load.own.daemon.memory > 0);
        assert!(!inside(&b).is_empty());
        let all: Vec<_> = load.places.iter().flat_map(|l| &l.programs).map(|p| (p.pid, p.started)).collect();
        // Số đúng mà lúc sinh sai thì không được đụng tới.
        assert_eq!(stop(&[(all[0].0, all[0].1 + 999_999_999)]), 0);
        assert!(term.try_wait().unwrap().is_none());
        // Tiến trình con chết phải có cha đón thì mới biến mất.
        let reap = std::thread::spawn(move || (term.wait(), stray.wait()));
        assert_eq!(stop(&all), 0);
        let _ = reap.join();
        assert!(inside(&a).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
