//! Chạy daemon thật với shell thật.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::daemon::{Options, run};
use x_agents_core::os::Stream;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Event, Reply, Request, TermInfo};
use x_agents_core::scope::Scope;
use x_agents_core::screen::{Screen, Size};

struct Rig {
    paths: Paths,
    root: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("xg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let paths = Paths::at(root.join("home"));
        let p = paths.clone();
        std::thread::spawn(move || run(p, Options { idle_exit: None }).unwrap());
        until(|| Stream::connect(paths.socket()).is_ok());
        Self { paths, root }
    }

    fn client(&self) -> (Arc<Client>, Receiver<Incoming>) {
        let (tx, rx) = channel();
        (Client::connect(&self.paths, move |m| drop(tx.send(m))).unwrap(), rx)
    }

    fn open(&self, c: &Client, command: &str) -> TermInfo {
        let request =
            Request::TermOpen { cwd: self.root.clone(), command: Some(command.into()), cols: 80, rows: 24 };
        match c.call(request).unwrap() {
            Reply::Term { term } => term,
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Ok(c) = Client::connect(&self.paths, |_| {}) {
            let _ = c.call(Request::Shutdown { force: true });
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[track_caller]
fn until(mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(20), "chờ quá lâu");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn text(c: &Client, term: u64) -> String {
    match c.call(Request::TermText { term, lines: 5000 }).unwrap() {
        Reply::Text { text } => text,
        other => panic!("{other:?}"),
    }
}

/// Dựng màn hình như app làm, từ đúng những gì daemon gửi.
fn mirror(c: &Client, rx: Receiver<Incoming>, term: u64) -> Arc<Mutex<Screen>> {
    let screen = Arc::new(Mutex::new(Screen::new(Size::new(80, 24), 3000)));
    let out = screen.clone();
    std::thread::spawn(move || {
        for m in rx {
            let mut s = out.lock().unwrap();
            match m {
                Incoming::Data(t, bytes) if t == term => drop(s.feed(&bytes)),
                Incoming::Event(Event::TermReset { term: t, cols, rows }) if t == term => {
                    *s = Screen::new(Size::new(cols, rows), 3000);
                }
                Incoming::Event(Event::TermChanged { term: i }) if i.id == term => {
                    s.resize(Size::new(i.cols, i.rows));
                }
                _ => {}
            }
        }
    });
    c.call(Request::TermAttach { term }).unwrap();
    screen
}

#[test]
fn terminal_outlives_the_app_and_comes_back_the_same() {
    let rig = Rig::new("song");
    let (c, _rx) = rig.client();
    let t = rig.open(&c, "echo tiếng Việt; read x; echo nhận:$x; sleep 100").id;
    until(|| text(&c, t).contains("tiếng Việt"));
    drop(c);

    // App khác mở lại: thấy chữ cũ, gõ được tiếp.
    let (c, rx) = rig.client();
    let screen = mirror(&c, rx, t);
    until(|| screen.lock().unwrap().text(100).contains("tiếng Việt"));
    c.input(t, "xin chào\n".into()).unwrap();
    until(|| screen.lock().unwrap().text(100).contains("nhận:xin chào"));

    let (c2, rx2) = rig.client();
    let second = mirror(&c2, rx2, t);
    c2.call(Request::TermResize { term: t, cols: 40, rows: 10, cell: None, claim: true }).unwrap();
    until(|| screen.lock().unwrap().size() == Size::new(40, 10));
    until(|| second.lock().unwrap().text(100) == screen.lock().unwrap().text(100));
}

#[test]
fn one_window_at_a_time_decides_the_size() {
    let rig = Rig::new("giu-co");
    let (mac, mac_rx) = rig.client();
    let t = rig.open(&mac, "sleep 100").id;
    let _shown = mirror(&mac, mac_rx, t);
    let (win, win_rx) = rig.client();
    let screen = mirror(&win, win_rx, t);
    let ask = |c: &Client, cols, claim| {
        c.call(Request::TermResize { term: t, cols, rows: 20, cell: None, claim }).unwrap();
    };
    let is = |cols| until(|| screen.lock().unwrap().size() == Size::new(cols, 20));
    ask(&mac, 150, true);
    is(150);
    // Chỉ mở ra xem thì không giành; bấm "vừa khung này" hoặc gõ thì giành.
    ask(&win, 90, false);
    is(150);
    ask(&win, 90, true);
    is(90);
    ask(&mac, 151, false);
    is(90);
    ask(&mac, 151, true);
    is(151);
    // Máy đang giữ rời đi: về lại vừa khung của máy còn lại.
    drop(mac);
    is(90);
    let (cli, cli_rx) = rig.client();
    let _third = mirror(&cli, cli_rx, t);
    ask(&cli, 60, true);
    is(60);
    cli.call(Request::TermDetach { term: t }).unwrap();
    is(90);
}

#[test]
fn slow_reader_skips_ahead_and_ends_on_the_true_screen() {
    let rig = Rig::new("cham");
    // Hàng chờ nhỏ: app không đọc thì kết nối nghẽn thật.
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let c = Client::connect(&rig.paths, move |m| drop(tx.send(m))).unwrap();
    let t = rig.open(&c, "sleep 0.5; seq 1 3000000; echo XONG; sleep 100").id;
    c.call(Request::TermAttach { term: t }).unwrap();
    // Không đọc gì trong lúc chữ đổ ra ào ạt. Lệnh khác vẫn phải trả lời nhanh.
    let (fast, _rx2) = rig.client();
    until(|| text(&fast, t).contains("XONG"));
    let bytes: usize;
    let mut screen = Screen::new(Size::new(80, 24), 3000);
    {
        let mut total = 0;
        let start = Instant::now();
        while !screen.text(3).contains("XONG") {
            assert!(start.elapsed() < Duration::from_secs(60));
            match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                Incoming::Data(_, b) => {
                    total += b.len();
                    screen.feed(&b);
                }
                Incoming::Event(Event::TermReset { cols, rows, .. }) => {
                    screen = Screen::new(Size::new(cols, rows), 3000);
                }
                _ => {}
            }
        }
        bytes = total;
    }
    assert_eq!(screen.text(5000), text(&fast, t));
    assert!(bytes < 12_000_000, "phải bỏ phần cũ, nhưng đã nhận {bytes} byte");
}

#[test]
fn main_screen_returns_after_leaving_a_fullscreen_program() {
    let rig = Rig::new("alt");
    let (c, rx) = rig.client();
    let t = rig
        .open(
            &c,
            r"echo TRUOC; printf '\033[?1049hTOANMAN'; read x; printf '\033[?1049l'; echo SAU; sleep 100",
        )
        .id;
    until(|| text(&c, t).contains("TOANMAN"));
    // Vào xem giữa lúc chương trình đang chiếm toàn màn hình.
    let screen = mirror(&c, rx, t);
    until(|| screen.lock().unwrap().text(100).contains("TOANMAN"));
    c.input(t, b"\n".to_vec()).unwrap();
    until(|| {
        let s = screen.lock().unwrap().text(100);
        s.contains("TRUOC") && s.contains("SAU") && !s.contains("TOANMAN")
    });
}

#[test]
fn closing_kills_what_runs_inside() {
    let rig = Rig::new("dong");
    let (c, rx) = rig.client();
    let t = rig.open(&c, "sleep 98765 & echo pid=$!; wait").id;
    let mut pid = 0;
    until(|| {
        pid =
            text(&c, t).lines().find_map(|l| l.trim().strip_prefix("pid=")?.parse::<i32>().ok()).unwrap_or(0);
        pid != 0
    });
    let alive = |pid| unsafe { libc::kill(pid, 0) } == 0;
    assert!(alive(pid));
    c.call(Request::TermClose { term: t }).unwrap();
    until(|| !alive(pid));
    until(|| matches!(rx.recv().unwrap(), Incoming::Event(Event::TermClosed { term }) if term == t));
    assert!(c.call(Request::TermText { term: t, lines: 1 }).is_err());
}

#[test]
fn shell_can_be_chosen_and_bad_ones_are_refused() {
    let rig = Rig::new("shell");
    let (c, _rx) = rig.client();
    let set = |shell: &str| c.call(Request::ShellSet { shell: shell.into() });
    assert!(set("khong-co-shell-nay").is_err());
    set("bash").unwrap();
    let Reply::Settings { shell, system_shell, awake } = c.call(Request::SettingsGet).unwrap() else {
        panic!()
    };
    assert!(awake);
    assert_eq!(shell, "bash");
    assert!(system_shell.starts_with('/'));
    let Reply::Term { term } =
        c.call(Request::TermOpen { cwd: std::env::temp_dir(), command: None, cols: 80, rows: 24 }).unwrap()
    else {
        panic!()
    };
    c.input(term.id, b"echo dang-dung-$BASH_VERSINFO\r".to_vec()).unwrap();
    until(|| {
        let text = c.call(Request::TermText { term: term.id, lines: 10 }).unwrap();
        matches!(text, Reply::Text { text } if text.lines().any(|l| l.starts_with("dang-dung-") && l.len() > 10))
    });
}

#[test]
fn a_prepared_shell_is_handed_over_ready() {
    let rig = Rig::new("san");
    let (c, _rx) = rig.client();
    let here = std::env::temp_dir().canonicalize().unwrap();
    let prepare = || c.call(Request::TermPrepare { cwd: here.clone(), cols: 80, rows: 24 }).unwrap();
    let open = |command: Option<&str>| {
        let command = command.map(str::to_owned);
        match c.call(Request::TermOpen { cwd: here.clone(), command, cols: 90, rows: 20 }).unwrap() {
            Reply::Term { term } => term,
            other => panic!("{other:?}"),
        }
    };
    let text = |term| match c.call(Request::TermText { term, lines: 20 }).unwrap() {
        Reply::Text { text } => text,
        other => panic!("{other:?}"),
    };
    c.call(Request::ShellSet { shell: "bash".into() }).unwrap();
    prepare();
    std::thread::sleep(Duration::from_millis(1500));
    // Chưa ai mở thì không ai thấy nó.
    let Reply::Terms { terms } = c.call(Request::TermList).unwrap() else { panic!() };
    assert!(terms.is_empty());
    let first = open(None);
    assert_eq!((first.cols, first.rows), (90, 20));
    assert!(!text(first.id).trim().is_empty(), "dấu nhắc phải có sẵn");
    // Lệnh cũng chạy trong shell có sẵn, và lần sau lại là một shell khác.
    prepare();
    std::thread::sleep(Duration::from_millis(1500));
    let second = open(Some("echo ket-qua-$((40+2))"));
    assert_ne!(first.id, second.id);
    assert_eq!(second.command.as_deref(), Some("echo ket-qua-$((40+2))"));
    until(|| text(second.id).lines().any(|l| l == "ket-qua-42"));
    // Chỉ còn shell dự phòng thì vẫn tắt daemon được bình thường.
    prepare();
    c.call(Request::TermClose { term: first.id }).unwrap();
    c.call(Request::TermClose { term: second.id }).unwrap();
    c.call(Request::Shutdown { force: false }).unwrap();
}

#[test]
fn coming_back_to_a_place_still_finds_its_shell_ready() {
    let rig = Rig::new("san-hai");
    let (c, _rx) = rig.client();
    let root = std::env::temp_dir().canonicalize().unwrap();
    let places = ["mot", "hai"].map(|n| root.join(format!("x-agents-san-{n}-{}", std::process::id())));
    c.call(Request::ShellSet { shell: "bash".into() }).unwrap();
    for cwd in &places {
        std::fs::create_dir_all(cwd).unwrap();
        c.call(Request::TermPrepare { cwd: cwd.clone(), cols: 80, rows: 24 }).unwrap();
    }
    std::thread::sleep(Duration::from_millis(1500));
    let ready = |cwd: &std::path::PathBuf| {
        let open = Request::TermOpen { cwd: cwd.clone(), command: None, cols: 80, rows: 24 };
        let Reply::Term { term } = c.call(open).unwrap() else { panic!() };
        let Reply::Text { text } = c.call(Request::TermText { term: term.id, lines: 5 }).unwrap() else {
            panic!()
        };
        !text.trim().is_empty()
    };
    assert!(ready(&places[1]) && ready(&places[0]));
    // Lấy cái chờ sẵn đi thì cái kế tiếp tự được chuẩn bị, không cần app xin.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(ready(&places[0]));
    for cwd in places {
        let _ = std::fs::remove_dir_all(cwd);
    }
}

#[test]
fn knows_whether_a_terminal_is_busy() {
    let rig = Rig::new("ban");
    let (c, _rx) = rig.client();
    let t = rig.open(&c, "sleep 97").id;
    let busy = || match c.call(Request::TermBusy { term: t }).unwrap() {
        Reply::Busy { program } => program,
        other => panic!("{other:?}"),
    };
    until(|| busy().as_deref() == Some("sleep"));
    c.input(t, vec![3]).unwrap();
    // Dừng lệnh thì về shell chờ gõ tiếp.
    until(|| busy().is_none());
}

#[test]
fn worktree_flow_refuses_to_lose_work() {
    let rig = Rig::new("wt");
    let (c, _rx) = rig.client();
    let repo = rig.root.join("app");
    let sh = |cmd: &str| {
        let ok =
            std::process::Command::new("sh").arg("-ec").arg(cmd).current_dir(&rig.root).status().unwrap();
        assert!(ok.success());
    };
    sh(
        "git init -q -b main app; cd app; echo a > a; git add .; git -c user.name=t -c user.email=t@t commit -qm a",
    );
    let Reply::Project { project } = c.call(Request::ProjectAdd { path: repo.clone() }).unwrap() else {
        panic!()
    };
    let make = Request::WorktreeCreate { project: project.id.clone(), branch: "việc-1".into(), base: None };
    let Reply::Worktree { worktree } = c.call(make).unwrap() else { panic!() };
    let path = worktree.path;
    let open = Request::TermOpen { cwd: path.clone(), command: Some("sleep 100".into()), cols: 80, rows: 24 };
    c.call(open).unwrap();

    let remove = |force| Request::WorktreeRemove { project: project.id.clone(), path: path.clone(), force };
    // Terminal đang mở: từ chối. Thêm lần nữa vẫn từ chối vì file mới.
    assert!(c.call(remove(false)).is_err());
    std::fs::write(path.join("mới"), "x").unwrap();
    let Reply::Removal { check } =
        c.call(Request::WorktreeCheck { project: project.id.clone(), path: path.clone() }).unwrap()
    else {
        panic!()
    };
    assert_eq!((check.changed.len(), check.terminals.len()), (1, 1));
    assert!(path.exists());
    c.call(remove(true)).unwrap();
    assert!(!path.exists());
    let Reply::Terms { terms } = c.call(Request::TermList).unwrap() else { panic!() };
    assert!(terms.is_empty());

    // Bỏ dự án không đụng tới file.
    // Thư mục ngoài dự án: thấy trong danh sách, tìm được file, và worktree nào của dự án cũng có.
    let outside = x_agents_core::os::real(&repo).unwrap().with_file_name("tai lieu");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("quy-uoc.md"), "mau xanh").unwrap();
    let link = |path: &std::path::Path| {
        c.call(Request::ProjectLink { project: project.id.clone(), path: path.into() })
    };
    assert!(link(&repo.join("khong-co")).is_err());
    assert!(link(&repo).is_err());
    link(&outside).unwrap();
    link(&outside).unwrap();
    let Reply::Projects { projects } = c.call(Request::ProjectList).unwrap() else { panic!() };
    assert_eq!(projects[0].folders, std::slice::from_ref(&outside));
    let find = || {
        let request = Request::FileFind { place: project.path.clone(), query: "quy uoc".into() };
        let Reply::Files { files } = c.call(request).unwrap() else { panic!() };
        files
    };
    assert_eq!(find(), [outside.join("quy-uoc.md")]);
    c.call(Request::ProjectUnlink { project: project.id.clone(), path: outside.clone() }).unwrap();
    assert!(find().is_empty());
    assert!(outside.join("quy-uoc.md").is_file());

    c.call(Request::ProjectForget { project: project.id }).unwrap();
    assert!(repo.join("a").exists());
}

#[test]
fn second_daemon_and_unsafe_shutdown_are_refused() {
    let rig = Rig::new("hai");
    let err = run(rig.paths.clone(), Options::default()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
    let (c, _rx) = rig.client();
    rig.open(&c, "sleep 100");
    assert!(c.call(Request::Shutdown { force: false }).unwrap_err().contains("1 terminal"));
}

#[test]
fn agents_report_through_hooks_and_titles() {
    use x_agents_core::status::{Report, State};
    let rig = Rig::new("agent");
    let (c, _rx) = rig.client();
    let state = |id: u64| match c.call(Request::TermList).unwrap() {
        Reply::Terms { terms } => {
            let t = terms.into_iter().find(|t| t.id == id).unwrap();
            (t.agent.map(|a| (a.kind, a.state)), t.title)
        }
        other => panic!("{other:?}"),
    };
    // Terminal có đủ biến để hook tìm về, và plugin nằm đúng chỗ.
    let t = rig.open(&c, r#"echo "[$X_AGENTS_TERM $X_AGENTS_HOME $CLAUDE_CODE_PLUGIN_DIRS]"; sleep 100"#).id;
    let home = rig.paths.home.display().to_string();
    let want = format!("[{t} {home} {home}/claude-plugin]");
    until(|| text(&c, t).contains(']'));
    assert!(text(&c, t).contains(&want), "{want}\n{}", text(&c, t));
    assert!(rig.paths.home.join("claude-plugin/hooks/hooks.json").exists());
    let report = |state| Report {
        kind: "claude".into(),
        state,
        session: None,
        home: None,
        note: None,
        task: None,
        child: None,
    };
    c.call(Request::AgentReport { term: t, report: report(Some(State::Running)) }).unwrap();
    assert_eq!(state(t).0, Some(("claude".into(), State::Running)));
    c.call(Request::AgentReport { term: t, report: report(None) }).unwrap();
    assert_eq!(state(t).0, None);

    // Không có hook: nhận ra từ tiêu đề và tên chương trình, và quên đi khi nó bị dừng.
    let fake = rig.root.join("codex");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf '\\033]0;⠋ dự án\\007'; read x; printf '\\033]0;dự án\\007'; read x\n",
    )
    .unwrap();
    std::process::Command::new("chmod").arg("+x").arg(&fake).status().unwrap();
    let t = rig.open(&c, &fake.display().to_string()).id;
    until(|| state(t) == (Some(("codex".into(), State::Running)), "dự án".into()));
    c.input(t, b"\r".to_vec()).unwrap();
    until(|| state(t).0 == Some(("codex".into(), State::Done)));
    c.input(t, vec![3]).unwrap();
    until(|| state(t).0.is_none());

    // Tự gõ lệnh trong một shell thường, agent im lặng: vẫn có mặt, thoát thì mất.
    let quiet = rig.root.join("cursor-agent");
    std::fs::write(&quiet, "#!/bin/sh\nread x\n").unwrap();
    std::process::Command::new("chmod").arg("+x").arg(&quiet).status().unwrap();
    let t = rig.open(&c, "sh").id;
    c.input(t, format!("{}\r", quiet.display()).into_bytes()).unwrap();
    until(|| state(t).0 == Some(("cursor".into(), State::Ready)));
    c.input(t, b"\r".to_vec()).unwrap();
    until(|| state(t).0.is_none());
}

#[test]
fn work_thrown_away_through_the_daemon_comes_back() {
    let rig = Rig::new("bo-thay-doi");
    let (c, _rx) = rig.client();
    let place = rig.root.join("du-an");
    std::fs::create_dir(&place).unwrap();
    let git = std::process::Command::new("git").arg("-C").arg(&place).args(["init", "-q"]).status();
    assert!(git.unwrap().success());
    std::fs::write(place.join("a.txt"), "việc dở").unwrap();
    let ask = |request| {
        let (tx, rx) = channel();
        c.call_then(request, move |r| drop(tx.send(r)));
        rx.recv_timeout(Duration::from_secs(10)).expect("daemon không trả lời").unwrap()
    };
    let gone = ask(Request::Discard { place: place.clone(), paths: vec!["a.txt".into()] });
    let Reply::Kept { kept: Some(kept) } = gone else { panic!("{gone:?}") };
    assert!(!place.join("a.txt").exists());
    ask(Request::Undiscard { place: place.clone(), kept });
    assert_eq!(std::fs::read_to_string(place.join("a.txt")).unwrap(), "việc dở");
    let look = ask(Request::RemoteLook { place });
    assert!(matches!(look, Reply::Remote { remote } if remote.target.is_none() && remote.branch.is_some()));
}

/// Phần chạy nền chết rồi chạy lại: terminal còn nguyên chỗ và chữ, shell chỉ mở khi có người xem.
#[test]
fn terminals_come_back_after_the_daemon_dies() {
    let rig = Rig::new("nho");
    let (c, _rx) = rig.client();
    let sub = rig.root.join("con");
    std::fs::create_dir_all(&sub).unwrap();
    let open = Request::TermOpen { cwd: rig.root.clone(), command: None, cols: 80, rows: 24 };
    let Reply::Term { term } = c.call(open).unwrap() else { panic!() };
    let gone = rig.open(&c, "sleep 100").id;
    c.input(term.id, b"cd con; echo chu-$((40+2))-cu\n".to_vec()).unwrap();
    until(|| text(&c, term.id).contains("chu-42-cu"));
    // Đóng hẳn thì không được sống lại.
    c.call(Request::TermClose { term: gone }).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    c.call(Request::Shutdown { force: true }).unwrap();
    until(|| !rig.paths.socket().exists());
    let p = rig.paths.clone();
    std::thread::spawn(move || {
        // Bản cũ còn giữ khoá thêm một lát.
        while run(p.clone(), Options { idle_exit: None }).is_err() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    until(|| Client::connect(&rig.paths, |_| {}).is_ok());

    let (c, rx) = rig.client();
    let Reply::Terms { terms } = c.call(Request::TermList).unwrap() else { panic!() };
    assert_eq!(terms.iter().map(|t| (t.id, t.resting, t.alive)).collect::<Vec<_>>(), [(term.id, true, true)]);
    assert!(text(&c, term.id).contains("chu-42-cu"));
    let screen = mirror(&c, rx, term.id);
    // App báo cỡ thật ngay khi vừa xem, lúc shell còn chưa mở xong.
    c.call(Request::TermResize { term: term.id, cols: 61, rows: 17, cell: None, claim: true }).unwrap();
    until(|| screen.lock().unwrap().text(100).contains("Reopened after a shutdown"));
    // Phím gõ ngay lúc shell còn đang mở cũng không mất.
    c.input(term.id, b"echo dang-o-$(basename \"$PWD\")\n".to_vec()).unwrap();
    until(|| screen.lock().unwrap().text(100).contains("dang-o-con"));
    assert!(screen.lock().unwrap().text(100).contains("chu-42-cu"));
    c.input(term.id, b"stty size\n".to_vec()).unwrap();
    until(|| screen.lock().unwrap().text(100).contains("17 61"));
    let Reply::Terms { terms } = c.call(Request::TermList).unwrap() else { panic!() };
    assert!(!terms[0].resting);
    // Terminal mới không dùng lại số cũ.
    assert!(rig.open(&c, "sleep 1").id > term.id);
}

/// Mạng yếu giả: `speed` byte mỗi giây, đi một chiều mất `delay`, và chỗ chờ trên đường rộng như mạng thật.
fn slow_line(rig: &Rig, speed: f64, delay: Duration) -> (Stream, Stream) {
    use std::io::{Read, Write};
    let (ours, theirs) = Stream::pair().unwrap();
    let daemon = Stream::connect(rig.paths.socket()).unwrap();
    let pipe = |mut from: Stream, mut to: Stream, speed: f64| {
        let (tx, rx) = channel::<(Instant, Vec<u8>)>();
        std::thread::spawn(move || {
            let (mut buf, mut free) = (vec![0u8; 16 * 1024], Instant::now());
            while let Ok(n @ 1..) = from.read(&mut buf) {
                free = free.max(Instant::now()) + Duration::from_secs_f64(n as f64 / speed);
                if tx.send((free + delay, buf[..n].to_vec())).is_err() {
                    return;
                }
                // Chừng 2 MB nằm chờ trên đường, rồi mới nghẽn ngược lại.
                let full = Instant::now() + Duration::from_secs_f64(2e6 / speed);
                std::thread::sleep(free.saturating_duration_since(full));
            }
        });
        std::thread::spawn(move || {
            for (at, bytes) in rx {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                if to.write_all(&bytes).is_err() {
                    return;
                }
            }
        });
    };
    pipe(daemon.try_clone().unwrap(), theirs.try_clone().unwrap(), speed);
    pipe(theirs, daemon, speed);
    (ours.try_clone().unwrap(), ours)
}

/// Gõ vào một terminal trong lúc terminal khác đổ chữ ào ạt và một file lớn đang tải. Trả về lúc chờ chữ dội lại.
fn typing_waits(name: &str, scope: &Scope, keys: u8) -> Vec<Duration> {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("to.bin"), vec![7u8; 600_000]).unwrap();
    let (near, _keep) = rig.client();
    let flood = rig.open(&near, "while :; do head -c 3000 /dev/urandom | base64; done").id;
    let quiet = rig.open(&near, "cat").id;
    let (tx, rx) = channel();
    let (from, to) = slow_line(&rig, 250e3, Duration::from_millis(30));
    let far = Client::over(from, to, || {}, scope.clone(), move |m| drop(tx.send(m))).unwrap();
    for term in [flood, quiet] {
        far.call(Request::TermAttach { term: scope.term(term) }).unwrap();
    }
    let (done, finished) = channel();
    let path = scope.path(&rig.root.join("to.bin"));
    far.call_then(Request::FileRead { path, from: 0, unless: None, most: None, within: None }, move |r| {
        drop(done.send(r))
    });
    std::thread::sleep(Duration::from_millis(1500));
    let mut waits = Vec::new();
    for n in 0..keys {
        let key = b'a' + n;
        while rx.try_recv().is_ok() {}
        let start = Instant::now();
        far.input(scope.term(quiet), vec![key]).unwrap();
        loop {
            let got = rx.recv_timeout(Duration::from_secs(40)).expect("mất chữ");
            if matches!(got, Incoming::Data(t, ref b) if t == scope.term(quiet) && b.contains(&key)) {
                break;
            }
        }
        waits.push(start.elapsed());
        std::thread::sleep(Duration::from_millis(120));
    }
    // File vẫn tới nơi, nguyên vẹn.
    let Ok(Ok(Reply::File { data: Some(data), .. })) = finished.recv_timeout(Duration::from_secs(60)) else {
        panic!("file không tới");
    };
    assert_eq!(data.len(), 800_000);
    waits.sort();
    waits
}

#[test]
fn typing_stays_quick_on_a_slow_line() {
    let waits = typing_waits("xa", &Scope { machine: 1 }, 12);
    eprintln!("chữ dội lại trên đường 2 Mbit/s đang đầy: giữa {:?}, chậm nhất {:?}", waits[6], waits[11]);
    assert!(waits[6] < Duration::from_millis(300), "{waits:?}");
}

/// Để so: cùng đường đó, theo cách gửi cũ. Chạy tay với `--ignored --nocapture`.
#[test]
#[ignore = "chỉ để so"]
fn typing_the_old_way() {
    let waits = typing_waits("xa-cu", &Scope::default(), 4);
    eprintln!("cách cũ: giữa {:?}, chậm nhất {:?}", waits[2], waits[3]);
}

/// Ảnh chương trình in ra: chỉ gửi một lần, mà ai vào xem sau vẫn có, và đọc được file của nó từ xa.
#[test]
fn pictures_reach_every_viewer_however_late() {
    let rig = Rig::new("anh");
    let (c, rx) = rig.client();
    let dot =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let line = format!("sleep 0.4; printf '\\033_Ga=T,f=100,c=3,r=2;{dot}\\033\\\\xong\\n'; sleep 30");
    let term = rig.open(&c, &line).id;
    let pictures = |rx: &Receiver<Incoming>| loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("không thấy ảnh") {
            Incoming::Event(Event::TermPictures { term: t, pictures }) if t == term => break pictures,
            _ => {}
        }
    };
    c.call(Request::TermAttach { term }).unwrap();
    let first = pictures(&rx);
    assert_eq!((first[0].cols, first[0].rows, first[0].width), (3, 2, 1));
    until(|| text(&c, term).contains("xong"));
    let (late, rx) = rig.client();
    late.call(Request::TermAttach { term }).unwrap();
    assert_eq!(pictures(&rx), first);
    let read = Request::FileRead {
        path: first[0].file.clone(),
        from: 0,
        unless: None,
        most: Some(10),
        within: None,
    };
    let Reply::File { data, size, .. } = late.call(read).unwrap() else { panic!() };
    assert_eq!((data.as_deref(), size > 60), (Some("iVBORw0KGgoAAA=="), true));
}
