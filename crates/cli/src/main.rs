//! `x-agents`: điều khiển daemon từ dòng lệnh. Agent cũng dùng được các lệnh này.

mod agent;
mod attach;
mod plugin;
#[cfg(unix)]
mod timing;
mod web;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::daemon;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Project, Reply, Request, TermId, TermInfo, place_of};
use x_agents_core::remote::{self, Machine};
use x_agents_core::status::State;

const HELP: &str = "\
x-agents: dự án, worktree và terminal sống lâu

  x-agents ls                              dự án, worktree và terminal đang chạy
  x-agents add <thư mục>                   thêm dự án
  x-agents forget <dự án>                  bỏ khỏi danh sách (không xoá file)

  x-agents wt new <dự án> <nhánh> [--from <nhánh gốc>]
  x-agents wt check <dự án> <nhánh|đường dẫn>    xem trước những gì sẽ mất
  x-agents wt rm <dự án> <nhánh|đường dẫn> [--force]

  x-agents run [-C <thư mục>] [lệnh...]    mở terminal chạy ngầm, in ra số của nó
  x-agents attach <số>                     vào terminal; Ctrl+\\ để rời ra
  x-agents text <số> [số dòng]             chữ trong terminal
  x-agents send <số> <chữ...>              gõ chữ rồi Enter
  x-agents key <số> <phím>                 gửi một phím: esc, enter, tab, ctrl-c, up, down
  x-agents close <số>                      dừng và đóng terminal

  x-agents agent <claude|codex|cursor> [-C <thư mục>] [--model <tên>] [--effort <mức>] <việc>
                                        giao việc cho agent mới, in ra số terminal của nó
  x-agents agents                          mọi agent đang mở, mỗi dòng: số, loại, trạng thái,
                                        số agent con, việc được giao, đang làm gì (cách nhau bằng tab)
  x-agents wait <số...> [--all] [--timeout <giây>]
                                        chờ agent xong hoặc cần trả lời
  x-agents web                             điều khiển trình duyệt, gõ để xem các lệnh con
  x-agents mcp                             trình duyệt qua MCP, cho agent không có dòng lệnh
  x-agents guide                           hướng dẫn để đưa cho agent đọc

  x-agents time                            đo xem mở terminal chậm ở đâu
  x-agents plugin [install|update|remove]  plugin, ví dụ: x-agents plugin install browser
  x-agents update                          tải và cài bản mới từ nơi phát hành, terminal vẫn sống
  x-agents upgrade                         thay phần chạy nền bằng bản này, terminal vẫn sống
  x-agents stop [--force]                  tắt daemon

Thêm -M <máy> ngay sau x-agents để làm trên máy khác qua SSH, ví dụ: x-agents -M toan@may-nha ls
";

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
            eprintln!("Lỗi: {e}");
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[&str]) -> Res<()> {
    let paths = Paths::from_env().map_err(|e| e.to_string())?;
    if let Some(done) = daemon::by_words(&paths, args) {
        return done.map_err(|e| e.to_string());
    }
    let number = |s: &str| s.parse::<TermId>().map_err(|_| format!("\"{s}\" không phải số terminal"));
    match args {
        [] | ["help" | "-h" | "--help"] => {
            print!("{HELP}");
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
        ["mcp"] => web::mcp(&paths),
        ["agent", kind, rest @ ..] => agent::launch(&paths, kind, rest),
        ["wait", rest @ ..] => agent::wait(&paths, rest),
        ["link"] => x_agents_link::start(&paths),
        ["link-serve"] => x_agents_link::serve(&paths),
        ["connect"] => connect_stdio(&paths),
        ["upgrade"] => upgrade(&paths),
        ["update"] => update(&paths),
        ["plugin", rest @ ..] => plugin::run(&paths, rest),
        ["ls"] => list(&*connect(&paths)?),
        ["add", path] => {
            // Daemon chạy ở thư mục khác nên phải đổi sang đường dẫn đầy đủ ở đây.
            let path = there(path)?;
            let Reply::Project { project } = connect(&paths)?.call(Request::ProjectAdd { path })? else {
                return Err(odd());
            };
            println!("Đã thêm {} ({})", project.id, project.path.display());
            Ok(())
        }
        ["forget", project] => done(&paths, Request::ProjectForget { project: project.to_string() }),
        ["wt", "new", project, branch, rest @ ..] => {
            let base = match rest {
                [] => None,
                ["--from", base] => Some(base.to_string()),
                _ => return Err("Cách dùng: x-agents wt new <dự án> <nhánh> [--from <nhánh gốc>]".into()),
            };
            let request =
                Request::WorktreeCreate { project: project.to_string(), branch: branch.to_string(), base };
            let Reply::Worktree { worktree } = connect(&paths)?.call(request)? else { return Err(odd()) };
            println!("{}", worktree.path.display());
            Ok(())
        }
        ["wt", "check", project, which] => {
            let client = connect(&paths)?;
            let path = find_worktree(&client, project, which)?;
            let request = Request::WorktreeCheck { project: project.to_string(), path };
            let Reply::Removal { check } = client.call(request)? else { return Err(odd()) };
            for f in &check.changed {
                println!("chưa commit    {f}");
            }
            for f in &check.local_files {
                println!("chỉ có ở đây   {f}");
            }
            if check.orphaned > 0 {
                println!("sẽ mất         {} commit không thuộc nhánh nào", check.orphaned);
            }
            for t in &check.terminals {
                println!("đang mở        terminal {t}");
            }
            if check.locked {
                println!("đang khoá");
            }
            if check.unpushed > 0 {
                println!("vẫn giữ        {} commit chưa đẩy, còn trong nhánh", check.unpushed);
            }
            println!(
                "{}",
                if check.is_safe() {
                    "Xoá được, không mất gì."
                } else {
                    "Xoá là mất những mục trên."
                }
            );
            Ok(())
        }
        ["wt", "rm", project, which, rest @ ..] => {
            let force = match rest {
                [] => false,
                ["--force"] => true,
                _ => return Err("Cách dùng: x-agents wt rm <dự án> <nhánh|đường dẫn> [--force]".into()),
            };
            let client = connect(&paths)?;
            let path = find_worktree(&client, project, which)?;
            client
                .call(Request::WorktreeRemove { project: project.to_string(), path: path.clone(), force })
                .map_err(|e| format!("{e}\nXem chi tiết: x-agents wt check {project} {which}"))?;
            println!("Đã xoá {}. Nhánh vẫn còn.", path.display());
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
                [n] => n.parse().map_err(|_| format!("\"{n}\" không phải số dòng"))?,
                _ => return Err("Cách dùng: x-agents text <số> [số dòng]".into()),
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
                _ => return Err("Phím gửi được: esc, enter, tab, ctrl-c, up, down".into()),
            };
            client.input(term, bytes.to_vec()).map_err(|e| e.to_string())
        }
        #[cfg(unix)]
        ["time"] => timing::run(&paths),
        #[cfg(windows)]
        ["time"] => Err("Lệnh này mới có cho Mac và Linux".into()),
        ["agents"] => agent::table(&*connect(&paths)?),
        ["close", id] => done(&paths, Request::TermClose { term: number(id)? }),
        ["stop", rest @ ..] => {
            let force = match rest {
                [] => false,
                ["--force"] => true,
                _ => return Err("Cách dùng: x-agents stop [--force]".into()),
            };
            match Client::connect(&paths, |_| {}) {
                Ok(client) => client.call(Request::Shutdown { force }).map(drop),
                Err(_) => {
                    println!("Daemon không chạy.");
                    Ok(())
                }
            }
        }
        _ => Err(format!("Không hiểu lệnh này.\n\n{HELP}")),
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
    let place = x_agents_update::Place::own().ok_or("Đây là bản tự build, không tự cập nhật được.")?;
    // Hỏi trước khi thay: xong rồi thì Linux trả lời bằng chỗ cất bản cũ.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let now = place.version().unwrap_or_default();
    let Some(found) = x_agents_update::look(&paths.home, &now)? else {
        println!("Đang dùng bản mới nhất ({now}).");
        return Ok(());
    };
    let shown = std::io::stdout().is_terminal();
    x_agents_update::bring(&place, &paths.home, &found, |done, whole| {
        if shown {
            print!("\rĐang tải bản {}: {} / {} KB", found.news.version, done / 1024, whole / 1024);
            let _ = std::io::stdout().flush();
        }
    })?;
    println!("{}Đã cài bản {}.", if shown { "\n" } else { "" }, found.news.version);
    // Không có ai mở app để xem nó có chạy ổn không: file chạy được đã kiểm qua chữ ký rồi.
    match Client::connect(paths, |_| {}) {
        Ok(client) if client.upgrade(paths, &exe).is_ok() => println!("Phần chạy nền đã đổi sang bản mới."),
        _ => {}
    }
    Ok(())
}

fn upgrade(paths: &Paths) -> Res<()> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let Ok(client) = Client::connect(paths, |_| {}) else {
        println!("Phần chạy nền chưa chạy, lần mở tới sẽ là bản mới.");
        return Ok(());
    };
    client.upgrade(paths, &exe)?;
    println!("Đã sang bản mới.");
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
    "Daemon trả lời lạ".into()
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

fn find_worktree(client: &Client, project: &str, which: &str) -> Res<PathBuf> {
    let all = projects(client)?;
    let project = all
        .iter()
        .find(|p| p.id == project || p.name == project)
        .ok_or_else(|| format!("Không có dự án \"{project}\""))?;
    let path = std::path::absolute(which).ok().and_then(|p| x_agents_core::os::real(&p).ok());
    project
        .worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some(which) || Some(&w.path) == path.as_ref())
        .map(|w| w.path.clone())
        .ok_or_else(|| format!("Dự án {} không có worktree \"{which}\"", project.id))
}

fn list(client: &Client) -> Res<()> {
    let Reply::Terms { terms } = client.call(Request::TermList)? else { return Err(odd()) };
    let show = |t: &TermInfo| {
        let what = t.command.clone().unwrap_or_else(|| "shell".into());
        let state = if t.alive { "" } else { " (đã kết thúc)" };
        println!("      {:<4} {what}{state}", t.id);
    };
    let mut shown = Vec::new();
    let projects = projects(client)?;
    if projects.is_empty() {
        println!("Chưa có dự án nào. Thêm bằng: x-agents add <thư mục>");
    }
    for p in &projects {
        println!("{}  {}", p.id, p.path.display());
        if let Some(problem) = &p.problem {
            println!("    ! {problem}");
        }
        let folder = [(p.path.clone(), String::from("(thư mục thường)"))];
        let places: Vec<(PathBuf, String)> = if p.git {
            p.worktrees
                .iter()
                .map(|w| {
                    let name =
                        w.branch.clone().unwrap_or_else(|| format!("({})", &w.head[..w.head.len().min(8)]));
                    let note = if w.missing { "  ! thư mục đã mất" } else { "" };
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
        println!("Terminal ở nơi khác");
        for t in rest {
            println!("    {}", t.cwd.display());
            show(t);
        }
    }
    Ok(())
}
