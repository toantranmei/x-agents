//! Mac và Linux cho máy khác nối vào. Một tiến trình ngầm giữ cửa, sống cả khi đóng app; app hỏi chuyện nó qua socket
//! chỉ chủ máy mở được. Bên Windows việc này là của dịch vụ `may-nha`, và app gọi nó bằng đúng những hàm này.

use crate::host::Seen;
use crate::{Book, Host, Office, View, fail, own_name};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_core::os;
use x_agents_core::paths::{Paths, write_atomic};
use x_agents_lang::t;

/// Dấu của bản này, để app biết tiến trình giữ cửa có phải bản cũ không.
const BUILD: &str = env!("CARGO_PKG_VERSION");

type Res<T> = Result<T, String>;

/// App chạy lại chính nó với lời này để thành tiến trình giữ cửa.
const SERVE: &str = "giu-cua";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub able: bool,
    pub on: bool,
    /// Tiến trình giữ cửa chạy bản khác với app.
    pub old: bool,
    /// Màn hình ảo, chỉ Windows mới có.
    pub spare: bool,
    pub view: View,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    TurnOn,
    TurnOff,
    AddSpare,
    DropSpare,
}

#[derive(Serialize, Deserialize)]
enum Ask {
    Look,
    Renew,
    Forget(String),
    Quit,
}

struct Place(PathBuf);

impl Place {
    fn of(paths: &Paths) -> Self {
        // Khoá ở đây khác khoá lúc đi gọi máy khác: hai tiến trình không được dùng chung một khoá.
        Self(paths.home.join("nha"))
    }

    fn switch(&self) -> PathBuf {
        self.0.join("bat")
    }

    fn socket(&self) -> PathBuf {
        self.0.join("cua.sock")
    }

    fn is_on(&self) -> bool {
        self.switch().exists()
    }

    fn ask(&self, what: &Ask) -> Res<Seen> {
        let mut line = UnixStream::connect(self.socket()).map_err(fail)?;
        line.set_read_timeout(Some(Duration::from_secs(2))).map_err(fail)?;
        let mut said = serde_json::to_vec(what).map_err(fail)?;
        said.push(b'\n');
        line.write_all(&said).map_err(fail)?;
        let mut answer = String::new();
        BufReader::new(line).read_line(&mut answer).map_err(fail)?;
        serde_json::from_str(&answer).map_err(fail)
    }

    /// Mở tiến trình giữ cửa rồi chờ nó trả lời.
    fn wake(&self, paths: &Paths) -> Res<Seen> {
        let mut command = Command::new(std::env::current_exe().map_err(fail)?);
        command.arg(SERVE).env("X_AGENTS_HOME", &paths.home).current_dir(&paths.home);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        os::detach(&mut command);
        let mut child = command.spawn().map_err(fail)?;
        // Đón nó khi nó tắt, tránh để lại xác.
        std::thread::spawn(move || child.wait());
        let since = Instant::now();
        loop {
            match self.ask(&Ask::Look) {
                Ok(seen) => return Ok(seen),
                Err(_) if since.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => return Err(t!("The part that accepts connections could not start.").into()),
            }
        }
    }

    /// Bảo nó tắt và chờ tắt hẳn, để bản mới lấy được chỗ.
    fn dismiss(&self) {
        let _ = self.ask(&Ask::Quit);
        let since = Instant::now();
        while UnixStream::connect(self.socket()).is_ok() && since.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn state(ask: &Ask) -> State {
    let mut state = State { able: true, ..State::default() };
    let Ok(paths) = Paths::from_env() else { return state };
    let place = Place::of(&paths);
    state.on = place.is_on();
    if !state.on {
        return state;
    }
    // Bị tắt ngang thì tự mở lại, nhưng đừng thử mỗi giây.
    static TRIED: Mutex<Option<Instant>> = Mutex::new(None);
    let mut tried = TRIED.lock().unwrap_or_else(|e| e.into_inner());
    let seen = place.ask(ask).or_else(|e| {
        if tried.is_some_and(|at| at.elapsed() < Duration::from_secs(15)) {
            return Err(e);
        }
        *tried = Some(Instant::now());
        place.wake(&paths)
    });
    match seen {
        Ok(seen) => {
            state.old = seen.build != BUILD;
            state.view = seen.view();
        }
        Err(_) => {
            state.view.error = Some(t!("The part that accepts connections does not answer yet.").into())
        }
    }
    state
}

pub fn look() -> State {
    state(&Ask::Look)
}

pub fn renew() -> State {
    state(&Ask::Renew)
}

pub fn forget(id: &str) -> State {
    state(&Ask::Forget(id.to_owned()))
}

/// Gọi lúc mở app: đang bật mà chưa chạy thì mở, chạy bản cũ thì thay.
pub fn tend() {
    if look().old {
        let _ = change(Deed::TurnOn);
    }
}

pub fn change(deed: Deed) -> Res<()> {
    let paths = Paths::from_env().map_err(fail)?;
    let place = Place::of(&paths);
    match deed {
        Deed::TurnOn => {
            paths.ensure().map_err(fail)?;
            std::fs::create_dir_all(&place.0).map_err(fail)?;
            write_atomic(&place.switch(), b"").map_err(fail)?;
            at_login(&paths, true).map_err(|e| t!("Could not set it to start with the machine: {e}"))?;
            place.dismiss();
            place.wake(&paths).map(drop)
        }
        Deed::TurnOff => {
            let _ = std::fs::remove_file(place.switch());
            let _ = at_login(&paths, false);
            place.dismiss();
            Ok(())
        }
        Deed::AddSpare | Deed::DropSpare => Err(t!("Only Windows machines need the virtual display.").into()),
    }
}

/// Đăng nhập vào máy là nhận kết nối, không cần mở app.
fn at_login(paths: &Paths, on: bool) -> std::io::Result<()> {
    // Đang thử với thư mục riêng thì đừng động vào máy thật.
    if std::env::var_os("X_AGENTS_HOME").is_some_and(|h| !h.is_empty()) {
        return Ok(());
    }
    let user = os::home().ok_or_else(|| std::io::Error::other(t!("The user folder was not found")))?;
    let exe = std::env::current_exe()?;
    let (file, text) = if cfg!(target_os = "macos") {
        (user.join("Library/LaunchAgents/com.toantranmei.x-agents.host.plist"), plist(&exe, &paths.home))
    } else {
        let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| user.join(".config"), PathBuf::from);
        (config.join("autostart/x-agents-host.desktop"), entry(&exe))
    };
    if !on {
        return std::fs::remove_file(file);
    }
    std::fs::create_dir_all(file.parent().unwrap_or(&user))?;
    write_atomic(&file, text.as_bytes())
}

fn plist(exe: &Path, home: &Path) -> String {
    let safe =
        |p: &Path| p.display().to_string().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.toantranmei.x-agents.host</string>
  <key>ProgramArguments</key><array><string>{}</string><string>{SERVE}</string></array>
  <key>WorkingDirectory</key><string>{}</string>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
        safe(exe),
        safe(home)
    )
}

fn entry(exe: &Path) -> String {
    let exe = exe.display().to_string().replace('\\', "\\\\\\\\").replace('"', "\\\\\"").replace('%', "%%");
    format!("[Desktop Entry]\nType=Application\nName=x-agents host\nExec=\"{exe}\" {SERVE}\nNoDisplay=true\n")
}

/// Đưa máy đã ghép tới phần chạy nền của người đang dùng máy.
struct Own(Paths);

impl Office for Own {
    fn open(&self) -> Res<os::Stream> {
        let exe = std::env::current_exe().map_err(fail)?;
        x_agents_core::client::socket(&self.0, &exe).map_err(fail)
    }
}

/// Lời gọi trên dòng lệnh có phải để giữ cửa không. Chạy tới khi được bảo tắt.
pub fn by_words(paths: &Paths, words: &[String]) -> Option<Res<()>> {
    matches!(words, [word] if word == SERVE).then(|| serve(paths))
}

fn serve(paths: &Paths) -> Res<()> {
    let place = Place::of(paths);
    if !place.is_on() {
        return Ok(());
    }
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(place.0.join("khoa"))
        .map_err(fail)?;
    // Đã có tiến trình khác giữ cửa.
    if lock.try_lock().is_err() {
        return Ok(());
    }
    x_agents_lang::load(&paths.home);
    let _ = std::fs::remove_file(place.socket());
    let door = UnixListener::bind(place.socket()).map_err(fail)?;
    std::fs::set_permissions(place.socket(), std::fs::Permissions::from_mode(0o600)).map_err(fail)?;
    // Cắm điện thì máy không tự ngủ, kẻo không ai nối vào được. Chạy pin thì vẫn ngủ như thường.
    #[cfg(target_os = "macos")]
    let _ = Command::new("/usr/bin/caffeinate").args(["-s", "-w", &std::process::id().to_string()]).spawn();
    let office: Arc<dyn Office> = Arc::new(Own(paths.clone()));
    let host = Host::start(Book::at(&place.0), own_name(), None, Some(office), || {});
    for line in door.incoming().flatten() {
        if answer(&line, &host).is_ok_and(|quit| quit) {
            break;
        }
    }
    let _ = std::fs::remove_file(place.socket());
    drop(lock);
    Ok(())
}

/// Trả về `true` khi được bảo tắt.
fn answer(line: &UnixStream, host: &Res<Host>) -> Res<bool> {
    line.set_read_timeout(Some(Duration::from_secs(1))).map_err(fail)?;
    let mut said = String::new();
    BufReader::new(line).read_line(&mut said).map_err(fail)?;
    let ask: Ask = serde_json::from_str(&said).map_err(fail)?;
    let view = match host {
        Ok(host) => {
            match &ask {
                Ask::Renew => host.new_code(),
                Ask::Forget(id) => host.forget(id),
                Ask::Look | Ask::Quit => {}
            }
            host.view()
        }
        Err(e) => View { error: Some(e.clone()), ..View::default() },
    };
    let mut out = serde_json::to_vec(&Seen::of(view, BUILD)).map_err(fail)?;
    out.push(b'\n');
    let mut line = line;
    line.write_all(&out).map_err(fail)?;
    Ok(matches!(ask, Ask::Quit))
}
