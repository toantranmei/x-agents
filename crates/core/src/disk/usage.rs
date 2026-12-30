//! Mỗi dự án đã tạo ra bao nhiêu dữ liệu, và nằm ở những đâu: mã nguồn, lịch sử git, thư viện, worktree, và cả
//! những gì Claude, Codex, Gemini, Cursor ghi lại ở thư mục nhà.

use super::scan::{self, Scan};
use super::{MB, Place, ProjectUse, Where, ignored_only, junk, known};
use crate::os;
use crate::proto::Project;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

const DAY: u64 = 86400;
/// Phiên vừa được ghi trong chừng này thì coi như đang mở.
pub const LIVE: u64 = 15 * 60;
const OLD: u64 = 30 * DAY;

/// Một mẩu dữ liệu mà agent để lại: thường là một phiên.
struct Trace {
    agent: &'static str,
    /// Thư mục mà phiên đó chạy.
    place: Option<PathBuf>,
    paths: Vec<PathBuf>,
    bytes: u64,
    touched: u64,
}

/// `live` là mã các phiên đang mở trong x-agents.
pub fn measure(
    projects: &[Project],
    user: &Path,
    trees: &Path,
    live: &[String],
    now: u64,
) -> Vec<ProjectUse> {
    let mut out: Vec<ProjectUse> = projects.iter().map(|p| of_project(p, projects)).collect();
    // Dài hơn đứng trước, để dự án nằm trong dự án khác vẫn nhận đúng phần mình.
    let mut homes: Vec<(PathBuf, usize)> = Vec::new();
    for (i, p) in projects.iter().enumerate() {
        homes.push((p.path.clone(), i));
        homes.extend(p.worktrees.iter().map(|w| (w.path.clone(), i)));
        // Worktree đã xoá thì vẫn biết là của dự án nào.
        homes.extend(p.worktrees.iter().filter(|w| !w.main).filter_map(|w| {
            let near = w.path.parent()?;
            (near.starts_with(trees) && near != trees).then(|| (near.to_owned(), i))
        }));
        homes.push((trees.join(&p.id), i));
    }
    homes.sort_by_key(|(p, _)| std::cmp::Reverse(p.as_os_str().len()));
    let mut elsewhere: BTreeMap<PathBuf, Vec<Trace>> = BTreeMap::new();
    let (mut mine, mut gone, mut lost) = (BTreeMap::<usize, Vec<Trace>>::new(), Vec::new(), Vec::new());
    for mut trace in traces(user, projects) {
        let named = |p: &PathBuf| live.iter().any(|id| p.to_string_lossy().contains(id.as_str()));
        if trace.paths.iter().any(named) {
            trace.touched = now;
        }
        match &trace.place {
            Some(at) => match homes.iter().find(|(home, _)| at.starts_with(home)) {
                Some((_, i)) => mine.entry(*i).or_default().push(trace),
                None if at.exists() => elsewhere.entry(at.clone()).or_default().push(trace),
                None => gone.push(trace),
            },
            None => lost.push(trace),
        }
    }
    for (i, traces) in mine {
        out[i].places.extend(places(traces, now));
    }
    let other = |name: String, path: Option<PathBuf>, traces: Vec<Trace>| ProjectUse {
        project: None,
        name,
        path,
        bytes: 0,
        places: places(traces, now),
    };
    out.extend(elsewhere.into_iter().map(|(at, traces)| {
        let name = at.file_name().map_or_else(|| at.display().to_string(), |n| n.to_string_lossy().into());
        other(if at == *user { t!("Home folder").into() } else { name }, Some(at), traces)
    }));
    out.push(other(t!("Folders that were deleted").into(), None, gone));
    out.push(other(t!("Unknown project").into(), None, lost));
    for one in &mut out {
        one.places.sort_by_key(|p| std::cmp::Reverse(p.bytes));
        one.bytes = one.places.iter().map(|p| p.bytes).sum();
    }
    out.retain(|p| p.project.is_some() || p.bytes >= MB);
    out.sort_by_key(|p| std::cmp::Reverse(p.bytes));
    out
}

fn of_project(project: &Project, all: &[Project]) -> ProjectUse {
    let mut places = Vec::new();
    let mut roots: Vec<(&Path, Option<String>)> = vec![(&project.path, None)];
    for w in project.worktrees.iter().filter(|w| !w.main && !w.missing) {
        roots.push((&w.path, Some(w.branch.clone().unwrap_or_else(|| w.head.chars().take(8).collect()))));
    }
    for (root, tree) in &roots {
        // Worktree của agent hay nằm ngay trong dự án, và có dự án nằm trong dự án khác: mỗi chỗ chỉ tính một lần.
        let within: Vec<&Path> = roots
            .iter()
            .map(|(r, _)| *r)
            .chain(all.iter().map(|p| &*p.path))
            .filter(|r| r != root && r.starts_with(root))
            .collect();
        places.extend(of_folder(root, tree.as_deref(), &within));
    }
    let path = Some(project.path.clone());
    ProjectUse { project: Some(project.id.clone()), name: project.name.clone(), path, bytes: 0, places }
}

fn of_folder(root: &Path, tree: Option<&str>, within: &[&Path]) -> Vec<Place> {
    let Ok(real) = os::real(root) else { return Vec::new() };
    let scan = Scan::new(real.clone(), None);
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    scan.run((cores / 2).clamp(2, 8));
    let found = scan.look(|nodes, _| {
        let own = |id: u32| within.iter().any(|w| scan::path_of(nodes, &real, id).starts_with(w));
        let mut rest = nodes[0].bytes;
        for other in within {
            // Cái nằm trong một cái khác đã được trừ cùng với nó.
            if !within.iter().any(|w| w != other && other.starts_with(w)) {
                rest -= scan::find(nodes, &real, other).map_or(0, |id| nodes[id as usize].bytes).min(rest);
            }
        }
        let (mut light, mut history) = (Vec::new(), None);
        for (id, node) in (0u32..).zip(nodes).skip(1) {
            if node.parent == 0 && &*node.name == ".git" {
                history = Some((real.join(".git"), node.bytes, node.touched));
            } else if let Some(kind) = node.kind.filter(|_| node.bytes >= MB)
                && !own(id)
            {
                light.push((scan::path_of(nodes, &real, id), kind, node.bytes, node.touched));
            }
        }
        (rest, nodes[0].touched, light, history)
    });
    let Some((mut rest, touched, light, history)) = found else { return Vec::new() };
    let sure = ignored_only(&real, &light.iter().map(|l| l.0.clone()).collect::<Vec<_>>());
    let place = |kind, name: String, path: PathBuf, paths, bytes, touched| Place {
        kind,
        name,
        path: os::slashed(&path),
        paths,
        bytes,
        touched,
        old: false,
        count: 0,
        note: None,
    };
    let within = |name: String| match tree {
        Some(tree) => format!("{name} · {tree}"),
        None => name,
    };
    let mut out = Vec::new();
    for (path, kind, bytes, at) in light.into_iter().filter(|l| sure.contains(&l.0)) {
        rest -= bytes.min(rest);
        let name = path.strip_prefix(&real).unwrap_or(&path).display().to_string().replace('\\', "/");
        let kind = if kind == known::Kind::Library { Where::Library } else { Where::Build };
        out.push(place(kind, within(name), path.clone(), vec![os::slashed(&path)], bytes, at));
    }
    if let Some((path, bytes, at)) = history {
        rest -= bytes.min(rest);
        out.push(place(Where::Git, t!("Git history").into(), path, Vec::new(), bytes, at));
    }
    let (kind, name) = match tree {
        Some(tree) => (Where::Tree, t!("Worktree {tree}")),
        None => (Where::Code, t!("Source code and other files").into()),
    };
    out.push(place(kind, name, real, Vec::new(), rest, touched));
    out.retain(|p| p.bytes > 0);
    out
}

/// Gộp các phiên của từng agent: cũ hơn 30 ngày một mục, gần đây một mục.
fn places(traces: Vec<Trace>, now: u64) -> Vec<Place> {
    let mut all: BTreeMap<(&str, bool), Vec<Trace>> = BTreeMap::new();
    for t in traces {
        let old = t.touched + OLD < now;
        all.entry((t.agent, old)).or_default().push(t);
    }
    let make = |((agent, old), traces): ((&str, bool), Vec<Trace>)| {
        let open = traces.iter().filter(|t| t.touched + LIVE > now).count();
        let when = if old { t!("older than 30 days") } else { t!("last 30 days") };
        let path = common(traces.iter().filter_map(|t| t.paths.first()));
        Place {
            kind: Where::Agent,
            name: format!("{agent}, {when}"),
            path,
            bytes: traces.iter().map(|t| t.bytes).sum(),
            old,
            count: traces.len() as u32,
            touched: traces.iter().map(|t| t.touched).max().unwrap_or(0),
            paths: (traces.iter().filter(|t| t.touched + LIVE <= now))
                .flat_map(|t| t.paths.clone())
                .collect(),
            note: (open > 0).then(|| t!("{open} open sessions are kept")),
        }
    };
    all.into_iter().map(make).collect()
}

/// Thư mục gần nhất chứa tất cả.
fn common<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> PathBuf {
    let mut out: Option<PathBuf> = None;
    for path in paths {
        let near = path.parent().unwrap_or(path);
        match &mut out {
            None => out = Some(near.to_owned()),
            Some(out) => while !near.starts_with(&*out) && out.pop() {},
        }
    }
    out.unwrap_or_default()
}

fn list(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    std::fs::read_dir(dir).into_iter().flatten().flatten()
}

fn traces(user: &Path, projects: &[Project]) -> Vec<Trace> {
    let mut out = Vec::new();
    crate::accounts::homes(user, crate::agents::Kind::Claude)
        .iter()
        .for_each(|home| claude(home, projects, &mut out));
    let own = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()).map(PathBuf::from);
    codex(&own.unwrap_or_else(|| user.join(".codex")), &mut out);
    gemini(&user.join(".gemini"), projects, &mut out);
    let apps = if cfg!(target_os = "macos") {
        "Library/Application Support"
    } else if cfg!(windows) {
        "AppData/Roaming"
    } else {
        ".config"
    };
    for (name, agent) in [("Cursor", "Cursor"), ("Code", "VS Code")] {
        editor(&user.join(apps).join(name), agent, &mut out);
    }
    out
}

fn trace(agent: &'static str, place: Option<PathBuf>, paths: Vec<PathBuf>) -> Trace {
    let (mut bytes, mut touched) = (0, 0);
    for path in &paths {
        let (size, at) = junk::measure(path);
        bytes += size;
        touched = touched.max(at);
    }
    Trace { agent, place, paths: paths.iter().map(|p| os::slashed(p)).collect(), bytes, touched }
}

/// Tên thư mục mà Claude đặt cho một dự án: chữ lạ thành `-`.
fn folded(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn claude(home: &Path, projects: &[Project], out: &mut Vec<Trace>) {
    // `todos` để chung một chỗ, tên bắt đầu bằng mã phiên.
    let mut todos: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for entry in list(&home.join("todos")) {
        if let Some(id) = entry.file_name().to_string_lossy().get(..36) {
            todos.entry(id.into()).or_default().push(entry.path());
        }
    }
    for folder in list(&home.join("projects")).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        let mut sessions: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for entry in list(&folder.path()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            // `memory` là điều Claude ghi nhớ về dự án, không phải phiên: không bao giờ kể để xoá.
            let is_session = name.contains(".jsonl") || is_id(&name);
            if is_session && let Some(id) = name.split('.').next() {
                sessions.entry(id.into()).or_default().push(entry.path());
            }
        }
        let place = sessions.values().flatten().find_map(|p| started_in(p)).or_else(|| {
            let name = folder.file_name().to_string_lossy().into_owned();
            let all = projects
                .iter()
                .flat_map(|p| std::iter::once(&p.path).chain(p.worktrees.iter().map(|w| &w.path)));
            all.into_iter().find(|p| folded(p) == name).cloned()
        });
        for (id, mut paths) in sessions {
            paths.extend(
                ["file-history", "tasks", "session-env", "image-cache"].map(|d| home.join(d).join(&id)),
            );
            paths.push(home.join("debug").join(format!("{id}.txt")));
            paths.extend(todos.remove(&id).unwrap_or_default());
            paths.retain(|p| p.symlink_metadata().is_ok());
            out.push(trace("Claude", place.clone(), paths));
        }
    }
}

fn is_id(name: &str) -> bool {
    name.len() == 36 && name.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn codex(home: &Path, out: &mut Vec<Trace>) {
    let mut open = vec![home.join("sessions"), home.join("archived_sessions")];
    while let Some(dir) = open.pop() {
        for entry in list(&dir) {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                open.push(entry.path());
            } else if name.ends_with(".jsonl") || name.ends_with(".jsonl.zst") {
                out.push(trace("Codex", started_in(&entry.path()), vec![entry.path()]));
            }
        }
    }
}

fn gemini(home: &Path, projects: &[Project], out: &mut Vec<Trace>) {
    let hashed: HashMap<String, &PathBuf> = projects.iter().map(|p| (sha256(&p.path), &p.path)).collect();
    for dir in ["tmp", "history"] {
        for entry in list(&home.join(dir)).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let name = entry.file_name().to_string_lossy().into_owned();
            // `bin` là công cụ Gemini tải về, dùng chung cho mọi dự án.
            if name == "bin" {
                continue;
            }
            let said = std::fs::read_to_string(entry.path().join(".project_root")).ok();
            let place =
                said.map(|s| PathBuf::from(s.trim())).or_else(|| hashed.get(&name).map(|p| (*p).clone()));
            out.push(trace("Gemini", place, vec![entry.path()]));
        }
    }
}

fn sha256(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(path.to_string_lossy().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Cursor và VS Code giữ các cuộc trò chuyện và trạng thái cửa sổ của từng thư mục ở đây.
fn editor(app: &Path, agent: &'static str, out: &mut Vec<Trace>) {
    for entry in list(&app.join("User/workspaceStorage")) {
        let said = std::fs::read(entry.path().join("workspace.json")).ok();
        let said = said.and_then(|s| serde_json::from_slice::<serde_json::Value>(&s).ok());
        let place = said.as_ref().and_then(|v| from_url(v["folder"].as_str()?));
        out.push(trace(agent, place, vec![entry.path()]));
    }
}

/// "file:///Users/a/D%E1%BB%B1%20%C3%A1n" thành đường dẫn. Thư mục ở máy khác (ssh, wsl) thì không phải của máy này.
fn from_url(url: &str) -> Option<PathBuf> {
    let text = url.strip_prefix("file://")?.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(text.len()), 0);
    while i < text.len() {
        let code = (text[i] == b'%').then(|| std::str::from_utf8(text.get(i + 1..i + 3)?).ok()).flatten();
        match code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    let text = String::from_utf8(out).ok()?;
    // Windows viết "/c:/Users".
    let drive = text.as_bytes().get(2) == Some(&b':');
    Some(PathBuf::from(if drive { text[1..2].to_uppercase() + &text[2..] } else { text }))
}

/// Thư mục ghi ở đầu file phiên. Dòng đầu của Codex kèm cả chỉ dẫn hệ thống nên rất dài, nhưng `cwd` đứng trước.
fn started_in(path: &Path) -> Option<PathBuf> {
    let file = File::open(path).ok().filter(|_| path.is_file())?;
    let mut head = Vec::new();
    if path.extension().is_some_and(|e| e == "zst") {
        ruzstd::decoding::StreamingDecoder::new(file).ok()?.take(64 * 1024).read_to_end(&mut head).ok()?;
    } else {
        file.take(256 * 1024).read_to_end(&mut head).ok()?;
    }
    let mark = b"\"cwd\":";
    let at = memchr::memmem::find(&head, mark)? + mark.len();
    let text = head[at..].trim_ascii_start();
    // Lấy trọn chuỗi JSON đầu tiên, có thể chứa ký tự thoát.
    let text = serde_json::Deserializer::from_slice(text).into_iter::<String>().next()?.ok()?;
    let path = os::slashed(Path::new(&text));
    // Phiên ghi "/tmp/a" còn dự án là "/private/tmp/a": cùng một chỗ.
    Some(os::real(&path).unwrap_or(path)).filter(|p| !p.as_os_str().is_empty())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::proto::Worktree;
    use std::fs;

    fn put(path: &Path, text: &str, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{text}\n{}", "x".repeat(size))).unwrap();
    }

    #[test]
    fn every_trace_goes_to_its_project() {
        const M: usize = 2_000_000;
        let dir = std::env::temp_dir().join(format!("x-agents-du-an-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let user = os::real(&dir).unwrap();
        let (web, trees) = (user.join("Codes/web"), user.join(".x-agents/worktrees"));
        let tree = web.join(".claude/worktrees/thu");
        put(&web.join("package.json"), "{}", 0);
        fs::write(web.join(".gitignore"), "node_modules\n.claude\n").unwrap();
        crate::git::git(&web, ["init", "-q"]).unwrap();
        put(&web.join("src/a"), "", M);
        put(&web.join("node_modules/a/b"), "", M);
        put(&tree.join("src/a"), "", M);
        let id = |n: u8| format!("0000000{n}-0000-0000-0000-000000000000");
        let said = |at: &Path| format!(r#"{{"type":"user","cwd":"{}","x":1}}"#, at.display());
        let claude = user.join(".claude");
        put(&claude.join(format!("projects/-a/{}.jsonl", id(1))), &said(&web), M);
        put(&claude.join(format!("projects/-a/{}/subagents/a.jsonl", id(1))), "", M);
        put(&claude.join("projects/-a/memory/MEMORY.md"), "", M);
        put(&claude.join(format!("file-history/{}/f", id(1))), "", M);
        put(&claude.join(format!("projects/-b/{}.jsonl", id(2))), &said(&trees.join("p/da-xoa")), M);
        put(&claude.join(format!("projects/-c/{}.jsonl", id(3))), &said(&user.join("khong-con")), M);
        let meta = |at: &Path| {
            format!(r#"{{"type":"session_meta","payload":{{"id":"1","cwd":"{}","base":"…"}}}}"#, at.display())
        };
        // "web-2" không phải là "web".
        fs::create_dir_all(user.join("Codes/web-2")).unwrap();
        put(&user.join(".codex/sessions/2026/12/01/rollout-1.jsonl"), &meta(&web.join("src")), M);
        put(&user.join(".codex/archived_sessions/rollout-2.jsonl"), &meta(&user.join("Codes/web-2")), M);
        put(&user.join(format!(".gemini/tmp/{}/chats/a.json", sha256(&web))), "", M);
        let store =
            user.join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".config" });
        put(&store.join("Cursor/User/workspaceStorage/a/state.vscdb"), "", M);
        put(
            &store.join("Cursor/User/workspaceStorage/a/workspace.json"),
            &format!(r#"{{"folder":"file://{}"}}"#, web.display()),
            0,
        );
        fs::write(
            store.join("Cursor/User/workspaceStorage/a/workspace.json"),
            format!(r#"{{"folder":"file://{}"}}"#, web.display()),
        )
        .unwrap();

        let w = |path: &Path, main| Worktree {
            path: path.into(),
            branch: Some("thu".into()),
            head: "1".into(),
            main,
            locked: false,
            missing: false,
        };
        let project = Project {
            id: "p".into(),
            name: "web".into(),
            path: web.clone(),
            git: true,
            worktrees: vec![w(&web, true), w(&tree, false)],
            problem: None,
            setup: String::new(),
            folders: Vec::new(),
            logins: Vec::new(),
        };
        // Giờ của một ngày sau, để phiên vừa ghi không bị coi là đang mở.
        let now = crate::status::now() + DAY;
        let all = measure(std::slice::from_ref(&project), &user, &trees, &[], now);
        let one = all.iter().find(|p| p.project.is_some()).unwrap();
        let size = |name: &str| {
            let found: Vec<_> = one.places.iter().filter(|p| p.name.starts_with(name)).collect();
            assert_eq!(found.len(), 1, "{name}: {one:#?}");
            (found[0].bytes as f64 / M as f64).round() as u32
        };
        assert_eq!(size("Source code"), 1, "without worktrees and dependencies");
        assert_eq!(size("node_modules"), 1);
        assert_eq!(size("Worktree thu"), 1);
        assert_eq!(size("Claude"), 4, "two sessions, one from a deleted worktree, no memory");
        assert_eq!((size("Codex"), size("Gemini"), size("Cursor")), (1, 1, 1));
        assert!(one.places.iter().flat_map(|p| &p.paths).all(|p| !p.to_string_lossy().contains("memory")));
        let names: Vec<_> = all.iter().filter(|p| p.project.is_none()).map(|p| p.name.as_str()).collect();
        assert!(
            names.contains(&"web-2") && names.contains(&"Folders that were deleted") && names.len() == 2,
            "{names:?}"
        );
        // Đang mở thì không kể ra để xoá.
        let all = measure(&[project], &user, &trees, &[], now - DAY);
        let agents = all.iter().flat_map(|p| &p.places).filter(|p| p.kind == Where::Agent);
        assert!(agents.clone().count() > 0 && agents.clone().all(|p| p.paths.is_empty() && p.note.is_some()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn urls_become_paths() {
        assert_eq!(from_url("file:///a/D%E1%BB%B1%20%C3%A1n"), Some("/a/Dự án".into()));
        assert_eq!(from_url("file:///c%3A/Users/a"), Some("C:/Users/a".into()));
        assert_eq!(from_url("vscode-remote://ssh/a"), None);
    }
}
