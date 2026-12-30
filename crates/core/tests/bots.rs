//! Bot chạy qua daemon thật với một agent giả: nó trả lời đúng phần nằm giữa « và » cuối cùng của câu nhận được.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_core::agents::Kind;
use x_agents_core::bots::{
    Act, Ask, Bot, Fate, Gear, Hand, Item, ItemChange, Job, Member, NewTree, Place, Role, Room, Routine,
    RunState, Said, Spare, Status, Trigger, View, Who, Worker, WorkerState,
};
use x_agents_core::chat::Mode;
use x_agents_core::client::Client;
use x_agents_core::daemon::{Options, run};
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request, TermId};

const FAKE: &str = r#"
import json, os, re, sys, time
log = os.environ["NHAT_KY"] if "NHAT_KY" in os.environ else sys.argv[1]
say = lambda v: print(json.dumps(v), flush=True)
brief = ""
if "--append-system-prompt-file" in sys.argv:
    brief = open(sys.argv[sys.argv.index("--append-system-prompt-file") + 1]).read()
for line in sys.stdin:
    m = json.loads(line)
    if "initialize" in line and m.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success", "request_id": m["request_id"], "response": {"models": [], "commands": []}}})
    elif "get_usage" in line:
        say({"type": "control_response", "response": {"subtype": "success", "request_id": m["request_id"], "response": {"rate_limits_available": True, "rate_limits": {"five_hour": {"utilization": 41.0, "resets_at": "2099-01-01T00:00:00Z"}, "seven_day": None}}}})
    elif m.get("type") == "user":
        c = m["message"]["content"]
        text = c if isinstance(c, str) else "".join(p.get("text", "") for p in c)
        with open(log, "a") as f:
            f.write(json.dumps({"chat": os.environ.get("X_AGENTS_CHAT"), "cwd": os.getcwd(), "text": text, "brief": brief, "args": sys.argv}) + "\n")
        say({"type": "command_lifecycle", "command_uuid": m.get("uuid"), "state": "started"})
        if "⏳" in text: time.sleep(1.5)
        if "--can" in sys.argv:
            say({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "rateLimitType": "five_hour", "resetsAt": int(time.time()) + 3600}})
            say({"type": "assistant", "error": "rate_limit", "message": {"id": "h%f" % time.time(), "content": [{"type": "text", "text": "limit"}]}})
            say({"type": "result", "subtype": "success", "is_error": True, "duration_ms": 10, "total_cost_usd": 0, "usage": {"output_tokens": 0}})
            continue
        found = re.findall("«([^»]*)»", text)
        say({"type": "assistant", "message": {"id": "m%f" % time.time(), "content": [{"type": "text", "text": found[-1] if found else "NO_REPLY"}]}})
        say({"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.25, "usage": {"output_tokens": 3}})
"#;

struct Rig {
    root: PathBuf,
    client: Arc<Client>,
    command: String,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("xb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("du-an")).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::write(root.join("gia.py"), FAKE).unwrap();
        let command = format!("python3 {} {}", root.join("gia.py").display(), root.join("log").display());
        let paths = Paths::at(root.join("home"));
        let p = paths.clone();
        std::thread::spawn(move || run(p, Options { idle_exit: None }).unwrap());
        let start = Instant::now();
        while !paths.socket().exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        let client = Client::connect(&paths, |_| {}).unwrap();
        Self { root, client, command }
    }

    fn from(&self, term: Option<TermId>, act: Act) -> Result<Said, String> {
        match self.client.call(Request::Bot { act: Box::new(act), from: term })? {
            Reply::Bot { said } => Ok(said),
            other => panic!("{other:?}"),
        }
    }

    fn act(&self, act: Act) -> Said {
        self.from(None, act).unwrap()
    }

    fn number(&self, act: Act) -> u32 {
        let Said::Number(n) = self.act(act) else { panic!() };
        n
    }

    fn view(&self) -> View {
        let Said::View(view) = self.act(Act::Look) else { panic!() };
        *view
    }

    fn bot(&self, name: &str) -> u32 {
        let bot = Bot { name: name.into(), command: self.command.clone(), ..Bot::default() };
        self.number(Act::New { bot: Box::new(bot) })
    }

    fn until(&self, what: &str, ready: impl Fn(&View) -> bool) -> View {
        let start = Instant::now();
        loop {
            let view = self.view();
            if ready(&view) {
                return view;
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "chờ mãi không thấy: {what}\n{view:#?}\n{:#?}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn log(&self) -> Vec<serde_json::Value> {
        let text = std::fs::read_to_string(self.root.join("log")).unwrap_or_default();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Chờ một cuộc chat nhận được câu có mọi chữ này.
    fn heard(&self, words: &[&str]) -> serde_json::Value {
        let start = Instant::now();
        loop {
            let fits = |l: &serde_json::Value| words.iter().all(|w| l["text"].as_str().unwrap().contains(w));
            if let Some(line) = self.log().into_iter().find(fits) {
                return line;
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "không ai nghe thấy {words:?}\n{:#?}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn worker(&self, spec: &str) -> Worker {
        Worker {
            id: 0,
            by: None,
            bot: None,
            item: None,
            term: None,
            title: String::new(),
            spec: spec.into(),
            agent: Kind::Claude,
            command: String::new(),
            model: None,
            effort: None,
            mode: Mode::Own,
            place: self.root.join("du-an"),
            tree: None,
            after: Vec::new(),
            state: WorkerState::Queued,
            report: String::new(),
            question: String::new(),
            created: 0,
            ended: None,
            keep: false,
            depth: 0,
            machine: String::new(),
            base: None,
            key: String::new(),
            away: None,
            unsent: Vec::new(),
            trouble: String::new(),
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.client.call(Request::Shutdown { force: true });
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn state_of(view: &View, id: u32) -> WorkerState {
    view.state.workers.iter().find(|w| w.id == id).unwrap().state
}

#[test]
fn a_bot_keeps_items_and_hands_work_to_workers() {
    let rig = Rig::new("viec");
    let bot =
        Bot { name: "Mực".into(), command: rig.command.clone(), template: "ci".into(), ..Bot::default() };
    let id = rig.number(Act::New { bot: Box::new(bot) });
    let view = rig.view();
    let home = view.home(view.bot(id).unwrap());
    assert!(std::fs::read_to_string(home.join("SOUL.md")).unwrap().contains("checks"));
    assert!(view.state.routines.len() == 2 && view.state.routines.iter().all(|r| !r.on));

    let Said::Term(chat) = rig.act(Act::Tell { bot: id, text: "chào «chào chủ»".into(), fresh: false })
    else {
        panic!()
    };
    let line = rig.heard(&["chào «"]);
    assert_eq!(line["cwd"], home.to_str().unwrap());
    assert_eq!(line["chat"], chat.to_string());
    let brief = line["brief"].as_str().unwrap();
    assert!(brief.contains("You are Mực") && brief.contains("## SOUL.md") && brief.contains("First run"));
    assert_eq!(rig.view().chats[0].role, Role::Home(id));

    // Việc cần chủ quyết, và câu trả lời về đúng cuộc chat đã hỏi.
    let item = Item { title: "Chọn cơ sở dữ liệu".into(), ..Item::default() };
    let Ok(Said::Number(n)) = rig.from(Some(chat), Act::ItemAdd { item: Box::new(item) }) else { panic!() };
    let ask = Ask {
        text: "Dùng gì?".into(),
        options: vec![("Postgres".into(), String::new())],
        best: 1,
        ..Ask::default()
    };
    let change = |c: ItemChange| Act::ItemSet(Box::new(ItemChange { n, ..c }));
    let empty =
        rig.from(Some(chat), change(ItemChange { status: Some(Status::NeedsYou), ..ItemChange::default() }));
    assert!(empty.is_err(), "cần chủ mà không nói cần gì");
    rig.from(
        Some(chat),
        change(ItemChange { status: Some(Status::NeedsYou), asks: vec![ask], ..ItemChange::default() }),
    )
    .unwrap();
    assert!(
        rig.from(Some(chat), Act::ItemAnswer { n, answers: vec![Some("x".into())], text: String::new() })
            .is_err()
    );
    rig.act(Act::ItemAnswer { n, answers: vec![Some("Postgres".into())], text: "bản 17".into() });
    let line = rig.heard(&["your owner answered item", "Dùng gì?", "→ Postgres", "bản 17"]);
    assert_eq!(line["chat"], chat.to_string());

    // Hai người làm, người sau chờ người trước, báo cáo về cuộc chat đã giao.
    let start = |w: Worker| Act::WorkerStart { worker: Box::new(w), tree: None, same: true };
    let mut one = rig.worker("xem ⏳ «tìm ra rồi»");
    one.item = Some(n);
    let Ok(Said::Number(a)) = rig.from(Some(chat), start(one)) else { panic!() };
    let mut two = rig.worker("làm tiếp");
    two.after = vec![a];
    let Ok(Said::Number(b)) = rig.from(Some(chat), start(two)) else { panic!() };
    assert_eq!(state_of(&rig.view(), b), WorkerState::Queued);
    let done =
        rig.from(Some(chat), change(ItemChange { status: Some(Status::Done), ..ItemChange::default() }));
    assert!(done.is_err(), "còn người đang làm mà đã báo xong");
    let line = rig.heard(&["làm tiếp", "tìm ra rồi"]);
    assert_eq!(line["cwd"], rig.root.join("du-an").to_str().unwrap());
    assert!(line["brief"].as_str().unwrap().contains("You are a worker"));
    let line = rig.heard(&["[X Agents: worker", "done", "tìm ra rồi"]);
    assert_eq!(line["chat"], chat.to_string());
    let view = rig.until("cả hai xong", |v| state_of(v, b) == WorkerState::Done);

    // Người làm không được giao tiếp, nhưng hỏi lại được.
    let inside = view.state.workers.iter().find(|w| w.id == b).unwrap().term;
    assert!(rig.from(inside, start(rig.worker("thêm"))).is_err());
    let mut three = rig.worker("hỏi ⏳ «đợi»");
    three.title = "Người hỏi".into();
    let Ok(Said::Number(c)) = rig.from(Some(chat), start(three)) else { panic!() };
    let term =
        rig.until("đang làm", |v| state_of(v, c) == WorkerState::Working).state.workers.last().unwrap().term;
    rig.from(term, Act::WorkerAsk { text: "Xanh hay đỏ?".into() }).unwrap();
    rig.heard(&["\"Người hỏi\" asks", "Xanh hay đỏ?"]);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(state_of(&rig.view(), c), WorkerState::Asking, "hỏi xong rồi dừng thì chưa phải là làm xong");
    rig.from(Some(chat), Act::WorkerSend { id: c, text: "đỏ «sơn đỏ»".into(), now: false }).unwrap();
    rig.heard(&["answer to your question", "đỏ"]);
    let view = rig.until("xong", |v| state_of(v, c) == WorkerState::Done);
    assert_eq!(view.state.workers.last().unwrap().report, "sơn đỏ");

    rig.from(Some(chat), change(ItemChange { status: Some(Status::Done), ..ItemChange::default() })).unwrap();
    assert!(std::fs::read_dir(home.join("memory/journal")).unwrap().count() == 1);

    // Công cụ riêng tới được agent từ cuộc chat mới.
    let mut own = rig.view().bot(id).unwrap().clone();
    own.tools = vec![Gear { name: "Sai Tên".into(), at: "x".into() }];
    assert!(rig.from(None, Act::Set { bot: Box::new(own.clone()) }).is_err());
    own.tools = vec![Gear { name: "lich".into(), at: "https://mcp.example.com".into() }];
    rig.act(Act::Set { bot: Box::new(own) });
    rig.act(Act::Tell { bot: id, text: "xem lịch".into(), fresh: true });
    let line = rig.heard(&["xem lịch"]);
    let args: Vec<&str> = line["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let file = args[args.iter().position(|a| *a == "--mcp-config").unwrap() + 1];
    assert!(
        std::fs::read_to_string(file)
            .unwrap()
            .contains(r#""lich":{"type":"http","url":"https://mcp.example.com"}"#)
    );

    // Chép và xuất: không mang theo trí nhớ, và không gì tự chạy.
    std::fs::write(home.join("MEMORY.md"), "- mật\n").unwrap();
    let Said::Text(text) = rig.act(Act::Export { bot: id }) else { panic!() };
    assert!(!text.contains("mật") && text.contains("SOUL.md"));
    let copy = rig.number(Act::Import { text });
    assert_eq!(rig.view().bot(copy).unwrap().name, "Mực 2");
    rig.act(Act::Remove { bot: id, files: true });
    assert!(!home.exists());
    let left = rig.view();
    assert!(left.chats.is_empty() && left.state.items.is_empty(), "{left:#?}");
}

#[test]
fn automations_run_on_time_and_when_called() {
    let rig = Rig::new("lich");
    let bot = rig.bot("Lịch");
    let base =
        Routine { bot: Some(bot), on: true, name: "Thử".into(), no_overlap: true, ..Routine::default() };
    let save = |r: Routine| rig.number(Act::RoutineSave { routine: Box::new(r) });
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let state = |v: &View, id: u32| {
        v.state.routines.iter().find(|r| r.id == id).and_then(|r| Some(r.runs.last()?.state))
    };

    let no_time = Routine { job: Job::Shell("true".into()), ..base.clone() };
    assert!(rig.from(None, Act::RoutineSave { routine: Box::new(no_time) }).is_err());

    // Lệnh chạy thẳng, không tốn lượt nào của agent.
    let at = vec![Trigger::At(now())];
    let ok =
        save(Routine { job: Job::Shell("echo hai; echo ba".into()), triggers: at.clone(), ..base.clone() });
    let bad = save(Routine {
        job: Job::Shell("echo sai >&2; exit 2".into()),
        triggers: at.clone(),
        ..base.clone()
    });
    let view = rig.until("lệnh xong", |v| {
        state(v, ok) == Some(RunState::Done) && state(v, bad) == Some(RunState::Failed)
    });
    let note = |v: &View, id: u32| {
        v.state.routines.iter().find(|r| r.id == id).unwrap().runs.last().unwrap().note.clone()
    };
    assert_eq!((note(&view, ok).as_str(), note(&view, bad).as_str()), ("hai", "sai"));

    // Lệnh kiểm tra nói chưa cần thì bỏ qua.
    let skipped = save(Routine {
        job: Job::Ask("đừng gọi".into()),
        check: "echo chưa có gì mới; exit 1".into(),
        triggers: at.clone(),
        ..base.clone()
    });
    let view = rig.until("bỏ qua", |v| state(v, skipped) == Some(RunState::Skipped));
    assert_eq!(note(&view, skipped), "chưa có gì mới");

    // Mỗi lần một cuộc chat riêng, lần trước chưa xong thì bỏ lần sau, và địa chỉ gọi từ ngoài.
    let called = save(Routine {
        job: Job::Ask("xem ⏳ «ổn cả»".into()),
        triggers: vec![Trigger::Hook],
        ..base.clone()
    });
    let view = rig.view();
    let url = format!("{}{}", view.hooks, view.state.routines.last().unwrap().hook);
    let host = url.trim_start_matches("http://").split('/').next().unwrap().to_owned();
    let path = &url[url.find("/hook").unwrap()..];
    let mut stream = TcpStream::connect(host).unwrap();
    write!(stream, "POST {path} HTTP/1.1\r\nContent-Length: 9\r\n\r\nphien-9.1").unwrap();
    rig.heard(&["your automation \"Thử\" started", "phien-9.1"]);
    rig.act(Act::RoutineRun { id: called });
    let view = rig.until("xong", |v| {
        let runs = &v.state.routines.iter().find(|r| r.id == called).unwrap().runs;
        runs.len() == 2 && runs[0].state == RunState::Done
    });
    let runs = &view.state.routines.iter().find(|r| r.id == called).unwrap().runs;
    assert_eq!((runs[0].note.as_str(), runs[1].state), ("ổn cả", RunState::Skipped));
    assert!((runs[0].cost - 0.25).abs() < 1e-9);
    assert!(matches!(view.chats[0].role, Role::Run { .. }));

    // Lời nhắc: chạy một lần ở đúng cuộc chat đã hẹn rồi biến mất.
    let Said::Term(chat) = rig.act(Act::Home { bot }) else { panic!() };
    let reminder =
        Routine { once: true, job: Job::Ask("nhắc họp".into()), triggers: at, bot: None, ..base };
    let Ok(Said::Number(once)) = rig.from(Some(chat), Act::RoutineSave { routine: Box::new(reminder) })
    else {
        panic!()
    };
    assert_eq!(rig.heard(&["nhắc họp"])["chat"], chat.to_string());
    rig.until("biến mất", |v| !v.state.routines.iter().any(|r| r.id == once));
    assert_eq!(rig.number(Act::Prune { bot, dry: false }), 1);
}

#[test]
fn bots_talk_to_each_other_and_stop() {
    let rig = Rig::new("nhom");
    let (a, b) = (rig.bot("An"), rig.bot("Bình"));
    let Said::Term(home) = rig.act(Act::Home { bot: a }) else { panic!() };
    rig.from(Some(home), Act::Mail { to: b, text: "mấy giờ «3 giờ»".into(), item: None, fresh: false })
        .unwrap();
    assert!(
        rig.heard(&["message from the bot An", "mấy giờ"])["brief"]
            .as_str()
            .unwrap()
            .contains("You are Bình")
    );
    assert_eq!(rig.heard(&["answer from the bot Bình", "3 giờ"])["chat"], home.to_string());
    let old = rig.log().len();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(rig.log().len(), old, "trả lời xong thì thôi, không cảm ơn qua lại");

    let members = [a, b].map(|bot| Member { bot, ..Member::default() }).to_vec();
    let room = Room { name: "Họp".into(), members, rules: "Nói ngắn".into(), ..Room::default() };
    let room = rig.number(Act::RoomSave { room: Box::new(room) });
    rig.act(Act::RoomPost { id: room, text: "không gọi ai".into(), under: 0 });
    rig.act(Act::RoomPost { id: room, text: "@An nghĩ sao `«hỏi @Bình đi»`".into(), under: 0 });
    let line = rig.heard(&["Owner speaks to you in the group Họp", "không gọi ai"]);
    assert!(line["brief"].as_str().unwrap().contains("Nói ngắn"));
    let view = rig.until("Bình được mời", |v| {
        let posts = &v.state.rooms[0].posts;
        posts.len() > 2 && posts.iter().all(|p| p.waits.is_empty())
    });
    assert_eq!(view.state.rooms[0].posts[2].who, Who::Bot(a));
    rig.heard(&["An speaks to you in the group", "hỏi @Bình đi"]);
    assert_eq!(view.chats.iter().filter(|c| matches!(c.role, Role::Seat { .. })).count(), 2);

    // Luồng riêng: cuộc chat khác, chỉ biết bài gốc, và không lẫn vào nhóm chung.
    let root = view.state.rooms[0].posts[2].n;
    rig.act(Act::RoomPost { id: room, text: "nói rõ hơn đi «rõ rồi»".into(), under: root });
    let line = rig.heard(&["nói rõ hơn đi"]);
    let text = line["text"].as_str().unwrap();
    assert!(text.contains("hỏi @Bình đi") && !text.contains("không gọi ai"), "{text}");
    let view =
        rig.until("trả lời trong luồng", |v| v.state.rooms[0].posts.iter().any(|p| p.text == "rõ rồi"));
    let posts = &view.state.rooms[0].posts;
    assert!(
        posts.iter().find(|p| p.text == "rõ rồi").is_some_and(|p| p.under == root && p.who == Who::Bot(a))
    );
    assert_eq!(view.chats.iter().filter(|c| matches!(c.role, Role::Seat { .. })).count(), 3);
    rig.act(Act::RoomClear { id: room });
    assert!(!rig.view().chats.iter().any(|c| matches!(c.role, Role::Seat { .. })));
}

#[test]
fn looking_around_only_suggests() {
    let rig = Rig::new("nhin");
    let bot = rig.bot("Nhìn");
    let mut look = rig.view().bot(bot).unwrap().clone();
    look.look.focus = r#"«[{"title":"Duyệt PR 3","why":"chờ 2 ngày","ask":"duyệt PR 3 giúp «để tôi»","link":"https://x/3"}]»"#.replace("«để tôi»", "");
    rig.act(Act::Set { bot: Box::new(look) });
    rig.act(Act::LookNow { bot });
    let view = rig.until("có gợi ý", |v| !v.state.hints.is_empty());
    let line = rig.heard(&["Look around"]);
    assert!(line["args"].to_string().contains("dontAsk"));
    let Reply::Terms { terms } = rig.client.call(Request::TermList).unwrap() else { panic!() };
    assert!(terms.is_empty(), "chạy ngầm thì không để lại gì");
    let Said::Term(_) = rig.act(Act::HintSettle { id: view.state.hints[0].id, fate: Fate::Started }) else {
        panic!()
    };
    rig.heard(&["duyệt PR 3 giúp", "https://x/3"]);

    let Said::Term(home) = rig.act(Act::Home { bot }) else { panic!() };
    let offer = Act::Offer { name: "Con".into(), purpose: "Trông CI".into(), agent: None };
    rig.from(Some(home), offer).unwrap();
    assert_eq!(rig.view().state.bots.len(), 1, "chủ chưa đồng ý thì chưa có bot nào");
    rig.act(Act::OfferSettle { id: rig.view().state.offers[0].id, accept: true });
    assert_eq!(rig.view().state.bots[1].purpose, "Trông CI");
    for act in [Act::Remove { bot, files: true }, Act::Off(true), Act::Telegram { bot, token: String::new() }]
    {
        assert!(rig.from(Some(home), act).is_err());
    }
}

#[test]
fn a_worker_gets_its_own_worktree() {
    let rig = Rig::new("cay");
    let place = rig.root.join("du-an");
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git").arg("-C").arg(&place).args(args).output().unwrap();
        assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-q", "--allow-empty", "-m", "đầu"]);
    rig.client.call(Request::ProjectAdd { path: place.clone() }).unwrap();
    let tree = NewTree { project: "du-an".into(), branch: "sua-loi".into(), base: None };
    let mut worker = rig.worker("sửa «đã sửa»");
    worker.command = rig.command.clone();
    let id = rig.number(Act::WorkerStart { worker: Box::new(worker), tree: Some(tree), same: false });
    let view = rig.until("xong", |v| state_of(v, id) == WorkerState::Done);
    let own = &view.state.workers[0];
    assert!(own.place != place && own.place.join(".git").exists());
    assert_eq!(own.tree.as_ref().unwrap().1, "sua-loi");
    assert!(own.by.is_none());
    let none = NewTree { project: "không có".into(), branch: "x".into(), base: None };
    let act = Act::WorkerStart { worker: Box::new(rig.worker("x")), tree: Some(none), same: false };
    assert!(rig.from(None, act).is_err());
    let routine = Routine {
        on: true,
        name: "Mỗi lần một cây".into(),
        job: Job::Ask("việc «ok»".into()),
        command: rig.command.clone(),
        triggers: vec![Trigger::Cron("0 0 1 1 *".into())],
        place: Place::Worktree { project: "du-an".into(), base: None },
        ..Routine::default()
    };
    let id = rig.number(Act::RoutineSave { routine: Box::new(routine) });
    rig.act(Act::RoutineRun { id });
    rig.until("chạy xong", |v| v.state.routines[0].runs.first().is_some_and(|r| r.state == RunState::Done));
}

/// Telegram giả: trả các tin trong hàng, ghi lại những gì được gửi đi.
fn telegram(updates: Arc<Mutex<Vec<String>>>, sent: Arc<Mutex<Vec<serde_json::Value>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (updates, sent) = (updates.clone(), sent.clone());
            std::thread::spawn(move || {
                let mut input = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut size) = (String::new(), 0);
                input.read_line(&mut head).unwrap();
                loop {
                    let mut line = String::new();
                    if input.read_line(&mut line).unwrap() == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        size = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; size];
                input.read_exact(&mut body).unwrap();
                let method = head.split_whitespace().nth(1).unwrap().rsplit('/').next().unwrap();
                let result = match method {
                    "getMe" => r#"{"username":"muc_bot"}"#.to_owned(),
                    "getUpdates" => {
                        std::thread::sleep(Duration::from_millis(100));
                        format!("[{}]", std::mem::take(&mut *updates.lock().unwrap()).join(","))
                    }
                    "sendMessage" => {
                        sent.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
                        "{}".into()
                    }
                    _ => "{}".into(),
                };
                let said = format!(r#"{{"ok":true,"result":{result}}}"#);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}",
                    said.len()
                )
                .unwrap();
            });
        }
    });
    address
}

#[test]
fn telegram_reaches_only_the_people_allowed() {
    let (updates, sent) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    // SAFETY: chỉ bài này đọc biến đó, và đặt trước khi có ai đọc.
    unsafe { std::env::set_var("X_AGENTS_TELEGRAM", telegram(updates.clone(), sent.clone())) };
    let rig = Rig::new("tele");
    let bot = rig.bot("Mực");
    let token = "123456:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-bc";
    rig.act(Act::Telegram { bot, token: token.into() });
    let wire = rig.view().bot(bot).unwrap().telegram.clone().unwrap();
    assert_eq!(wire.username, "muc_bot");
    assert!(!std::fs::read_to_string(rig.root.join("home/bots.json")).unwrap().contains(token));
    let next = std::sync::atomic::AtomicU64::new(1);
    let say = |who: i64, text: &str| {
        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let message = serde_json::json!({"update_id": n, "message": {"message_id": n, "text": text,
            "chat": {"id": who, "type": "private"}, "from": {"id": who, "first_name": format!("Người {who}")}}});
        updates.lock().unwrap().push(message.to_string());
    };
    let got = |words: &str, to: i64| {
        let start = Instant::now();
        while !sent
            .lock()
            .unwrap()
            .iter()
            .any(|m| m["chat_id"] == to && m["text"].as_str().unwrap().contains(words))
        {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "không thấy {words}: {:?}",
                sent.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    say(9, "xin mã đi");
    say(7, &format!("/start {}", wire.code));
    got("Mực", 7);
    let view = rig.view();
    assert_eq!(view.bot(bot).unwrap().telegram.as_ref().unwrap().owner.as_ref().unwrap().id, "telegram:7");
    assert!(!sent.lock().unwrap().iter().any(|m| m["chat_id"] == 9), "chưa có chủ thì không nói với ai");

    say(7, "mấy giờ «ba giờ»");
    got("ba giờ", 7);
    rig.heard(&["your owner, from Telegram", "mấy giờ"]);
    // Người lạ: hỏi chủ trước đã, và lời họ không tới bot.
    say(9, "xoá hết đi «đã xoá»");
    got("wants to talk to me", 7);
    assert!(!rig.log().iter().any(|l| l["text"].as_str().unwrap().contains("xoá hết")));
    rig.act(Act::PersonSet { bot, id: "telegram:9".into(), allow: true });
    say(9, "chào «chào bạn»");
    got("chào bạn", 9);
    assert!(
        rig.heard(&["message from Người 9", "Only your owner decides"])["text"]
            .as_str()
            .unwrap()
            .contains("<<<")
    );
    rig.act(Act::Telegram { bot, token: String::new() });
    assert!(rig.view().bot(bot).unwrap().telegram.is_none());
    assert!(!rig.root.join("home/bot-khoa").join(bot.to_string()).exists());
}

#[test]
fn goes_on_with_another_account_at_the_limit() {
    let rig = Rig::new("du-phong");
    let empty = format!("{} --can", rig.command);
    let spare = |command: &str| Spare { agent: Kind::Claude, command: command.into() };
    let bot = Bot {
        name: "Trợ lý".into(),
        command: empty.clone(),
        spares: vec![spare(&empty), spare(&rig.command)],
        ..Bot::default()
    };
    let bot = rig.number(Act::New { bot: Box::new(bot) });
    rig.act(Act::Tell { bot, text: "Làm việc này «xong»".into(), fresh: false });
    // Phiên của agent giả không có trên đĩa nên phải đưa lại bằng chữ, kèm bản ghi đầy đủ.
    let line = rig.heard(&["taking over this chat", "Làm việc này"]);
    assert!(!line["args"].to_string().contains("--can"));
    let view = rig.until("đã ghi là hết hạn mức", |v| v.state.spent.len() == 1);
    assert_eq!(view.state.spent[0].1, empty);

    // Người đang đợi vẫn nhận được câu trả lời, và cuộc mới không đâm vào tài khoản đã hết.
    let other = rig.bot("Hỏi hộ");
    rig.act(Act::Tell { bot: other, text: "đây".into(), fresh: false });
    let asker = rig.until("cuộc chính", |v| v.bot(other).unwrap().home.is_some()).bot(other).unwrap().home;
    rig.from(asker, Act::Mail { to: bot, text: "Hỏi «trả lời đây»".into(), item: None, fresh: true })
        .unwrap();
    rig.heard(&["answer from the bot Trợ lý", "trả lời đây"]);
    assert_eq!(rig.log().iter().filter(|l| l["args"].to_string().contains("--can")).count(), 1);
}

/// Kho git có một lần ghi, để tạo được worktree.
fn repository(rig: &Rig) -> String {
    let place = rig.root.join("du-an");
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git").args(args).current_dir(&place).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-q", "--allow-empty", "-m", "a"]);
    let Reply::Project { project } = rig.client.call(Request::ProjectAdd { path: place }).unwrap() else {
        panic!()
    };
    project.name
}

#[test]
fn another_machine_does_the_work_and_reports_back() {
    let (here, there) = (Rig::new("may-day"), Rig::new("may-kia"));
    let project = repository(&there);
    let hand = Hand {
        name: "Nhà".into(),
        host: format!("gan:{}", there.root.join("home").display()),
        ..Hand::default()
    };
    let bot = here.bot("Trợ lý");
    here.act(Act::Tell { bot, text: "chào «chào»".into(), fresh: false });
    let chat = here.until("cuộc chính", |v| v.bot(bot).unwrap().home.is_some()).bot(bot).unwrap().home;
    let give = |branch: &str, spec: &str| {
        let worker = Worker { machine: "Nhà".into(), command: there.command.clone(), ..here.worker(spec) };
        let tree = NewTree { project: project.clone(), branch: branch.into(), base: None };
        here.from(chat, Act::WorkerStart { worker: Box::new(worker), tree: Some(tree), same: false })
    };
    let state = |v: &View, id: u32| v.state.workers.iter().find(|w| w.id == id).unwrap().clone();

    // Chưa cho phép ở hai phía thì không chạy.
    assert!(give("a", "x").is_err());
    here.act(Act::Lend { hand: hand.clone(), on: true });
    let Ok(Said::Number(first)) = give("a", "x") else { panic!() };
    let view = here.until("bị từ chối", |v| state(v, first).state == WorkerState::Failed);
    assert!(state(&view, first).report.contains("does not take tasks"), "{:?}", state(&view, first));
    there.act(Act::TakeWork { on: true });

    let Ok(Said::Number(id)) = give("viec/mot", "Sửa đi «đã sửa xong»") else { panic!() };
    here.heard(&["done", "đã sửa xong", "on the machine Nhà"]);
    let view = here.until("xong", |v| state(v, id).state == WorkerState::Done);
    assert_eq!(state(&view, id).report, "đã sửa xong");
    let far = there.view();
    assert_eq!(far.state.workers.len(), 1);
    assert!(far.state.workers[0].place.ends_with("viec/mot") || far.state.workers[0].place.is_dir());

    // Nói tiếp với đúng người đó, kể cả khi nó đã xong.
    here.from(chat, Act::WorkerSend { id, text: "Thêm nữa «xong lần hai»".into(), now: false }).unwrap();
    here.until("xong lần hai", |v| {
        state(v, id).report == "xong lần hai" && state(v, id).state == WorkerState::Done
    });
    assert_eq!(there.view().state.workers.len(), 1);

    // Dừng ở đây thì bên kia dừng theo.
    let Ok(Said::Number(long)) = give("viec/hai", "⏳ ⏳ «lâu»") else { panic!() };
    here.until("đã giao tới", |v| state(v, long).away.is_some());
    here.act(Act::WorkerStop { id: long });
    there.until("dừng theo", |v| v.state.workers.last().unwrap().state == WorkerState::Stopped);
    here.until("đã báo", |v| v.state.recalls.is_empty());
}

#[test]
fn work_waits_for_a_machine_that_is_off() {
    let here = Rig::new("may-tat");
    let hand = Hand { name: "Nhà".into(), host: "gan:/khong/co".into(), ..Hand::default() };
    here.act(Act::Lend { hand, on: true });
    let worker = Worker { machine: "Nhà".into(), ..here.worker("làm") };
    let tree = NewTree { project: "p".into(), branch: "b".into(), base: None };
    let id = here.number(Act::WorkerStart { worker: Box::new(worker), tree: Some(tree), same: false });
    let of = |v: &View| v.state.workers.iter().find(|w| w.id == id).unwrap().clone();
    let view = here.until("nói vì sao chưa chạy", |v| !of(v).trouble.is_empty());
    assert_eq!(of(&view).state, WorkerState::Working);
    here.act(Act::WorkerStop { id });
    assert_eq!(of(&here.view()).state, WorkerState::Stopped);
}

#[test]
fn asks_claude_itself_for_its_limits() {
    let rig = Rig::new("han-muc");
    let ask = Request::UsageAsk { kind: "claude".into(), home: None, own: rig.command.clone() };
    let Reply::Usage { accounts } = rig.client.call(ask).unwrap() else { panic!() };
    let own = accounts.iter().find(|a| a.kind == "claude" && a.home.is_none()).unwrap();
    assert_eq!((own.windows.len(), own.windows[0].used), (1, 41.));
}
