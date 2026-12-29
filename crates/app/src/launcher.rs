//! Những gì ô gõ trong menu tab mới hiểu được, và cách mở các thứ bên ngoài app.

use std::path::{Path, PathBuf};
use std::process::Command;
use x_agents_core::accounts::Account;
use x_agents_core::agents;
use x_agents_core::fold::fold;
use x_agents_core::ports::Port;
use x_agents_core::proto::TermId;
use x_agents_core::quick::Quick;
use x_agents_core::sessions::Session;
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Agent(agents::Kind),
    /// Cùng agent đó, bằng tài khoản khác.
    Account(Account),
    Tab(TermId, String, String),
    Quick(Quick),
    /// Phiên agent cũ, mở lại được.
    Session(Session),
    /// Web đang chạy, ở máy của chỗ đang xem.
    /// Trang web đang chạy ở máy này: cổng, tên trang, chương trình.
    Port(Port),
    /// Đường dẫn tính từ chỗ đang xem.
    File(PathBuf),
    Url(String),
    Run(String),
    Settings,
}

/// Địa chỉ web nếu chữ gõ vào giống địa chỉ, và có chắc không.
fn as_url(text: &str) -> Option<(String, bool)> {
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        return Some((text.into(), true));
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    if port.is_some_and(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok() {
        return Some((format!("http://{text}"), true));
    }
    let (rest, end) = name.rsplit_once('.')?;
    let fine = !rest.is_empty() && end.len() >= 2 && end.chars().all(|c| c.is_ascii_alphabetic());
    fine.then(|| (format!("https://{text}"), false))
}

/// Trang web chạy ngay trên máy in ra liên kết: giao thức, cổng, và phần sau cổng.
#[derive(Debug, PartialEq)]
pub struct Web {
    pub scheme: &'static str,
    pub port: u16,
    pub rest: String,
}

pub fn web_of(url: &str) -> Option<Web> {
    let (scheme, after, usual) = match url.split_once("://")? {
        ("http", after) => ("http", after, 80),
        ("https", after) => ("https", after, 443),
        _ => return None,
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (host, rest) = after.split_at(end);
    let (name, port) = match host.strip_prefix("[::1]") {
        Some(port) => ("localhost", port.strip_prefix(':')),
        None => host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p))),
    };
    if !["localhost", "127.0.0.1", "0.0.0.0"].contains(&name) {
        return None;
    }
    let port = port.map_or(Some(usual), |p| p.parse().ok())?;
    Some(Web { scheme, port, rest: rest.into() })
}

/// Cùng địa chỉ, cổng khác. `0.0.0.0` là mọi địa chỉ của máy, trình duyệt không vào được, nên đổi luôn.
pub fn with_port(url: &str, port: u16) -> String {
    let Some(web) = web_of(url) else { return url.into() };
    let numbers = url.split_once("://").is_some_and(|(_, after)| after.starts_with("127.0.0.1"));
    let name = if numbers { "127.0.0.1" } else { "localhost" };
    format!("{}://{name}:{port}{}", web.scheme, web.rest)
}

pub const SEARCH: &str = "https://www.google.com/search?q=";
/// Google bắt Chrome trong khung giải captcha mãi, vì nó tự khai là do chương trình điều khiển. Nơi này thì không.
pub const CALM_SEARCH: &str = "https://duckduckgo.com/?q=";

/// Chữ gõ trong ô địa chỉ của trình duyệt: là địa chỉ thì mở, còn lại thì tìm trên Google.
pub fn address(text: &str) -> String {
    let text = text.trim();
    let scheme = ["about:", "data:", "file:", "chrome:", "view-source:"].iter().any(|s| text.starts_with(s));
    if text.is_empty() || scheme || (text.contains("://") && !text.contains(char::is_whitespace)) {
        return text.into();
    }
    if let Some((url, _)) = as_url(text) {
        return url;
    }
    // Tên máy trong mạng nhà không có dấu chấm: `may-nha:3000`, hay `may-nha/` như Chrome vẫn nhận.
    let host = text.split('/').next().unwrap_or_default();
    let port = host.rsplit_once(':').is_some_and(|(n, p)| !n.is_empty() && p.parse::<u16>().is_ok());
    if !text.contains(char::is_whitespace) && (port || (text.contains('/') && !host.is_empty())) {
        return format!("http://{text}");
    }
    let mut query = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => query.push(byte as char),
            b' ' => query.push('+'),
            _ => query.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("{SEARCH}{query}")
}

pub fn items(
    typed: &str,
    (shown, accounts): (&[agents::Kind], &[Account]),
    quick: &[Quick],
    sessions: &[Session],
    ports: &[Port],
    files: &[PathBuf],
    tabs: &[(TermId, String, String)],
) -> Vec<Item> {
    let quick = quick.iter().filter(|q| !q.line.trim().is_empty());
    let typed = typed.trim();
    if typed.is_empty() {
        // Tài khoản khác đứng ngay dưới agent của nó.
        let own = |k: agents::Kind| {
            let its = accounts.iter().filter(move |a| a.kind == k).cloned().map(Item::Account);
            std::iter::once(Item::Agent(k)).chain(its)
        };
        return shown
            .iter()
            .flat_map(|&k| own(k))
            .chain(quick.take(6).cloned().map(Item::Quick))
            .chain(ports.iter().filter(|p| p.here).take(4).cloned().map(Item::Port))
            .chain(sessions.iter().take(4).cloned().map(Item::Session))
            .chain([Item::Settings])
            .collect();
    }
    let low = fold(typed);
    let mut out: Vec<Item> =
        shown.iter().filter(|k| fold(k.label()).starts_with(&low)).map(|&k| Item::Agent(k)).collect();
    out.extend(accounts.iter().filter(|a| fold(&a.name).contains(&low)).cloned().map(Item::Account));
    out.extend(quick.filter(|q| fold(q.label()).contains(&low)).take(5).cloned().map(Item::Quick));
    out.extend(sessions.iter().filter(|s| fold(&s.title).contains(&low)).take(6).cloned().map(Item::Session));
    let wanted = low.trim_start_matches("localhost").trim_start_matches(':');
    out.extend(
        ports
            .iter()
            .filter(|p| {
                fold(&p.program).contains(&low)
                    || fold(&p.title).contains(&low)
                    || (!wanted.is_empty() && p.port.to_string().starts_with(wanted))
            })
            .take(5)
            .cloned()
            .map(Item::Port),
    );
    let url = as_url(typed);
    if let Some((url, true)) = &url {
        out.push(Item::Url(url.clone()));
    }
    out.extend(
        tabs.iter()
            .filter(|(_, name, place)| fold(&format!("{name} {place}")).contains(&low))
            .take(5)
            .map(|(id, name, place)| Item::Tab(*id, name.clone(), place.clone())),
    );
    out.extend(files.iter().take(6).cloned().map(Item::File));
    out.push(Item::Run(typed.into()));
    if let Some((url, false)) = url {
        out.push(Item::Url(url));
    }
    out
}

/// Mở Chrome thật ở ngoài. Không có Chrome thì trả lỗi để app báo lại.
pub fn open_chrome(url: Option<&str>) -> Result<(), String> {
    if cfg!(windows) {
        let chrome = x_agents_core::web::find_chrome()?;
        let done = Command::new(chrome).arg("--new-window").args(url).spawn();
        return done.map(drop).map_err(|e| t!("Could not open the browser: {e}"));
    }
    let tries: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["open", "-na", "Google Chrome", "--args", "--new-window"]]
    } else {
        &[
            &["google-chrome", "--new-window"],
            &["chromium", "--new-window"],
            &["chromium-browser", "--new-window"],
        ]
    };
    for line in tries {
        let mut command = Command::new(line[0]);
        command.args(&line[1..]).args(url);
        // `open` trả lời ngay; trình duyệt trên Linux thì chạy mãi nên không chờ.
        let done = if cfg!(target_os = "macos") {
            command.output().is_ok_and(|o| o.status.success())
        } else {
            command.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok()
        };
        if done {
            return Ok(());
        }
    }
    Err(t!("Could not open Google Chrome. Is Chrome installed on this machine?").into())
}

/// Hình đại diện của video, do công cụ có sẵn của máy làm. Không có thì thôi.
pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("x-agents-hinh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let mut to = dir.join(path.file_name()?);
    to.set_file_name(format!("{}.png", to.file_name()?.to_string_lossy()));
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("qlmanage");
        c.args(["-t", "-s", "1200", "-o"]).arg(&dir).arg(path);
        c
    } else {
        let mut c = Command::new("ffmpeg");
        c.args(["-y", "-loglevel", "error", "-i"]).arg(path).args(["-frames:v", "1"]).arg(&to);
        c
    };
    x_agents_core::os::quiet(&mut command);
    command.stdin(std::process::Stdio::null()).output().ok()?;
    let bytes = std::fs::read(&to).ok();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

/// Windows chỉ hiện thông báo của app đã khai tên. Khai ở phần riêng của người dùng, không cần quyền gì.
#[cfg(windows)]
pub fn notify(title: &str, body: &str) {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, h};
    let show = || -> windows::core::Result<()> {
        let key = windows_registry::CURRENT_USER.create(r"Software\Classes\AppUserModelId\x-agents")?;
        key.set_string("DisplayName", "x-agents")?;
        if let Ok(exe) = std::env::current_exe() {
            key.set_string("IconUri", exe.with_file_name("x-agents.png").to_string_lossy().as_ref())?;
        }
        let toast = XmlDocument::new()?;
        toast.LoadXml(h!(
            "<toast><visual><binding template='ToastGeneric'><text/><text/></binding></visual></toast>"
        ))?;
        let lines = toast.GetElementsByTagName(h!("text"))?;
        for (at, text) in [title, body].into_iter().enumerate() {
            lines.Item(at as u32)?.SetInnerText(&HSTRING::from(text))?;
        }
        let toast = ToastNotification::CreateToastNotification(&toast)?;
        ToastNotificationManager::CreateToastNotifierWithId(h!("x-agents"))?.Show(&toast)
    };
    if let Err(why) = show() {
        eprintln!("notification: {why}");
    }
}

/// Thông báo của hệ điều hành. Không gửi được thì thôi, trong app vẫn có chấm báo.
#[cfg(not(windows))]
pub fn notify(title: &str, body: &str) {
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        // Nội dung đi qua tham số, không ghép vào mã, nên chữ gì cũng an toàn.
        c.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
        ]);
        c.args(["-e", "end run", "--", title, body]);
        c
    } else {
        let mut c = Command::new("notify-send");
        c.args(["--app-name=x-agents", "--", title, body]);
        c
    };
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    if let Ok(mut child) = command.stderr(std::process::Stdio::null()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// Như `ago`, cho trạng thái đang diễn ra: "mới", "5 phút".
pub fn age(at: u64) -> String {
    if x_agents_core::status::now().saturating_sub(at) < 60 { t!("new").into() } else { ago(at) }
}

/// "5 phút", "3 giờ", "2 ngày" trước.
pub fn ago(at: u64) -> String {
    let past = x_agents_core::status::now().saturating_sub(at);
    match past {
        0..60 => t!("just now").into(),
        60..3600 => t!("{} min", past / 60),
        3600..86400 => t!("{} h", past / 3600),
        _ => t!("{} d", past / 86400),
    }
}

const WINDOWS_EDITORS: [(&str, &str); 4] = [
    ("Cursor", r"cursor\Cursor.exe"),
    ("Visual Studio Code", r"Microsoft VS Code\Code.exe"),
    ("Zed", r"Zed\Zed.exe"),
    ("Windsurf", r"Windsurf\Windsurf.exe"),
];

/// Cài cho riêng một người hoặc cho cả máy.
fn windows_app(at: &str) -> Option<PathBuf> {
    let own = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs"));
    let all = std::env::var_os("ProgramFiles").map(PathBuf::from);
    own.into_iter().chain(all).map(|root| root.join(at)).find(|exe| exe.is_file())
}

/// Đường dẫn viết theo kiểu của máy này. Trong x-agents luôn dùng `/`, mà Explorer thì không hiểu.
pub fn native(path: &Path) -> PathBuf {
    if cfg!(windows) { PathBuf::from(path.to_string_lossy().replace('/', "\\")) } else { path.to_owned() }
}

/// Trình soạn mã đang cài trên máy, để mở dự án ở đó.
pub fn editors() -> Vec<&'static str> {
    if cfg!(windows) {
        return WINDOWS_EDITORS.iter().filter(|(_, at)| windows_app(at).is_some()).map(|(n, _)| *n).collect();
    }
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let user = std::env::var("HOME").unwrap_or_default();
    let here = |name: &str| {
        ["", &user].iter().any(|root| Path::new(&format!("{root}/Applications/{name}.app")).exists())
    };
    ["Cursor", "Visual Studio Code", "Zed", "Windsurf"].into_iter().filter(|name| here(name)).collect()
}

pub fn open_in(app: &str, path: &Path) -> Result<(), String> {
    if let Some((_, at)) = WINDOWS_EDITORS.iter().find(|(name, _)| cfg!(windows) && *name == app) {
        let done = windows_app(at).map(|exe| Command::new(exe).arg(native(path)).spawn());
        return if matches!(done, Some(Ok(_))) { Ok(()) } else { Err(t!("Could not open {app}.")) };
    }
    let done = Command::new("open").args(["-a", app]).arg(path).output();
    if done.is_ok_and(|o| o.status.success()) { Ok(()) } else { Err(t!("Could not open {app}.")) }
}

pub fn open_simulator() -> Result<(), String> {
    let done = Command::new("open").args(["-a", "Simulator"]).output().is_ok_and(|o| o.status.success());
    if done { Ok(()) } else { Err(t!("Could not open Simulator. Install Xcode first.").into()) }
}

/// Tạo file ghi chú mới, không bao giờ đè lên file đã có.
pub fn new_note(dir: &Path) -> Result<std::path::PathBuf, String> {
    for n in 1..1000 {
        let name = if n == 1 { "ghi-chu.md".into() } else { format!("ghi-chu-{n}.md") };
        let path = dir.join(name);
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(t!("Could not create the note: {e}")),
        }
    }
    Err(t!("This folder already has too many notes").into())
}

#[cfg(test)]
mod tests {
    use super::{Item, address, items, new_note, web_of};
    use x_agents_core::agents::Kind::*;
    use x_agents_core::ports::Port;
    use x_agents_core::quick::Quick;

    #[test]
    fn knows_which_links_live_on_the_machine_that_printed_them() {
        let web = |url: &str| web_of(url).map(|w| (w.scheme, w.port, w.rest));
        assert_eq!(web("http://localhost:3000/a?b=1#c"), Some(("http", 3000, "/a?b=1#c".into())));
        assert_eq!(web("https://127.0.0.1:8443"), Some(("https", 8443, String::new())));
        assert_eq!(web("http://0.0.0.0:5173/"), Some(("http", 5173, "/".into())));
        assert_eq!(web("http://[::1]:80"), Some(("http", 80, String::new())));
        for far in
            ["https://github.com/a", "http://localhost.evil.com:3000", "http://localhost:x", "mailto:a@b"]
        {
            assert_eq!(web(far), None, "{far}");
        }
    }

    #[test]
    fn lists_what_enter_will_do() {
        let shown = [Claude, Codex];
        let deploy = Quick { name: "Push".into(), line: "make deploy".into() };
        let quick = [deploy.clone(), Quick::default()];
        let port = |port, here| Port { port, program: "node".into(), here, title: String::new() };
        let ports = [port(3000, true), port(5432, false)];
        let tabs = [(4, "npm run dev".to_owned(), "main".to_owned())];
        let i = |typed: &str| items(typed, (&shown, &[]), &quick, &[], &ports, &[], &tabs);
        assert_eq!(
            i(" "),
            [
                Item::Agent(Claude),
                Item::Agent(Codex),
                Item::Quick(deploy.clone()),
                Item::Port(port(3000, true)),
                Item::Settings
            ]
        );
        assert_eq!(i("push")[0], Item::Quick(deploy.clone()));
        assert_eq!(i("cla"), [Item::Agent(Claude), Item::Run("cla".into())]);
        assert_eq!(i("npm")[0], Item::Tab(4, "npm run dev".into(), "main".into()));
        assert_eq!(i("localhost:3000/a")[0], Item::Url("http://localhost:3000/a".into()));
        assert_eq!(
            i("vnexpress.net"),
            [Item::Run("vnexpress.net".into()), Item::Url("https://vnexpress.net".into())]
        );
        assert_eq!(i("ls -la"), [Item::Run("ls -la".into())]);
        assert_eq!(i("a:b"), [Item::Run("a:b".into())]);
    }

    #[test]
    fn notes_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("x-agents-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = new_note(&dir).unwrap();
        std::fs::write(&first, "quan trọng").unwrap();
        assert_eq!(new_note(&dir).unwrap(), dir.join("ghi-chu-2.md"));
        assert_eq!(std::fs::read_to_string(first).unwrap(), "quan trọng");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn address_bar_opens_or_searches() {
        for (typed, opened) in [
            ("", ""),
            ("hello", "https://www.google.com/search?q=hello"),
            ("giỏ hàng", "https://www.google.com/search?q=gi%E1%BB%8F+h%C3%A0ng"),
            ("node.js là gì", "https://www.google.com/search?q=node.js+l%C3%A0+g%C3%AC"),
            ("vnexpress.net", "https://vnexpress.net"),
            ("localhost:3000/a", "http://localhost:3000/a"),
            ("may-nha:3000", "http://may-nha:3000"),
            ("may-nha/", "http://may-nha/"),
            ("http://hello", "http://hello"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(address(typed), opened, "{typed}");
        }
    }
}
