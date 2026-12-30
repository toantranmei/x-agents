//! Chat chạy qua daemon thật. Mặc định nói chuyện với agent giả viết bằng shell; đặt `X_AGENTS_THU_CLAUDE` hoặc
//! `X_AGENTS_THU_CODEX` thành lệnh gọi agent thật thì thử thêm với chúng.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_core::agents::Kind;
use x_agents_core::chat::{
    Act, Answer, Does, Fix, Item, Mirror, Mode, Part, Phase, Ran, Sent, Subject, Tone, What,
};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::daemon::{Options, run};
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Event, Reply, Request, TermId};

struct Rig {
    paths: Paths,
    root: PathBuf,
    client: Arc<Client>,
    events: Mutex<Receiver<Event>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("xc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("du-an")).unwrap();
        let root = root.canonicalize().unwrap();
        let paths = Paths::at(root.join("home"));
        let p = paths.clone();
        std::thread::spawn(move || run(p, Options { idle_exit: None }).unwrap());
        let start = Instant::now();
        while !paths.socket().exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        let (client, events) = Self::join(&paths);
        Self { paths, root, client, events: Mutex::new(events) }
    }

    fn join(paths: &Paths) -> (Arc<Client>, Receiver<Event>) {
        let (tx, rx) = channel();
        let client = Client::connect(paths, move |m| {
            if let Incoming::Event(event) = m {
                let _ = tx.send(event);
            }
        });
        (client.unwrap(), rx)
    }

    fn open(&self, kind: Kind, command: &str, session: Option<&str>) -> Seen<'_> {
        let request = Request::ChatOpen {
            cwd: self.root.join("du-an"),
            kind,
            command: command.into(),
            session: session.map(Into::into),
            title: String::new(),
            model: None,
            effort: None,
            mode: Mode::Own,
        };
        let Reply::Term { term } = self.client.call(request).unwrap() else { panic!() };
        assert_eq!(term.chat, Some(kind));
        let seen = Seen { rig: self, term: term.id, copy: Mirror::default() };
        seen.act(Act::Watch).unwrap();
        seen
    }

    /// Agent giả: mỗi câu trong `script` là một đoạn shell chạy khi nhận được dòng có chữ đó.
    fn fake(&self, script: &str) -> String {
        let file = self.root.join("agent-gia");
        std::fs::write(&file, format!("#!/bin/bash\n{script}")).unwrap();
        format!("bash {}", file.display())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.client.call(Request::Shutdown { force: true });
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Seen<'a> {
    rig: &'a Rig,
    term: TermId,
    copy: Mirror,
}

impl Seen<'_> {
    fn act(&self, act: Act) -> Result<Reply, String> {
        self.rig.client.call(Request::Chat { term: self.term, act })
    }

    fn say(&self, text: &str) {
        self.act(Act::Send { text: text.into(), images: Vec::new() }).unwrap();
    }

    /// Nhận tin tới khi `ready`.
    fn until(&mut self, what: &str, ready: impl Fn(&Mirror) -> bool) {
        let start = Instant::now();
        while !ready(&self.copy) {
            let left = Duration::from_secs(30).saturating_sub(start.elapsed());
            match self.rig.events.lock().unwrap().recv_timeout(left) {
                Ok(Event::Chat { term, changes }) if term == self.term => {
                    changes.into_iter().for_each(|c| _ = self.copy.apply(c));
                }
                Ok(_) => {}
                Err(_) => panic!("chờ mãi không thấy: {what}\n{:#?}", self.copy),
            }
        }
    }

    fn idle(&mut self) {
        self.until("hết lượt", |c| {
            c.info.phase == Phase::Idle && matches!(c.items.last(), Some(Item { part: Part::End { .. }, .. }))
        });
    }

    fn asked(&mut self) -> (u64, What) {
        fn open(c: &Mirror) -> Option<(u64, What)> {
            c.items.iter().find_map(|i| match &i.part {
                Part::Ask(a) if a.outcome.is_none() => Some((i.id, a.what.clone())),
                _ => None,
            })
        }
        self.until("câu hỏi", |c| open(c).is_some());
        open(&self.copy).unwrap()
    }

    fn answer(&self, item: u64, answer: Answer) {
        self.act(Act::Answer { item, answer }).unwrap();
    }

    fn said(&self) -> String {
        let all = self.copy.items.iter().filter_map(|i| match &i.part {
            Part::Say { text, .. } => Some(text.as_str()),
            _ => None,
        });
        all.collect::<Vec<_>>().join("\n")
    }

    fn tools(&self) -> Vec<(Does, Ran, String)> {
        let all = self.copy.items.iter().filter_map(|i| match &i.part {
            Part::Tool(t) => Some((t.kind, t.state, t.title.clone())),
            _ => None,
        });
        all.collect()
    }
}

const ECHO: &str = r#"
while read -r line; do
  key=$(sed -n 's/.*"uuid":"\([^"]*\)".*/\1/p' <<<"$line")
  case "$line" in
    *'"initialize"'*) echo '{"type":"control_response","response":{"subtype":"success","request_id":"x-agents-1","response":{"models":[{"value":"opus","displayName":"Opus"}],"commands":[]}}}';;
    *chết*) echo "hết bộ nhớ" >&2; exit 3;;
    *im*) ;;
    *'"type":"user"'*)
      echo "{\"type\":\"command_lifecycle\",\"command_uuid\":\"$key\",\"state\":\"started\"}"
      echo '{"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"nghe rồi"}]}}'
      echo '{"type":"result","subtype":"success","duration_ms":1200,"total_cost_usd":0.5,"usage":{"output_tokens":3}}';;
  esac
done
"#;

#[test]
fn talks_survives_a_crash_and_remembers() {
    let rig = Rig::new("nho");
    // In linh tinh trước khi chạy, như nhiều cấu hình shell vẫn làm.
    let command = rig.fake(&format!("printf 'chào mừng'; echo\n{ECHO}"));
    let mut chat = rig.open(Kind::Claude, &command, None);
    chat.say("xin chào");
    chat.idle();
    assert_eq!(chat.said(), "nghe rồi");
    assert_eq!(chat.copy.info.title, "xin chào");
    assert_eq!(chat.copy.menu.models.len(), 1);
    assert!((chat.copy.info.cost - 0.5).abs() < 1e-9);

    chat.say("chết đi");
    chat.until("báo tắt", |c| {
        matches!(&c.items.last().unwrap().part, Part::Note { .. }) && c.info.phase == Phase::Idle
    });
    let Part::Note { text, .. } = &chat.copy.items.last().unwrap().part else { panic!() };
    assert!(text.contains("code 3") && text.contains("hết bộ nhớ"), "{text}");
    let lost = chat.copy.items.iter().find_map(|i| match &i.part {
        Part::User { text, state: Sent::Failed(_), key, .. } if text == "chết đi" => Some(key.clone()),
        _ => None,
    });
    assert!(lost.is_some(), "câu chưa ai đọc phải báo là chưa tới");

    // Bật lại bình thường sau khi chết.
    chat.say("còn đó không");
    chat.idle();

    // Người vào sau thấy đúng như người đang xem.
    let term = chat.term;
    let (other, events) = Rig::join(&rig.paths);
    other.call(Request::Chat { term, act: Act::Watch }).unwrap();
    let mut copy = Mirror::default();
    while copy.items.len() < chat.copy.items.len() {
        if let Event::Chat { changes, .. } = events.recv_timeout(Duration::from_secs(5)).unwrap() {
            changes.into_iter().for_each(|c| _ = copy.apply(c));
        }
    }
    assert_eq!(copy.items, chat.copy.items);

    // Và đĩa cũng giữ y như vậy.
    let dir = rig.paths.home.join("chats").join(term.to_string());
    let lines = std::fs::read_to_string(dir.join("items.jsonl")).unwrap();
    let mut kept = std::collections::BTreeMap::new();
    for line in lines.lines() {
        if let Ok(item) = serde_json::from_str::<Item>(line) {
            kept.insert(item.id, item);
        }
    }
    kept.retain(|id, _| copy.items.iter().any(|i| i.id == *id));
    assert_eq!(kept.into_values().collect::<Vec<_>>(), copy.items);
    rig.client.call(Request::TermClose { term }).unwrap();
    assert!(!dir.exists());
}

#[test]
fn an_agent_that_will_not_stop_is_switched_off() {
    let rig = Rig::new("dung");
    let command = rig.fake(ECHO);
    let mut chat = rig.open(Kind::Claude, &command, None);
    chat.say("im lặng nào");
    chat.until("đang làm", |c| c.info.phase != Phase::Idle);
    chat.act(Act::Stop).unwrap();
    chat.act(Act::Stop).unwrap();
    chat.until("đã dừng", |c| c.info.phase == Phase::Idle && c.info.stopped && !c.info.live);
}

#[test]
fn your_own_commands_run_beside_the_agent() {
    let rig = Rig::new("lenh");
    let command = rig.fake(ECHO);
    let mut chat = rig.open(Kind::Claude, &command, None);
    let ended = |state: Ran| move |c: &Mirror| matches!(c.items.last(), Some(Item { part: Part::Tool(t), .. }) if t.state == state);
    chat.say("!pwd; echo lỗi-ra-đây >&2; cd /khong-co");
    chat.until("lệnh hỏng", ended(Ran::Failed));
    let Part::Tool(tool) = &chat.copy.items[0].part else { panic!() };
    assert!(
        tool.output.contains("/du-an\nlỗi-ra-đây\n") && tool.output.ends_with("[exit code 1]"),
        "{tool:?}"
    );
    assert!(!chat.copy.info.live, "lệnh của bạn không cần bật agent");
    chat.say("!echo bắt đầu; sleep 60");
    chat.until(
        "chữ chảy về",
        |c| matches!(&c.items.last().unwrap().part, Part::Tool(t) if t.output.contains("bắt đầu")),
    );
    assert_eq!(chat.copy.info.shells, 1);
    chat.act(Act::Stop).unwrap();
    chat.until("lệnh bị dừng", ended(Ran::Stopped));
    assert_eq!(chat.copy.info.shells, 0);
    chat.say("!if then");
    chat.until("sai cú pháp", ended(Ran::Failed));
    let Part::Tool(tool) = &chat.copy.items.last().unwrap().part else { panic!() };
    assert!(tool.output.lines().count() == 2, "{tool:?}");
}

#[test]
fn a_cursor_too_old_to_talk_says_so() {
    let rig = Rig::new("cu");
    let command = rig.fake("echo 'Press any key to sign in...'; exit 1");
    let mut chat = rig.open(Kind::Cursor, &command, None);
    chat.say("alo");
    chat.until("lời nhắc", |c| {
        c.items.iter().any(|i| matches!(&i.part, Part::Note { text, .. } if text.contains("update")))
    });
}

#[test]
fn a_missing_program_says_so() {
    let rig = Rig::new("thieu");
    let mut chat = rig.open(Kind::Claude, "khong-co-lenh-nay", None);
    chat.say("alo");
    chat.until("báo thiếu", |c| c.items.iter().any(|i| matches!(&i.part, Part::Note { .. })));
    let Some(Part::Note { text, fix, .. }) =
        chat.copy.items.iter().map(|i| &i.part).find(|p| matches!(p, Part::Note { .. }))
    else {
        panic!()
    };
    assert!(text.contains("was not found on this machine") && fix.is_none(), "{text}");
}

fn real(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|c| !c.is_empty())
}

#[test]
fn the_real_claude() {
    let Some(command) = real("X_AGENTS_THU_CLAUDE") else { return };
    everything(Kind::Claude, &command);
}

/// Các con số `/usage`, `/context`, `/mcp` cho xem, rồi `/clear`.
fn tells_about_itself(name: &str, command: &str) {
    let rig = Rig::new(name);
    let mut chat = rig.open(Kind::Claude, command, None);
    for subject in [Subject::Usage, Subject::Context, Subject::Mcp] {
        chat.act(Act::Look(subject)).unwrap();
    }
    chat.until("các con số", |c| {
        c.looks.spent.is_some() && c.looks.filled.is_some() && c.looks.servers.is_some()
    });
    assert!(chat.copy.looks.trouble.is_empty(), "{:?}", chat.copy.looks);
    let filled = chat.copy.looks.filled.clone().unwrap();
    assert!(filled.all >= 100_000 && filled.used > 0 && filled.folds > filled.used, "{filled:?}");
    let sum: u64 = filled.parts.iter().map(|p| p.tokens).sum();
    assert!(sum > 0 && sum <= filled.used + filled.used / 10, "{filled:?}");

    chat.say("xin chào");
    chat.until("trả lời", |c| {
        c.info.phase == Phase::Idle && matches!(c.items.last(), Some(i) if i.id > 0)
    });
    let before = chat.copy.info.session.clone();
    chat.act(Act::Rename("tên tôi đặt".into())).unwrap();
    let Reply::Terms { terms } = rig.client.call(Request::TermList).unwrap() else { panic!() };
    assert_eq!(terms[0].agent.as_ref().unwrap().task, "tên tôi đặt");
    chat.act(Act::Clear).unwrap();
    chat.until("trang trắng", |c| c.items.is_empty() && c.info.title.is_empty() && c.looks.spent.is_none());
    assert_eq!((chat.copy.info.context.0, chat.copy.info.cost), (0, 0.));
    assert!(chat.copy.info.session.is_none());
    chat.say("lần hai");
    chat.until("câu mới", |c| c.info.phase == Phase::Idle && c.items.len() > 1);
    assert_ne!(chat.copy.info.session, before);
    // Người mở lại sau cũng chỉ thấy cuộc mới.
    let (other, events) = Rig::join(&rig.paths);
    other.call(Request::Chat { term: chat.term, act: Act::Watch }).unwrap();
    let mut copy = Mirror::default();
    while copy.items.len() < chat.copy.items.len() {
        if let Event::Chat { changes, .. } = events.recv_timeout(Duration::from_secs(5)).unwrap() {
            changes.into_iter().for_each(|c| _ = copy.apply(c));
        }
    }
    assert_eq!(copy.items, chat.copy.items);
}

#[test]
fn claude_tells_about_itself() {
    let rig = Rig::new("ke-gia");
    let id = r#"id=$(sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p' <<<"$line")"#;
    let tell = |what: &str, body: &str| {
        let line = format!(
            r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"$id","response":{body}}}}}"#
        );
        format!("*'\"{what}\"'*) {id}; echo \"{}\";;\n", line.replace('"', "\\\""))
    };
    let own = [
        tell("get_usage", r#"{"session":{"total_cost_usd":1},"rate_limits":null}"#),
        tell(
            "get_context_usage",
            r#"{"totalTokens":900,"maxTokens":200000,"autoWindowAhead":160000,"categories":[{"id":"messages","name":"Messages","tokens":900,"kind":"used"}]}"#,
        ),
        tell("mcp_status", r#"{"mcpServers":[]}"#),
    ];
    let command =
        rig.fake(&ECHO.replacen("case \"$line\" in\n", &format!("case \"$line\" in\n{}", own.concat()), 1));
    tells_about_itself("ke", &command);
}

/// `X_AGENTS_THU_KE`: lệnh gọi Claude thật. Khoá giả cũng được, vì không câu hỏi nào ở đây cần tới máy chủ.
#[test]
fn the_real_claude_tells_about_itself() {
    let Some(command) = real("X_AGENTS_THU_KE") else { return };
    tells_about_itself("ke-that", &command);
}

#[test]
fn rewinding_claude() {
    let Some(command) = real("X_AGENTS_THU_CLAUDE") else { return };
    rewinding(Kind::Claude, &command);
}

#[test]
fn the_real_codex() {
    let Some(command) = real("X_AGENTS_THU_CODEX") else { return };
    everything(Kind::Codex, &command);
}

#[test]
fn rewinding_codex() {
    let Some(command) = real("X_AGENTS_THU_CODEX") else { return };
    rewinding(Kind::Codex, &command);
}

/// Quay ngược nhiều lần, có và không trả file về, rồi hỏi agent còn nhớ những câu nào.
fn rewinding(kind: Kind, command: &str) {
    let rig = Rig::new(&format!("nguoc-{}", kind.name()));
    let file = rig.root.join("du-an").join("a.txt");
    let mut chat = rig.open(kind, command, None);
    chat.act(Act::SetMode(Mode::Full)).unwrap();
    for said in ["câu một", "sửa file giúp mình", "câu ba"] {
        chat.say(said);
        chat.until(said, |c| c.info.phase != Phase::Idle);
        chat.idle();
    }
    assert!(file.exists());
    let id = |c: &Mirror, wanted: &str| {
        let found =
            c.items.iter().rev().find(|i| matches!(&i.part, Part::User { text, .. } if text == wanted));
        found.unwrap().id
    };
    let back = |chat: &mut Seen, wanted: &str, files: bool| {
        let item = id(&chat.copy, wanted);
        chat.act(Act::Rewind { item, files }).unwrap();
        chat.until("đã quay lại", |c| !c.items.iter().any(|i| i.id == item));
        assert_eq!(chat.copy.info.phase, Phase::Idle);
    };
    let ask = |chat: &mut Seen, said: &str| {
        chat.say(said);
        chat.until(said, |c| c.info.phase != Phase::Idle);
        chat.idle();
        chat.said().rsplit("NHỚ:").next().unwrap().to_owned()
    };
    back(&mut chat, "câu ba", false);
    let known = ask(&mut chat, "nhắc lại nào");
    assert!(known.contains("câu một") && known.contains("sửa file") && !known.contains("câu ba"), "{known}");
    // Quay tiếp từ phiên đã rẽ, lần này trả cả file.
    back(&mut chat, "sửa file giúp mình", kind == Kind::Claude);
    assert_eq!(file.exists(), kind != Kind::Claude, "{:#?}", chat.copy.items);
    if kind == Kind::Claude {
        assert!(
            matches!(&chat.copy.items.last().unwrap().part, Part::Note { text, .. } if text.ends_with(": a.txt"))
        );
    }
    // Tắt bật lại trước khi hỏi: chỗ rẽ vẫn phải nhớ.
    chat.act(Act::Release).unwrap();
    let known = ask(&mut chat, "nhắc lại lần nữa");
    assert!(known.contains("câu một") && !known.contains("sửa file"), "{known}");
    // Về tận câu đầu là bắt đầu lại từ trắng.
    back(&mut chat, "câu một", false);
    assert!(chat.copy.items.iter().all(|i| matches!(i.part, Part::Note { .. })), "{:#?}", chat.copy.items);
    // Lệnh tự chạy thì agent được nghe kể ở câu kế tiếp.
    chat.say("! echo quả-xoài; exit 3");
    chat.until("lệnh xong", |c| {
        c.items.iter().any(|i| matches!(&i.part, Part::Tool(t) if t.state == Ran::Failed))
    });
    let known = ask(&mut chat, "nhắc lại đi");
    assert!(
        known.contains("quả-xoài") && known.contains("exit code 3") && !known.contains("câu một"),
        "{known}"
    );
    let mine = asked_by_me(&chat.copy);
    assert_eq!(mine, ["nhắc lại đi"], "phần kể lại không được lẫn vào lời của bạn");
}

fn everything(kind: Kind, command: &str) {
    let rig = Rig::new(kind.name());
    let mut chat = rig.open(kind, command, None);
    chat.act(Act::Warm).unwrap();
    chat.until("danh sách model", |c| !c.menu.models.is_empty());

    // Chạy lệnh, có xin phép.
    chat.say("chạy thử giúp mình");
    loop {
        let start = Instant::now();
        chat.until("câu hỏi hoặc hết lượt", |c| {
            c.info.phase == Phase::Waiting
                || matches!(c.items.last(), Some(Item { part: Part::End { .. }, .. }))
        });
        assert!(start.elapsed() < Duration::from_secs(20));
        if chat.copy.info.phase != Phase::Waiting {
            break;
        }
        let (item, what) = chat.asked();
        let What::Allow { title, .. } = &what else { panic!("{what:?}") };
        let answer =
            if title.contains("rm -rf") { Answer::Deny("đừng xoá".into()) } else { Answer::Allow };
        chat.answer(item, answer);
        chat.until("đã trả lời", |c| {
            c.items.iter().any(|i| i.id == item && matches!(&i.part, Part::Ask(a) if a.outcome.is_some()))
        });
    }
    let tools = chat.tools();
    assert_eq!(tools.len(), 2, "{tools:?}");
    assert_eq!((tools[0].0, tools[0].1), (Does::Run, Ran::Done));
    assert!(tools[0].2.starts_with("echo chào"), "{tools:?}");
    assert_eq!(tools[1].1, Ran::Denied);
    assert!(chat.said().contains("Để mình chạy thử.") && chat.said().contains("__tests__"));
    assert!(chat.copy.info.context.0 > 30_000, "{:?}", chat.copy.info);
    let asks =
        chat.copy.items.iter().filter(|i| matches!(i.part, Part::User { state: Sent::Seen, .. })).count();
    assert!(asks >= 1);

    // Sửa file: hiện đúng phần đổi, với số dòng thật.
    chat.act(Act::SetMode(Mode::Edits)).unwrap();
    chat.say("sửa file giúp mình");
    chat.until("câu trả lời", |c| c.info.phase != Phase::Idle);
    chat.idle();
    let diffs: Vec<String> = chat
        .copy
        .items
        .iter()
        .filter_map(|i| match &i.part {
            Part::Tool(t) if t.kind == Does::Edit => Some(t.diff.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(diffs.len(), 2, "{:#?}", chat.copy.items);
    assert!(diffs[0].contains("+một") && diffs[1].contains("-hai\n+HAI RỒI"), "{diffs:?}");

    // Gửi lúc đang bận: chờ, rồi được đọc; không câu nào mất hay hiện hai lần.
    chat.act(Act::SetMode(Mode::Full)).unwrap();
    chat.say("ngủ một chút");
    chat.until("đang ngủ", |c| matches!(c.items.last(), Some(Item { part: Part::Tool(_), .. })));
    chat.say("thêm việc nữa nhé");
    chat.until("cả hai đã đọc", |c| {
        c.items.iter().filter(|i| matches!(&i.part, Part::User { state: Sent::Seen, text, .. } if text.contains("ngủ") || text.contains("thêm"))).count() == 2
    });
    chat.idle();

    // Rút lại một câu đang chờ, và bắt đọc ngay một câu khác.
    if kind == Kind::Claude {
        chat.say("ngủ lần ba");
        chat.until("đang ngủ", |c| matches!(c.items.last(), Some(Item { part: Part::Tool(_), .. })));
        let state = |c: &Mirror, wanted: &str| {
            c.items.iter().find_map(|i| match &i.part {
                Part::User { key, text, state, .. } if text == wanted => Some((key.clone(), state.clone())),
                _ => None,
            })
        };
        chat.say("câu này bỏ");
        chat.until("câu sẽ bỏ", |c| state(c, "câu này bỏ").is_some());
        chat.act(Act::Take(state(&chat.copy, "câu này bỏ").unwrap().0)).unwrap();
        chat.until("đã rút", |c| state(c, "câu này bỏ").unwrap().1 == Sent::Taken);
        chat.say("câu này gấp");
        chat.until("câu gấp", |c| state(c, "câu này gấp").is_some());
        let start = Instant::now();
        chat.act(Act::Hurry(state(&chat.copy, "câu này gấp").unwrap().0)).unwrap();
        chat.until("đã đọc câu gấp", |c| state(c, "câu này gấp").unwrap().1 == Sent::Seen);
        assert!(start.elapsed() < Duration::from_secs(4), "đọc ngay mà vẫn chờ hết giấc ngủ");
        chat.until("nghỉ", |c| c.info.phase == Phase::Idle);
    }

    // Dừng giữa chừng.
    chat.say("ngủ nữa đi");
    chat.until(
        "đang ngủ lại",
        |c| matches!(c.items.last(), Some(Item { part: Part::Tool(t), .. }) if t.state == Ran::Running),
    );
    chat.act(Act::Stop).unwrap();
    chat.until("đã dừng", |c| c.info.phase == Phase::Idle && c.info.stopped);

    // Hỏi lại người dùng. Codex chỉ hỏi được khi đang lập kế hoạch.
    chat.act(Act::SetMode(if kind == Kind::Codex { Mode::Plan } else { Mode::Ask })).unwrap();
    chat.say("cần thì hỏi mình");
    let (item, what) = chat.asked();
    let What::Questions(all) = what else { panic!("{what:?}") };
    assert_eq!((all.len(), all[0].options[1].0.as_str()), (2, "Postgres"));
    let picked = [(all[0].id.clone(), vec!["Postgres".into()]), (all[1].id.clone(), vec!["Nhật ký".into()])];
    chat.answer(item, Answer::Choices(picked.into()));
    chat.idle();
    let result = chat.copy.items.iter().rev().find_map(|i| match &i.part {
        Part::Tool(t) if t.name == "AskUserQuestion" => Some(t.output.clone()),
        _ => None,
    });
    assert!(kind == Kind::Codex || result.as_ref().is_some_and(|r| r.contains("Postgres")), "{result:?}");
    if kind == Kind::Claude {
        chat.act(Act::SetMode(Mode::Plan)).unwrap();
        chat.say("lên kế hoạch đi");
        let (item, what) = chat.asked();
        assert!(matches!(&what, What::Plan(p) if p.contains("Chạy thử")), "{what:?}");
        chat.answer(item, Answer::Go(Mode::Edits));
        chat.idle();
        assert_eq!(chat.copy.info.mode, Mode::Edits);
        assert!(
            !chat.copy.items.iter().any(|i| matches!(&i.part, Part::Note { tone: Tone::Warn, .. })),
            "{:#?}",
            chat.copy.items
        );
    }

    // Mở lại phiên này ở cuộc chat khác, như phiên do terminal để lại.
    let session = chat.copy.info.session.clone().unwrap();
    let before = asked_by_me(&chat.copy);
    let term = chat.term;
    chat.act(Act::Release).unwrap();
    rig.client.call(Request::TermClose { term }).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let mut again = rig.open(kind, command, Some(&session));
    again.until("đọc lại phiên", |c| !c.items.is_empty());
    assert_eq!(asked_by_me(&again.copy), before);
    again.say("xong chưa");
    again.until("đang trả lời", |c| c.info.phase != Phase::Idle);
    again.idle();
    assert!(!again.copy.info.failed, "{:#?}", again.copy.items);
}

/// Cursor: lệnh gọi trong `X_AGENTS_THU_CURSOR` trỏ tới bản giả dựng trên thư viện ACP chính thức.
#[test]
fn cursor_from_start_to_end() {
    let Some(command) = real("X_AGENTS_THU_CURSOR") else { return };
    let rig = Rig::new("cursor");
    let mut chat = rig.open(Kind::Cursor, &command, None);
    chat.act(Act::SetModel(Some("gpt-6.2".into()))).unwrap();
    chat.act(Act::SetEffort(Some("extra-high".into()))).unwrap();
    chat.say("chạy thử đi");
    let (item, what) = chat.asked();
    assert!(matches!(&what, What::Allow { title, kind: Does::Run, .. } if title == "ls /usr"), "{what:?}");
    chat.answer(item, Answer::Allow);
    chat.until("câu thứ hai", |c| c.items.iter().filter(|i| matches!(i.part, Part::Ask(_))).count() == 2);
    let (item, _) = chat.asked();
    chat.answer(item, Answer::Deny("đừng xoá gì cả".into()));
    chat.until("lời dặn đã tới", |c| {
        let seen = |i: &Item| matches!(&i.part, Part::User { text, state: Sent::Seen, .. } if text == "đừng xoá gì cả");
        c.info.phase == Phase::Idle && c.items.iter().any(seen)
    });
    assert!(chat.said().contains("model gpt-6.2, mức extra-high"), "{}", chat.said());
    let tools = chat.tools();
    assert_eq!((tools[0].1, tools[1].1), (Ran::Done, Ran::Failed), "{tools:?}");
    assert_eq!(chat.copy.info.context, (42_000, 200_000));
    assert_eq!(chat.copy.info.using, "GPT-6.2");

    chat.act(Act::SetMode(Mode::Edits)).unwrap();
    chat.say("sửa file");
    chat.until("bắt đầu", |c| c.info.phase != Phase::Idle);
    chat.idle();
    let diffs = chat.copy.items.iter().filter_map(|i| match &i.part {
        Part::Tool(t) if t.kind == Does::Edit => Some((t.title.clone(), t.diff.clone())),
        _ => None,
    });
    let diffs: Vec<_> = diffs.collect();
    assert_eq!(diffs[0].0, "a.txt");
    assert!(diffs[0].1.ends_with("+một\n+hai\n+ba\n") && !diffs[0].1.contains("b/a.txt"), "{diffs:?}");
    assert!(diffs[1].1.contains("-hai\n+HAI RỒI\n"), "{diffs:?}");

    chat.say("ngủ đi");
    chat.until("đang ngủ", |c| matches!(c.items.last(), Some(Item { part: Part::Tool(_), .. })));
    chat.act(Act::Stop).unwrap();
    chat.until("đã dừng", |c| c.info.phase == Phase::Idle && c.info.stopped);

    chat.say("cần thì hỏi mình");
    let (item, _) = chat.asked();
    let picked =
        [("db".into(), vec!["Postgres".into()]), ("p".into(), vec!["Nhật ký".into(), "Sao lưu".into()])];
    chat.answer(item, Answer::Choices(picked.into()));
    chat.idle();
    assert!(chat.said().contains(r#""selectedOptionIds":["x","y"]"#), "{}", chat.said());

    chat.act(Act::SetMode(Mode::Plan)).unwrap();
    chat.say("lên kế hoạch");
    let (item, what) = chat.asked();
    assert!(matches!(&what, What::Plan(p) if p.contains("Chạy thử")), "{what:?}");
    chat.answer(item, Answer::Go(Mode::Full));
    chat.until("bắt tay làm", |c| c.info.mode == Mode::Full && c.info.phase == Phase::Idle);
    assert!(chat.said().ends_with("chế độ agent, model gpt-6.2, mức extra-high."), "{}", chat.said());

    chat.say("báo lỗi");
    chat.until("lỗi", |c| c.info.failed && c.info.phase == Phase::Idle);

    // Tắt rồi nói tiếp vẫn là phiên cũ, và không câu nào hiện hai lần.
    let before = asked_by_me(&chat.copy).len();
    chat.act(Act::Release).unwrap();
    chat.say("còn đó không");
    chat.until("bật lại", |c| c.info.phase != Phase::Idle);
    chat.idle();
    assert_eq!(asked_by_me(&chat.copy).len(), before + 1);
    let session = chat.copy.info.session.clone().unwrap();
    let mine = asked_by_me(&chat.copy);
    let term = chat.term;
    rig.client.call(Request::TermClose { term }).unwrap();
    let mut again = rig.open(Kind::Cursor, &command, Some(&session));
    again.act(Act::Warm).unwrap();
    again.until("đọc lại", |c| c.items.len() > 5 && c.info.live);
    assert_eq!(asked_by_me(&again.copy), mine);
    assert_eq!(again.copy.info.phase, Phase::Idle);
}

#[test]
fn cursor_says_what_it_needs_from_you() {
    let Some(command) = real("X_AGENTS_THU_CURSOR") else { return };
    let rig = Rig::new("cursor-thieu");
    for (env, fix, word) in
        [("CURSOR_LOGIN", Fix::SignIn, "đăng nhập"), ("CURSOR_TIN", Fix::Open, "thư mục này")]
    {
        let mut chat = rig.open(Kind::Cursor, &format!("env {env}=0 {command}"), None);
        chat.say("alo");
        chat.until("lời nhắc", |c| c.info.phase == Phase::Idle && c.info.failed);
        let note = chat.copy.items.iter().find_map(|i| match &i.part {
            Part::Note { text, fix, .. } => Some((text.clone(), *fix)),
            _ => None,
        });
        assert!(note.as_ref().is_some_and(|n| n.0.contains(word) && n.1 == Some(fix)), "{note:?}");
    }
}

fn asked_by_me(copy: &Mirror) -> Vec<String> {
    let all = copy.items.iter().filter_map(|i| match &i.part {
        Part::User { text, state, .. } if *state != Sent::Taken => Some(text.clone()),
        _ => None,
    });
    all.collect()
}
