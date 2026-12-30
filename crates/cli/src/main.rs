//! `x-agents`: điều khiển daemon từ dòng lệnh. Agent cũng dùng được các lệnh này.

mod account;
mod agent;
mod attach;
mod bot;
mod plugin;
#[cfg(unix)]
mod timing;
mod web;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use x_agents_core::agents;
use x_agents_core::client::{Client, Incoming};
use x_agents_core::daemon;
use x_agents_core::guide::GuideState;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Project, Reply, Request, TermId, TermInfo, place_of};
use x_agents_core::remote::{self, Machine};
use x_agents_core::status::State;
use x_agents_lang::t;

x_agents_lang::watch!();

fn help() -> &'static str {
    t!("\
X Agents: projects, worktrees and long-lived terminals

  x-agents ls                              projects, worktrees and running terminals
  x-agents add <folder>                    add a project
  x-agents forget <project>                remove it from the list (deletes no files)
  x-agents link <project> <folder>         show agents a folder outside the project
  x-agents unlink <project> <folder>       stop showing it (deletes no files)

  x-agents wt new <project> <branch> [--from <base branch>]
  x-agents wt check <project> <branch|path>      see what would be lost
  x-agents wt rm <project> <branch|path> [--force]

  x-agents run [-C <folder>] [command...]  open a background terminal and print its number
  x-agents attach <number>                 enter a terminal; Ctrl+\\ to leave
  x-agents text <number> [lines]           text in the terminal
  x-agents send <number> <text...>         type text, then Enter
  x-agents key <number> <key>              send one key: esc, enter, tab, ctrl-c, up, down
  x-agents close <number>                  stop and close the terminal

  x-agents agent <claude|codex|cursor> [-C <folder>] [--model <name>] [--effort <level>] <task>
                                        give a task to a new agent and print its terminal number
  x-agents agents                          every open agent, one per line: number, kind, state,
                                        subagents, task, current step (separated by tabs)
  x-agents wait <number...> [--all] [--timeout <seconds>]
                                        wait until an agent finishes or needs an answer
  x-agents bot                             bots, their items and groups; run it to see its commands
  x-agents worker                          hand a task to another agent and get its report back
  x-agents auto                            start work on a schedule, later, or when something happens
  x-agents web                             control the browser; run it to see its commands
  x-agents mcp                             the browser over MCP, for agents without a shell
  x-agents guide                           instructions for agents to read
  x-agents guide <install|remove> <codex|cursor>
                                        teach that agent this command, or take it back

  x-agents time                            measure what slows down opening a terminal
  x-agents account [add|default|remove|use]  GitHub and GitLab accounts, one per project if you like
  x-agents plugin [install|update|remove]  plugins, e.g. x-agents plugin install browser
  x-agents update                          download and install the latest release, terminals keep running
  x-agents upgrade                         switch the background process to this version, terminals keep running
  x-agents stop [--force]                  stop the daemon

Add -M <machine> right after x-agents to work on another machine over SSH, e.g. x-agents -M me@home-pc ls
")
}

type Res<T> = Result<T, String>;

/// Máy khác mà lệnh này nhắm tới, theo địa chỉ SSH.
static MACHINE: OnceLock<String> = OnceLock::new();

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: &[&str] = &args.iter().map(String::as_str).collect::<Vec<_>>();
    if let ["-M", host, rest @ ..] = args {
        let _ = MACHINE.set(host.to_string());
        args = rest;
    }
    match go(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", t!("Error: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[&str]) -> Res<()> {
    let paths = Paths::from_env().map_err(|e| e.to_string())?;
    x_agents_lang::load(&paths.home);
    if let Some(done) = daemon::by_words(&paths, args) {
        return done.map_err(|e| e.to_string());
    }
    let number = |s: &str| s.parse::<TermId>().map_err(|_| t!("\"{s}\" is not a terminal number"));
    match args {
        [] | ["help" | "-h" | "--help"] => {
            print!("{}", help());
            Ok(())
        }
        ["--version"] => {
            println!("x-agents {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["guide"] => {
            print!("{}", x_agents_core::guide::TEXT);
            Ok(())
        }
        ["guide", what @ ("install" | "remove"), kind] => {
            let kind = agents::KINDS.into_iter().find(|k| k.name() == *kind);
            let kind = kind.ok_or(t!("Usage: x-agents guide <install|remove> <codex|cursor>"))?;
            let request = Request::GuideSet { kind, on: *what == "install" };
            let Reply::Guides { guides } = connect(&paths)?.call(request)? else { return Err(odd()) };
            for g in guides.iter().filter(|g| g.kind == kind) {
                match g.state {
                    GuideState::Installed => println!("{}", t!("Written to {}", g.path.display())),
                    _ => println!("{}", t!("Removed {}", g.path.display())),
                }
            }
            Ok(())
        }
        ["hook", kind] => {
            agent::hook(&paths, kind);
            Ok(())
        }
        ["statusline", "claude"] => {
            // Như hook: lỗi gì cũng im lặng, đừng làm bẩn màn hình của Claude.
            let mut input = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
            if let Some(user) = x_agents_core::os::home() {
                let _ = x_agents_core::usage::statusline(&paths, &user, &input, &mut std::io::stdout());
            }
            Ok(())
        }
        ["web", rest @ ..] => web::run(&paths, rest),
        ["bot", rest @ ..] => bot::run(&paths, rest),
        ["worker", rest @ ..] => bot::worker(&paths, rest),
        ["auto", rest @ ..] => bot::auto(&paths, rest),
        ["mcp"] => web::mcp(&paths),
        ["agent", kind, rest @ ..] => agent::launch(&paths, kind, rest),
        ["wait", rest @ ..] => agent::wait(&paths, rest),
        ["link"] => x_agents_link::start(&paths),
        ["link-serve"] => x_agents_link::serve(&paths),
        ["connect"] => connect_stdio(&paths),
        ["upgrade"] => upgrade(&paths),
        ["update"] => update(&paths),
        ["plugin", rest @ ..] => plugin::run(&paths, rest),
        ["account", rest @ ..] => account::run(&paths, rest),
        ["ls"] => list(&*connect(&paths)?),
        ["add", path] => {
            // Daemon chạy ở thư mục khác nên phải đổi sang đường dẫn đầy đủ ở đây.
            let path = there(path)?;
            let Reply::Project { project } = connect(&paths)?.call(Request::ProjectAdd { path })? else {
                return Err(odd());
            };
            println!("{}", t!("Added {} ({})", project.id, project.path.display()));
            Ok(())
        }
        ["forget", project] => done(&paths, Request::ProjectForget { project: project.to_string() }),
        ["link", project, path] => {
            done(&paths, Request::ProjectLink { project: project.to_string(), path: there(path)? })
        }
        ["unlink", project, path] => {
            done(&paths, Request::ProjectUnlink { project: project.to_string(), path: there(path)? })
        }
        ["wt", "new", project, branch, rest @ ..] => {
            let base = match rest {
                [] => None,
                ["--from", base] => Some(base.to_string()),
                _ => {
                    return Err(t!("Usage: x-agents wt new <project> <branch> [--from <base branch>]").into());
                }
            };
            let client = connect(&paths)?;
            let project = find_project(&projects(&client)?, project)?.id.clone();
            let request = Request::WorktreeCreate { project, branch: branch.to_string(), base };
            let Reply::Worktree { worktree } = client.call(request)? else { return Err(odd()) };
            println!("{}", worktree.path.display());
            Ok(())
        }
        ["wt", "check", project, which] => {
            let client = connect(&paths)?;
            let (project, path) = find_worktree(&client, project, which)?;
            let request = Request::WorktreeCheck { project, path };
            let Reply::Removal { check } = client.call(request)? else { return Err(odd()) };
            for f in &check.changed {
                println!("{}", t!("uncommitted    {f}"));
            }
            for f in &check.local_files {
                println!("{}", t!("only here      {f}"));
            }
            if check.orphaned > 0 {
                println!("{}", t!("will be lost   {} commits on no branch", check.orphaned));
            }
            for t in &check.terminals {
                println!("{}", t!("open           terminal {t}"));
            }
            if check.locked {
                println!("{}", t!("locked"));
            }
            if check.unpushed > 0 {
                println!(
                    "{}",
                    t!("kept           {} commits not pushed, still on the branch", check.unpushed)
                );
            }
            println!(
                "{}",
                if check.is_safe() {
                    t!("Safe to delete, nothing is lost.")
                } else {
                    t!("Deleting it loses the items above.")
                }
            );
            Ok(())
        }
        ["wt", "rm", project, which, rest @ ..] => {
            let force = match rest {
                [] => false,
                ["--force"] => true,
                _ => return Err(t!("Usage: x-agents wt rm <project> <branch|path> [--force]").into()),
            };
            let client = connect(&paths)?;
            let (id, path) = find_worktree(&client, project, which)?;
            client
                .call(Request::WorktreeRemove { project: id, path: path.clone(), force })
                .map_err(|e| t!("{e}\nFor details: x-agents wt check {project} {which}"))?;
            println!("{}", t!("Deleted {}. The branch is kept.", path.display()));
            Ok(())
        }
        ["run", rest @ ..] => {
            let (dir, command) = match rest {
                ["-C", dir, command @ ..] => (PathBuf::from(dir), command),
                command => (PathBuf::from("."), command),
            };
            let cwd = there(dir)?;
            let command = (!command.is_empty()).then(|| command.join(" "));
            let request = Request::TermOpen { cwd, command, cols: 120, rows: 40 };
            let Reply::Term { term } = connect(&paths)?.call(request)? else { return Err(odd()) };
            println!("{}", term.id);
            Ok(())
        }
        ["attach", id] => attach::attach(&paths, number(id)?),
        ["text", id, rest @ ..] => {
            let lines = match rest {
                [] => 200,
                [n] => n.parse().map_err(|_| t!("\"{n}\" is not a number of lines"))?,
                _ => return Err(t!("Usage: x-agents text <number> [lines]").into()),
            };
            let Reply::Text { text } =
                connect(&paths)?.call(Request::TermText { term: number(id)?, lines })?
            else {
                return Err(odd());
            };
            println!("{text}");
            Ok(())
        }
        ["send", id, words @ ..] if !words.is_empty() => {
            let (client, term) = (connect(&paths)?, number(id)?);
            // Hỏi trước để báo lỗi nếu terminal không còn.
            client.call(Request::TermText { term, lines: 1 })?;
            client.input(term, words.join(" ").into_bytes()).map_err(|e| e.to_string())?;
            // Tách Enter ra: nhiều agent coi chữ đến cùng lúc với Enter là đoạn dán.
            std::thread::sleep(std::time::Duration::from_millis(60));
            client.input(term, b"\r".to_vec()).map_err(|e| e.to_string())?;
            // Agent cần một nhịp để bắt đầu; không chờ thì `x-agents wait` gọi ngay sau sẽ thấy lượt cũ.
            for _ in 0..30 {
                let Reply::Terms { terms } = client.call(Request::TermList)? else { return Err(odd()) };
                let agent = terms.into_iter().find(|t| t.id == term).and_then(|t| t.agent);
                if agent.is_none_or(|a| a.state == State::Running) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Ok(())
        }
        ["key", id, name] => {
            let (client, term) = (connect(&paths)?, number(id)?);
            client.call(Request::TermText { term, lines: 1 })?;
            let bytes: &[u8] = match name.to_lowercase().as_str() {
                "esc" => b"\x1b",
                "enter" => b"\r",
                "tab" => b"\t",
                "ctrl-c" => b"\x03",
                "up" => b"\x1b[A",
                "down" => b"\x1b[B",
                _ => return Err(t!("Keys you can send: esc, enter, tab, ctrl-c, up, down").into()),
            };
            client.input(term, bytes.to_vec()).map_err(|e| e.to_string())
        }
        #[cfg(unix)]
        ["time"] => timing::run(&paths),
        #[cfg(windows)]
        ["time"] => Err(t!("This command is only available on Mac and Linux").into()),
        ["agents"] => agent::table(&*connect(&paths)?),
        ["close", id] => done(&paths, Request::TermClose { term: number(id)? }),
        ["stop", rest @ ..] => {
            let force = match rest {
                [] => false,
                ["--force"] => true,
                _ => return Err(t!("Usage: x-agents stop [--force]").into()),
            };
            match Client::connect(&paths, |_| {}) {
                Ok(client) => client.call(Request::Shutdown { force }).map(drop),
                Err(_) => {
                    println!("{}", t!("The daemon is not running."));
                    Ok(())
                }
            }
        }
        _ => Err(format!("{}\n\n{}", t!("Unknown command."), help())),
    }
}

/// Nối stdin/stdout với daemon ở đây. Máy khác gọi lệnh này qua `ssh`.
fn connect_stdio(paths: &Paths) -> Res<()> {
    use std::io::{Read, Write};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let stream = x_agents_core::client::socket(paths, &exe).map_err(|e| e.to_string())?;
    let mut from = stream.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut from);
        // Bên kia đã đi: đóng để vòng đọc dưới đây cũng dừng.
        let _ = from.shutdown(std::net::Shutdown::Both);
    });
    let (mut stream, mut out) = (stream, std::io::stdout().lock());
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n @ 1..) = stream.read(&mut buf) {
        // Đẩy đi ngay từng mẩu, không đợi đầy: đây là chữ người dùng đang chờ thấy.
        if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    Ok(())
}

/// Thay phần chạy nền bằng bản này, terminal vẫn sống.
/// Dịch vụ ở máy nhà cũng gọi lệnh này, khi không có ai mở app.
fn update(paths: &Paths) -> Res<()> {
    let place =
        x_agents_update::Place::own().ok_or(t!("This is your own build, it cannot update itself."))?;
    // Hỏi trước khi thay: xong rồi thì Linux trả lời bằng chỗ cất bản cũ.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let now = place.version().unwrap_or_default();
    let Some(found) = x_agents_update::look(&paths.home, &now)? else {
        println!("{}", t!("You have the latest version ({now})."));
        return Ok(());
    };
    let shown = std::io::stdout().is_terminal();
    x_agents_update::bring(&place, &paths.home, &found, |done, whole| {
        if shown {
            print!(
                "{}",
                t!("\rDownloading version {}: {} / {} KB", found.news.version, done / 1024, whole / 1024)
            );
            let _ = std::io::stdout().flush();
        }
    })?;
    println!("{}", t!("{}Installed version {}.", if shown { "\n" } else { "" }, found.news.version));
    // Không có ai mở app để xem nó có chạy ổn không: file chạy được đã kiểm qua chữ ký rồi.
    match Client::connect(paths, |_| {}) {
        Ok(client) if client.upgrade(paths, &exe).is_ok() => {
            println!("{}", t!("The background process now runs the new version."))
        }
        _ => {}
    }
    Ok(())
}

fn upgrade(paths: &Paths) -> Res<()> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let Ok(client) = Client::connect(paths, |_| {}) else {
        println!("{}", t!("The background process is not running; it will start with the new version."));
        return Ok(());
    };
    client.upgrade(paths, &exe)?;
    println!("{}", t!("Switched to the new version."));
    Ok(())
}

fn connect(paths: &Paths) -> Res<Arc<Client>> {
    connect_with(paths, |_| {})
}

fn connect_with(paths: &Paths, on: impl FnMut(Incoming) + Send + 'static) -> Res<Arc<Client>> {
    if let Some(host) = MACHINE.get() {
        // Tên trong danh sách máy của app cũng dùng được.
        let known = Machine::load(&paths.machines()).into_iter().find(|m| m.name == *host);
        let host = known.map_or_else(|| host.clone(), |m| m.host);
        return remote::connect(paths, &Machine { id: 0, name: host.clone(), host, fast: false }, on);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Client::connect_or_start(paths, &exe, on).map_err(|e| e.to_string())
}

/// Đường dẫn đầy đủ. Của máy khác, hoặc bắt đầu bằng `~`, thì để bên đó tự hiểu.
fn there(path: impl AsRef<std::path::Path>) -> Res<PathBuf> {
    let path = path.as_ref();
    if MACHINE.get().is_some() || path.starts_with("~") {
        return Ok(path.to_owned());
    }
    std::path::absolute(path).map(|p| x_agents_core::os::slashed(&p)).map_err(|e| e.to_string())
}

fn odd() -> String {
    t!("Unexpected reply from the daemon").into()
}

fn done(paths: &Paths, request: Request) -> Res<()> {
    connect(paths)?.call(request).map(drop)
}

fn projects(client: &Client) -> Res<Vec<Project>> {
    match client.call(Request::ProjectList)? {
        Reply::Projects { projects } => Ok(projects),
        _ => Err(odd()),
    }
}

/// Theo tên, hoặc `.` là dự án chứa thư mục đang đứng, kể cả khi đứng trong một worktree của nó.
fn find_project<'a>(all: &'a [Project], project: &str) -> Res<&'a Project> {
    if project == "." {
        let here =
            std::env::current_dir().ok().and_then(|d| x_agents_core::os::real(&d).ok()).unwrap_or_default();
        let deep = |p: &&Project| {
            let inside = p.worktrees.iter().filter(|w| here.starts_with(&w.path));
            inside.map(|w| w.path.as_os_str().len()).max()
        };
        let found = all.iter().filter(|p| deep(p).is_some()).max_by_key(deep);
        return found
            .ok_or_else(|| t!("{} is not in a project. See the names with: x-agents ls", here.display()));
    }
    all.iter()
        .find(|p| p.id == project || p.name == project)
        .ok_or_else(|| t!("There is no project \"{project}\""))
}

/// Số của dự án và thư mục của worktree.
fn find_worktree(client: &Client, project: &str, which: &str) -> Res<(String, PathBuf)> {
    let all = projects(client)?;
    let project = find_project(&all, project)?;
    let path = std::path::absolute(which).ok().and_then(|p| x_agents_core::os::real(&p).ok());
    project
        .worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some(which) || Some(&w.path) == path.as_ref())
        .map(|w| (project.id.clone(), w.path.clone()))
        .ok_or_else(|| t!("Project {} has no worktree \"{which}\"", project.id))
}

fn list(client: &Client) -> Res<()> {
    let Reply::Terms { terms } = client.call(Request::TermList)? else { return Err(odd()) };
    let show = |t: &TermInfo| {
        let what = t.command.clone().unwrap_or_else(|| "shell".into());
        let state = if t.alive { "" } else { t!(" (ended)") };
        println!("      {:<4} {what}{state}", t.id);
    };
    let mut shown = Vec::new();
    let projects = projects(client)?;
    if projects.is_empty() {
        println!("{}", t!("No projects yet. Add one with: x-agents add <folder>"));
    }
    for p in &projects {
        println!("{}  {}", p.id, p.path.display());
        if let Some(problem) = &p.problem {
            println!("    ! {problem}");
        }
        let folder = [(p.path.clone(), String::from(t!("(plain folder)")))];
        let places: Vec<(PathBuf, String)> = if p.git {
            p.worktrees
                .iter()
                .map(|w| {
                    let name =
                        w.branch.clone().unwrap_or_else(|| format!("({})", &w.head[..w.head.len().min(8)]));
                    let note = if w.missing { t!("  ! the folder is gone") } else { "" };
                    (w.path.clone(), format!("{name}{note}"))
                })
                .collect()
        } else {
            folder.to_vec()
        };
        for (path, name) in places {
            println!("    {name}");
            for t in terms.iter().filter(|t| place_of(&projects, &t.cwd) == Some(&path)) {
                show(t);
                shown.push(t.id);
            }
        }
    }
    let rest: Vec<_> = terms.iter().filter(|t| !shown.contains(&t.id)).collect();
    if !rest.is_empty() {
        println!("{}", t!("Terminals elsewhere"));
        for t in rest {
            println!("    {}", t.cwd.display());
            show(t);
        }
    }
    Ok(())
}
