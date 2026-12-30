//! Điều khiển Chrome thật, chạy ẩn. Máy không có Chrome thì bỏ qua.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_core::paths::Paths;
use x_agents_core::plugin::{BROWSER, Installed, record};
use x_agents_core::web::{Action, Aim, Answer, Browser, Host, Input, WebState, Who};

#[derive(Default)]
struct Seen {
    pictures: Mutex<Vec<usize>>,
}

impl Host for Seen {
    fn changed(&self, _: WebState) {}
    fn picture(&self, watcher: u64, jpeg: Vec<u8>) {
        assert_eq!((watcher, &jpeg[..2]), (7, &[0xff, 0xd8][..]));
        self.pictures.lock().unwrap().push(jpeg.len());
    }
}

const PAGE: &str = "data:text/html;charset=utf-8,<title>Thử</title><h1>Chào</h1>\
<label>Tên <input id=t></label><select><option>Một<option>Hai</select>\
<button onclick=\"console.log('bấm',t.value);document.title=t.value;setTimeout(()=>{r.textContent='xong rồi'},300)\">Gửi</button><p id=r></p>";

#[test]
fn an_agent_can_use_a_page() {
    let home = std::env::temp_dir().join(format!("xg-web-{}", std::process::id()));
    let host = Arc::new(Seen::default());
    let browser = Browser::new(Paths::at(&home), host.clone());
    let run = |action| match browser.run(action, &Aim::default()) {
        Ok(Answer::Text(text)) => Ok(text),
        Ok(Answer::Picture(png)) => Ok(format!("{:?}", &png[1..4])),
        Err(e) => Err(e),
    };
    match run(Action::Open { url: PAGE.into(), new_tab: false, hidden: Some(true) }) {
        Err(e) if e.contains("not installed") => return eprintln!("bỏ qua: {e}"),
        other => assert!(other.unwrap().starts_with("Thử"), "mở trang"),
    }
    let page = run(Action::Snapshot).unwrap();
    assert!(page.contains("# Chào") && page.contains("[1] textbox \"Tên\""), "{page}");
    run(Action::Type { item: 1.into(), text: "trà đá".into(), enter: false }).unwrap();
    assert_eq!(run(Action::Type { item: 2.into(), text: "hai".into(), enter: false }).unwrap(), "chose Hai");
    assert!(run(Action::Click { item: 3.into() }).unwrap().starts_with("trà đá"));
    // App dựa vào đây để vẽ con trỏ của agent, đúng chỗ nó vừa bấm.
    let drive = browser.state().tabs[0].drive.clone().unwrap();
    assert!(drive.n > 0 && drive.press && drive.x > 0. && drive.x < 1. && drive.y > 0. && drive.y < 1.);
    run(Action::Wait { text: "xong rồi".into(), gone: false, seconds: 5 }).unwrap();
    assert!(run(Action::Console).unwrap().contains("bấm trà đá"));
    assert!(run(Action::Click { item: 9.into() }).unwrap_err().contains("No item 9"));
    assert_eq!(run(Action::Shot { full: false }).unwrap(), format!("{:?}", b"PNG"));
    assert_eq!(run(Action::Eval { code: "1 + 1".into(), seconds: None }).unwrap(), "2");

    // Đăng nhập bằng Google hay GitHub mở cửa sổ nhỏ: cả nó lẫn trang mở ra nó phải còn trả lời.
    run(Action::Eval {
        code: "document.title = 'gốc'; window.open('about:blank', 'x', 'width=300,height=200'); 1".into(),
        seconds: None,
    })
    .unwrap();
    let start = Instant::now();
    while run(Action::Tabs).unwrap().lines().count() < 2 {
        assert!(start.elapsed() < Duration::from_secs(10), "không có cửa sổ mới");
        std::thread::sleep(Duration::from_millis(20));
    }
    let title = || {
        run(Action::Eval {
            code: "!!opener + ' ' + document.title + document.hasFocus()".into(),
            seconds: None,
        })
        .unwrap()
    };
    assert_eq!(title(), "true true");
    run(Action::Tab { index: 1 }).unwrap();
    assert_eq!(title(), "false gốctrue");
    run(Action::Tab { index: 2 }).unwrap();
    run(Action::CloseTab).unwrap();
    run(Action::Eval { code: "document.title = t.value".into(), seconds: None }).unwrap();

    // Khung xem: có hình, và phím gõ vào khung tới được trang.
    browser.watch(7, 800, 600, 2., None);
    let start = Instant::now();
    while host.pictures.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(10), "không có hình");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Trang đổi cỡ theo khung, nhưng Chrome cần một nhịp để xếp lại.
    let size = || run(Action::Eval { code: "innerWidth + 'x' + innerHeight".into(), seconds: None }).unwrap();
    while size() != "400x300" {
        assert!(start.elapsed() < Duration::from_secs(10), "{}", size());
        std::thread::sleep(Duration::from_millis(20));
    }
    run(Action::Eval { code: "t.value = ''; t.focus()".into(), seconds: None }).unwrap();
    browser.input(Input::Text { text: "ố".into() }, None);
    for down in [true, false] {
        browser.input(Input::Key { down, key: "k".into(), modifiers: 0 }, None);
    }
    // Phím đi đường riêng, không chờ trang nhận.
    let typed = || run(Action::Eval { code: "t.value".into(), seconds: None }).unwrap();
    while typed() != "ốk" {
        assert!(start.elapsed() < Duration::from_secs(10), "{}", typed());
        std::thread::sleep(Duration::from_millis(20));
    }

    assert_eq!(run(Action::CloseTab).unwrap(), "closed");
    assert!(run(Action::Snapshot).is_err());
    let _ = std::fs::remove_dir_all(home);
}

/// Người xem ở mạng chậm: mỗi hình 200 ms sau mới báo nhận.
struct Far {
    pictures: Mutex<Vec<(Instant, (u16, u16))>>,
    seen: std::sync::mpsc::Sender<Instant>,
}

/// Cỡ ảnh ghi trong đầu file JPEG.
fn jpeg_size(jpeg: &[u8]) -> (u16, u16) {
    let mut at = 2;
    loop {
        let (mark, len) = (jpeg[at + 1], u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if matches!(mark, 0xc0..=0xc2) {
            let side = |i: usize| u16::from_be_bytes([jpeg[at + i], jpeg[at + i + 1]]);
            return (side(7), side(5));
        }
        at += 2 + len as usize;
    }
}

impl Host for Far {
    fn changed(&self, _: WebState) {}
    fn picture(&self, _: u64, jpeg: Vec<u8>) {
        self.pictures.lock().unwrap().push((Instant::now(), jpeg_size(&jpeg)));
        let _ = self.seen.send(Instant::now());
    }
}

#[test]
fn a_slow_viewer_gets_rough_motion_then_a_sharp_last_picture() {
    let home = std::env::temp_dir().join(format!("xg-xa-{}", std::process::id()));
    let (seen, waiting) = std::sync::mpsc::channel::<Instant>();
    let host = Arc::new(Far { pictures: Mutex::default(), seen });
    let browser = Browser::new(Paths::at(&home), host.clone());
    let page = "data:text/html,<body style='font:40px serif'><p id=p>0</p><p>chữ</p>";
    match browser.run(Action::Open { url: page.into(), new_tab: false, hidden: Some(true) }, &Aim::default())
    {
        Err(e) if e.contains("not installed") => return eprintln!("bỏ qua: {e}"),
        other => drop(other.unwrap()),
    }
    let viewer = browser.clone();
    std::thread::spawn(move || {
        while let Ok(at) = waiting.recv() {
            std::thread::sleep(Duration::from_millis(200).saturating_sub(at.elapsed()));
            viewer.seen(7);
        }
    });
    browser.watch(7, 800, 600, 1., None);
    std::thread::sleep(Duration::from_millis(800));
    // Đổi liên tục hơn một giây rồi dừng hẳn.
    let code = "new Promise(done => { let n = 0; const t = setInterval(() => { p.textContent = ++n; \
                document.body.style.background = `hsl(${n * 7} 80% 60%)`; \
                if (n === 80) { clearInterval(t); done(n) } }, 16) })";
    browser.run(Action::Eval { code: code.into(), seconds: None }, &Aim::default()).unwrap();
    let end = Instant::now();
    std::thread::sleep(Duration::from_millis(1800));
    let pictures = host.pictures.lock().unwrap().clone();
    let last = pictures.last().unwrap();
    assert!(pictures.iter().any(|(_, size)| *size == (400, 300)), "lúc chuyển động phải hạ cỡ: {pictures:?}");
    assert!(last.0 > end, "phải có hình sau khi trang dừng");
    assert_eq!(last.1, (800, 600), "hình cuối phải nét");
    // Đứng yên rồi thì thôi, không gửi mãi.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(host.pictures.lock().unwrap().len(), pictures.len());
    let _ = browser.run(Action::CloseTab, &Aim::default());
    let _ = std::fs::remove_dir_all(home);
}

/// Cần Electron thật: `X_AGENTS_ELECTRON=/duong/dan/electron cargo test`. Không có thì bỏ qua.
#[test]
fn each_place_has_its_own_page() {
    let Some(exe) = std::env::var_os("X_AGENTS_ELECTRON") else { return };
    let home = std::env::temp_dir().join(format!("xg-web-plugin-{}", std::process::id()));
    let paths = Paths::at(&home);
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/trinh-duyet");
    let plugin = Installed {
        version: "0".into(),
        exe: exe.to_string_lossy().into(),
        args: vec![source.into()],
        ..Installed::default()
    };
    record(&paths, BROWSER, &plugin).unwrap();
    let browser = Browser::new(paths, Arc::new(Seen::default()));
    let at = |place: &str| Aim { place: place.into(), ..Aim::default() };
    let run = |action, aim: &Aim| match browser.run(action, aim) {
        Ok(Answer::Text(text)) => Ok(text),
        Ok(Answer::Picture(_)) => Ok("PNG".into()),
        Err(e) => Err(e),
    };
    let open = |url: &str| Action::Open { url: url.into(), new_tab: false, hidden: None };
    let (a, b) = (at("/a"), at("/b"));
    assert!(run(open(PAGE), &a).unwrap().starts_with("Thử"));
    run(open("data:text/html,<title>B</title>"), &b).unwrap();
    // Người dùng mở tab của mình: agent ở hai nơi vẫn lái đúng trang của nó.
    let mine = Aim { who: Who::Person, tab: Some("Wtoi".into()), place: "/a".into() };
    run(open("data:text/html,<title>Toi</title>"), &mine).unwrap();
    let title = || Action::Eval { code: "document.title".into(), seconds: None };
    assert_eq!((run(title(), &a).unwrap(), run(title(), &b).unwrap()), ("Thử".into(), "B".into()));
    let state = browser.state();
    let places: Vec<_> = state.tabs.iter().map(|t| t.more.place.to_string_lossy().into_owned()).collect();
    assert_eq!(places, ["/a", "/b", "/a"]);
    assert!(state.tabs[1].more.quiet && !state.tabs[2].more.quiet && state.tabs[2].id == "Wtoi");
    run(Action::Snapshot, &a).unwrap();
    run(Action::Type { item: 1.into(), text: "trà đá".into(), enter: false }, &a).unwrap();
    assert!(run(Action::Click { item: 3.into() }, &a).unwrap().starts_with("trà đá"));
    assert_eq!(run(Action::Shot { full: false }, &b).unwrap(), "PNG");
    // Kịch bản: nhiều bước, chỉ trả về thứ nó in; hỏng giữa chừng thì vẫn thấy phần đã in.
    let script = |code: &str| run(Action::Script { code: code.into(), seconds: 5 }, &a);
    let code = "web.type('label=Tên', 'xôi'); web.click('text=Gửi'); web.wait('xong rồi'); print(web.get('value', '#t'), web.eval(() => 1 + 1))";
    assert_eq!(script(code).unwrap(), "xôi 2\n");
    assert_eq!(script("print('a'); web.click('#khong')").unwrap_err(), "a\nNothing matches #khong");
    assert!(script("while (true);").unwrap_err().contains("out of time"));
    // Hộp thoại chỉ chặn agent của đúng trang đó.
    run(
        Action::Eval {
            code: "setTimeout(() => document.title = confirm('xoá?'), 50); 1".into(),
            seconds: None,
        },
        &a,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(run(title(), &a).unwrap_err().contains("xoá?"));
    assert_eq!(run(title(), &b).unwrap(), "B");
    run(Action::Answer { id: None, yes: true, text: None }, &a).unwrap();
    assert_eq!(run(title(), &a).unwrap(), "true");
    run(Action::CloseTab, &b).unwrap();
    assert!(run(title(), &b).unwrap_err().contains("No page is open"));
    browser.quit();
    // Tắt rồi mở lại thì tab cũ còn, trừ tab vừa đóng và tab bị đóng lúc đang tắt.
    run(Action::CloseTab, &mine).unwrap();
    run(Action::Open { url: String::new(), new_tab: false, hidden: None }, &Aim { who: Who::Person, ..a })
        .unwrap();
    assert_eq!(
        browser.state().tabs.iter().map(|t| t.more.place.clone()).collect::<Vec<_>>(),
        [Path::new("/a")]
    );
    browser.quit();
    let _ = std::fs::remove_dir_all(home);
}

/// Còn sót một Chrome trên cùng hồ sơ thì Chrome mới từng đưa trang sang cửa sổ cũ rồi tự thoát.
#[test]
fn a_leftover_browser_does_not_steal_the_page() {
    let Ok(chrome) = x_agents_core::web::find_chrome() else {
        return eprintln!("bỏ qua: không có Chrome");
    };
    let home = std::env::temp_dir().join(format!("xg-web-sot-{}", std::process::id()));
    let profile = home.join("chrome");
    std::fs::create_dir_all(&profile).unwrap();
    let mut old = std::process::Command::new(chrome);
    old.arg(format!("--user-data-dir={}", profile.display())).args(["--no-first-run", "about:blank"]);
    if !cfg!(windows) {
        old.args(["--headless=new", "--no-sandbox", "--remote-debugging-port=0"]);
    }
    let mut old =
        old.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(matches!(old.try_wait(), Ok(None)), "Chrome thử không đứng lại");
    let browser = Browser::new(Paths::at(&home), Arc::new(Seen::default()));
    let start = Instant::now();
    let action = Action::Open { url: PAGE.into(), new_tab: false, hidden: Some(true) };
    match browser.run(action, &Aim::default()) {
        Ok(Answer::Text(text)) => assert!(text.starts_with("Thử"), "{text}"),
        Ok(Answer::Picture(_)) => panic!("không phải chữ"),
        Err(e) => panic!("{e}"),
    }
    println!("mở được sau {:?}", start.elapsed());
    let _ = old.wait();
    browser.quit();
    let _ = std::fs::remove_dir_all(&home);
}
