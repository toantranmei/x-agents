//! Điều khiển Chrome thật trên máy này: cho agent qua lệnh `x-agents web`, và cho khung xem trong app.
//!
//! Chrome chạy với hồ sơ riêng (`~/.x-agents/chrome`), tách khỏi Chrome bạn dùng hằng ngày.

mod drive;
mod more;
mod own;
mod pipe;
mod script;
pub mod words;

pub use drive::{Drive, FLIGHT};
pub use more::Item;
pub use own::{Frames, Mark, TabMore, WebAsk, WebFile, marked};
pub use script::pictures;

use crate::paths::Paths;
use base64::Engine;
use pipe::Pipe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x_agents_lang::t;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// Trống thì chỉ mở Chrome.
    Open {
        url: String,
        new_tab: bool,
        /// `Some(true)`: không hiện cửa sổ, dùng khi không ai ngồi trước máy đó.
        hidden: Option<bool>,
    },
    Snapshot,
    Click {
        item: Item,
    },
    Type {
        item: Item,
        text: String,
        enter: bool,
    },
    /// `Enter`, `Escape`, `a`, `Control+a`…
    Key {
        key: String,
    },
    Scroll {
        by: i32,
    },
    Wait {
        text: String,
        gone: bool,
        seconds: u64,
    },
    Shot {
        full: bool,
    },
    Eval {
        code: String,
        /// Trống là hai phút.
        #[serde(default)]
        seconds: Option<u64>,
    },
    Console,
    Upload {
        item: Item,
        files: Vec<PathBuf>,
    },
    /// Giả lập cỡ màn hình; 0 là trở về cỡ cửa sổ.
    Size {
        width: u32,
        height: u32,
    },
    Back,
    Forward,
    Reload,
    /// Thôi tải.
    Stop,
    Tabs,
    Tab {
        index: usize,
    },
    CloseTab,
    /// Hiện hoặc giấu cửa sổ. Chrome phải mở lại nên chỉ giữ trang đang xem.
    Window {
        show: bool,
    },
    /// Trả lời hộp thoại hoặc câu xin quyền; không có số thì trả lời câu đang mở.
    Answer {
        id: Option<u64>,
        yes: bool,
        text: Option<String>,
    },
    Hover {
        item: Item,
    },
    Pdf {
        file: PathBuf,
    },
    /// Chữ trống là thôi tìm.
    Find {
        text: String,
        back: bool,
    },
    /// 1 là to ra, -1 là nhỏ lại, 0 là về như cũ.
    Zoom {
        by: i32,
    },
    /// Việc của menu chuột phải và phím tắt: `cut`, `copy`, `paste`, `selectAll`, `undo`, `redo`.
    Edit {
        what: String,
    },
    CopyImage {
        x: i32,
        y: i32,
    },
    Save {
        url: String,
    },
    /// Công cụ nhà phát triển; có toạ độ thì mở đúng phần tử đó.
    Inspect {
        at: Option<(i32, i32)>,
    },
    Mute,
    /// Bật hoặc tắt chặn quảng cáo, ở trang này hay ở mọi trang.
    Ads {
        all: bool,
    },
    /// Tải lại, bỏ qua bộ nhớ đệm.
    HardReload,
    /// `cancel`, `open`, `reveal`.
    File {
        id: u64,
        what: String,
    },
    /// Những trang từng vào khớp với chữ đang gõ.
    Suggest {
        text: String,
    },
    /// Những trang vừa vào, mới nhất trước.
    History {
        most: u32,
    },
    /// Xoá lịch sử, hoặc cả đăng nhập.
    Forget {
        history: bool,
        cookies: bool,
    },
    /// Các việc còn lại của `x-agents web`, xem `more.rs`.
    Do {
        what: String,
        args: Value,
    },
    /// Nhiều bước một lần, viết bằng JavaScript, xem `script.rs`.
    Script {
        code: String,
        seconds: u64,
    },
    Quit,
}

/// Ai ra lệnh. Agent có tab riêng, không đụng tới trang bạn đang xem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    #[default]
    Agent,
    Person,
}

/// Ai ra lệnh, và cho tab nào.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aim {
    pub who: Who,
    /// Số của tab, chỉ plugin mới có.
    pub tab: Option<String>,
    /// Thư mục làm việc của người ra lệnh.
    pub place: PathBuf,
}

/// Chuột và phím từ khung xem. Toạ độ tính theo tỉ lệ 0..1 của trang.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Input {
    Mouse {
        kind: MouseKind,
        x: f32,
        y: f32,
        button: MouseButton,
        clicks: u32,
        modifiers: u8,
    },
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        modifiers: u8,
    },
    Key {
        down: bool,
        key: String,
        modifiers: u8,
    },
    Text {
        text: String,
    },
    /// Chữ bộ gõ đang ghép dở.
    Compose {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseKind {
    Move,
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    None,
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WebState {
    pub running: bool,
    #[serde(default)]
    pub hidden: bool,
    pub tabs: Vec<WebTab>,
    pub active: usize,
    /// Đang dùng plugin Trình duyệt; không thì là Chrome của máy.
    #[serde(default)]
    pub frames: Option<Frames>,
    #[serde(default)]
    pub asks: Vec<WebAsk>,
    #[serde(default)]
    pub files: Vec<WebFile>,
    /// Trình duyệt đang tắt: những trang sẽ mở lại, để tab vẫn có tên và biểu tượng.
    #[serde(default)]
    pub kept: Vec<WebTab>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WebTab {
    #[serde(default)]
    pub id: String,
    pub title: String,
    pub url: String,
    pub loading: bool,
    #[serde(default)]
    pub more: TabMore,
    /// Agent đang lái trang này.
    #[serde(default)]
    pub drive: Option<Drive>,
}

pub enum Answer {
    Text(String),
    Picture(Vec<u8>),
}

/// Việc daemon làm thay: báo trạng thái đổi, gửi hình đi.
pub trait Host: Send + Sync {
    fn changed(&self, state: WebState);
    fn picture(&self, watcher: u64, jpeg: Vec<u8>);
}

pub struct Browser {
    paths: Paths,
    host: Arc<dyn Host>,
    state: Mutex<State>,
    /// Mở Chrome mất vài giây; hai lệnh tới cùng lúc thì chỉ một cái mở.
    starting: Mutex<()>,
    drives: Mutex<drive::Drives>,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    watch: Option<Watch>,
    /// Độ nét của màn hình người xem gần nhất.
    scale: Option<f32>,
    /// Tăng mỗi lần mở, để tin "đã tắt" của Chrome cũ không xoá nhầm cái mới.
    round: u64,
    /// Vì sao trình duyệt vừa tắt: mã thoát.
    left: Option<String>,
}

struct Running {
    child: Child,
    pipe: Arc<Pipe>,
    tabs: Vec<Tab>,
    active: usize,
    hidden: bool,
    /// Đang giả lập cỡ do người dùng chọn.
    sized: bool,
    /// Độ nét mà Chrome không cửa sổ được mở lên với.
    scale: Option<f32>,
    /// Là plugin Trình duyệt.
    own: Option<own::Own>,
}

struct Tab {
    target: String,
    session: Option<String>,
    title: String,
    url: String,
    loading: bool,
    logs: VecDeque<String>,
    /// Kích thước trang (px CSS) theo khung hình gần nhất.
    view: (f64, f64),
    more: TabMore,
}

struct Watch {
    watcher: u64,
    width: u32,
    height: u32,
    scale: f32,
    /// Hình đã gửi mà bên kia chưa báo nhận.
    in_flight: u32,
    /// Những hình Chrome đang chờ ta cho phép gửi tiếp.
    held: VecDeque<(String, u64)>,
    /// Lúc gửi từng hình chưa báo nhận.
    sent: VecDeque<Instant>,
    last: Instant,
    /// Từng phải bắt Chrome chờ, nên hình cuối có thể đã bị nó bỏ qua.
    behind: bool,
    /// Trang đang chuyển động mà đường truyền không theo kịp: gửi hình nhỏ và thô hơn.
    low: bool,
    /// Đã xin mà chưa có hình nào từ Chrome.
    empty: bool,
    /// Đang có luồng xin lại hình.
    chased: bool,
    /// Hình thô gần nhất, để không gửi hai lần và không chụp lại mãi một trang đứng yên.
    rough: Option<u64>,
    /// Đang chờ trang đứng yên để chụp một hình đủ nét.
    polishing: bool,
    /// Tab đang xem, khi dùng plugin.
    tab: Option<String>,
}

impl Watch {
    fn new(watcher: u64, width: u32, height: u32, scale: f32, tab: Option<String>) -> Self {
        Self {
            tab,
            watcher,
            width,
            height,
            scale: scale.clamp(1., 4.),
            in_flight: 0,
            held: VecDeque::new(),
            sent: VecDeque::new(),
            last: Instant::now(),
            behind: false,
            low: false,
            empty: false,
            chased: false,
            rough: None,
            polishing: false,
        }
    }

    /// Hình này (JPEG, viết bằng base64) ít điểm hơn khung đang xem, hoặc được co từ một độ nét khác.
    fn is_coarse(&self, data: &str, scale: Option<f32>) -> bool {
        if scale.is_some_and(|s| (s - self.scale).abs() > 0.01) {
            return true;
        }
        // Cỡ nằm ngay đầu hình, không cần đọc cả hình.
        let head = &data.as_bytes()[..data.len().min(4096) / 4 * 4];
        let Ok(head) = base64::engine::general_purpose::STANDARD.decode(head) else { return false };
        let size = image::ImageReader::with_format(std::io::Cursor::new(head), image::ImageFormat::Jpeg);
        size.into_dimensions().is_ok_and(|(w, h)| w + 2 < self.width && h + 2 < self.height)
    }

    /// Hình lâu nhất chưa báo nhận đã đi được bao lâu.
    fn lag(&self) -> Duration {
        self.sent.front().map_or(Duration::ZERO, Instant::elapsed)
    }
}

/// Hình đi về lâu hơn mức này là đường truyền chậm; máy này hay mạng trong nhà không tới mức đó.
const SLOW: Duration = Duration::from_millis(120);
/// Hai hình cách nhau dưới mức này là trang đang cuộn hoặc chuyển động.
const MOVING: Duration = Duration::from_millis(150);
/// Trang đứng yên chừng này thì gửi lại một hình nét.
const STILL: Duration = Duration::from_millis(200);

/// Cho phép vài hình trên đường để mạng xa vẫn mượt, nhưng không nhiều hơn: xếp hàng là trễ.
const MAX_IN_FLIGHT: u32 = 3;
const LOG_LINES: usize = 300;
const MINE: &str = "The person has taken over this page. You can still read it (snapshot, get, shot). Ask them to hand it back, or work in a new tab: open <url> --new";
fn needs_plugin() -> &'static str {
    t!("This needs the Browser plugin. Install it under Plugins, or run: x-agents plugin \
     install browser")
}
const PAGE: &str = include_str!("page.js");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn find_chrome() -> Result<PathBuf, String> {
    if let Some(own) = std::env::var_os("X_AGENTS_CHROME") {
        return Ok(own.into());
    }
    let apps: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ]
    } else {
        &[]
    };
    let names = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "brave-browser"];
    let path = std::env::var("PATH").unwrap_or_default();
    let on_path = names.iter().filter_map(|n| crate::os::find_program(n, &path));
    let home = crate::os::home().unwrap_or_default();
    let own = apps.iter().map(|a| home.join(a.trim_start_matches('/')));
    // Windows cài cho cả máy hoặc cho riêng một người, và Edge thì máy nào cũng có.
    let roots = ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"];
    let roots = roots.iter().filter(|_| cfg!(windows)).filter_map(std::env::var_os).map(PathBuf::from);
    let installed: Vec<_> = roots.collect();
    let windows = [
        "Google/Chrome/Application/chrome.exe",
        "BraveSoftware/Brave-Browser/Application/brave.exe",
        "Microsoft/Edge/Application/msedge.exe",
    ];
    let windows = windows.iter().flat_map(|app| installed.iter().map(move |root| root.join(app)));
    apps.iter()
        .map(PathBuf::from)
        .chain(own)
        .chain(on_path)
        .chain(windows)
        .find(|p| p.is_file())
        .ok_or_else(|| t!("Google Chrome is not installed on this machine").into())
}

/// Đóng trình duyệt còn sót lại trên hồ sơ của ta, từ lần daemon tắt ngang hay bản cũ. Để nó sống thì trình duyệt
/// mới chỉ đưa trang sang cửa sổ cũ rồi tự thoát: app báo Chrome đã đóng, còn trang hiện ra ở một cửa sổ ngoài.
fn clear(profile: &Path) {
    let mut force = false;
    while let Some(id) = crate::os::holder_of(profile) {
        match force {
            true => crate::os::end(id, true),
            false => crate::os::ask_to_quit(&[id]),
        }
        // Đóng tử tế trước, để nó kịp ghi đăng nhập xuống đĩa.
        let (start, most) = (Instant::now(), Duration::from_millis(if force { 1500 } else { 2000 }));
        while crate::os::is_alive(id as i32) && start.elapsed() < most {
            std::thread::sleep(Duration::from_millis(25));
        }
        if std::mem::replace(&mut force, true) {
            // Bị giết ngang thì nó không kịp gỡ khoá của mình, và trình duyệt mới sẽ tưởng hồ sơ còn người dùng.
            for lock in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
                let _ = std::fs::remove_file(profile.join(lock));
            }
            return;
        }
    }
}

fn has_screen() -> bool {
    cfg!(any(target_os = "macos", windows))
        || ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

impl Browser {
    pub fn new(paths: Paths, host: Arc<dyn Host>) -> Arc<Self> {
        Arc::new(Self {
            paths,
            host,
            state: Mutex::default(),
            starting: Mutex::default(),
            drives: Mutex::default(),
        })
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).running.is_some()
    }

    pub fn state(&self) -> WebState {
        let state = lock(&self.state);
        let Some(running) = &state.running else {
            return WebState { kept: own::kept(&self.paths), ..WebState::default() };
        };
        let tabs = running
            .tabs
            .iter()
            .map(|t| WebTab {
                id: t.target.clone(),
                title: t.title.clone(),
                url: t.url.clone(),
                loading: t.loading,
                more: t.more.clone(),
                // Bạn đã giành lái thì không còn là agent nữa.
                drive: self.drive_of(&t.target).filter(|_| !t.more.mine),
            })
            .collect();
        let own = running.own.clone();
        WebState {
            running: true,
            hidden: running.hidden,
            tabs,
            active: running.active,
            frames: own.as_ref().map(|o| o.frames.clone()),
            asks: own.as_ref().map(|o| o.asks.clone()).unwrap_or_default(),
            files: own.map(|o| o.files).unwrap_or_default(),
            kept: Vec::new(),
        }
    }

    fn tell(&self) {
        self.host.changed(self.state());
    }

    fn start(self: &Arc<Self>, hidden: Option<bool>) -> Result<(), String> {
        let _one = lock(&self.starting);
        if self.is_running() {
            return Ok(());
        }
        if let Some(plugin) = crate::plugin::installed(&self.paths, crate::plugin::BROWSER) {
            return self.launch_own(&plugin).or_else(|e| {
                // Bản vừa cập nhật mà không mở được thì dùng lại bản trước.
                match crate::plugin::fall_back(&self.paths, crate::plugin::BROWSER) {
                    Some(before) => self.launch_own(&before),
                    None => Err(e),
                }
            });
        }
        let hidden = hidden.unwrap_or(false) || !has_screen();
        self.launch(hidden).or_else(|e| {
            // Vào từ xa thì có khi không vẽ được cửa sổ: thử lại không cần cửa sổ.
            if hidden { Err(e) } else { self.launch(true).map_err(|_| e) }
        })
    }

    fn launch(self: &Arc<Self>, hidden: bool) -> Result<(), String> {
        let profile = self.paths.home.join("chrome");
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        clear(&profile);
        let mut command = Command::new(find_chrome()?);
        command.arg(format!("--user-data-dir={}", profile.display())).args([
            "--remote-debugging-pipe",
            "--no-first-run",
            "--no-default-browser-check",
            // Bị che hoặc thu nhỏ vẫn vẽ, nếu không khung xem sẽ đứng hình.
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
            "--window-size=1280,860",
        ]);
        // x-agents chạy bằng quyền quản trị thì Chrome tự mở lại một bản quyền thường rồi thoát: đứt đường điều khiển,
        // còn trang hiện ra ở một cửa sổ ngoài.
        if cfg!(windows) {
            command.arg("--do-not-de-elevate");
        }
        // Hình Chrome gửi ra không theo độ nét được giả lập, chỉ theo độ nét lúc mở. Màn hình 2x mà mở ở 1x thì
        // chữ nào cũng nhoè.
        let scale = hidden.then(|| lock(&self.state).scale.unwrap_or(1.));
        if let Some(scale) = scale {
            command.arg("--headless=new").arg(format!("--force-device-scale-factor={scale}"));
        }
        // Chrome từ chối chạy bằng root khi còn hộp cát; chỉ gặp trong container.
        // SAFETY: chỉ đọc số người dùng.
        #[cfg(target_os = "linux")]
        if unsafe { libc::geteuid() } == 0 {
            command.arg("--no-sandbox");
        }
        command.arg("about:blank");
        self.talk(command, hidden, scale, false)
    }

    fn launch_own(self: &Arc<Self>, plugin: &crate::plugin::Installed) -> Result<(), String> {
        std::fs::create_dir_all(self.paths.plugin_data(crate::plugin::BROWSER)).map_err(|e| e.to_string())?;
        clear(&own::profile(&self.paths));
        self.talk(own::command(&self.paths, plugin), true, None, true)
    }

    fn talk(
        self: &Arc<Self>,
        mut command: Command,
        hidden: bool,
        scale: Option<f32>,
        own: bool,
    ) -> Result<(), String> {
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let round = {
            let mut state = lock(&self.state);
            state.round += 1;
            state.round
        };
        lock(&self.state).left = None;
        let (on, end) = (Arc::downgrade(self), Arc::downgrade(self));
        let hear = move |session: Option<&str>, method: &str, params: &Value| {
            if let Some(this) = on.upgrade() {
                this.on_event(session, method, params);
            }
        };
        let ended = move || {
            let Some(this) = end.upgrade() else { return };
            let gone = {
                let mut state = lock(&this.state);
                if state.round == round { state.running.take() } else { None }
            };
            if let Some(mut running) = gone {
                // Ống đóng trước khi tiến trình thoát hẳn: đợi một chút để biết mã thoát.
                for _ in 0..20 {
                    if let Ok(Some(status)) = running.child.try_wait() {
                        lock(&this.state).left = Some(status.to_string());
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                let _ = running.child.kill();
                let _ = running.child.wait();
                this.tell();
            }
        };
        let started =
            if own { Pipe::start_own(command, hear, ended) } else { Pipe::start(command, hear, ended) };
        let (child, pipe) = started.map_err(|e| t!("Could not open the browser: {e}"))?;
        let mark = own.then(own::Own::default);
        lock(&self.state).running = Some(Running {
            child,
            pipe: pipe.clone(),
            tabs: Vec::new(),
            active: 0,
            hidden,
            sized: false,
            scale,
            own: mark,
        });
        let ready = pipe
            .call(None, "Target.setDiscoverTargets", json!({ "discover": true }))
            .and_then(|_| {
                let params = json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true });
                pipe.call(None, "Target.setAutoAttach", params)
            })
            .and_then(|_| {
                let start = Instant::now();
                // Plugin được phép không có tab nào.
                while !own && start.elapsed() < Duration::from_secs(10) {
                    if lock(&self.state)
                        .running
                        .as_ref()
                        .is_some_and(|r| r.tabs.iter().any(|t| t.session.is_some()))
                    {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                if own { Ok(()) } else { Err(t!("it opened without any page").into()) }
            })
            .and_then(|()| {
                if own {
                    let said = pipe.call(None, "XAgents.hello", json!({}))?;
                    let state = &mut *lock(&self.state);
                    if let Some(running) = &mut state.running {
                        if let Some(own) = &mut running.own {
                            own.frames = Frames::deserialize(&said).unwrap_or_default();
                        }
                        cast(running, state.watch.as_mut());
                    }
                }
                Ok(())
            });
        if let Err(e) = ready {
            self.quit();
            return Err(self.why(e));
        }
        self.tell();
        Ok(())
    }

    /// Nói rõ hơn "Chrome đã đóng": thoát với mã nào, và ổ đĩa có đầy không.
    fn why(&self, error: String) -> String {
        std::thread::sleep(Duration::from_millis(600));
        let left = lock(&self.state).left.take();
        let mut said = t!("Could not control the browser: {error}");
        if let Some(left) = left {
            said += &t!(". It quit right after opening ({left})");
        }
        let free = crate::os::volume(&self.paths.home).map_or(u64::MAX, |v| v.free) >> 20;
        if free < 1024 {
            said += &t!(". This machine has only {free} MB of free disk space, and Chrome needs more");
        }
        said
    }

    pub fn quit(&self) {
        let running = lock(&self.state).running.take();
        if let Some(mut running) = running {
            // Đóng tử tế để Chrome kịp ghi cookie, không thì mất đăng nhập.
            running.pipe.send(None, "Browser.close", json!({}));
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(3) {
                if !matches!(running.child.try_wait(), Ok(None)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            let _ = running.child.kill();
            let _ = running.child.wait();
            self.tell();
        }
    }

    /// Chrome không báo khi tiêu đề đổi sau lúc tải, nên hỏi lại khi trang tải xong.
    fn refresh(&self, target: &str) {
        let page = {
            let state = lock(&self.state);
            // Plugin tự báo tên và địa chỉ, khỏi phải gắn bộ điều khiển vào trang chỉ để hỏi.
            let Some(running) = state.running.as_ref().filter(|r| r.own.is_none()) else { return };
            let Some(tab) = running.tabs.iter().find(|t| t.target == target) else { return };
            let Some(session) = tab.session.clone() else { return };
            Page {
                pipe: running.pipe.clone(),
                session,
                target: target.into(),
                hidden: running.hidden,
                own: false,
                driver: None,
            }
        };
        let Ok(found) = page.eval("[document.title, location.href]", None) else { return };
        let past = page.call("Page.getNavigationHistory", json!({})).unwrap_or_default();
        let at = past["currentIndex"].as_u64().unwrap_or(0) as usize;
        let count = past["entries"].as_array().map_or(0, Vec::len);
        // Trang trống lúc Chrome vừa mở không phải chỗ để quay về.
        let start = usize::from(past["entries"][0]["url"] == "about:blank");
        if let Some(tab) =
            lock(&self.state).running.as_mut().and_then(|r| r.tabs.iter_mut().find(|t| t.target == target))
        {
            (tab.title, tab.url) =
                (found[0].as_str().unwrap_or_default().into(), found[1].as_str().unwrap_or_default().into());
            (tab.more.back, tab.more.forward) = (at > start, at + 1 < count);
        }
        self.tell();
    }

    fn on_event(self: &Arc<Self>, session: Option<&str>, method: &str, params: &Value) {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let mut tell = false;
        let mut settle = false;
        let mut polish = false;
        let mut picture = None;
        {
            let state = &mut *lock(&self.state);
            let Some(running) = &mut state.running else { return };
            let pipe = running.pipe.clone();
            let index =
                session.and_then(|s| running.tabs.iter().position(|t| t.session.as_deref() == Some(s)));
            match method {
                "Target.targetCreated" | "Target.targetInfoChanged" | "Target.attachedToTarget" => {
                    let info = &params["targetInfo"];
                    if info["type"] != "page" || text(&info["url"]).starts_with("devtools:") {
                        return;
                    }
                    let id = text(&info["targetId"]);
                    if let Some(own) = &mut running.own
                        && method == "Target.targetCreated"
                        && let Some(mine) =
                            own.agent.values_mut().find(|a| a.last().is_some_and(|a| info["openerId"] == **a))
                    {
                        mine.push(id.clone());
                    }
                    let at = running.tabs.iter().position(|t| t.target == id).unwrap_or_else(|| {
                        running.tabs.push(Tab {
                            target: id,
                            session: None,
                            title: String::new(),
                            url: String::new(),
                            loading: false,
                            logs: VecDeque::new(),
                            view: (1280., 800.),
                            more: TabMore::default(),
                        });
                        // Trang vừa mở (kể cả do bấm liên kết) là trang đang xem. Plugin thì tự nói tab nào đang xem.
                        if running.own.is_none() {
                            running.active = running.tabs.len() - 1;
                        }
                        running.tabs.len() - 1
                    });
                    let tab = &mut running.tabs[at];
                    (tab.title, tab.url) = (text(&info["title"]), text(&info["url"]));
                    if method == "Target.attachedToTarget" && running.own.is_some() {
                        running.tabs[at].session = Some(text(&params["sessionId"]));
                    } else if method == "Target.attachedToTarget" {
                        let own = text(&params["sessionId"]);
                        for domain in ["Page.enable", "Runtime.enable", "Log.enable"] {
                            pipe.send(Some(&own), domain, json!({}));
                        }
                        pipe.send(
                            Some(&own),
                            "Page.addScriptToEvaluateOnNewDocument",
                            json!({ "source": PAGE, "worldName": "x-agents" }),
                        );
                        // Cửa sổ do `window.open` mở ra đứng chờ lời này, và trang mở ra nó cũng treo theo.
                        pipe.send(Some(&own), "Runtime.runIfWaitingForDebugger", json!({}));
                        tab.session = Some(own);
                        cast(running, state.watch.as_mut());
                    }
                    // Plugin sẽ nói thêm tab này của chỗ nào ngay sau đó; báo sớm thì app đặt nhầm chỗ.
                    tell = running.own.is_none();
                }
                "Target.targetDestroyed" | "Target.targetCrashed" => {
                    let Some(at) = running.tabs.iter().position(|t| params["targetId"] == *t.target) else {
                        return;
                    };
                    running.tabs.remove(at);
                    if running.active >= at && running.active > 0 {
                        running.active -= 1;
                    }
                    if let Some(own) = &mut running.own {
                        for mine in own.agent.values_mut() {
                            mine.retain(|a| params["targetId"] != **a);
                        }
                    }
                    cast(running, state.watch.as_mut());
                    tell = true;
                }
                "XAgents.state" => {
                    running.told(params);
                    tell = true;
                }
                "XAgents.log" => {
                    let Some(at) = index else { return };
                    let logs = &mut running.tabs[at].logs;
                    logs.push_back(text(&params["line"]).chars().take(1000).collect());
                    if logs.len() > LOG_LINES {
                        logs.pop_front();
                    }
                }
                "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                    let Some(at) = index else { return };
                    // Chỉ khung chính; quảng cáo tải mãi không xong thì mặc nó.
                    if params["frameId"] == *running.tabs[at].target {
                        running.tabs[at].loading = method == "Page.frameStartedLoading";
                        tell = true;
                        if !running.tabs[at].loading {
                            // Có agent dùng trang lúc bạn đang gõ chỗ khác: trang vẫn phải nghĩ là mình được chọn,
                            // không thì ô soạn thảo và nút chép của nhiều trang không chạy. Bật trước khi trang
                            // tải xong thì Chrome 1 trong 3 lần làm sập trang.
                            let on = json!({ "enabled": true });
                            pipe.send(session, "Emulation.setFocusEmulationEnabled", on);
                            let (this, target) = (self.clone(), running.tabs[at].target.clone());
                            std::thread::spawn(move || this.refresh(&target));
                        }
                    }
                }
                // Trang tự đổi địa chỉ mà không tải lại, như phần lớn trang viết bằng React.
                "Page.navigatedWithinDocument" => {
                    let Some(at) = index.filter(|&at| params["frameId"] == *running.tabs[at].target) else {
                        return;
                    };
                    let (this, target) = (self.clone(), running.tabs[at].target.clone());
                    std::thread::spawn(move || this.refresh(&target));
                }
                "Page.frameNavigated" if params["frame"]["parentId"].is_null() => {
                    if let Some(at) = index {
                        running.tabs[at].logs.clear();
                    }
                }
                "Runtime.consoleAPICalled" | "Runtime.exceptionThrown" | "Log.entryAdded" => {
                    let Some(at) = index else { return };
                    let line = match method {
                        "Runtime.consoleAPICalled" => {
                            let show = |a: &Value| match &a["value"] {
                                Value::Null => text(&a["description"]),
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            };
                            let args = params["args"].as_array().into_iter().flatten().map(show);
                            format!("{}: {}", text(&params["type"]), args.collect::<Vec<_>>().join(" "))
                        }
                        "Runtime.exceptionThrown" => {
                            let d = &params["exceptionDetails"];
                            let what = d["exception"]["description"].as_str().or(d["text"].as_str());
                            format!("exception: {}", what.unwrap_or_default())
                        }
                        _ => {
                            let e = &params["entry"];
                            format!("{}: {} {}", text(&e["level"]), text(&e["text"]), text(&e["url"]))
                        }
                    };
                    let logs = &mut running.tabs[at].logs;
                    logs.push_back(line.chars().take(1000).collect());
                    if logs.len() > LOG_LINES {
                        logs.pop_front();
                    }
                }
                "Page.javascriptDialogOpening" => {
                    // Hộp thoại chặn cả trang. Báo tin thì đồng ý, hỏi lại thì từ chối, và ghi vào nhật ký.
                    let accept = matches!(params["type"].as_str(), Some("alert" | "beforeunload"));
                    pipe.send(session, "Page.handleJavaScriptDialog", json!({ "accept": accept }));
                    if let Some(at) = index {
                        let answer = if accept { "accepted" } else { "dismissed" };
                        running.tabs[at].logs.push_back(format!(
                            "dialog ({}, {answer}): {}",
                            text(&params["type"]),
                            text(&params["message"])
                        ));
                    }
                }
                "Page.screencastFrame" => {
                    let (Some(at), Some(watch)) = (index, &mut state.watch) else { return };
                    let meta = &params["metadata"];
                    if let (Some(w), Some(h)) = (meta["deviceWidth"].as_f64(), meta["deviceHeight"].as_f64())
                    {
                        running.tabs[at].view = (w, h - meta["offsetTop"].as_f64().unwrap_or(0.));
                    }
                    let frame = params["sessionId"].as_u64().unwrap_or(0);
                    let data = params["data"].as_str().unwrap_or_default();
                    let coarse = running.own.is_none() && !watch.low && watch.is_coarse(data, running.scale);
                    let print = coarse.then(|| print(data));
                    if coarse && watch.rough == print {
                        // Chụp hình cũng làm Chrome gửi lại đúng hình thô vừa rồi: gửi đi thì hình nét bị thay mất.
                        return pipe.send(session, "Page.screencastFrameAck", json!({ "sessionId": frame }));
                    }
                    watch.rough = print;
                    let moving = watch.last.elapsed() < MOVING;
                    watch.last = Instant::now();
                    watch.empty = false;
                    watch.in_flight += 1;
                    watch.sent.push_back(watch.last);
                    polish = coarse && !std::mem::replace(&mut watch.polishing, true);
                    picture = Some((watch.watcher, data.to_owned()));
                    if watch.in_flight < MAX_IN_FLIGHT {
                        pipe.send(session, "Page.screencastFrameAck", json!({ "sessionId": frame }));
                    } else {
                        watch.held.extend(session.map(|s| (s.to_owned(), frame)));
                        settle = !std::mem::replace(&mut watch.behind, true);
                        if moving && !watch.low && watch.lag() > SLOW && running.own.is_none() {
                            watch.low = true;
                            cast(running, Some(watch));
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some((watcher, data)) = picture
            && let Ok(jpeg) = base64::engine::general_purpose::STANDARD.decode(data)
        {
            self.host.picture(watcher, jpeg);
        }
        if settle {
            let browser = self.clone();
            std::thread::spawn(move || browser.settle_picture());
        }
        if polish {
            let browser = self.clone();
            std::thread::spawn(move || browser.polish_picture());
        }
        self.chase();
        if tell {
            self.tell();
        }
    }

    /// Bắt đầu gửi hình cho `watcher`; người xem mới thay người cũ.
    pub fn watch(self: &Arc<Self>, watcher: u64, width: u32, height: u32, scale: f32, tab: Option<String>) {
        {
            let state = &mut *lock(&self.state);
            state.scale = Some(scale.clamp(1., 4.));
            state.watch = Some(Watch::new(watcher, width, height, scale, tab));
            if let Some(running) = &state.running {
                cast(running, state.watch.as_mut());
            }
        }
        self.chase();
    }

    /// Cỡ của khung đang xem thẳng một tab ở máy này.
    pub fn size(&self, tab: &str, width: u32, height: u32, scale: f32) {
        if let Some(running) = &lock(&self.state).running {
            own::size(running, tab, width, height, scale);
        }
    }

    /// `tab`: chỉ thôi nếu đang xem đúng tab đó.
    pub fn unwatch(&self, watcher: u64, tab: Option<&String>) {
        let state = &mut *lock(&self.state);
        let mine = |w: &Watch| w.watcher == watcher && (tab.is_none() || w.tab.as_ref() == tab);
        if state.watch.as_ref().is_some_and(mine) {
            let was = state.watch.take().and_then(|w| w.tab);
            if let Some(running) = &state.running {
                if running.own.is_some() {
                    return running.pipe.send(was.as_deref(), "Page.stopScreencast", json!({}));
                }
                for session in running.tabs.iter().filter_map(|t| t.session.as_deref()) {
                    running.pipe.send(Some(session), "Page.stopScreencast", json!({}));
                    if !running.hidden && !running.sized {
                        // Không ai xem trong app nữa: trả trang về đúng cỡ cửa sổ thật của nó.
                        running.pipe.send(Some(session), "Emulation.clearDeviceMetricsOverride", json!({}));
                    }
                }
            }
        }
    }

    /// Bên xem đã nhận một hình.
    pub fn seen(&self, watcher: u64) {
        let state = &mut *lock(&self.state);
        let Some(watch) = state.watch.as_mut().filter(|w| w.watcher == watcher) else { return };
        watch.in_flight = watch.in_flight.saturating_sub(1);
        watch.sent.pop_front();
        if let (Some((session, frame)), Some(running)) = (watch.held.pop_front(), &state.running) {
            running.pipe.send(Some(&session), "Page.screencastFrameAck", json!({ "sessionId": frame }));
        }
    }

    /// Chrome không gửi được hình đủ nét thì chờ trang đứng yên rồi chụp một hình thay vào.
    fn polish_picture(&self) {
        loop {
            std::thread::sleep(STILL / 4);
            let (pipe, session, last) = {
                let state = &mut *lock(&self.state);
                let (Some(watch), Some(running)) = (&mut state.watch, &state.running) else { return };
                if watch.last.elapsed() < STILL / 2 {
                    continue;
                }
                // Từ đây hình nào tới nữa là trang lại chuyển động, lần đó sẽ tự chụp lại.
                watch.polishing = false;
                let Some(session) = running.tabs.get(running.active).and_then(|t| t.session.clone()) else {
                    return;
                };
                (running.pipe.clone(), session, watch.last)
            };
            let params = json!({ "format": "jpeg", "quality": 88, "optimizeForSpeed": true });
            let Ok(shot) = pipe.call_for(Some(&session), "Page.captureScreenshot", params, 10) else {
                return;
            };
            let data = shot["data"].as_str().unwrap_or_default();
            let Ok(jpeg) = base64::engine::general_purpose::STANDARD.decode(data) else { return };
            let watcher = {
                let state = &mut *lock(&self.state);
                let Some(watch) = state.watch.as_mut().filter(|w| w.last == last) else { return };
                watch.in_flight += 1;
                watch.sent.push_back(Instant::now());
                watch.watcher
            };
            return self.host.picture(watcher, jpeg);
        }
    }

    /// Có lúc Chrome nhận lời xin mà không gửi hình nào, thường là khi trang đang chuyển từ trống sang trang
    /// thật. Trang đứng yên thì không có hình thứ hai, nên phải xin lại tới khi có.
    fn chase(self: &Arc<Self>) {
        match &mut lock(&self.state).watch {
            Some(watch) if watch.empty && !watch.chased => watch.chased = true,
            _ => return,
        }
        let browser = self.clone();
        std::thread::spawn(move || {
            for wait in [400, 800, 1600, 3000, 3000] {
                std::thread::sleep(Duration::from_millis(wait));
                let state = &mut *lock(&browser.state);
                match (&mut state.watch, &state.running) {
                    (Some(watch), Some(running)) if watch.empty => cast(running, Some(watch)),
                    _ => break,
                }
            }
            if let Some(watch) = &mut lock(&browser.state).watch {
                watch.chased = false;
            }
        });
    }

    /// Chờ trang đứng yên rồi xin lại một hình, đủ nét. Chrome bỏ qua những hình tới lúc nó đang phải chờ,
    /// nên không xin lại thì màn hình có thể dừng ở trạng thái cũ.
    fn settle_picture(&self) {
        loop {
            std::thread::sleep(STILL / 4);
            let state = &mut *lock(&self.state);
            let (Some(watch), Some(running)) = (&mut state.watch, &state.running) else { return };
            if !watch.behind {
                return;
            }
            let quiet = watch.last.elapsed();
            // Quá một giây mà vẫn thiếu lời báo nhận thì lời đó đã lạc, đừng chờ nữa.
            if (watch.in_flight == 0 && quiet > STILL) || quiet > Duration::from_secs(1) {
                (watch.behind, watch.low, watch.in_flight) = (false, false, 0);
                watch.sent.clear();
                return cast(running, Some(watch));
            }
        }
    }

    pub fn input(&self, input: Input, tab: Option<String>) {
        let state = lock(&self.state);
        let Some(running) = &state.running else { return };
        let aim = Aim { who: Who::Person, tab, ..Aim::default() };
        let Some(tab) = running.aim(&aim).and_then(|at| running.tabs.get(at)) else { return };
        // Plugin tự biết trang rộng bao nhiêu, nên chỉ cần nói bấm ở mấy phần của trang.
        let part = running.own.is_some();
        let (session, (w, h)) = (tab.session.as_deref(), if part { (1., 1.) } else { tab.view });
        let send = |method: &str, params: Value| running.pipe.send(session, method, params);
        match input {
            Input::Mouse { kind, x, y, button, clicks, modifiers } => {
                let name = match button {
                    MouseButton::None => "none",
                    MouseButton::Left => "left",
                    MouseButton::Middle => "middle",
                    MouseButton::Right => "right",
                };
                let bits = match button {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 4,
                    MouseButton::None => 0,
                };
                let (kind, buttons) = match kind {
                    MouseKind::Move => ("mouseMoved", bits),
                    MouseKind::Down => ("mousePressed", bits),
                    MouseKind::Up => ("mouseReleased", 0),
                };
                send(
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": kind, "x": f64::from(x) * w, "y": f64::from(y) * h, "button": name,
                        "buttons": buttons, "clickCount": clicks, "modifiers": modifiers, "part": part,
                    }),
                );
            }
            Input::Wheel { x, y, dx, dy, modifiers } => send(
                "Input.dispatchMouseEvent",
                json!({
                    "type": "mouseWheel", "x": f64::from(x) * w, "y": f64::from(y) * h,
                    "deltaX": dx, "deltaY": dy, "modifiers": modifiers, "part": part,
                }),
            ),
            Input::Key { down, key, modifiers } => {
                send("Input.dispatchKeyEvent", key_event(&key, down, modifiers));
            }
            Input::Text { text } => send("Input.insertText", json!({ "text": text, "typed": part })),
            Input::Compose { text } if running.own.is_some() => {
                send("XAgents.compose", json!({ "text": text }));
            }
            // Chrome của máy chỉ nhận chữ đã ghép xong.
            Input::Compose { .. } => {}
        }
    }

    pub fn run(self: &Arc<Self>, action: Action, aim: &Aim) -> Result<Answer, String> {
        let text = |t: String| Ok(Answer::Text(t));
        // Hộp thoại chặn cả trang: nói ngay, thay vì để lệnh chờ hết giờ.
        if aim.who == Who::Agent && !matches!(action, Action::Answer { .. } | Action::Quit | Action::Tabs) {
            self.blocked(aim)?;
        }
        match action {
            Action::Quit => {
                self.quit();
                return text("closed".into());
            }
            Action::Script { code, seconds } => return self.script(&code, aim, seconds),
            Action::Window { show } => {
                let state = self.state();
                let url = state.tabs.get(state.active).map(|t| t.url.clone()).unwrap_or_default();
                self.quit();
                return self.run(Action::Open { url, new_tab: false, hidden: Some(!show) }, aim);
            }
            Action::Open { url, new_tab, hidden } => {
                let fresh = !self.is_running();
                self.start(hidden)?;
                if url.is_empty() {
                    // Khung của tab này vừa hiện: phải có trang cho nó.
                    if self.is_own() && aim.tab.is_some() {
                        self.tab_for(new_tab, aim)?;
                        return text(String::new());
                    }
                    return text(self.describe(aim));
                }
                let url = if url.contains("://") || url.starts_with("about:") || url.starts_with("data:") {
                    url
                } else {
                    // Gõ trống không như trong thanh địa chỉ.
                    let local =
                        ["localhost", "127.", "192.168.", "10.", "[::1]"].iter().any(|p| url.starts_with(p));
                    format!("{}://{url}", if local { "http" } else { "https" })
                };
                if self.is_own() {
                    self.open_own(&url, new_tab, aim)?;
                    let _lease = self.lead(aim);
                    self.settle(aim);
                    return text(self.describe(aim));
                }
                if new_tab && !fresh {
                    let before = self.state().tabs.len();
                    self.pipe()?.call(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
                    self.until(5, |s| s.tabs.len() > before);
                }
                let page = self.page(aim)?;
                let _lease = self.lead(aim);
                let went = page.call("Page.navigate", json!({ "url": url }))?;
                if let Some(why) = went["errorText"].as_str() {
                    return Err(format!("{url}: {why}"));
                }
                self.settle(aim);
                return text(self.describe(aim));
            }
            // Chưa mở mà đã đóng tab: chỉ cần quên nó đi, đừng mở cả trình duyệt lên.
            Action::CloseTab if !self.is_running() => {
                if let Some(tab) = &aim.tab {
                    own::forget(&self.paths, tab);
                }
                return text("closed".into());
            }
            // Chưa có trang của mình thì vẫn chọn được một trang có sẵn.
            Action::Tab { index } if self.is_running() => {
                {
                    let state = &mut *lock(&self.state);
                    let running = state.running.as_mut().ok_or(t!("Chrome was closed"))?;
                    let at = index.checked_sub(1).filter(|&i| i < running.tabs.len());
                    let at = at.ok_or_else(|| t!("There is no page {index}"))?;
                    if let Some(own) = &mut running.own {
                        let target = running.tabs[at].target.clone();
                        own.agent.insert(aim.place.clone(), vec![target]);
                    }
                    running.active = at;
                    let target = running.tabs[running.active].target.clone();
                    running.pipe.send(None, "Target.activateTarget", json!({ "targetId": target }));
                    cast(running, state.watch.as_mut());
                }
                self.tell();
                return text(self.describe(aim));
            }
            // Những việc không thuộc về trang nào.
            Action::Tabs
            | Action::Suggest { .. }
            | Action::History { .. }
            | Action::Forget { .. }
            | Action::File { .. }
                if self.is_own() =>
            {
                return self.run_app(action, aim);
            }
            _ if !self.is_running() => {
                return Err(t!("The browser is not open. Use: x-agents web open <address>").into());
            }
            _ => {}
        }
        let mut page = self.page(aim)?;
        let led = aim.who == Who::Agent && !self.is_mine(&page.target);
        let _lease = led.then(|| self.drive(&page.target));
        page.driver = led.then(|| self.clone());
        if aim.who == Who::Agent && self.is_mine(&page.target) {
            let free = matches!(&action, Action::Do { what, .. } if ["snapshot", "notes", "get"].contains(&what.as_str()));
            if !free && !matches!(action, Action::Shot { .. } | Action::Console) {
                return Err(MINE.into());
            }
        }
        let own = |method: &str, params: Value| {
            if page.own { page.call(method, params) } else { Err(needs_plugin().into()) }
        };
        match action {
            Action::Open { .. }
            | Action::Window { .. }
            | Action::Quit
            | Action::Script { .. }
            | Action::Tab { .. } => {
                unreachable!("handled above")
            }
            Action::Snapshot => self.more(&page, aim, "snapshot", &json!({})),
            Action::Click { item } => {
                page.click(&item)?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Type { item, text: words, enter } => {
                if page.ask_of("kind", &item, json!([]))? == "select" {
                    return text(format!("chose {}", string(page.ask_of("choose", &item, json!([words]))?)));
                }
                page.click(&item)?;
                page.ask_of("clear", &item, json!([]))?;
                if words.is_empty() {
                    page.press("Backspace")?;
                } else {
                    page.insert(&words)?;
                }
                if enter {
                    page.press("Enter")?;
                    self.settle(aim);
                }
                text(self.describe(aim))
            }
            Action::Key { key } => {
                page.press(&key)?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Scroll { by } => page
                .eval(&format!("window.scrollBy({{top:{by},behavior:'instant'}}); Math.round(scrollY)"), None)
                .and_then(|v| text(format!("scrolled to {v}"))),
            Action::Wait { text: wanted, gone, seconds } => {
                let start = Instant::now();
                loop {
                    // Đang chuyển trang thì hỏi không được: coi như chưa thấy.
                    let there = page.ask("has", json!([wanted])).ok().and_then(|v| v.as_bool());
                    if there == Some(!gone) {
                        return text(if gone { "gone".into() } else { "found".into() });
                    }
                    if start.elapsed() > Duration::from_secs(seconds) {
                        let what = if gone { "still there" } else { "not found" };
                        return Err(format!("\"{wanted}\" {what} after {seconds} s"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            Action::Shot { full } => {
                let params = json!({ "format": "png", "captureBeyondViewport": full });
                let params = if full {
                    let size = page.call("Page.getLayoutMetrics", json!({}))?["cssContentSize"].clone();
                    let (w, h) =
                        (size["width"].as_f64().unwrap_or(1280.), size["height"].as_f64().unwrap_or(800.));
                    let clip = json!({ "x": 0, "y": 0, "width": w, "height": h.min(16000.), "scale": 1 });
                    json!({ "format": "png", "captureBeyondViewport": true, "clip": clip })
                } else {
                    params
                };
                let shot = page.call("Page.captureScreenshot", params)?;
                let data = shot["data"].as_str().unwrap_or_default();
                let bytes =
                    base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
                Ok(Answer::Picture(bytes))
            }
            Action::Do { what, args } => self.more(&page, aim, &what, &args),
            Action::Eval { code, seconds } => {
                text(string(page.eval_for(&code, None, seconds.unwrap_or(120))?))
            }
            Action::Console => {
                let state = lock(&self.state);
                let logs = state.running.as_ref().and_then(|r| r.tabs.get(r.aim(aim)?)).map(|t| &t.logs);
                let all: Vec<_> = logs.into_iter().flatten().cloned().collect();
                text(if all.is_empty() { "(nothing logged)".into() } else { all.join("\n") })
            }
            Action::Upload { item, files } => {
                if let Some(gone) = files.iter().find(|f| !f.is_file()) {
                    return Err(t!("There is no file {}", gone.display()));
                }
                let (at, item) = item.place()?;
                let world = page.world(at)?;
                let found = page.call_in(
                    at,
                    "Runtime.evaluate",
                    json!({ "expression": format!("__x_agents.element({})", json!(item)), "contextId": world }),
                )?;
                let object = found["result"]["objectId"]
                    .as_str()
                    .ok_or(t!("There is no such item, take a new snapshot"))?;
                page.call_in(at, "DOM.setFileInputFiles", json!({ "files": files, "objectId": object }))?;
                text("uploaded".into())
            }
            Action::Size { width: 0, .. } | Action::Size { height: 0, .. } => {
                page.call("Emulation.clearDeviceMetricsOverride", json!({}))?;
                self.sized(false);
                text("window size".into())
            }
            Action::Size { width, height } => {
                let phone = width < 600;
                let params =
                    json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": phone });
                page.call("Emulation.setDeviceMetricsOverride", params)?;
                self.sized(true);
                text(format!("{width}x{height}"))
            }
            Action::Back | Action::Forward => {
                let history = page.call("Page.getNavigationHistory", json!({}))?;
                let step = if matches!(action, Action::Back) { -1 } else { 1 };
                let at = history["currentIndex"].as_i64().unwrap_or(0) + step;
                let entry = usize::try_from(at)
                    .ok()
                    .and_then(|at| history["entries"].get(at))
                    .ok_or(t!("No more pages"))?;
                page.call("Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] }))?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Reload => {
                page.call("Page.reload", json!({}))?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Tabs => text(self.list(aim)),
            Action::Answer { id, yes, text: words } => {
                let id = {
                    let state = lock(&self.state);
                    let own = state.running.as_ref().and_then(|r| r.own.as_ref()).ok_or(needs_plugin())?;
                    let mine = |a: &&WebAsk| a.tab == page.target;
                    let ask = own.asks.iter().rev().find(mine).map(|a| a.id);
                    id.or(ask).ok_or(t!("The page is not asking anything"))?
                };
                page.pipe.call(None, "XAgents.answer", json!({ "id": id, "yes": yes, "text": words }))?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Hover { item } => {
                let at = page.point(&item)?;
                page.show(at, false);
                page.mouse("mouseMoved", at, "none", 0)?;
                self.settle(aim);
                text(self.describe(aim))
            }
            Action::Pdf { file } => {
                if page.own {
                    page.call("XAgents.pdf", json!({ "path": file }))?;
                } else {
                    let made = page.call("Page.printToPDF", json!({ "printBackground": true }))?;
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(made["data"].as_str().unwrap_or_default())
                        .map_err(|e| e.to_string())?;
                    std::fs::write(&file, bytes)
                        .map_err(|e| t!("Could not write {}: {e}", file.display()))?;
                }
                text(file.display().to_string())
            }
            Action::Find { text: words, back } => {
                own("XAgents.find", json!({ "text": words, "back": back })).and_then(|_| text(String::new()))
            }
            Action::Zoom { by } => own("XAgents.zoom", json!({ "by": by })).and_then(|_| text(String::new())),
            Action::Edit { what } => {
                own("XAgents.edit", json!({ "do": what })).and_then(|_| text(String::new()))
            }
            Action::CopyImage { x, y } => {
                own("XAgents.copyImage", json!({ "x": x, "y": y })).and_then(|_| text(String::new()))
            }
            Action::Save { url } => {
                own("XAgents.save", json!({ "url": url })).and_then(|_| text(String::new()))
            }
            Action::Inspect { at } => {
                let (x, y) = at.unwrap_or((-1, -1));
                own("XAgents.inspect", json!({ "x": x, "y": y })).and_then(|_| text(String::new()))
            }
            Action::Mute => own("XAgents.mute", json!({})).and_then(|_| text(String::new())),
            Action::Ads { all } => {
                own("XAgents.ads", json!({ "all": all })).and_then(|_| text(String::new()))
            }
            Action::Stop => page.call("Page.stopLoading", json!({})).and_then(|_| text(String::new())),
            Action::HardReload => own("XAgents.hard", json!({})).and_then(|_| text(String::new())),
            Action::File { .. } | Action::Suggest { .. } | Action::History { .. } | Action::Forget { .. } => {
                Err(needs_plugin().into())
            }
            Action::CloseTab => {
                let state = self.state();
                if state.tabs.len() <= 1 && !page.own {
                    self.quit();
                    return text("closed".into());
                }
                self.pipe()?.call(None, "Target.closeTarget", json!({ "targetId": page.target }))?;
                let gone = |s: &WebState| page.own || s.tabs.len() < state.tabs.len();
                self.until(5, gone);
                text(self.describe(aim))
            }
        }
    }

    /// Việc của cả plugin, không của riêng trang nào.
    fn run_app(&self, action: Action, aim: &Aim) -> Result<Answer, String> {
        let call = |method: &str, params: Value| self.pipe()?.call(None, method, params);
        Ok(Answer::Text(match action {
            Action::Suggest { text } => call("XAgents.suggest", json!({ "text": text }))?.to_string(),
            Action::History { most } => call("XAgents.history", json!({ "most": most }))?.to_string(),
            Action::Forget { history, cookies } => {
                call("XAgents.forget", json!({ "history": history, "cookies": cookies }))?;
                "done".into()
            }
            Action::File { id, what } => {
                call("XAgents.file", json!({ "id": id, "do": what }))?;
                String::new()
            }
            _ => self.list(aim),
        }))
    }

    fn list(&self, aim: &Aim) -> String {
        let at = lock(&self.state).running.as_ref().and_then(|r| r.aim(aim));
        let tabs = self.state().tabs;
        let line = |(i, t): (usize, &WebTab)| {
            let mark = if Some(i) == at { "*" } else { " " };
            format!("{mark} {}  {}  {}", i + 1, t.title, t.url)
        };
        tabs.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
    }

    fn describe(&self, aim: &Aim) -> String {
        if let Ok(page) = self.page(aim) {
            self.refresh(&page.target);
        }
        let Some(at) = lock(&self.state).running.as_ref().and_then(|r| r.aim(aim)) else {
            return String::new();
        };
        let state = self.state();
        let tab = state.tabs.get(at).cloned().unwrap_or_default();
        let ask = state.asks.iter().find(|a| a.tab == tab.id && aim.who == Who::Agent);
        let ask = ask.map(|a| format!("\n(the page asks, {}: {} — use `dialog yes|no`)", a.kind, a.text));
        let more = if state.tabs.len() > 1 {
            format!("\n(tab {} of {})", at + 1, state.tabs.len())
        } else {
            String::new()
        };
        let error = if tab.more.error.is_empty() { String::new() } else { format!("\n({})", tab.more.error) };
        format!("{}\n{}{more}{error}{}", tab.title, tab.url, ask.unwrap_or_default())
    }

    /// Lệnh mở trang cũng là đang lái trang đó.
    fn lead(self: &Arc<Self>, aim: &Aim) -> Option<drive::Lease> {
        let page = self.page(aim).ok().filter(|_| aim.who == Who::Agent)?;
        Some(self.drive(&page.target))
    }

    fn sized(&self, sized: bool) {
        let state = &mut *lock(&self.state);
        if let Some(running) = &mut state.running {
            running.sized = sized;
            cast(running, state.watch.as_mut());
        }
    }

    fn pipe(&self) -> Result<Arc<Pipe>, String> {
        lock(&self.state)
            .running
            .as_ref()
            .map(|r| r.pipe.clone())
            .ok_or_else(|| t!("Chrome was closed").into())
    }

    fn is_own(&self) -> bool {
        lock(&self.state).running.as_ref().is_some_and(|r| r.own.is_some())
    }

    /// Có hộp thoại đang chờ ở trang agent dùng.
    fn blocked(&self, aim: &Aim) -> Result<(), String> {
        let state = lock(&self.state);
        let Some(running) = &state.running else { return Ok(()) };
        let (Some(own), Some(tab)) = (&running.own, running.aim(aim).and_then(|at| running.tabs.get(at)))
        else {
            return Ok(());
        };
        let dialog = |a: &&WebAsk| a.tab == tab.target && !matches!(&*a.kind, "quyen");
        match own.asks.iter().find(dialog) {
            Some(a) => Err(format!(
                "The page is waiting on a dialog ({}): {}\nAnswer it with: x-agents web dialog yes|no [text]",
                a.kind, a.text
            )),
            None => Ok(()),
        }
    }

    /// Tab cho lệnh này; chưa có thì mở. Agent có tab riêng ở mỗi thư mục, không đè lên trang bạn đang xem.
    fn tab_for(&self, new_tab: bool, aim: &Aim) -> Result<String, String> {
        let (pipe, here) = {
            let state = lock(&self.state);
            let running = state.running.as_ref().ok_or(t!("The browser was closed"))?;
            let here = running.aim(aim).filter(|_| !new_tab || aim.tab.is_some());
            (running.pipe.clone(), here.map(|at| running.tabs[at].target.clone()))
        };
        if let Some(target) = here {
            return Ok(target);
        }
        let quiet = aim.who == Who::Agent;
        let params = json!({ "id": aim.tab, "place": aim.place, "background": quiet });
        let made = pipe.call(None, "Target.createTarget", params)?;
        let target = made["targetId"].as_str().unwrap_or_default().to_owned();
        if quiet && let Some(own) = lock(&self.state).running.as_mut().and_then(|r| r.own.as_mut()) {
            own.agent.insert(aim.place.clone(), vec![target.clone()]);
        }
        Ok(target)
    }

    fn open_own(&self, url: &str, new_tab: bool, aim: &Aim) -> Result<(), String> {
        let target = self.tab_for(new_tab, aim)?;
        if aim.who == Who::Agent && self.is_mine(&target) {
            return Err(MINE.into());
        }
        let pipe = self.pipe()?;
        let went = pipe.call(Some(&target), "Page.navigate", json!({ "url": url }))?;
        match went["errorText"].as_str() {
            // Địa chỉ của một file tải về: trang không đổi, file đã bắt đầu tải.
            None | Some("net::ERR_ABORTED") => Ok(()),
            Some(why) => Err(format!("{url}: {why}")),
        }
    }

    fn page(&self, aim: &Aim) -> Result<Page, String> {
        let state = lock(&self.state);
        let running = state.running.as_ref().ok_or(t!("Chrome was closed"))?;
        let none = t!("No page is open here. Use: x-agents web open <address>");
        let tab = running.aim(aim).and_then(|at| running.tabs.get(at)).ok_or(none)?;
        let session = tab.session.clone().ok_or(t!("This page is not ready yet, try again"))?;
        Ok(Page {
            pipe: running.pipe.clone(),
            session,
            target: tab.target.clone(),
            hidden: running.hidden,
            own: running.own.is_some(),
            driver: None,
        })
    }

    /// Người dùng đang tự lái trang này.
    fn is_mine(&self, target: &str) -> bool {
        self.state().tabs.iter().any(|t| t.id == target && t.more.mine)
    }

    fn until(&self, seconds: u64, ready: impl Fn(&WebState) -> bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) && !ready(&self.state()) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Chờ trang yên: cho nó một nhịp để bắt đầu tải, rồi đợi tải xong.
    fn settle(&self, aim: &Aim) {
        let at = || lock(&self.state).running.as_ref().and_then(|r| r.aim(aim));
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(60) {
            std::thread::sleep(Duration::from_millis(5));
            if at().and_then(|at| self.state().tabs.get(at).map(|t| t.loading)) == Some(true) {
                break;
            }
        }
        self.until(15, |s| {
            let tab = at().and_then(|at| s.tabs.get(at));
            tab.is_none_or(|t| !t.loading || s.asks.iter().any(|a| a.tab == t.id))
        });
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Dấu của một hình, để biết hai hình có giống hệt nhau không.
fn print(data: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    data.hash(&mut hash);
    hash.finish()
}

/// Chỉ trang đang xem được gửi hình.
fn cast(running: &Running, watch: Option<&mut Watch>) {
    let Some(watch) = watch else { return };
    if running.own.is_some() {
        watch.held.clear();
        return own::show(running, watch);
    }
    // Bắt đầu lại thì Chrome quên những hình cũ; bên xem thì vẫn sẽ báo nhận chúng.
    watch.held.clear();
    watch.empty = true;
    for (i, tab) in running.tabs.iter().enumerate() {
        let Some(session) = tab.session.as_deref() else { continue };
        running.pipe.send(Some(session), "Page.stopScreencast", json!({}));
        if i == running.active {
            // Trang lấy luôn cỡ của khung xem, từng điểm ảnh khớp nhau thì chữ mới nét. Kể cả khi Chrome có cửa
            // sổ thật: hình co từ cửa sổ đó về khung thì chữ nào cũng nhoè.
            if !running.sized {
                let side = |px: u32| (px as f32 / watch.scale).round();
                let size = json!({
                    "width": side(watch.width), "height": side(watch.height),
                    "deviceScaleFactor": watch.scale, "mobile": false,
                });
                running.pipe.send(Some(session), "Emulation.setDeviceMetricsOverride", size);
            }
            let (quality, part) = if watch.low { (50, 2) } else { (88, 1) };
            let params = json!({
                "format": "jpeg", "quality": quality, "everyNthFrame": 1,
                "maxWidth": watch.width / part, "maxHeight": watch.height / part,
                // Chrome cũ không biết mục này và bỏ qua nó; khi đó đã có `settle_picture`.
                "sendLastFrame": true,
            });
            running.pipe.send(Some(session), "Page.startScreencast", params);
        }
    }
}

fn string(value: Value) -> String {
    match value {
        Value::String(s) => s,
        Value::Null => "undefined".into(),
        other => serde_json::to_string_pretty(&other).unwrap_or_default(),
    }
}

/// Chỗ chạy mã của ta ở từng trang, từng khung.
static WORLDS: Mutex<BTreeMap<(String, usize), Value>> = Mutex::new(BTreeMap::new());

struct Page {
    pipe: Arc<Pipe>,
    session: String,
    target: String,
    hidden: bool,
    /// Là trang của plugin Trình duyệt.
    own: bool,
    /// Có khi agent ra lệnh: để báo cho người xem nó trỏ vào đâu.
    driver: Option<Arc<Browser>>,
}

impl Page {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.pipe.call(Some(&self.session), method, params)
    }

    /// Gọi trong khung con số `frame`; 0 là chính trang này.
    fn call_in(&self, frame: usize, method: &str, params: Value) -> Result<Value, String> {
        if frame == 0 {
            return self.call(method, params);
        }
        self.call("XAgents.in", json!({ "frame": frame, "method": method, "params": params }))
    }

    /// Chỗ chạy mã của ta, tách khỏi mã của trang để hai bên không đụng nhau.
    fn world(&self, frame: usize) -> Result<Value, String> {
        let params = json!({ "frameId": self.target, "worldName": "x-agents" });
        let world = self.call_in(frame, "Page.createIsolatedWorld", params)?["executionContextId"].clone();
        self.eval_in(frame, PAGE, Some(&world), 30)?;
        lock(&WORLDS).insert((self.target.clone(), frame), world.clone());
        Ok(world)
    }

    fn ask(&self, name: &str, args: Value) -> Result<Value, String> {
        self.ask_in(0, name, args)
    }

    fn ask_in(&self, frame: usize, name: &str, args: Value) -> Result<Value, String> {
        let code = format!("__x_agents.{name}(...{args})");
        // Chỗ của lần trước thường vẫn còn: đỡ hai lượt đi về. Trang đã đổi thì nó mất, dựng lại.
        let known = lock(&WORLDS).get(&(self.target.clone(), frame)).cloned();
        if let Some(world) = known {
            match self.eval_in(frame, &code, Some(&world), 30) {
                Err(e) if e.contains("context") || e.contains("__x_agents") => {}
                done => return done,
            }
        }
        let world = self.world(frame)?;
        self.eval_in(frame, &code, Some(&world), 30)
    }

    /// Hỏi về một phần tử, ở khung nào thì hỏi khung đó.
    fn ask_of(&self, name: &str, item: &Item, more: Value) -> Result<Value, String> {
        let (frame, item) = item.place()?;
        let mut args = vec![json!(item)];
        args.extend(more.as_array().into_iter().flatten().cloned());
        self.ask_in(frame, name, Value::Array(args))
    }

    fn eval(&self, code: &str, world: Option<&Value>) -> Result<Value, String> {
        self.eval_in(0, code, world, 30)
    }

    fn eval_for(&self, code: &str, world: Option<&Value>, seconds: u64) -> Result<Value, String> {
        self.eval_in(0, code, world, seconds)
    }

    fn eval_in(
        &self,
        frame: usize,
        code: &str,
        world: Option<&Value>,
        seconds: u64,
    ) -> Result<Value, String> {
        match self.eval_once(frame, code, world, seconds, false) {
            // `await` ở ngoài cùng, hoặc khai lại một biến: chỉ kiểu bảng điều khiển mới hiểu. Kiểu đó lại không chờ
            // được một promise, nên không dùng ngay từ đầu.
            Err(e) if world.is_none() && e.starts_with("SyntaxError") => {
                self.eval_once(frame, code, world, seconds, true)
            }
            done => done,
        }
    }

    fn eval_once(
        &self,
        frame: usize,
        code: &str,
        world: Option<&Value>,
        seconds: u64,
        console: bool,
    ) -> Result<Value, String> {
        let mut params = json!({
            "expression": code, "returnByValue": true, "awaitPromise": true, "userGesture": true,
            "replMode": console,
        });
        if let Some(world) = world {
            params["contextId"] = world.clone();
        }
        let (method, params) = if frame == 0 {
            ("Runtime.evaluate", params)
        } else {
            ("XAgents.in", json!({ "frame": frame, "method": "Runtime.evaluate", "params": params }))
        };
        let done = self.pipe.call_for(Some(&self.session), method, params, seconds).map_err(|e| {
            if e.starts_with(pipe::silent()) {
                return format!("No answer after {seconds} s; the code may still be running in the page");
            }
            e
        })?;
        if let Some(problem) = done.get("exceptionDetails") {
            let what = problem["exception"]["description"].as_str().or(problem["text"].as_str());
            // Dòng đầu là lỗi, phần sau là dấu vết của mã nhúng.
            let what = what.unwrap_or(t!("error")).lines().next().unwrap_or_default();
            return Err(what.trim_start_matches("Error: ").to_owned());
        }
        let result = &done["result"];
        Ok(result.get("value").or(result.get("description")).cloned().unwrap_or(Value::Null))
    }

    fn click(&self, item: &Item) -> Result<(), String> {
        let at = self.point(item)?;
        if !self.hidden {
            // Cửa sổ phải ở trước thì một số trang mới nhận focus.
            self.pipe.send(Some(&self.session), "Page.bringToFront", json!({}));
        }
        self.press_at(at, "left", 1)
    }

    fn press(&self, key: &str) -> Result<(), String> {
        let (mut modifiers, mut name) = (0, key);
        // Dấu + ở cuối là chính phím +.
        while let Some((first, rest)) = name.split_once('+').filter(|(_, rest)| !rest.is_empty()) {
            modifiers |= match first.to_lowercase().as_str() {
                "alt" | "option" => 1,
                "control" | "ctrl" => 2,
                "meta" | "cmd" | "command" => 4,
                "shift" => 8,
                other => return Err(t!("Unknown key {other}")),
            };
            name = rest;
        }
        for down in [true, false] {
            self.call("Input.dispatchKeyEvent", key_event(name, down, modifiers))?;
        }
        Ok(())
    }
}

/// Sự kiện phím đủ mã để trang nhận như bàn phím thật.
fn key_event(key: &str, down: bool, modifiers: u8) -> Value {
    let named =
        |code: &str, number: u32, text: &str| (key.to_owned(), code.to_owned(), number, text.to_owned());
    let (key, code, number, text) = match key {
        "Enter" => named("Enter", 13, "\r"),
        "Tab" => named("Tab", 9, ""),
        "Escape" => named("Escape", 27, ""),
        "Backspace" => named("Backspace", 8, ""),
        "Delete" => named("Delete", 46, ""),
        "ArrowLeft" => named("ArrowLeft", 37, ""),
        "ArrowUp" => named("ArrowUp", 38, ""),
        "ArrowRight" => named("ArrowRight", 39, ""),
        "ArrowDown" => named("ArrowDown", 40, ""),
        "Home" => named("Home", 36, ""),
        "End" => named("End", 35, ""),
        "PageUp" => named("PageUp", 33, ""),
        "PageDown" => named("PageDown", 34, ""),
        "Space" => (" ".into(), "Space".into(), 32, " ".into()),
        one => {
            let c = one.chars().next().unwrap_or(' ');
            let upper = c.to_ascii_uppercase();
            let code = match c {
                'a'..='z' | 'A'..='Z' => format!("Key{upper}"),
                '0'..='9' => format!("Digit{c}"),
                ' ' => "Space".into(),
                _ => String::new(),
            };
            (
                one.into(),
                code,
                if upper.is_ascii_alphanumeric() || c == ' ' { upper as u32 } else { 0 },
                one.into(),
            )
        }
    };
    let command = modifiers & 0b0111 != 0;
    let kind = match (down, text.is_empty() || command) {
        (false, _) => "keyUp",
        (true, true) => "rawKeyDown",
        (true, false) => "keyDown",
    };
    let mut event = json!({
        "type": kind, "key": key, "code": code, "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number,
        "modifiers": modifiers,
    });
    if kind == "keyDown" {
        event["text"] = text.into();
    }
    // Phím tắt soạn thảo do hệ điều hành xử lý, nên phải gọi tên lệnh.
    if down && modifiers & 0b0110 != 0 {
        let edit = match event["key"].as_str().unwrap_or_default() {
            "a" => "selectAll",
            "c" => "copy",
            "x" => "cut",
            "v" => "paste",
            "z" if modifiers & 8 != 0 => "redo",
            "z" => "undo",
            _ => "",
        };
        if !edit.is_empty() {
            event["commands"] = json!([edit]);
        }
    }
    event
}
