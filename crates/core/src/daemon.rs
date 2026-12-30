//! Daemon: chủ của mọi terminal. App đóng hay sập thì daemon và agent vẫn chạy.

use crate::accounts::{self, Account};
use crate::agents::{Commands, Kind};
use crate::awake::Awake;
use crate::begin;
use crate::bots::{self, Bots, Role};
use crate::chat::{Act as ChatAct, Chats, Done, Opening, Watcher};
use crate::disk::{self, Disks, Held};
use crate::edit;
use crate::files;
use crate::git;
use crate::grep;
use crate::handover::{self, Saved, SavedTerm};
use crate::history;
use crate::lanes::Lanes;
use crate::load::{self, Meter, Root};
use crate::memory::{self, Memory, Note, Who};
use crate::os::{self, Foreground, Listener, Running, Stream};
use crate::pace::Pace;
use crate::paths::Paths;
use crate::pictures::{self, Album, Picture, Shelf, Taken};
use crate::ports;
use crate::proto::{self, Call, Event, Frame, Message, Reply, Request, TermId, TermInfo};
use crate::screen::{self, HISTORY, Screen, Size};
use crate::sessions;
use crate::settings::{Settings, find_shell};
use crate::status::{self, AgentInfo, State};
use crate::store::{Store, folders_at};
use crate::sync;
use crate::usage;
use crate::web::{self, Browser, WebState};
use alacritty_terminal::term::TermMode;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};
use x_agents_lang::t;
use x_agents_pty::{DataCallback, EventCallback, HostEvent, PtySession, SpawnRequest};

/// App đọc chậm hơn mức này thì bỏ chữ cũ và gửi thẳng màn hình mới nhất.
const LAG_LIMIT: usize = 4 * 1024 * 1024;
/// Mỗi shell chờ tốn vài MB, nên chỉ giữ cho hai chỗ xem gần nhất.
const KEEP_SPARES: usize = 2;
/// Mạng 4G hay rớt vài giây: đổi cỡ qua lại lúc đó chỉ làm chương trình bên trong vẽ lại vô ích.
const RETURN_WITHIN: Duration = Duration::from_secs(20);
const KEEP_EXITED: Duration = Duration::from_secs(10 * 60);
/// Chừng này mà agent chưa chạy thì là không chạy được.
const SHELL_START: Duration = Duration::from_secs(15);
/// Đứng đầu dòng báo terminal vừa được mở lại.
fn woken() -> &'static str {
    t!("── Reopened ")
}
/// Chữ chạy không ngừng thì chừng này mới ghi trí nhớ một lần.
const REMEMBER_BUSY: u64 = 60;
/// Shell tự tắt rồi mới quên sau chừng này: lúc máy tắt, shell cũng chết trước phần chạy nền một chút.
const FORGET_AFTER: Duration = Duration::from_secs(10);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Options {
    /// Tự tắt khi không còn terminal lẫn app nào trong khoảng này.
    pub idle_exit: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self { idle_exit: Some(Duration::from_secs(60)) }
    }
}

/// Vì sao daemon ngừng.
enum End {
    Stop,
    Upgrade(PathBuf),
}

/// Những vai mà file chạy nào của x-agents cũng đóng được: in bản build, chạy nền, nhận việc từ bản cũ.
/// `None` là lời gọi này không nhắc tới chúng.
pub fn by_words(paths: &Paths, words: &[impl AsRef<str>]) -> Option<io::Result<()>> {
    let words: Vec<&str> = words.iter().map(AsRef::as_ref).collect();
    Some(match words[..] {
        ["--build"] => {
            println!("{}", crate::BUILD);
            Ok(())
        }
        ["daemon"] => run(paths.clone(), Options::default()),
        #[cfg(windows)]
        ["don-he-thong", ref names @ ..] => crate::os::clean_system(names),
        #[cfg(windows)]
        [crate::os::uninstall::WORD, key] => {
            crate::os::uninstall::quietly(key, false).map_err(io::Error::other)
        }
        ["daemon", handover::TAKE, file] => {
            // Trên Windows, bản cũ còn đang chép tay nắm sang. Nó gửi một dòng khi xong.
            let ready =
                if cfg!(windows) { io::stdin().read_line(&mut String::new()).map(drop) } else { Ok(()) };
            ready.and_then(|()| take_over(paths.clone(), Options::default(), Path::new(file)))
        }
        _ => return None,
    })
}

/// Chạy tới khi được bảo tắt. Trả lỗi `AddrInUse` nếu đã có daemon khác.
pub fn run(paths: Paths, options: Options) -> io::Result<()> {
    paths.ensure()?;
    let only_one = exclusive_lock(&paths.lock())?;
    // Bản mới đang nhận terminal từ bản cũ: chỗ này là của nó.
    drop(exclusive_lock(&paths.home.join(COMING))?);
    // Giữ được khoá nghĩa là không còn ai dùng socket cũ.
    let _ = std::fs::remove_file(paths.socket());
    let listener = Listener::bind(paths.socket())?;
    live(paths, options, only_one, listener, None)
}

/// Nhận mọi terminal từ bản cũ, theo file nó để lại, rồi chạy tiếp như thường.
pub fn take_over(paths: Paths, options: Options, file: &Path) -> io::Result<()> {
    let saved = Saved::read(file).map_err(io::Error::other)?;
    let (only_one, listener) = claim(&paths, &saved)?;
    live(paths, options, only_one, listener, Some(saved))
}

#[cfg(unix)]
fn claim(_: &Paths, saved: &Saved) -> io::Result<(std::fs::File, Listener)> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let take = |fd: i32| {
        // SAFETY: cùng một tiến trình, ruột cũ để lại hai số này mở cho ta và không ai khác dùng chúng.
        unsafe {
            if fd < 3 || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::other(t!("A handle is missing in the handover")));
            }
            Ok(OwnedFd::from_raw_fd(fd))
        }
    };
    Ok((take(saved.lock)?.into(), take(saved.listener)?.into()))
}

/// Báo cho bản cũ là đã nhận, chờ nó đi rồi mới lấy khoá.
#[cfg(windows)]
fn claim(paths: &Paths, _: &Saved) -> io::Result<(std::fs::File, Listener)> {
    let _coming = exclusive_lock(&paths.home.join(COMING))?;
    println!("{READY}");
    io::stdout().flush()?;
    let start = Instant::now();
    let only_one = loop {
        match exclusive_lock(&paths.lock()) {
            Ok(lock) => break lock,
            Err(e) if start.elapsed() > Duration::from_secs(15) => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    };
    let _ = std::fs::remove_file(paths.socket());
    Ok((only_one, Listener::bind(paths.socket())?))
}

const COMING: &str = "daemon.den";
#[cfg(windows)]
const READY: &str = "X_AGENTS DA NHAN";

fn live(
    paths: Paths,
    options: Options,
    only_one: std::fs::File,
    listener: Listener,
    saved: Option<Saved>,
) -> io::Result<()> {
    let store = Store::open(paths.clone()).map_err(io::Error::other)?;
    // Thiếu hai thứ này thì chỉ mất phần báo trạng thái, terminal vẫn chạy.
    if let Err(e) = status::link_tool(&paths)
        .and_then(|()| status::write_claude_plugin(&paths))
        .and_then(|_| usage::write_claude_settings(&paths))
    {
        eprintln!("Could not install status reporting: {e}");
    }
    if let Some(user) = os::home() {
        crate::guide::refresh(&paths, &user);
    }
    let memory = Memory::new(&paths.home);
    let shelf = Shelf::new(&paths.home);
    std::thread::spawn(move || shelf.tidy());
    // Nhận từ bản cũ thì mọi terminal đều đang sống. Tự khởi động thì chúng đã chết theo lần trước.
    let remembered = if saved.is_none() { memory.load() } else { Vec::new() };
    let newest = remembered.last().map_or(0, |(note, _)| note.id);
    let next_term = saved.as_ref().map_or(1, |s| s.next_term).max(newest + 1);
    let daemon = Arc::new_cyclic(|own: &Weak<Daemon>| {
        let to = own.clone();
        let bots = Bots::open(paths.clone(), Arc::new(BotGround(own.clone())));
        let (chats, last) = Chats::open(paths.clone(), bots.clone(), move |event| {
            // Cuộc chạy ngầm của bot thì không app nào cần thấy.
            if let Event::TermOpened { term } | Event::TermChanged { term } = &event
                && term.role.as_ref().is_some_and(Role::is_hidden)
            {
                return;
            }
            if let Some(daemon) = to.upgrade() {
                daemon.broadcast(&event);
            }
        });
        Daemon {
            own: own.clone(),
            chats,
            bots,
            later: Mutex::default(),
            disks: Disks::new(paths.home.clone()),
            shelf: Shelf::new(&paths.home),
            browser: Browser::new(paths.clone(), Arc::new(WebHost(own.clone()))),
            memory,
            meter: Meter::default(),
            resumed: Mutex::default(),
            leaving: Mutex::default(),
            paths,
            store,
            cloning: Mutex::default(),
            terms: Mutex::default(),
            clients: Mutex::default(),
            next_term: AtomicU64::new(next_term.max(last + 1)),
            next_client: AtomicU64::new(1),
            busy: AtomicU64::new(0),
            ending: (Mutex::new(None), Condvar::new()),
            spares: Mutex::default(),
            awake: Mutex::default(),
            tidying: AtomicBool::new(false),
        }
    });
    for term in saved.into_iter().flat_map(|s| s.terms) {
        let id = term.id;
        if let Err(e) = daemon.adopt(term) {
            eprintln!("Could not take over terminal {id}: {e}");
        }
    }
    for (note, text) in remembered {
        daemon.lay_down(note, &text);
    }
    let left = daemon.paths.worktrees();
    let home = daemon.paths.home.clone();
    std::thread::spawn(move || {
        git::sweep(&left);
        disk::sweep(&home);
        files::sweep_received(&home);
    });
    let bots = daemon.bots.clone();
    std::thread::Builder::new().name("bots".into()).spawn(move || bots.run())?;
    let (accepting, listener) = (daemon.clone(), Arc::new(listener));
    let open = listener.clone();
    std::thread::Builder::new().name("accept connections".into()).spawn(move || {
        for stream in open.incoming() {
            match stream {
                Ok(stream) => accepting.serve(stream),
                Err(e) => {
                    eprintln!("Could not accept a connection: {e}");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    })?;
    while let End::Upgrade(exe) = daemon.wait_until_stopped(options.idle_exit) {
        // Thành công thì không quay lại đây nữa.
        let Err(e) = daemon.hand_over(&exe, &only_one, &listener);
        eprintln!("Could not switch to the new version, continuing with the old one: {e}");
        daemon.resume();
    }
    let _ = std::fs::remove_file(daemon.paths.socket());
    daemon.remember(true);
    daemon.close_all();
    Ok(())
}

fn exclusive_lock(path: &Path) -> io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.try_lock()
        .map_err(|_| io::Error::new(io::ErrorKind::AddrInUse, t!("The daemon is already running")))?;
    Ok(file)
}

/// Đường từ trình duyệt về các app đang nối.
struct WebHost(Weak<Daemon>);

impl web::Host for WebHost {
    fn changed(&self, state: WebState) {
        if let Some(daemon) = self.0.upgrade() {
            daemon.broadcast(&Event::WebChanged { state });
        }
    }

    fn picture(&self, watcher: u64, jpeg: Vec<u8>) {
        let Some(daemon) = self.0.upgrade() else { return };
        let client = lock(&daemon.clients).iter().find(|c| c.id == watcher).cloned();
        match client {
            Some(client) => {
                // Hình cũ bị hình mới thay trước khi kịp đi: coi như bên kia đã nhận.
                if client.push_picture(jpeg) {
                    daemon.browser.seen(watcher);
                }
            }
            None => daemon.browser.seen(watcher),
        }
    }
}

/// Đường từ bot về các cuộc chat và dự án.
struct BotGround(Weak<Daemon>);

/// Bot không xem chat, nó chỉ gửi.
struct Nobody;

impl Watcher for Nobody {
    fn id(&self) -> u64 {
        u64::MAX
    }

    fn send(&self, _: Event) {}
}

impl BotGround {
    fn daemon(&self) -> Result<Arc<Daemon>, String> {
        self.0.upgrade().ok_or_else(|| t!("X Agents is closing").into())
    }

    fn act(&self, term: TermId, act: ChatAct) -> Result<(), String> {
        let nobody: Arc<dyn Watcher> = Arc::new(Nobody);
        self.daemon()?.chats.act(term, act, &nobody).map(drop)
    }
}

impl bots::Ground for BotGround {
    fn open(&self, opening: Opening) -> Result<TermId, String> {
        let daemon = self.daemon()?;
        let id = daemon.next_term.fetch_add(1, Ordering::Relaxed);
        Ok(daemon.chats.start(id, opening)?.id)
    }

    fn send(&self, term: TermId, text: String) -> Result<(), String> {
        self.act(term, ChatAct::Send { text, images: Vec::new() })
    }

    fn reach(
        &self,
        hand: &bots::Hand,
        on: Box<dyn FnMut(crate::client::Incoming) + Send>,
    ) -> Result<Arc<crate::client::Client>, String> {
        let daemon = self.daemon()?;
        // Thư mục của một daemon khác ngay trên máy này; chỉ để thử.
        if let Some(home) = hand.host.strip_prefix("gan:") {
            return crate::client::Client::connect(&Paths::at(home), on).map_err(|e| e.to_string());
        }
        crate::remote::reach(&daemon.paths, &hand.host, &hand.exe, on)
    }

    fn shift(&self, term: TermId, kind: Kind, command: String, why: String) -> Result<(), String> {
        self.act(term, ChatAct::Move { kind, command, why })
    }

    fn spent(&self, kind: Kind, command: &str) -> Option<u64> {
        let daemon = self.daemon().ok()?;
        let user = os::home()?;
        let home = accounts::home_of(&daemon.accounts(), &user, kind, command)?;
        let known = crate::usage::all(&daemon.paths, &user);
        let name = kind.name();
        let account = known.iter().find(|a| {
            a.kind == name && a.home.clone().unwrap_or_else(|| user.join(format!(".{name}"))) == home
        })?;
        account.windows.iter().filter(|w| w.used >= 99.5).map(|w| w.resets).max()
    }

    fn stop(&self, term: TermId) {
        let _ = self.act(term, ChatAct::Stop);
    }

    fn close(&self, term: TermId) {
        if let Ok(daemon) = self.daemon() {
            daemon.chats.close(term);
        }
    }

    fn tune(&self, term: TermId, bot: &bots::Bot) {
        // Cuộc đã chuyển sang agent khác thì model của bot không có nghĩa ở đó.
        let own = self.report(term).is_some_and(|(i, ..)| i.kind == bot.agent);
        if !own {
            let _ = self.act(term, ChatAct::SetMode(bot.mode));
            return;
        }
        let _ = self.act(term, ChatAct::SetModel(bot.model.clone()));
        let _ = self.act(term, ChatAct::SetEffort(bot.effort.clone()));
        let _ = self.act(term, ChatAct::SetMode(bot.mode));
    }

    fn report(&self, term: TermId) -> Option<(crate::chat::Info, String, String)> {
        Some(self.daemon().ok()?.chats.get(term)?.report())
    }

    fn typed(&self, term: TermId, since: u64) -> Vec<String> {
        self.daemon().ok().and_then(|d| Some(d.chats.get(term)?.typed(since))).unwrap_or_default()
    }

    fn cast(&self) -> Vec<(TermId, Role)> {
        self.daemon().map(|d| d.chats.cast()).unwrap_or_default()
    }

    fn signs(&self) -> Vec<(TermId, String, String)> {
        self.daemon().map(|d| d.chats.signs()).unwrap_or_default()
    }

    fn command(&self, kind: Kind) -> String {
        let own = self.daemon().map(|d| Commands::load(&d.paths.agents())).unwrap_or_default();
        own.get(kind).to_owned()
    }

    fn grow(&self, tree: &bots::NewTree) -> Result<PathBuf, String> {
        let daemon = self.daemon()?;
        let (id, _) =
            self.project(&tree.project).ok_or_else(|| t!("There is no project {}", tree.project))?;
        let made = git::create(
            &daemon.store.repo(&id)?,
            &daemon.store.worktree_parent(&id)?,
            &tree.branch,
            tree.base.as_deref(),
        )?;
        daemon.broadcast(&Event::ProjectsChanged);
        Ok(made.path)
    }

    fn project(&self, name: &str) -> Option<(String, PathBuf)> {
        let all = self.daemon().ok()?.store.list();
        let fits = |p: &&proto::Project| {
            p.id == name || p.path == Path::new(name) || p.name.eq_ignore_ascii_case(name)
        };
        all.iter().find(fits).map(|p| (p.id.clone(), p.path.clone()))
    }

    fn changed(&self) {
        if let Ok(daemon) = self.daemon() {
            daemon.broadcast(&Event::BotsChanged);
        }
    }
}

struct Daemon {
    own: Weak<Daemon>,
    browser: Arc<Browser>,
    chats: Chats,
    bots: Arc<Bots>,
    /// Bản mới chờ các cuộc chat trả lời xong rồi mới thay.
    later: Mutex<Option<PathBuf>>,
    disks: Disks,
    memory: Memory,
    meter: Meter,
    /// Phiên agent đã được một terminal mở lại, để terminal khác khỏi mở trùng.
    resumed: Mutex<HashSet<String>>,
    /// Terminal vừa đóng vì chương trình bên trong tự chết; chờ một lát rồi mới quên.
    leaving: Mutex<Vec<(TermId, Instant)>>,
    paths: Paths,
    store: Store,
    /// Kho đang tải, và cờ để dừng nó.
    cloning: Mutex<HashMap<PathBuf, Arc<AtomicBool>>>,
    terms: Mutex<BTreeMap<TermId, Arc<Terminal>>>,
    clients: Mutex<Vec<Arc<Client>>>,
    next_term: AtomicU64,
    next_client: AtomicU64,
    /// Lệnh git đang chạy; đừng tự tắt giữa chừng.
    busy: AtomicU64,
    ending: (Mutex<Option<End>>, Condvar),
    /// Shell mở sẵn, cái mới dùng đứng cuối.
    spares: Mutex<Vec<Spare>>,
    awake: Mutex<Awake>,
    /// Đang tự dọn ổ đĩa.
    tidying: AtomicBool,
    /// Ảnh của mọi terminal.
    shelf: Shelf,
}

/// Shell khởi động sẵn, chưa ai thấy.
struct Spare {
    term: Arc<Terminal>,
    shell: String,
    born: Instant,
}

// Thứ tự khoá: Daemon.spares → Terminal.inner → Daemon.clients → Client.out. Không giữ `terms` khi lấy khoá khác.

struct Terminal {
    id: TermId,
    cwd: PathBuf,
    command: OnceLock<String>,
    /// Shell dự phòng chưa giao cho ai: không báo tin gì về nó.
    hidden: AtomicBool,
    session: OnceLock<Arc<PtySession>>,
    inner: Mutex<Inner>,
    /// Lần cuối hỏi xem ai đang chạy, tính bằng giây Unix.
    looked: AtomicU64,
    /// Nhóm tiến trình giữ tiền cảnh ở lần soát trước.
    group: AtomicI32,
    /// Giây Unix lúc chương trình bên trong được mở.
    born: AtomicU64,
    /// Còn từ trước khi máy tắt, chưa ai xem nên chưa chạy lại.
    resting: Mutex<Option<Note>>,
    /// Phím tới trước khi shell kịp mở.
    early: Mutex<Vec<u8>>,
    /// Giây Unix lần cuối có chữ mới.
    touched: AtomicU64,
    noted: Mutex<Noted>,
}

/// Những gì trí nhớ đã có về một terminal.
#[derive(Default)]
struct Noted {
    note: Option<Note>,
    /// Giây Unix lúc chép màn hình.
    screen: u64,
}

struct Inner {
    agent: Option<AgentInfo>,
    screen: Screen,
    album: Album,
    title: String,
    exited: Option<Instant>,
    viewers: Vec<Viewer>,
    hold: Hold,
}

/// Nhiều cửa sổ cùng xem một terminal nhưng chương trình bên trong chỉ có một cỡ: ai đang giữ cỡ đó.
#[derive(Default)]
struct Hold {
    owner: Option<u64>,
    /// Được trao lại hoặc nhận lúc trống chứ không phải người dùng giành: ai xin cũng nhường.
    weak: bool,
    /// Người giữ vừa rớt mạng: đợi nó nối lại rồi hãy trao cho người khác.
    vacant: Option<Instant>,
    /// Số lần giành, để biết ai vừa dùng gần đây nhất.
    turns: u64,
}

struct Viewer {
    client: Arc<Client>,
    /// Bắt đầu xem lúc đang ở màn hình phụ nên chưa có màn hình chính.
    lacks_main: bool,
    /// Cỡ vừa khung của nó, và cỡ một ô.
    wants: Option<(Size, (u16, u16))>,
    /// Lần giành cỡ gần nhất; 0 là chưa từng.
    turn: u64,
}

impl Inner {
    fn has(&self, client: u64) -> bool {
        self.viewers.iter().any(|v| v.client.id == client)
    }
}

impl Spare {
    /// Cấu hình shell có thể đã đổi, nên không giữ quá lâu.
    const MAX_AGE: Duration = Duration::from_secs(30 * 60);

    fn fits(&self, cwd: &Path, shell: &str) -> bool {
        self.term.cwd == cwd
            && self.shell == shell
            && self.born.elapsed() < Self::MAX_AGE
            && lock(&self.term.inner).exited.is_none()
    }

    /// Shell đang chờ gõ lệnh. Trình soạn dòng của zsh, bash, fish bật chế độ dán có khung đúng lúc này;
    /// nếu cấu hình shell đang hỏi gì đó thì chưa bật, và ta không gõ nhầm vào câu hỏi.
    fn at_prompt(&self) -> bool {
        lock(&self.term.inner).screen.term().mode().contains(TermMode::BRACKETED_PASTE)
    }

    fn discard(self) {
        if let Some(session) = self.term.session.get() {
            session.dispose();
        }
    }
}

impl Terminal {
    fn new(id: TermId, cwd: PathBuf, command: Option<String>, hidden: bool, inner: Inner) -> Arc<Self> {
        Arc::new(Self {
            id,
            cwd,
            command: command.map_or_else(OnceLock::new, OnceLock::from),
            hidden: AtomicBool::new(hidden),
            session: OnceLock::new(),
            looked: AtomicU64::new(0),
            group: AtomicI32::new(0),
            born: AtomicU64::new(status::now()),
            resting: Mutex::default(),
            early: Mutex::default(),
            touched: AtomicU64::new(status::now()),
            noted: Mutex::default(),
            inner: Mutex::new(inner),
        })
    }

    fn is_resting(&self) -> bool {
        lock(&self.resting).is_some()
    }

    /// Trao cho terminal này chương trình vừa mở.
    fn give(&self, session: Arc<PtySession>) {
        let mut early = lock(&self.early);
        let waiting = std::mem::take(&mut *early);
        let _ = self.session.set(session);
        drop(early);
        if !waiting.is_empty() {
            self.write(&waiting);
        }
    }

    /// Báo cho chương trình bên trong biết cỡ màn hình đang có.
    fn fit(&self, inner: &Inner) -> Result<(), String> {
        let Some(session) = self.session.get().filter(|_| inner.exited.is_none()) else { return Ok(()) };
        let Size { cols, rows } = inner.screen.size();
        let (wide, tall) = inner.screen.cell;
        let pixels = [cols.saturating_mul(wide), rows.saturating_mul(tall)];
        session.resize(cols, rows, Some(pixels))
    }

    fn info(&self, inner: &Inner) -> TermInfo {
        let size = inner.screen.size();
        TermInfo {
            id: self.id,
            cwd: self.cwd.clone(),
            command: self.command.get().cloned(),
            title: inner.title.clone(),
            cols: size.cols,
            rows: size.rows,
            alive: inner.exited.is_none(),
            agent: inner.agent.clone(),
            chat: None,
            resting: self.is_resting(),
            role: None,
        }
    }

    fn write(&self, bytes: &[u8]) {
        let mut early = lock(&self.early);
        let Some(session) = self.session.get() else {
            // Đang mở. Giữ lại, nhưng không giữ mãi cho một shell không bao giờ tới.
            if early.len() + bytes.len() <= 64 * 1024 {
                early.extend_from_slice(bytes);
            }
            return;
        };
        drop(early);
        if let Err(e) = session.write_raw(bytes) {
            eprintln!("Terminal {} does not take keys: {e}", self.id);
        }
    }

    /// Gửi toàn bộ màn hình hiện tại. Gọi khi đang giữ khoá, nên không chữ nào chen vào giữa.
    fn send_screen(&self, screen: &Screen, album: &Album, viewer: &mut Viewer) {
        use alacritty_terminal::term::TermMode;
        let Size { cols, rows } = screen.size();
        viewer.client.send(&Message::Event { event: Event::TermReset { term: self.id, cols, rows } });
        self.send_pictures(&album.seen(screen), viewer);
        // Cả ảnh chụp phải nằm lọt trong chỗ chờ, không thì vừa gửi đã bị bỏ rồi lại gửi, mãi không xong.
        // Nhiều chữ quá thì bớt phần đã cuộn qua từ lâu.
        let most = viewer.client.backlog() / 2;
        let (mut lines, mut shot) = (screen.history(), screen.snapshot());
        while shot.len() > most && lines > 0 {
            lines = (lines as f64 * 0.9 * most as f64 / shot.len() as f64) as usize;
            shot = screen.last_lines(lines);
        }
        // Từng miếng nhỏ, để chữ của terminal khác chen được vào giữa.
        for piece in shot.chunks(8 * 1024) {
            viewer.client.push(Frame::Data(self.id, piece.to_vec()));
        }
        viewer.lacks_main = screen.term().mode().contains(TermMode::ALT_SCREEN);
    }

    fn send_pictures(&self, pictures: &[Picture], viewer: &Viewer) {
        if !pictures.is_empty() {
            let event = Event::TermPictures { term: self.id, pictures: pictures.to_vec() };
            viewer.client.send(&Message::Event { event });
        }
    }

    fn send_all(&self, inner: &mut Inner) {
        for viewer in &mut inner.viewers {
            self.send_screen(&inner.screen, &inner.album, viewer);
        }
    }

    /// Không có chương trình nào chạy trong shell.
    fn is_idle(&self) -> bool {
        self.session.get().is_some_and(|s| os::foreground(s).is_none_or(|f| f.at_shell))
    }

    fn resend(&self, client: &Arc<Client>) {
        let inner = &mut *lock(&self.inner);
        if let Some(viewer) = inner.viewers.iter_mut().find(|v| v.client.id == client.id) {
            self.send_screen(&inner.screen, &inner.album, viewer);
        }
    }
}

impl Watcher for Client {
    fn id(&self) -> u64 {
        self.id
    }

    fn send(&self, event: Event) {
        Client::send(self, &Message::Event { event });
    }
}

struct Client {
    id: u64,
    out: Mutex<Outbox>,
    ready: Condvar,
    stream: Stream,
}

#[derive(Default)]
struct Outbox {
    lanes: Lanes,
    lagging: Vec<TermId>,
    /// Hình trang web chờ gửi: chỉ giữ cái mới nhất, và nhường chữ đi trước.
    picture: Option<Vec<u8>>,
    closed: bool,
    /// Chỉ có khi bên kia ở xa.
    pace: Option<Pace>,
    /// Khung lớn đang gửi dần từng mẩu, xen giữa chữ của terminal.
    bulk: VecDeque<Bulk>,
    next_bulk: u32,
}

struct Bulk {
    id: u32,
    kind: u8,
    body: Vec<u8>,
    from: usize,
}

impl Outbox {
    /// Chữ chờ quá mức này thì bỏ, rồi gửi thẳng màn hình mới nhất.
    fn backlog(&self) -> usize {
        self.pace.as_ref().map_or(LAG_LIMIT, Pace::backlog)
    }

    fn add_bulk(&mut self, kind: u8, body: Vec<u8>) {
        self.next_bulk = self.next_bulk.wrapping_add(1);
        self.bulk.push_back(Bulk { id: self.next_bulk, kind, body, from: 0 });
    }

    /// Mẩu kế tiếp. Các khung thay phiên nhau, nên file lớn không bắt câu trả lời nhỏ phải chờ.
    fn next_part(&mut self) -> Option<Frame> {
        let mut bulk = self.bulk.pop_front()?;
        let end = (bulk.from + proto::PART).min(bulk.body.len());
        let body = bulk.body[bulk.from..end].to_vec();
        let (id, kind, last) = (bulk.id, bulk.kind, end == bulk.body.len());
        if !last {
            bulk.from = end;
            self.bulk.push_back(bulk);
        }
        Some(Frame::Part { id, kind, last, body })
    }
}

impl Client {
    fn backlog(&self) -> usize {
        lock(&self.out).backlog()
    }

    fn send(&self, message: &Message) {
        match serde_json::to_vec(message) {
            Ok(body) => {
                let term = if let Message::Event { event } = message { event.term() } else { None };
                self.push_about(term, Frame::Json(body));
            }
            Err(e) => eprintln!("Could not encode the message: {e}"),
        }
    }

    /// Câu trả lời. Chỉ để xem (nội dung file, diff…) mà lớn thì nhường chữ của terminal đi trước.
    fn reply(&self, message: &Message) {
        use Reply::*;
        let calm = matches!(
            message,
            Message::Ok {
                reply: File { .. }
                    | Bytes { .. }
                    | Text { .. }
                    | Dirs { .. }
                    | Changes { .. }
                    | CommitDiff { .. }
                    | CommitInfo { .. }
                    | Log { .. }
                    | Texts { .. }
                    | ChatItems { .. }
                    | Sessions { .. }
                    | Loads { .. }
                    | Disk { .. }
                    | DiskFinds { .. }
                    | DiskLast { .. }
                    | DiskProjects { .. }
                    | DiskApps { .. },
                ..
            }
        );
        let body = match serde_json::to_vec(message) {
            Ok(body) => body,
            Err(e) => return eprintln!("Could not encode the message: {e}"),
        };
        let mut out = lock(&self.out);
        if calm && body.len() > proto::PART && out.pace.is_some() && !out.closed {
            out.add_bulk(proto::KIND_JSON, body);
            return self.ready.notify_one();
        }
        drop(out);
        self.push(Frame::Json(body));
    }

    /// `true` khi nó thế chỗ một hình chưa kịp gửi.
    fn push_picture(&self, jpeg: Vec<u8>) -> bool {
        let mut out = lock(&self.out);
        let old = if out.closed { None } else { out.picture.replace(jpeg) };
        self.ready.notify_one();
        old.is_some()
    }

    fn push(&self, frame: Frame) {
        let term = if let Frame::Data(term, _) = &frame { Some(*term) } else { None };
        self.push_about(term, frame);
    }

    /// `term`: khung này nói về terminal nào, để nó không vượt lên trước chữ của chính terminal đó.
    fn push_about(&self, term: Option<TermId>, frame: Frame) {
        let mut out = lock(&self.out);
        if out.closed {
            return;
        }
        if let Frame::Data(term, body) = &frame {
            if out.lagging.contains(term) {
                return;
            }
            let (term, size) = (*term, body.len());
            let limit = out.backlog();
            while out.lanes.bytes() + size > limit
                && let Some(loud) = out.lanes.drop_heaviest()
            {
                out.lagging.push(loud);
                if loud == term {
                    return self.ready.notify_one();
                }
            }
        }
        out.lanes.push(term, frame);
        self.ready.notify_one();
    }

    fn close(&self) {
        lock(&self.out).closed = true;
        self.ready.notify_all();
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

/// Đường tới app. Từ xa thì nén: chữ của terminal nhỏ đi nhiều lần, và mỗi lượt đều được đẩy đi ngay.
enum Output {
    Plain(BufWriter<Stream>),
    Packed(flate2::write::DeflateEncoder<BufWriter<Stream>>),
}

impl Output {
    fn packed(self) -> Self {
        match self {
            Output::Plain(to) => {
                Output::Packed(flate2::write::DeflateEncoder::new(to, flate2::Compression::fast()))
            }
            packed => packed,
        }
    }

    fn total(&self) -> u64 {
        match self {
            Output::Plain(_) => 0,
            Output::Packed(to) => to.total_out(),
        }
    }
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Output::Plain(to) => to.write(buf),
            Output::Packed(to) => to.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Output::Plain(to) => to.flush(),
            Output::Packed(to) => to.flush(),
        }
    }
}

enum Next {
    Frames(VecDeque<Frame>),
    Resend(TermId),
    Closed,
}

impl Daemon {
    fn serve(self: &Arc<Self>, stream: Stream) {
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        let (Ok(reading), Ok(writing)) = (stream.try_clone(), stream.try_clone()) else {
            eprintln!("Could not duplicate the connection");
            return;
        };
        let client = Arc::new(Client { id, out: Mutex::default(), ready: Condvar::new(), stream });
        lock(&self.clients).push(client.clone());
        let (daemon, writer) = (self.clone(), client.clone());
        let sending = std::thread::Builder::new().name(t!("send-{id}")).spawn(move || {
            if let Err(e) = daemon.write_loop(&writer, writing)
                && e.kind() != io::ErrorKind::BrokenPipe
            {
                eprintln!("Lost connection {}: {e}", writer.id);
            }
            writer.close();
        });
        let (daemon, reader) = (self.clone(), client.clone());
        let receiving = std::thread::Builder::new().name(t!("receive-{id}")).spawn(move || {
            daemon.read_loop(&reader, reading);
            daemon.drop_client(&reader);
        });
        if sending.is_err() || receiving.is_err() {
            self.drop_client(&client);
        }
    }

    fn drop_client(&self, client: &Arc<Client>) {
        client.close();
        self.browser.unwatch(client.id, None);
        self.chats.leave(client.id);
        lock(&self.clients).retain(|c| c.id != client.id);
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        for term in terms {
            let far = lock(&client.out).pace.is_some();
            self.unwatch(&term, client.id, far);
        }
    }

    /// Một cửa sổ thôi xem. Nó đang giữ cỡ thì trả terminal về vừa khung của người dùng gần đây nhất còn lại.
    fn unwatch(&self, term: &Terminal, client: u64, may_return: bool) {
        let mut inner = lock(&term.inner);
        inner.viewers.retain(|v| v.client.id != client);
        if inner.hold.owner != Some(client) {
            return;
        }
        inner.hold.owner = None;
        inner.hold.vacant = Some(Instant::now());
        if !may_return {
            self.pass_on(term, &mut inner);
        }
    }

    fn pass_on(&self, term: &Terminal, inner: &mut Inner) {
        inner.hold.vacant = None;
        let next = inner.viewers.iter().filter(|v| v.wants.is_some()).max_by_key(|v| v.turn);
        let Some((id, (size, cell))) = next.and_then(|v| Some((v.client.id, v.wants?))) else { return };
        (inner.hold.owner, inner.hold.weak) = (Some(id), true);
        let _ = self.set_size(term, inner, size, cell);
    }

    /// Người giữ cỡ rớt mạng đã lâu mà không quay lại.
    fn settle_sizes(&self) {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        for term in terms {
            let mut inner = lock(&term.inner);
            if inner.hold.vacant.is_some_and(|at| at.elapsed() > RETURN_WITHIN) {
                self.pass_on(&term, &mut inner);
            }
        }
    }

    fn set_size(
        &self,
        term: &Terminal,
        inner: &mut Inner,
        size: Size,
        cell: (u16, u16),
    ) -> Result<(), String> {
        let sharper = std::mem::replace(&mut inner.screen.cell, cell) != cell;
        let resized = inner.screen.size() != size;
        inner.screen.resize(size);
        if resized || sharper {
            term.fit(inner)?;
        }
        if resized {
            // Đi cùng hàng với chữ, nên mọi app đổi kích thước đúng thời điểm.
            self.broadcast(&Event::TermChanged { term: term.info(inner) });
        }
        Ok(())
    }

    fn write_loop(&self, client: &Arc<Client>, stream: Stream) -> io::Result<()> {
        let mut stream = Output::Plain(BufWriter::with_capacity(64 * 1024, stream));
        loop {
            let next = {
                let mut out = lock(&client.out);
                loop {
                    // Đường đang đầy: để chữ ở lại đây, nơi còn bỏ được thứ đã cũ.
                    let room = out.pace.as_ref().map_or(256 * 1024, |p| p.room().min(8 * 1024) as usize);
                    if room == 0 && !out.closed {
                        out = client.ready.wait(out).unwrap_or_else(|e| e.into_inner());
                        continue;
                    }
                    // Đã vơi đi nhiều: gửi thẳng màn hình mới nhất của những terminal vừa bị bỏ chữ.
                    if out.lanes.bytes() < out.backlog() / 4
                        && !out.closed
                        && let Some(id) = out.lagging.pop()
                    {
                        break Next::Resend(id);
                    }
                    if !out.lanes.is_empty() {
                        // Lấy từng đợt nhỏ để `push` còn bỏ được phần chưa gửi khi app đọc chậm.
                        let mut taken = 0;
                        let mut batch = VecDeque::new();
                        while taken < room
                            && let Some(frame) = out.lanes.pop()
                        {
                            if let Frame::Data(_, body) = &frame {
                                taken += body.len();
                            }
                            batch.push_back(frame);
                        }
                        // Chữ chạy không ngừng thì thứ lớn vẫn phải nhích được.
                        batch.extend(out.next_part());
                        break Next::Frames(batch);
                    }
                    if out.closed {
                        break Next::Closed;
                    }
                    if let Some(part) = out.next_part() {
                        break Next::Frames([part].into());
                    }
                    if let Some(jpeg) = out.picture.take() {
                        if out.pace.is_none() {
                            break Next::Frames([Frame::Picture(jpeg)].into());
                        }
                        out.add_bulk(proto::KIND_PICTURE, jpeg);
                        continue;
                    }
                    out = client.ready.wait(out).unwrap_or_else(|e| e.into_inner());
                }
            };
            match next {
                Next::Frames(frames) => {
                    for frame in &frames {
                        proto::write_frame(&mut stream, frame)?;
                        if matches!(frame, Frame::Packed) {
                            stream.flush()?;
                            stream = stream.packed();
                        }
                    }
                    stream.flush()?;
                    if let Some(pace) = &mut lock(&client.out).pace {
                        pace.sent(stream.total(), Instant::now());
                    }
                }
                Next::Resend(id) => {
                    if let Ok(term) = self.term(id) {
                        term.resend(client);
                    }
                }
                Next::Closed => return Ok(()),
            }
        }
    }

    fn read_loop(self: &Arc<Self>, client: &Arc<Client>, stream: Stream) {
        let mut stream = BufReader::with_capacity(64 * 1024, stream);
        let mut greeted = false;
        loop {
            let body = match proto::read_frame(&mut stream) {
                Ok(Some(Frame::Data(id, bytes))) if greeted => {
                    if let Ok(term) = self.term(id) {
                        self.wake(&term);
                        term.write(&bytes);
                    }
                    continue;
                }
                Ok(Some(Frame::Seen(total))) if greeted => {
                    if let Some(pace) = &mut lock(&client.out).pace {
                        pace.seen(total, Instant::now());
                    }
                    client.ready.notify_all();
                    continue;
                }
                Ok(Some(Frame::Json(body))) => body,
                Ok(Some(_) | None) => return,
                Err(e) => {
                    if !lock(&client.out).closed {
                        eprintln!("Reading from connection {} failed: {e}", client.id);
                    }
                    return;
                }
            };
            let Call { id, request } = match serde_json::from_slice(&body) {
                Ok(call) => call,
                Err(e) => {
                    // Vẫn trả lời đúng id để bên kia không chờ mãi.
                    let id = serde_json::from_slice::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| v["id"].as_u64())
                        .unwrap_or(0);
                    client.send(&Message::Err { id, error: t!("Command not understood: {e}") });
                    continue;
                }
            };
            if !greeted && !matches!(request, Request::Hello { .. }) {
                client.send(&Message::Err { id, error: t!("Say hello first").into() });
                return;
            }
            let far = !greeted && matches!(request, Request::Hello { far: true, .. });
            greeted = true;
            let answer = move |client: &Client, result: Result<Reply, String>| {
                client.reply(&match result {
                    Ok(reply) => Message::Ok { id, reply },
                    Err(error) => Message::Err { id, error },
                });
            };
            if is_slow(&request) {
                // Lệnh git chạy riêng, không để nó chặn phím và chữ.
                self.busy.fetch_add(1, Ordering::SeqCst);
                let (daemon, to) = (self.clone(), client.clone());
                std::thread::spawn(move || {
                    let result = daemon.handle(&to, request);
                    answer(&to, result);
                    daemon.busy.fetch_sub(1, Ordering::SeqCst);
                });
            } else {
                let result = self.handle(client, request);
                let fine = result.is_ok();
                answer(client, result);
                if far && fine {
                    let mut out = lock(&client.out);
                    out.lanes.push(None, Frame::Packed);
                    out.pace = Some(Pace::default());
                    client.ready.notify_one();
                }
            }
        }
    }

    fn handle(self: &Arc<Self>, client: &Arc<Client>, request: Request) -> Result<Reply, String> {
        x_agents_lang::follow(&self.paths.home);
        match request {
            Request::Hello { version, far } => {
                if version != proto::VERSION {
                    return Err(t!(
                        "The running daemon speaks protocol {}, the app speaks \
                         {version}. Run `x-agents stop`, then reopen the app.",
                        proto::VERSION
                    ));
                }
                Ok(Reply::Hello {
                    version: proto::VERSION,
                    pid: std::process::id(),
                    build: crate::BUILD.into(),
                    release: env!("CARGO_PKG_VERSION").into(),
                    far,
                })
            }
            Request::TermOpen { cwd, command, cols, rows } => {
                let term = self.open_terminal(&from_home(cwd), command, Size::new(cols, rows))?;
                Ok(Reply::Term { term })
            }
            Request::TermPrepare { cwd, cols, rows } => {
                self.prepare(&cwd, Size::new(cols, rows))?;
                Ok(Reply::Done)
            }
            Request::SettingsGet => Ok(Reply::Settings {
                shell: Settings::load(&self.paths.settings()).shell,
                system_shell: os::login_shell(),
                awake: Settings::load(&self.paths.settings()).awake,
            }),
            Request::ShellSet { shell } => {
                let shell = shell.trim().to_owned();
                if !shell.is_empty() {
                    find_shell(&shell, &user_path())?;
                }
                let file = self.paths.settings();
                let mut settings = Settings::load(&file);
                settings.shell = shell;
                settings.save(&file).map_err(|e| t!("Could not save the settings: {e}"))?;
                Ok(Reply::Done)
            }
            Request::Bot { act, from } => {
                let from = from.map_or(bots::Caller::Owner, |term| match self.chats.get(term) {
                    Some(chat) => bots::Caller::Chat(term, chat.report().0.role),
                    None => bots::Caller::Term(term),
                });
                Ok(Reply::Bot { said: self.bots.act(*act, &from)? })
            }
            Request::ToolsFind => Ok(Reply::Tools { tools: crate::tools::look(&user_path()) }),
            Request::GuidesGet => {
                let user = os::home().ok_or("no home folder")?;
                Ok(Reply::Guides { guides: crate::guide::look(&self.paths, &user) })
            }
            Request::GuideSet { kind, on } => {
                let user = os::home().ok_or("no home folder")?;
                crate::guide::set(&self.paths, &user, kind, on)?;
                Ok(Reply::Guides { guides: crate::guide::look(&self.paths, &user) })
            }
            Request::AwakeSet { on } => {
                let file = self.paths.settings();
                Settings { awake: on, ..Settings::load(&file) }
                    .save(&file)
                    .map_err(|e| t!("Could not save the settings: {e}"))?;
                self.keep_awake();
                Ok(Reply::Done)
            }
            Request::TidyGet => Ok(Reply::Tidy { tidy: Settings::load(&self.paths.settings()).tidy }),
            Request::TidySet { days } => {
                let file = self.paths.settings();
                let mut settings = Settings::load(&file);
                // Đổi nhịp không làm mới đồng hồ; vừa bật thì tính từ bây giờ.
                if settings.tidy.days == 0 {
                    settings.tidy.since = status::now();
                }
                settings.tidy.days = days.min(365);
                settings.save(&file).map_err(|e| t!("Could not save the settings: {e}"))?;
                Ok(Reply::Tidy { tidy: settings.tidy })
            }
            Request::ColorsSet { colors } => {
                screen::set_colors(colors);
                Ok(Reply::Done)
            }
            Request::Usage => {
                let user = os::home().ok_or(t!("The user folder was not found"))?;
                Ok(Reply::Usage { accounts: usage::all(&self.paths, &user) })
            }
            Request::UsageAsk { kind, home, own } => {
                let user = os::home().ok_or(t!("The user folder was not found"))?;
                if kind == Kind::Claude.name() {
                    let line = self.asking_line(&user, Kind::Claude, home.as_deref(), &own);
                    usage::ask_claude(&self.paths, &line, home)?;
                    return Ok(Reply::Usage { accounts: usage::all(&self.paths, &user) });
                }
                let line = self.asking_line(&user, Kind::Codex, home.as_deref(), &own);
                usage::ask_codex(&self.paths, &line, home)?;
                Ok(Reply::Usage { accounts: usage::all(&self.paths, &user) })
            }
            Request::UsageRefill { home, own, key } => {
                let user = os::home().ok_or(t!("The user folder was not found"))?;
                let line = self.asking_line(&user, Kind::Codex, home.as_deref(), &own);
                usage::refill_codex(&line, &key)?;
                // Nạp xong rồi mà không hỏi lại được con số thì cũng không phải là nạp hỏng.
                let _ = usage::ask_codex(&self.paths, &line, home);
                Ok(Reply::Usage { accounts: usage::all(&self.paths, &user) })
            }
            Request::DirList { place, dirs, unless } => {
                let (dirs, stamp) = files::list(&place, &dirs, unless)?;
                Ok(Reply::Dirs { dirs, stamp })
            }
            Request::WorktreeWeigh { project, path } => {
                Ok(Reply::Weight { weight: git::weigh(&self.store.repo(&project)?, &path)? })
            }
            Request::DiskScan { root } => {
                self.disks.scan(root.map(from_home), self.busy_dirs()).map(|()| Reply::Done)
            }
            Request::DiskRefresh => self.disks.refresh(self.busy_dirs()).map(|()| Reply::Done),
            Request::DiskLast => Ok(Reply::DiskLast { kept: self.disks.last() }),
            Request::DiskLook { path } => Ok(Reply::Disk { look: self.disks.look(path) }),
            Request::DiskFinds => Ok(Reply::DiskFinds { finds: self.disks.finds() }),
            Request::DiskProjects => {
                let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
                let terms = terms.iter().map(|t| t.info(&lock(&t.inner))).chain(self.chats.list());
                let live: Vec<String> =
                    terms.filter_map(|t| t.agent?.session).filter(|id| !id.is_empty()).collect();
                Ok(Reply::DiskProjects { projects: self.disks.projects(&self.store.list(), &live) })
            }
            Request::DiskRemove { paths, how } => {
                Ok(Reply::DiskLeft { failed: self.disks.remove(paths, how, &self.held()) })
            }
            Request::DiskApps => Ok(Reply::DiskApps { apps: self.disks.apps() }),
            Request::AppsRemove { apps } => {
                Ok(Reply::DiskLeft { failed: self.disks.uninstall(&apps, &self.held()) })
            }
            Request::DiskClose => {
                self.disks.close();
                Ok(Reply::Done)
            }
            Request::TermList => {
                let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
                let mut all: Vec<_> = terms.iter().map(|t| t.info(&lock(&t.inner))).collect();
                all.extend(self.chats.list());
                Ok(Reply::Terms { terms: all })
            }
            Request::TermAttach { term } => {
                let term = self.term(term)?;
                let inner = &mut *lock(&term.inner);
                let before = inner.viewers.iter().find(|v| v.client.id == client.id);
                let (wants, turn) = before.map_or((None, 0), |v| (v.wants, v.turn));
                inner.viewers.retain(|v| v.client.id != client.id);
                let mut viewer = Viewer { client: client.clone(), lacks_main: false, wants, turn };
                term.send_screen(&inner.screen, &inner.album, &mut viewer);
                inner.viewers.push(viewer);
                self.wake(&term);
                Ok(Reply::Done)
            }
            Request::TermDetach { term } => {
                self.unwatch(&*self.term(term)?, client.id, false);
                Ok(Reply::Done)
            }
            Request::TermResize { term, cols, rows, cell, claim } => {
                let term = self.term(term)?;
                let inner = &mut *lock(&term.inner);
                let cell = cell.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or(inner.screen.cell);
                let size = Size::new(cols, rows);
                let held = inner.hold.owner.filter(|&id| id != client.id && inner.has(id));
                let takes = claim || held.is_none() || inner.hold.weak;
                let mine = inner.hold.owner == Some(client.id);
                if claim {
                    inner.hold.turns += 1;
                }
                let turn = inner.hold.turns;
                if let Some(viewer) = inner.viewers.iter_mut().find(|v| v.client.id == client.id) {
                    viewer.wants = Some((size, cell));
                    if claim {
                        viewer.turn = turn;
                    }
                    if takes {
                        let weak = !claim && !(mine && !inner.hold.weak);
                        (inner.hold.owner, inner.hold.weak, inner.hold.vacant) =
                            (Some(client.id), weak, None);
                    }
                }
                if takes {
                    self.set_size(&term, inner, size, cell)?;
                }
                Ok(Reply::Done)
            }
            Request::ChatOpen { cwd, kind, command, session, title, model, effort, mode } => {
                let id = self.next_term.fetch_add(1, Ordering::Relaxed);
                let opening = Opening {
                    cwd: from_home(cwd),
                    kind,
                    command,
                    session,
                    title,
                    model,
                    effort,
                    mode,
                    role: None,
                };
                Ok(Reply::Term { term: self.chats.start(id, opening)? })
            }
            Request::Chat { term, act } => {
                let viewer: Arc<dyn Watcher> = client.clone();
                Ok(match self.chats.act(term, act, &viewer)? {
                    Done::Nothing => Reply::Done,
                    Done::Items(items, more) => Reply::ChatItems { items, more },
                    Done::Bytes(bytes) => Reply::Bytes { data: base64(&bytes) },
                })
            }
            Request::TermClose { term } if self.chats.close(term) => Ok(Reply::Done),
            Request::TermBusy { term } if self.chats.get(term).is_some() => {
                Ok(Reply::Busy { program: self.chats.get(term).and_then(|c| c.busy()) })
            }
            Request::TermClose { term } => {
                let term = self.term(term)?;
                self.close_terminal(&term);
                Ok(Reply::Done)
            }
            Request::TermClear { term } => {
                let term = self.term(term)?;
                let inner = &mut *lock(&term.inner);
                inner.screen.forget_history();
                // Agent tự vẽ phần cuối màn hình theo vị trí cũ, nên đừng đụng tới chữ đang hiện.
                if inner.agent.is_none() && term.is_idle() {
                    if inner.screen.term().mode().contains(TermMode::BRACKETED_PASTE) {
                        // Ctrl+L: shell tự xoá và vẽ lại cả dấu nhắc nhiều dòng lẫn chữ đang gõ dở.
                        term.write(b"\x0c");
                    } else {
                        inner.screen.keep_last_line();
                    }
                }
                term.send_all(inner);
                Ok(Reply::Done)
            }
            Request::TermRepair { term } => {
                let term = self.term(term)?;
                let inner = &mut *lock(&term.inner);
                inner.screen.repair();
                term.send_all(inner);
                Ok(Reply::Done)
            }
            Request::TermBusy { term } => {
                let term = self.term(term)?;
                let busy = term.session.get().and_then(|s| os::foreground(s)).filter(|f| !f.at_shell);
                Ok(Reply::Busy { program: busy.map(|f| f.name.unwrap_or_else(|| t!("a program").into())) })
            }
            Request::TermText { term, lines } => {
                Ok(Reply::Text { text: lock(&self.term(term)?.inner).screen.text(lines) })
            }
            Request::AgentReport { term, report } => {
                let term = self.term(term)?;
                let mut inner = lock(&term.inner);
                if status::apply(&mut inner.agent, report) {
                    self.broadcast(&Event::TermChanged { term: term.info(&inner) });
                }
                Ok(Reply::Done)
            }
            Request::AgentSessions { cwd, claude, codex, all } => {
                let user = os::home().ok_or(t!("The user folder was not found"))?;
                let mut found = sessions::list(&user, &cwd, &self.accounts(), &claude, &codex);
                found.truncate(if all { 500 } else { 60 });
                Ok(Reply::Sessions { sessions: found })
            }
            Request::Changes { place } => Ok(Reply::Changes { changes: git::changes(&place)? }),
            Request::Diff { place, path, old } => {
                Ok(Reply::Text { text: git::diff(&place, &path, old.as_deref())? })
            }
            Request::Commit { place, paths, message } => {
                Ok(Reply::Text { text: git::commit(&place, &paths, &message)? })
            }
            Request::RemoteLook { place } => Ok(Reply::Remote { remote: sync::look(&place)? }),
            Request::Fetch { place } => sync::fetch(&place).map(|()| Reply::Done),
            Request::Pull { place } => Ok(Reply::Text { text: sync::pull(&place)? }),
            Request::Push { place } => Ok(Reply::Text { text: sync::push(&place)? }),
            Request::Abort { place } => sync::abort(&place).map(|()| Reply::Done),
            Request::Discard { place, paths } => {
                Ok(Reply::Kept { kept: sync::discard(&place, &paths, &self.paths.discarded())? })
            }
            Request::Undiscard { place, kept } => {
                sync::restore(&place, &kept, &self.paths.discarded()).map(|_| Reply::Done)
            }
            Request::FileRead { path, from, unless, most, within } => {
                if let Some(within) = within {
                    files::must_be_in(&path, &within)?;
                }
                let (stamp, size) = files::stamp(&path)?;
                let data =
                    if unless == Some(stamp) { None } else { Some(base64(&files::read(&path, from, most)?)) };
                Ok(Reply::File { data, stamp, size })
            }
            Request::PictureWhole { term, file } => {
                let agent = lock(&self.term(term)?.inner).agent.clone();
                let log = agent.and_then(|a| {
                    let (id, user) = (a.session?, os::home()?);
                    // Tài khoản để ở thư mục riêng thì tìm ở đó trước.
                    let own = a.home.and_then(|home| crate::chat::import::inside(&home, &id));
                    own.or_else(|| crate::chat::import::find(&user, &id))
                });
                let path = log.and_then(|log| pictures::whole::find(&self.shelf, &log, &file));
                Ok(Reply::Spot { spot: path.map(|path| files::Spot { path, folder: false, which: 0 }) })
            }
            Request::FileSpot { term, place, names } => {
                Ok(Reply::Spot { spot: files::spot(&self.stands(term), &place, &names) })
            }
            Request::FileFind { place, query } => {
                let folders = folders_at(&self.paths, &place);
                Ok(Reply::Files { files: files::find_with(&place, &folders, &query, 8) })
            }
            Request::TextFind { place, query, asker } => {
                let (found, more) = grep::grep_with(&place, &folders_at(&self.paths, &place), &query, asker)?;
                Ok(Reply::Texts { found, more })
            }
            Request::FileMake { place, path, dir } => edit::make(&place, &path, dir).map(|()| Reply::Done),
            Request::FileBring { place, dir, from, take } => {
                edit::bring(&place, &dir, &from, take).map(|()| Reply::Done)
            }
            Request::FileRename { place, path, to } => edit::rename(&place, &path, &to).map(|()| Reply::Done),
            Request::FileTrash { place, path } => {
                Ok(Reply::Kept { kept: Some(edit::trash(&place, &path, &self.paths.discarded())?) })
            }
            Request::FileUntrash { place, kept } => {
                Ok(Reply::Text { text: edit::bring_back(&place, &kept, &self.paths.discarded())? })
            }
            Request::Log { place, path, skip } => {
                Ok(Reply::Log { entries: history::log(&place, path.as_deref(), skip)? })
            }
            Request::CommitLook { place, hash } => {
                Ok(Reply::CommitInfo { detail: history::detail(&place, &hash)? })
            }
            Request::CommitDiff { place, hash, path, old } => {
                let (diff, after) = history::diff(&place, &hash, &path, old.as_deref())?;
                Ok(Reply::CommitDiff { diff, after })
            }
            Request::BranchSwitch { place, branch, create } => {
                history::switch(&place, &branch, create)?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::Web { action, mut aim } => {
                // Agent đứng ở thư mục con thì vẫn là agent của worktree đó.
                if let Some(place) = crate::proto::place_of(&self.store.list(), &aim.place) {
                    aim.place = place.to_owned();
                }
                Ok(match self.browser.run(action, &aim)? {
                    web::Answer::Text(text) => Reply::Text { text },
                    web::Answer::Picture(png) => Reply::Bytes { data: base64(&png) },
                })
            }
            Request::WebStateGet => Ok(Reply::Web { state: self.browser.state() }),
            Request::WebWatch { width, height, scale, tab } => {
                self.browser.watch(client.id, width, height, scale, tab);
                Ok(Reply::Done)
            }
            Request::WebSize { tab, width, height, scale } => {
                self.browser.size(&tab, width, height, scale);
                Ok(Reply::Done)
            }
            Request::WebUnwatch { tab } => {
                self.browser.unwatch(client.id, tab.as_ref());
                Ok(Reply::Done)
            }
            Request::WebSeen => {
                self.browser.seen(client.id);
                Ok(Reply::Done)
            }
            Request::WebSaw { n } => {
                self.browser.saw_pointer(n);
                Ok(Reply::Done)
            }
            Request::WebInput { input, tab } => {
                self.browser.input(input, tab);
                Ok(Reply::Done)
            }
            Request::Ports { place } => Ok(Reply::Ports { ports: ports::list(&place) }),
            Request::ProjectList => Ok(Reply::Projects { projects: self.store.list() }),
            Request::ProjectAdd { path } => self.add_project(&from_home(path)),
            Request::ProjectClone { into, url } => {
                let into = from_home(into);
                let stop = Arc::new(AtomicBool::new(false));
                lock(&self.cloning).insert(into.clone(), stop.clone());
                let last = Mutex::new((String::new(), Instant::now()));
                let tell = |text: String| {
                    let mut last = lock(&last);
                    // Git báo hàng trăm lần mỗi giây; mắt người chỉ cần vài lần.
                    if last.0 != text && (last.0.is_empty() || last.1.elapsed() > Duration::from_millis(150))
                    {
                        *last = (text.clone(), Instant::now());
                        self.broadcast(&Event::Cloning { into: into.clone(), text });
                    }
                };
                let made = begin::clone(&into, &url, &stop, &tell);
                lock(&self.cloning).remove(&into);
                self.add_project(&made?)
            }
            Request::ProjectCloneStop { into } => {
                if let Some(stop) = lock(&self.cloning).get(&from_home(into)) {
                    stop.store(true, Ordering::Relaxed);
                }
                Ok(Reply::Done)
            }
            Request::ProjectCreate { into, title, git } => {
                self.add_project(&begin::create(&from_home(into), &title, git)?)
            }
            Request::ProjectGit { project } => {
                begin::start_git(&self.store.repo(&project)?)?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::AgentsFind => {
                let (found, git) = begin::found(&user_path());
                Ok(Reply::Agents { found, git, accounts: self.accounts() })
            }
            Request::Loads => {
                let projects = self.store.list();
                let places = projects.iter().flat_map(|p| {
                    std::iter::once(p.path.clone()).chain(p.worktrees.iter().map(|w| w.path.clone()))
                });
                Ok(Reply::Loads { load: self.meter.read(&places.collect::<Vec<_>>(), &self.roots()) })
            }
            Request::ProgramsStop { all } => match load::stop(&all) {
                0 => Ok(Reply::Done),
                left => Err(t!("{left} programs could not be stopped. They may run with higher rights.")),
            },
            Request::Folders { at } => {
                let (here, up, all) = files::folders(at.map(from_home).as_deref())?;
                Ok(Reply::Folders { here, up, all })
            }
            Request::FilePut { key, name, from, data } => {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD.decode(data);
                let bytes = bytes.map_err(|_| t!("A piece of the incoming file is damaged"))?;
                let path = files::receive(&self.paths.home, &key, &name, from, &bytes)?;
                Ok(Reply::Text { text: path.display().to_string() })
            }
            Request::ProjectForget { project } => {
                self.store.forget(&project)?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::ProjectSetup { project, setup } => {
                self.store.set_setup(&project, &setup)?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::LoginsFind => {
                Ok(Reply::Logins { desks: crate::forges::look(&self.paths, &user_path()) })
            }
            Request::LoginDo { login, deed } => {
                crate::forges::act(&self.paths, &user_path(), &login, &deed)?;
                Ok(Reply::Done)
            }
            Request::ProjectLogin { project, forge, login } => {
                if let Some(login) = &login {
                    crate::forges::verify(&self.paths, &user_path(), login)?;
                }
                self.store.set_login(&project, forge, login.as_ref())?;
                // Shell mở sẵn còn mang tài khoản cũ.
                self.drop_spares(|_| true);
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::ProjectTie { project } => {
                Ok(Reply::Tie { tie: crate::forges::tie(&self.store.repo(&project)?) })
            }
            Request::ProjectLink { project, path } => {
                self.store.link(&project, &from_home(path))?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::ProjectUnlink { project, path } => {
                self.store.unlink(&project, &path)?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Done)
            }
            Request::BranchList { project } => {
                let repo = self.store.repo(&project)?;
                let branches = git::branches(&repo)?;
                let remote = history::far_branches(&repo, &branches)?;
                Ok(Reply::Branches { branches, remote, default: git::default_base(&repo) })
            }
            Request::WorktreeCreate { project, branch, base } => {
                let repo = self.store.repo(&project)?;
                let parent = self.store.worktree_parent(&project)?;
                let worktree = git::create(&repo, &parent, &branch, base.as_deref())?;
                self.broadcast(&Event::ProjectsChanged);
                Ok(Reply::Worktree { worktree })
            }
            Request::WorktreeCheck { project, path } => {
                Ok(Reply::Removal { check: self.check_removal(&project, &path)? })
            }
            Request::WorktreeRemove { project, path, force } => {
                let check = self.check_removal(&project, &path)?;
                if !force && !check.is_safe() {
                    return Err(
                        t!("The worktree has unsaved work or open terminals, so it was not deleted").into()
                    );
                }
                self.drop_spares(|s| s.term.cwd.starts_with(&path));
                let closing: Vec<_> = check.terminals.iter().filter_map(|&id| self.term(id).ok()).collect();
                for term in &closing {
                    self.close_terminal(term);
                }
                for &id in &check.terminals {
                    self.chats.close(id);
                }
                wait_for_exit(&closing, Duration::from_secs(3));
                // Còn ai đứng trong đó thì Windows không cho xoá, và máy chủ thử sẽ tạo lại file ngay sau khi xoá.
                let inside: Vec<_> = load::inside(&path).iter().map(|p| (p.pid, p.started)).collect();
                load::stop(&inside);
                let result = git::remove(&self.store.repo(&project)?, &path, &self.paths.worktrees());
                self.broadcast(&Event::ProjectsChanged);
                result.map(|()| Reply::Done)
            }
            Request::Upgrade { exe } => {
                // Máy khác gọi tới thì không biết bản mới nằm ở đâu, nên để trống.
                let own =
                    || self.paths.home.join("bin").join(format!("x-agents{}", std::env::consts::EXE_SUFFIX));
                let exe = if exe.as_os_str().is_empty() { own() } else { exe };
                if handover::build_of(&exe)? != crate::BUILD {
                    // Thay bản mới là tắt agent của chat. Đang trả lời dở thì để nó nói xong đã.
                    if let Some(name) = self.chats.busy() {
                        *lock(&self.later) = Some(exe);
                        return Err(t!("{name} is still busy in a chat. It switches to the new \
                             version when done."));
                    }
                    self.end(End::Upgrade(exe));
                }
                Ok(Reply::Done)
            }
            Request::Shutdown { force } => {
                let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
                let alive =
                    terms.iter().filter(|t| !t.is_resting() && lock(&t.inner).exited.is_none()).count();
                if alive > 0 && !force {
                    return Err(t!("{alive} terminals are still running. Add --force to stop them all."));
                }
                self.end(End::Stop);
                Ok(Reply::Done)
            }
        }
    }

    fn check_removal(&self, project: &str, path: &Path) -> Result<proto::RemovalCheck, String> {
        let mut check = git::check_removal(&self.store.repo(project)?, path)?;
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        check.terminals = terms
            .iter()
            .filter(|t| t.cwd.starts_with(path) && lock(&t.inner).exited.is_none())
            .map(|t| t.id)
            .chain(self.chats.list().iter().filter(|c| c.cwd.starts_with(path)).map(|c| c.id))
            .collect();
        check.programs = load::strays(path, &self.roots());
        Ok(check)
    }

    fn term(&self, id: TermId) -> Result<Arc<Terminal>, String> {
        lock(&self.terms).get(&id).cloned().ok_or_else(|| t!("There is no terminal {id}"))
    }

    fn add_project(&self, path: &Path) -> Result<Reply, String> {
        let project = self.store.add(path)?;
        self.broadcast(&Event::ProjectsChanged);
        Ok(Reply::Project { project })
    }

    fn broadcast(&self, event: &Event) {
        for client in lock(&self.clients).iter() {
            client.send(&Message::Event { event: event.clone() });
        }
    }

    fn open_terminal(
        self: &Arc<Self>,
        cwd: &Path,
        command: Option<String>,
        size: Size,
    ) -> Result<TermInfo, String> {
        let cwd = os::real(cwd).map_err(|e| t!("Could not open {}: {e}", cwd.display()))?;
        if !cwd.is_dir() {
            return Err(t!("{} is not a folder", cwd.display()));
        }
        self.forget_old_terminals();
        // Dự án có thư mục ngoài thì agent mở trong đó cũng được vào.
        let command = command.map(|line| {
            let folders = folders_at(&self.paths, &cwd);
            match self.agent_kind(&line).filter(|_| !folders.is_empty()) {
                Some(kind) => crate::agents::with_folders(kind, &line, &folders),
                None => line,
            }
        });
        let shell = self.shell()?;
        let term = match self.take_spare(&cwd, &shell, command.as_deref(), size) {
            Some(term) => {
                // Mở sẵn ngay cái kế tiếp, để bấm "+" hai lần liền thì lần sau cũng nhanh.
                let (daemon, cwd) = (self.clone(), cwd.clone());
                std::thread::spawn(move || daemon.prepare(&cwd, size));
                term
            }
            None => self.spawn(&cwd, &shell, command, size, false)?,
        };
        lock(&self.terms).insert(term.id, term.clone());
        let info = term.info(&lock(&term.inner));
        self.broadcast(&Event::TermOpened { term: info.clone() });
        Ok(info)
    }

    /// Dòng lệnh này mở agent nào.
    fn agent_kind(&self, line: &str) -> Option<Kind> {
        let known = self.accounts();
        let set = Commands::load(&self.paths.agents());
        crate::agents::KINDS.into_iter().find(|&kind| launches(line, &known, &set, kind))
    }

    /// Shell theo cài đặt của máy.
    fn shell(&self) -> Result<String, String> {
        let wanted = Settings::load(&self.paths.settings()).shell;
        if wanted.is_empty() {
            return Ok(os::login_shell());
        }
        // Shell đã chọn vừa bị gỡ: báo rõ, đừng lặng lẽ mở cái khác.
        let found =
            find_shell(&wanted, &user_path()).map_err(|e| t!("{e}. Choose another one in Settings."))?;
        Ok(found.to_string_lossy().into_owned())
    }

    fn prepare(self: &Arc<Self>, cwd: &Path, size: Size) -> Result<(), String> {
        let cwd = os::real(cwd).map_err(|e| e.to_string())?;
        let shell = self.shell()?;
        let old: Vec<Spare> = {
            let mut spares = lock(&self.spares);
            if let Some(at) = spares.iter().position(|s| s.fits(&cwd, &shell)) {
                let spare = spares.remove(at);
                spares.push(spare);
                return Ok(());
            }
            let term = self.spawn(&cwd, &shell, None, size, true)?;
            // Cùng chỗ mà không dùng được nữa thì bỏ luôn, đừng để nó chiếm suất.
            let (mut old, keep): (Vec<_>, Vec<_>) = spares.drain(..).partition(|s| s.term.cwd == cwd);
            *spares = keep;
            spares.push(Spare { term, shell, born: Instant::now() });
            let extra = spares.len().saturating_sub(KEEP_SPARES);
            old.extend(spares.drain(..extra));
            old
        };
        old.into_iter().for_each(Spare::discard);
        Ok(())
    }

    /// Lấy shell dự phòng nếu dùng được, và gõ `command` vào nếu có.
    fn take_spare(
        &self,
        cwd: &Path,
        shell: &str,
        command: Option<&str>,
        size: Size,
    ) -> Option<Arc<Terminal>> {
        let term = {
            let mut spares = lock(&self.spares);
            let ready = |s: &Spare| s.fits(cwd, shell) && (command.is_none() || s.at_prompt());
            let at = spares.iter().position(ready)?;
            spares.remove(at).term
        };
        {
            let mut inner = lock(&term.inner);
            term.hidden.store(false, Ordering::SeqCst);
            if inner.screen.size() != size {
                inner.screen.resize(size);
                let _ = term.fit(&inner);
            }
        }
        if let Some(command) = command {
            let _ = term.command.set(command.to_owned());
            lock(&term.inner).agent = agent_of(command);
            term.write(format!("{}\r", self.launch_line(command)).as_bytes());
        }
        Some(term)
    }

    fn drop_spares(&self, only: impl Fn(&Spare) -> bool) {
        let gone: Vec<_> = lock(&self.spares).extract_if(.., |s| only(s)).collect();
        gone.into_iter().for_each(Spare::discard);
    }

    fn spawn(
        self: &Arc<Self>,
        cwd: &Path,
        shell: &str,
        command: Option<String>,
        size: Size,
        hidden: bool,
    ) -> Result<Arc<Terminal>, String> {
        let id = self.next_term.fetch_add(1, Ordering::Relaxed);
        let inner = Inner {
            agent: command.as_deref().and_then(agent_of),
            screen: Screen::new(size, HISTORY),
            album: Album::new(self.shelf.clone(), Vec::new()),
            title: String::new(),
            exited: None,
            viewers: Vec::new(),
            hold: Hold::default(),
        };
        let term = Terminal::new(id, cwd.to_owned(), command.clone(), hidden, inner);
        self.start(&term, shell, command.as_deref(), cwd, size)?;
        Ok(term)
    }

    /// Mở shell cho một terminal đã có chỗ.
    fn start(
        self: &Arc<Self>,
        term: &Arc<Terminal>,
        shell: &str,
        command: Option<&str>,
        cwd: &Path,
        size: Size,
    ) -> Result<(), String> {
        let run = command.map(|run| self.launch_line(run));
        let args = os::shell_args(shell, run.as_deref(), cwd);
        let request = SpawnRequest {
            pty_id: term.id as u32,
            file: shell.to_owned(),
            args,
            cwd: Some(cwd.to_str().ok_or(t!("The path is not UTF-8"))?.to_owned()),
            env: Some({
                let mut env = child_env(term.id, &self.paths);
                crate::forges::env_at(cwd).lay_over(&mut env);
                env
            }),
            name: Some("xterm-256color".into()),
            cols: size.cols,
            rows: size.rows,
            #[cfg(unix)]
            pixels: None,
            active_process_limit: None,
            conpty_dll_path: os::console_host(&self.paths.home),
            prefer_system_conpty: std::env::var_os("X_AGENTS_SYSTEM_CONSOLE").is_some(),
            meta: None,
        };
        let (on_data, on_event) = self.callbacks(term);
        let (session, _, io) = PtySession::spawn(request, on_data, on_event, Arc::new(|_, _| {}))
            .map_err(|e| t!("Could not open the terminal: {e}"))?;
        term.born.store(status::now(), Ordering::Relaxed);
        term.give(session.clone());
        // App có thể đã đổi cỡ trong lúc shell đang mở. Bỏ sót là chương trình in rộng hơn màn hình, chữ vỡ hết.
        let _ = term.fit(&lock(&term.inner));
        session.start_io(io);
        Ok(())
    }

    /// Lệnh để hỏi hạn mức. `own` là lệnh đặt ở app, có thể là alias chỉ có ở máy đang mở app.
    fn asking_line(&self, user: &Path, kind: Kind, home: Option<&Path>, own: &str) -> String {
        let all = self.accounts();
        let known = accounts::first_word(own).is_some_and(|word| {
            word == kind.default_command()
                || all.iter().any(|a| a.name == word)
                || os::find_program(&word, &user_path()).is_some()
        });
        let line = accounts::command_for(&all, user, kind, home, if known { own } else { "" });
        if cfg!(windows) { accounts::plain(&all, user, kind, &line) } else { line }
    }

    fn accounts(&self) -> Vec<Account> {
        let shell = self.shell().unwrap_or_default();
        os::home().map_or(Vec::new(), |user| accounts::all(&user, &shell))
    }

    /// Chương trình đứng đầu mỗi terminal và mỗi cuộc chat.
    fn roots(&self) -> Vec<Root> {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        let terms = terms.iter().filter_map(|t| {
            let pid = t.session.get()?.inspect().pid?;
            Some(Root { pid, term: t.id, cwd: t.cwd.clone() })
        });
        terms.chain(self.chats.roots()).collect()
    }

    // ── Nhớ terminal qua những lần tắt máy ──

    /// Ghi những gì đã đổi. `now`: sắp tắt, ghi hết.
    fn remember(&self, now: bool) {
        lock(&self.leaving).retain(|(id, at)| {
            let stay = at.elapsed() < FORGET_AFTER;
            if !stay {
                self.memory.forget(*id);
            }
            stay
        });
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        for term in terms {
            let Some(session) = term.session.get() else { continue };
            let gone = lock(&term.inner).exited.map(|at| at.elapsed());
            if let Some(gone) = gone {
                if gone > FORGET_AFTER && lock(&term.noted).note.take().is_some() {
                    self.memory.forget(term.id);
                }
                continue;
            }
            if let Err(e) = self.remember_one(&term, session, now) {
                eprintln!("Could not remember terminal {}: {e}", term.id);
            }
        }
    }

    fn remember_one(&self, term: &Terminal, session: &PtySession, all: bool) -> io::Result<()> {
        let mut noted = lock(&term.noted);
        let (time, touched) = (status::now(), term.touched.load(Ordering::Relaxed));
        // Chữ còn đang chạy thì đợi nó ngừng, nhưng không đợi mãi.
        let quiet = time >= touched + 2 || time >= noted.screen + REMEMBER_BUSY;
        let fresh = touched >= noted.screen && (quiet || all);
        // Shell có in gì đó thì mới có thể đã đổi thư mục.
        let at = if fresh {
            os::foreground(session).filter(|f| f.at_shell).map(|f| os::cwd_of(f.id as u32))
        } else {
            None
        };
        let at = match at {
            Some(at) => at.filter(|at| *at != term.cwd),
            None => noted.note.as_ref().and_then(|n| n.at.clone()),
        };
        let (note, screen) = {
            let inner = lock(&term.inner);
            let who = |a: &AgentInfo| Who {
                kind: a.kind.clone(),
                session: a.session.clone(),
                home: a.home.clone(),
                task: a.task.clone(),
            };
            let note = Note {
                id: term.id,
                cwd: term.cwd.clone(),
                at,
                command: term.command.get().cloned(),
                title: inner.title.clone(),
                agent: inner.agent.as_ref().map(who),
                size: inner.screen.size(),
                born: term.born.load(Ordering::Relaxed),
                pictures: inner.album.seen(&inner.screen),
            };
            // Đang mở vim hay less thì màn hình chính vẫn như lần ghi trước.
            let main = !inner.screen.term().mode().contains(TermMode::ALT_SCREEN);
            (note, (fresh && main).then(|| inner.screen.last_lines(memory::LINES)))
        };
        if let Some(screen) = screen {
            self.memory.screen(term.id, &screen)?;
        }
        if fresh {
            // Chữ tới trong đúng giây này thì lần sau ghi lại.
            noted.screen = time;
        }
        if noted.note.as_ref() != Some(&note) {
            self.memory.note(&note)?;
            noted.note = Some(note);
        }
        Ok(())
    }

    /// Đặt lại một terminal của lần chạy trước. Chưa mở chương trình nào.
    fn lay_down(&self, note: Note, text: &[u8]) {
        let mut screen = Screen::new(note.size, HISTORY);
        // Agent in lại cả cuộc trò chuyện khi mở tiếp. Bỏ lần in trước, không thì mỗi lần tắt máy lại dài gấp đôi.
        let again = note.agent.is_some().then(|| memchr::memmem::find(text, woken().as_bytes())).flatten();
        let kept = match again {
            // Bỏ cả dòng trống ngăn phía trên dòng báo đó.
            Some(at) => {
                let line = memchr::memmem::rfind(&text[..at], b"\r\n").unwrap_or(0);
                text[..line].strip_suffix(b"\r\n").unwrap_or(&text[..line])
            }
            None => text,
        };
        screen.feed(kept);
        screen.repair();
        let agent = note.agent.as_ref().map(|who| {
            let mut agent = AgentInfo::new(&who.kind, State::Ready, false);
            (agent.session, agent.home, agent.task) =
                (who.session.clone(), who.home.clone(), who.task.clone());
            agent
        });
        let album = Album::new(self.shelf.clone(), note.pictures.clone());
        let inner = Inner {
            agent,
            screen,
            album,
            title: note.title.clone(),
            exited: None,
            viewers: Vec::new(),
            hold: Hold::default(),
        };
        let term = Terminal::new(note.id, note.cwd.clone(), note.command.clone(), false, inner);
        *lock(&term.noted) = Noted { note: Some(note.clone()), screen: status::now() };
        *lock(&term.resting) = Some(note);
        lock(&self.terms).insert(term.id, term);
    }

    /// Có người xem tới terminal còn từ trước khi tắt máy: mở lại shell, và phiên agent nếu có.
    fn wake(self: &Arc<Self>, term: &Arc<Terminal>) {
        let Some(note) = lock(&term.resting).take() else { return };
        let (daemon, term) = (self.clone(), term.clone());
        self.busy.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let (cwd, line, said) = daemon.way_back(&note);
            let size = lock(&term.inner).screen.size();
            // Cửa sổ lệnh của Windows mở ra là xoá màn hình: đẩy chữ cũ lên phần đã cuộn qua trước.
            let room = if cfg!(windows) { "\r\n".repeat(usize::from(size.rows)) } else { String::new() };
            daemon.on_output(&term, format!("\r\n\x1b[0;2m{}{said} ──\x1b[0m\r\n{room}", woken()).as_bytes());
            let shell = daemon.shell();
            let done = shell.and_then(|shell| daemon.start(&term, &shell, line.as_deref(), &cwd, size));
            if let Err(e) = done {
                daemon.on_output(&term, format!("{e}\r\n").as_bytes());
                lock(&term.inner).exited = Some(Instant::now());
            }
            let info = term.info(&lock(&term.inner));
            daemon.broadcast(&Event::TermChanged { term: info });
            daemon.busy.fetch_sub(1, Ordering::SeqCst);
        });
    }

    /// Mở lại ở thư mục nào, bằng lệnh nào, và nói gì với người xem.
    fn way_back(&self, note: &Note) -> (PathBuf, Option<String>, String) {
        let here = note.at.clone().filter(|at| at.is_dir()).unwrap_or_else(|| note.cwd.clone());
        let plain = t!("after a shutdown").to_owned();
        let Some((who, kind)) = note.agent.as_ref().and_then(|w| Some((w, w.known()?))) else {
            let was = note.command.as_ref().map(|c| t!("{plain}. Last command: {c}"));
            return (here, None, was.unwrap_or(plain));
        };
        let user = os::home().unwrap_or_default();
        let known = self.accounts();
        let set = Commands::load(&self.paths.agents());
        // Terminal này mở bằng lệnh nào thì lệnh đó hợp nhất; không thì theo Cài đặt.
        let own = note.command.as_deref().filter(|c| launches(c, &known, &set, kind)).map(bare);
        let own = own.unwrap_or_else(|| set.get(kind).to_owned());
        let name = kind.label();
        let again = |home: Option<&Path>, id: &str| accounts::resume(&known, &user, kind, home, id, &own);
        let taken = |id: &str| !lock(&self.resumed).insert(id.to_owned());
        let found = match (kind, &who.session) {
            (Kind::Claude, Some(id)) => sessions::origin(&user, id)
                .map(|(home, cwd)| (if cwd.is_dir() { cwd } else { here.clone() }, again(Some(&home), id))),
            (Kind::Codex, Some(id)) => Some((here.clone(), again(who.home.as_deref(), id))),
            // Codex không báo mã phiên: lấy phiên mới nhất của thư mục này có từ sau khi terminal mở.
            (Kind::Codex, None) => sessions::list(&user, &here, &known, "", &own)
                .into_iter()
                .find(|s| s.kind == Kind::Codex && s.at >= note.born && !taken(&s.id))
                .map(|s| (here.clone(), s.resume)),
            _ => None,
        };
        match found {
            Some((cwd, line)) => {
                (cwd, Some(line), t!("after a shutdown, continuing the {name} conversation"))
            }
            // Chưa nói câu nào thì chưa có gì để tiếp: mở mới, vẫn đúng tài khoản.
            None => {
                let line = accounts::command_for(&known, &user, kind, who.home.as_deref(), &own);
                (here, Some(line), t!("{plain}, {name} starts a new one"))
            }
        }
    }

    /// Chữ và tin từ terminal chạy vào đâu.
    fn callbacks(self: &Arc<Self>, term: &Arc<Terminal>) -> (DataCallback, EventCallback) {
        let (on_data, to) = (Arc::downgrade(self), Arc::downgrade(term));
        let (on_event, of) = (Arc::downgrade(self), Arc::downgrade(term));
        (
            Arc::new(move |_, _, bytes| {
                if let (Some(daemon), Some(term)) = (on_data.upgrade(), to.upgrade()) {
                    daemon.on_output(&term, bytes);
                }
            }),
            Arc::new(move |event| {
                if let (Some(daemon), Some(term), HostEvent::Exit { exit_code, signal, .. }) =
                    (on_event.upgrade(), of.upgrade(), event)
                {
                    let mut inner = lock(&term.inner);
                    inner.exited = Some(Instant::now());
                    if term.hidden.load(Ordering::SeqCst) {
                        return;
                    }
                    daemon.broadcast(&Event::TermExited { term: term.id, code: exit_code, signal });
                }
            }),
        )
    }

    fn on_output(self: &Arc<Self>, term: &Arc<Terminal>, bytes: &[u8]) {
        let mut unknown = false;
        let reply = {
            term.touched.store(status::now(), Ordering::Relaxed);
            let inner = &mut *lock(&term.inner);
            let Taken { text, effects: fx, fresh } = inner.album.take(bytes, &mut inner.screen);
            for viewer in &mut inner.viewers {
                if fx.left_alt && viewer.lacks_main {
                    term.send_screen(&inner.screen, &inner.album, viewer);
                } else {
                    term.send_pictures(&fresh, viewer);
                    if !text.is_empty() {
                        viewer.client.push(Frame::Data(term.id, text.to_vec()));
                    }
                }
                if let Some(text) = &fx.copy {
                    let event = Event::TermCopy { term: term.id, text: text.clone() };
                    viewer.client.send(&Message::Event { event });
                }
            }
            let hidden = term.hidden.load(Ordering::SeqCst);
            if fx.bell && !hidden {
                self.broadcast(&Event::TermBell { term: term.id });
            }
            if let Some(title) = fx.title {
                unknown = inner.agent.is_none() && status::from_title(&title).is_some();
                let moved = status::title_changed(&mut inner.agent, &title, || None);
                // Ký hiệu quay đổi chục lần mỗi giây; bỏ nó đi thì chỉ báo khi tên thật sự đổi.
                let title = status::plain_title(&title);
                let renamed = title != inner.title;
                if renamed {
                    inner.title = title.to_owned();
                }
                if (renamed || moved) && !hidden {
                    self.broadcast(&Event::TermChanged { term: term.info(inner) });
                }
            }
            fx.reply
        };
        if unknown {
            self.identify(term);
        }
        if !reply.is_empty() {
            term.write(&reply);
        }
    }

    /// Tiêu đề trông như của một agent: xem chương trình đang chạy có đúng là agent không.
    fn identify(self: &Arc<Self>, term: &Arc<Terminal>) {
        let (now, last) = (status::now(), term.looked.load(Ordering::Relaxed));
        if now < last + 3 || term.looked.swap(now, Ordering::Relaxed) != last {
            return;
        }
        let (daemon, term) = (self.clone(), term.clone());
        std::thread::spawn(move || {
            let Some(session) = term.session.get() else { return };
            let Some(front) = os::foreground(session) else { return };
            let Some(kind) = agent_in(&Running::default().lines(session, front.id)) else { return };
            let mut inner = lock(&term.inner);
            let title = format!("⠋ {}", inner.title);
            if status::title_changed(&mut inner.agent, &title, || Some(kind)) {
                daemon.broadcast(&Event::TermChanged { term: term.info(&inner) });
            }
        });
    }

    /// Agent đã thoát mà không báo (bị kill, hoặc không có hook): terminal trở lại là shell thường.
    /// Agent nào còn, agent nào mới: soát chương trình đang giữ tiền cảnh của từng terminal. Nhờ vậy agent
    /// không có hook, hay bạn tự gõ lệnh mở, cũng có mặt trong danh sách.
    fn watch_agents(&self) {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        let mut running = Running::default();
        for term in terms {
            let Some(session) = term.session.get() else { continue };
            // Trên Unix không dựa vào "shell có tiến trình con hay không": nhiều dấu nhắc zsh luôn nuôi sẵn một cái.
            let Some(Foreground { id: group, at_shell, .. }) = os::foreground(session) else { continue };
            let (known, hooked) =
                lock(&term.inner).agent.as_ref().map_or((false, false), |a| (true, a.hooked));
            let moved = term.group.swap(group, Ordering::Relaxed) != group;
            // Chỉ gọi `ps` khi câu trả lời có thể đã khác.
            if !moved && !(known && at_shell) {
                continue;
            }
            match agent_in(&running.lines(session, group)) {
                Some(kind) if !known => {
                    let mut inner = lock(&term.inner);
                    let state = status::from_title(&inner.title).unwrap_or(State::Ready);
                    let state = if state == State::Done { State::Ready } else { state };
                    inner.agent.get_or_insert_with(|| AgentInfo::new(kind, state, false));
                    self.broadcast(&Event::TermChanged { term: term.info(&inner) });
                }
                // Shell nạp cấu hình có thể mất vài giây rồi mới tới lượt agent: để lần soát sau xem lại.
                None if known
                    && !hooked
                    && status::now() < term.born.load(Ordering::Relaxed) + SHELL_START.as_secs() =>
                {
                    term.group.store(0, Ordering::Relaxed);
                }
                None if known => {
                    let mut inner = lock(&term.inner);
                    inner.agent = None;
                    self.broadcast(&Event::TermChanged { term: term.info(&inner) });
                }
                _ => {}
            }
        }
    }

    /// Tới hẹn thì dọn ổ đĩa ở phía sau, lúc không agent nào đang làm.
    fn tidy_disk(&self) {
        let file = self.paths.settings();
        let due = Settings::load(&file).tidy.is_due(status::now());
        if !due || self.is_working() || self.tidying.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(me) = self.own.upgrade() else { return };
        std::thread::spawn(move || {
            let done = Disks::tidy(me.paths.home.clone(), || me.held());
            let mut settings = Settings::load(&file);
            let now = status::now();
            settings.tidy.since = now;
            match done {
                Ok((bytes, count, log)) => {
                    settings.tidy.last = Some((now, bytes, count));
                    let _ = std::fs::write(me.paths.home.join("tu-don.txt"), log.join("\n") + "\n");
                }
                Err(e) => eprintln!("Automatic disk cleaning: {e}"),
            }
            if let Err(e) = settings.save(&file) {
                eprintln!("Could not save the settings: {e}");
            }
            me.tidying.store(false, Ordering::SeqCst);
        });
    }

    /// Có agent nào đang làm không. Việc chạy nền không tính: một máy chủ thử sẽ giữ máy thức mãi.
    fn is_working(&self) -> bool {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        let working = |t: &Arc<Terminal>| {
            lock(&t.inner).agent.as_ref().is_some_and(|a| a.state == State::Running || !a.children.is_empty())
        };
        terms.iter().any(working) || self.chats.working().is_some()
    }

    fn keep_awake(&self) {
        let wanted = self.is_working() && Settings::load(&self.paths.settings()).awake;
        lock(&self.awake).set(wanted);
    }

    /// Lệnh thật sự chạy: Claude được kèm cài đặt để báo hạn mức.
    fn launch_line(&self, command: &str) -> String {
        let own = Commands::load(&self.paths.agents()).claude;
        let known = self.accounts();
        let known = known.iter().filter(|a| a.kind == Kind::Claude).map(|a| a.name.as_str());
        let own: Vec<&str> = known.chain([own.as_str()]).collect();
        usage::with_settings(command, &own, &self.paths.claude_settings())
    }

    fn close_terminal(&self, term: &Arc<Terminal>) {
        if lock(&self.terms).remove(&term.id).is_none() {
            return;
        }
        if let Some(session) = term.session.get() {
            session.dispose();
        }
        let died = lock(&term.inner).exited.is_some();
        if died {
            lock(&self.leaving).push((term.id, Instant::now()));
        } else {
            self.memory.forget(term.id);
        }
        self.broadcast(&Event::TermClosed { term: term.id });
    }

    fn forget_old_terminals(&self) {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        for term in terms {
            let stale = {
                let inner = lock(&term.inner);
                inner.viewers.is_empty() && inner.exited.is_some_and(|at| at.elapsed() > KEEP_EXITED)
            };
            if stale {
                self.close_terminal(&term);
            }
        }
    }

    fn end(&self, how: End) {
        *lock(&self.ending.0) = Some(how);
        self.ending.1.notify_all();
    }

    fn wait_until_stopped(&self, idle_exit: Option<Duration>) -> End {
        let mut idle_since: Option<Instant> = None;
        let mut ending = lock(&self.ending.0);
        loop {
            if let Some(end) = ending.take() {
                return end;
            }
            let tick = Duration::from_secs(5).min(idle_exit.unwrap_or(Duration::MAX));
            ending = self.ending.1.wait_timeout(ending, tick).unwrap_or_else(|e| e.into_inner()).0;
            if ending.is_some() {
                continue;
            }
            self.watch_agents();
            self.settle_sizes();
            self.keep_awake();
            self.remember(false);
            self.chats.tidy();
            self.tidy_disk();
            if self.chats.busy().is_none()
                && let Some(exe) = lock(&self.later).take()
            {
                return End::Upgrade(exe);
            }
            // Không còn app nào nối vào thì giữ shell dự phòng chỉ tốn RAM.
            if lock(&self.clients).is_empty() {
                self.drop_spares(|_| true);
            }
            let Some(limit) = idle_exit else { continue };
            let idle = lock(&self.clients).is_empty()
                && lock(&self.terms).values().all(|t| t.is_resting())
                && !self.browser.is_running()
                && !self.chats.is_running()
                && !self.bots.is_needed()
                && !self.tidying.load(Ordering::SeqCst)
                && self.busy.load(Ordering::SeqCst) == 0;
            if !idle {
                idle_since = None;
            } else if idle_since.get_or_insert_with(Instant::now).elapsed() >= limit {
                return End::Stop;
            }
        }
    }

    /// Dừng đọc mọi terminal và ghi lại chúng. Chương trình bên trong vẫn chạy, chữ mới nằm chờ ở hệ điều hành.
    fn pack(
        &self,
        keep: impl Fn(&PtySession) -> Result<x_agents_pty::Kept, String>,
    ) -> Result<Saved, String> {
        // Lệnh git đang dở mà bị cắt thì hỏng việc của bạn.
        let start = Instant::now();
        while self.busy.load(Ordering::SeqCst) > 0 {
            if start.elapsed() > Duration::from_secs(20) {
                return Err(t!("busy with something else").into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let spares: Vec<_> = lock(&self.spares).drain(..).collect();
        let waiting: Vec<_> = spares.iter().map(|s| s.term.clone()).collect();
        spares.into_iter().for_each(Spare::discard);
        self.browser.quit();
        self.chats.stop_all();
        lock(&self.awake).set(false);
        wait_for_exit(&waiting, Duration::from_secs(1));
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        let mut saved = Vec::new();
        for term in terms {
            let session = term.session.get().filter(|_| lock(&term.inner).exited.is_none());
            let kept = match session {
                Some(session) if session.freeze(Duration::from_secs(2)) => Some(keep(session)?),
                // Vừa thoát đúng lúc này thì thôi, còn sống mà không dừng được thì không liều.
                Some(_) if lock(&term.inner).exited.is_none() => {
                    return Err(t!("terminal {} could not be stopped", term.id));
                }
                _ => None,
            };
            let mut inner = lock(&term.inner);
            let (main, alt) = handover::pack(&mut inner.screen);
            saved.push(SavedTerm {
                id: term.id,
                cwd: term.cwd.clone(),
                command: term.command.get().cloned(),
                title: inner.title.clone(),
                agent: inner.agent.clone(),
                size: inner.screen.size(),
                main,
                alt,
                kept,
                resting: lock(&term.resting).clone(),
                born: term.born.load(Ordering::Relaxed),
                pictures: inner.album.all(),
            });
        }
        Ok(Saved { next_term: self.next_term.load(Ordering::SeqCst), terms: saved, listener: 0, lock: 0 })
    }

    fn resume(&self) {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        terms.iter().filter_map(|t| t.session.get()).for_each(|s| s.thaw());
    }

    /// Thư mục đang có terminal còn chạy.
    fn held(&self) -> Held {
        let projects = self.store.list();
        let places = projects
            .iter()
            .flat_map(|p| std::iter::once(p.path.clone()).chain(p.worktrees.iter().map(|w| w.path.clone())));
        Held { terms: self.busy_dirs(), places: places.collect() }
    }

    /// Những thư mục mà chữ in trong terminal này có thể tính từ đó: nơi chương trình đang đứng, rồi nơi mở ra nó.
    fn stands(&self, id: TermId) -> Vec<PathBuf> {
        if let Some(chat) = self.chats.list().into_iter().find(|c| c.id == id) {
            return vec![chat.cwd];
        }
        let Ok(term) = self.term(id) else { return Vec::new() };
        let live = term.session.get().and_then(|s| os::foreground(s)).and_then(|f| os::cwd_of(f.id as u32));
        live.into_iter().chain([term.cwd.clone()]).collect()
    }

    fn busy_dirs(&self) -> Vec<PathBuf> {
        let terms: Vec<_> = lock(&self.terms).values().cloned().collect();
        terms
            .iter()
            .filter(|t| lock(&t.inner).exited.is_none())
            .map(|t| t.info(&lock(&t.inner)).cwd)
            .chain(self.chats.list().into_iter().map(|c| c.cwd))
            .collect()
    }

    /// Thay ruột tại chỗ: vẫn là tiến trình này, nên vẫn là chủ của mọi shell.
    #[cfg(unix)]
    fn hand_over(
        &self,
        exe: &Path,
        only_one: &std::fs::File,
        listener: &Listener,
    ) -> Result<std::convert::Infallible, String> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let mut saved = self.pack(PtySession::keep)?;
        (saved.listener, saved.lock) = (listener.as_raw_fd(), only_one.as_raw_fd());
        let file = saved.write(&self.paths)?;
        let inherit = |on: bool| {
            for fd in [saved.listener, saved.lock] {
                // SAFETY: chỉ đổi cờ trên hai số đang mở của ta.
                unsafe { libc::fcntl(fd, libc::F_SETFD, if on { 0 } else { libc::FD_CLOEXEC }) };
            }
        };
        inherit(true);
        let why = std::process::Command::new(exe).args(["daemon", handover::TAKE]).arg(&file).exec();
        inherit(false);
        let _ = std::fs::remove_file(file);
        Err(why.to_string())
    }

    /// Windows không thay ruột được: mở bản mới, chép tay nắm sang, nó nhận xong thì ta đi.
    #[cfg(windows)]
    fn hand_over(
        &self,
        exe: &Path,
        _: &std::fs::File,
        _: &Listener,
    ) -> Result<std::convert::Infallible, String> {
        use std::io::BufRead;
        use std::os::windows::io::AsHandle;
        use std::process::Stdio;
        let file = self.paths.home.join("ban-giao.json");
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.paths.log());
        let mut command = std::process::Command::new(exe);
        command.args(["daemon", handover::TAKE]).arg(&file).stdin(Stdio::piped()).stdout(Stdio::piped());
        command.stderr(log.map_or_else(|_| Stdio::null(), Stdio::from)).current_dir(&self.paths.home);
        os::detach(&mut command);
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let done = (|| {
            let saved = self.pack(|s| s.keep(child.as_handle()))?;
            saved.write(&self.paths)?;
            // Có dòng này nó mới bắt đầu đọc.
            child.stdin.take().ok_or(t!("connection lost"))?.write_all(b"\n").map_err(|e| e.to_string())?;
            let mut said = String::new();
            let out = child.stdout.take().ok_or(t!("connection lost"))?;
            BufReader::new(out).read_line(&mut said).map_err(|e| e.to_string())?;
            if said.trim() == READY { Ok(()) } else { Err(t!("the new version did not accept").to_owned()) }
        })();
        if done.is_ok() {
            // Không dọn gì cả: dọn là đóng terminal, mà chúng đã thuộc về bản mới.
            std::process::exit(0);
        }
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(file);
        Err(done.unwrap_err())
    }

    /// Nhận một terminal từ bản cũ.
    fn adopt(self: &Arc<Self>, mut saved: SavedTerm) -> Result<(), String> {
        let screen = handover::unpack(&saved, HISTORY);
        let album = Album::new(self.shelf.clone(), std::mem::take(&mut saved.pictures));
        let gone = saved.kept.is_none() && saved.resting.is_none();
        let inner = Inner {
            agent: saved.agent,
            screen,
            album,
            title: saved.title,
            exited: gone.then(Instant::now),
            viewers: Vec::new(),
            hold: Hold::default(),
        };
        let term = Terminal::new(saved.id, saved.cwd, saved.command, false, inner);
        if saved.born > 0 {
            term.born.store(saved.born, Ordering::Relaxed);
        }
        *lock(&term.resting) = saved.resting;
        if let Some(kept) = saved.kept.take() {
            let (on_data, on_event) = self.callbacks(&term);
            let (session, io) = PtySession::adopt(kept, on_data, on_event, Arc::new(|_, _| {}))?;
            term.give(session.clone());
            lock(&self.terms).insert(term.id, term);
            session.start_io(io);
        } else {
            lock(&self.terms).insert(term.id, term);
        }
        Ok(())
    }

    fn close_all(&self) {
        self.bots.stop();
        self.drop_spares(|_| true);
        self.browser.quit();
        self.chats.stop_all();
        let terms: Vec<_> = std::mem::take(&mut *lock(&self.terms)).into_values().collect();
        for term in &terms {
            if let Some(session) = term.session.get() {
                session.dispose();
            }
        }
        wait_for_exit(&terms, Duration::from_secs(2));
        #[cfg(unix)]
        x_agents_pty::drain_pending_dispose_escalations(&[]);
        // Cho câu trả lời "đã tắt" kịp đi.
        std::thread::sleep(Duration::from_millis(50));
        for client in lock(&self.clients).iter() {
            client.close();
        }
    }
}

/// `~/web` gõ từ máy khác: nhà ở đây là nhà của máy này.
fn from_home(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    let rest = text.trim_start_matches('/').strip_prefix('~').map(|r| r.trim_start_matches('/').to_owned());
    match (rest, os::home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => path,
    }
}

/// Dòng lệnh này có phải để mở agent `kind` không, kể cả bằng lệnh riêng của một tài khoản.
fn launches(line: &str, known: &[Account], set: &Commands, kind: Kind) -> bool {
    let Some(word) = accounts::first_word(line) else { return false };
    word.rsplit(['/', '\\']).next() == Some(kind.default_command())
        || known.iter().any(|a| a.kind == kind && a.name == word)
        || accounts::first_word(set.get(kind)) == Some(word)
}

/// Bỏ lời nhắc và phần "mở lại phiên" khỏi một dòng lệnh, giữ model và các lựa chọn khác.
fn bare(line: &str) -> String {
    let line = line.split(" -- ").next().unwrap_or(line);
    let mut out: Vec<&str> = Vec::new();
    let mut words = line.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            "--resume" | "resume" => drop(words.next()),
            "--fork-session" | "--continue" => {}
            word => out.push(word),
        }
    }
    out.join(" ")
}

/// Nhiều agent cài qua npm nên tên tiến trình chỉ là `node`: phải nhìn cả dòng lệnh.
fn agent_in(lines: &[String]) -> Option<&'static str> {
    lines.iter().find_map(|line| status::agent_in_line(line))
}

/// Mở terminal bằng lệnh của agent thì có mặt trong danh sách ngay, khỏi chờ lần soát kế.
fn agent_of(command: &str) -> Option<AgentInfo> {
    status::agent_in_line(command).map(|kind| AgentInfo::new(kind, State::Ready, false))
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn is_slow(request: &Request) -> bool {
    use Request::*;
    matches!(
        request,
        ProjectList
            | ChatOpen { .. }
            | AgentSessions { .. }
            | Ports { .. }
            | Web { .. }
            | Changes { .. }
            | Diff { .. }
            | Commit { .. }
            | RemoteLook { .. }
            | Fetch { .. }
            | Pull { .. }
            | Push { .. }
            | Abort { .. }
            | Discard { .. }
            | Undiscard { .. }
            | FileRead { .. }
            | FileFind { .. }
            | FileSpot { .. }
            | PictureWhole { .. }
            | TextFind { .. }
            | FileMake { .. }
            | FileBring { .. }
            | FileRename { .. }
            | FileTrash { .. }
            | FileUntrash { .. }
            | Log { .. }
            | CommitLook { .. }
            | CommitDiff { .. }
            | BranchSwitch { .. }
            | ProjectAdd { .. }
            | ProjectClone { .. }
            | ProjectCreate { .. }
            | ProjectGit { .. }
            | AgentsFind
            | Bot { .. }
            | GuidesGet
            | ToolsFind
            | LoginsFind
            | LoginDo { .. }
            | ProjectLogin { .. }
            | ProjectTie { .. }
            | GuideSet { .. }
            | Folders { .. }
            | FilePut { .. }
            | Loads
            | ProgramsStop { .. }
            | ProjectForget { .. }
            | ProjectLink { .. }
            | ProjectUnlink { .. }
            | BranchList { .. }
            | WorktreeCreate { .. }
            | WorktreeCheck { .. }
            | WorktreeWeigh { .. }
            | DiskScan { .. }
            | DiskLook { .. }
            | DiskFinds
            | DiskRefresh
            | DiskLast
            | DiskProjects
            | DiskApps
            | AppsRemove { .. }
            | DiskRemove { .. }
            | DirList { .. }
            | Usage
            | UsageAsk { .. }
            | UsageRefill { .. }
            | WorktreeRemove { .. }
            | Upgrade { .. }
    )
}

fn wait_for_exit(terms: &[Arc<Terminal>], limit: Duration) {
    let start = Instant::now();
    while start.elapsed() < limit && terms.iter().any(|t| lock(&t.inner).exited.is_none()) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Nối những chỗ quen thuộc vào cuối `PATH`: chỉ lấp chỗ thiếu, không đè lên thứ tự của người dùng.
fn with_tool_dirs(path: &str, home: &Path) -> String {
    let mut all: Vec<PathBuf> = std::env::split_paths(path).filter(|p| !p.as_os_str().is_empty()).collect();
    for dir in os::tool_dirs(home) {
        if !all.contains(&dir) && dir.is_dir() {
            all.push(dir);
        }
    }
    os::join_dirs(all)
}

pub fn user_path() -> String {
    let now = std::env::var("PATH").unwrap_or_default();
    os::home().map_or(now.clone(), |home| with_tool_dirs(&now, &home))
}

/// Môi trường cho terminal: của người dùng, trừ những biến thuộc về nơi đã mở daemon.
/// Nếu không bỏ, agent mở từ đây sẽ tưởng mình đang nằm trong một agent khác.
fn child_env(id: TermId, paths: &Paths) -> Vec<(String, String)> {
    const DROP: &[&str] =
        &["CLAUDECODE", "TMUX", "TMUX_PANE", "STY", "NO_COLOR", "PWD", "OLDPWD", "SHLVL", "_"];
    const DROP_PREFIX: &[&str] =
        &["CLAUDE_CODE_", "CODEX_SANDBOX", "GIT_", "X_AGENTS_", "XUONG_", "ORCA_", "HERDR_", "TERM_"];
    let mut env: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| !DROP.contains(&k.as_str()) && !DROP_PREFIX.iter().any(|p| k.starts_with(p)))
        .collect();
    // App mở từ Finder không có LANG, và thiếu nó thì tiếng Việt vỡ chữ.
    if !env.iter().any(|(k, v)| matches!(k.as_str(), "LANG" | "LC_ALL" | "LC_CTYPE") && !v.is_empty()) {
        // Git Bash và WSL trên Windows cũng đọc biến này.
        let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
        env.push(("LANG".into(), utf8.into()));
    }
    // Windows viết là `Path`, và coi hoa thường như nhau.
    env.retain(|(k, _)| !k.eq_ignore_ascii_case("PATH"));
    let path = user_path();
    let dirs = std::env::split_paths(&path).chain([paths.home.join("bin")]);
    env.push(("PATH".into(), os::join_dirs(dirs)));
    // Nhờ biến này mà lệnh `x-agents` bên trong nói chuyện với đúng daemon đã mở terminal.
    env.push(("X_AGENTS_HOME".into(), paths.home.display().to_string()));
    env.push(("CLAUDE_CODE_PLUGIN_DIRS".into(), paths.home.join("claude-plugin").display().to_string()));
    env.push(("COLORTERM".into(), "truecolor".into()));
    env.push(("TERM_PROGRAM".into(), "x-agents".into()));
    env.push(("X_AGENTS_TERM".into(), id.to_string()));
    // Terminal này vẽ được ảnh. Mỗi chương trình chỉ tin danh sách terminal nó biết sẵn, nên phải nói riêng với
    // từng cái; người dùng đã tự đặt thì để nguyên.
    for (name, value) in PICTURES {
        let own = std::env::var(name).unwrap_or_else(|_| (*value).to_owned());
        env.retain(|(k, _)| k != name);
        env.push(((*name).to_owned(), own));
    }
    if cfg!(windows) {
        // Biến nào không có trong danh sách này thì không sang tới WSL.
        let names = PICTURES.iter().map(|(n, _)| *n).chain(["COLORTERM", "TERM_PROGRAM"]);
        let ours = names.map(|n| format!("{n}/u")).collect::<Vec<_>>().join(":");
        let old = env.iter().position(|(k, _)| k == "WSLENV").map(|i| env.remove(i).1);
        env.push((
            "WSLENV".into(),
            old.filter(|o| !o.is_empty()).map_or(ours.clone(), |o| format!("{o}:{ours}")),
        ));
    }
    env
}

/// Claude Code; Pi và các bản dựa trên nó; OpenCode.
const PICTURES: &[(&str, &str)] = &[
    ("CLAUDE_CODE_FORCE_TERMINAL_IMAGES", "1"),
    ("CLAUDE_CODE_IMAGE_THUMBNAILS", "1"),
    ("PI_IMAGE_PROTOCOL", "kitty"),
    ("PI_FORCE_IMAGE_PROTOCOL", "kitty"),
    ("OPENTUI_IMAGE_PROTOCOL", "kitty"),
];

/// Cho agent chạy trong chat: không phải terminal nào, nên hook không có ai để báo.
pub(crate) fn plain_env() -> Vec<(String, String)> {
    let paths = Paths::at("");
    let own = ["X_AGENTS_TERM", "X_AGENTS_HOME", "CLAUDE_CODE_PLUGIN_DIRS", "TERM_PROGRAM"];
    let ours = |k: &str| own.contains(&k) || PICTURES.iter().any(|(n, _)| *n == k);
    child_env(0, &paths).into_iter().filter(|(k, _)| !ours(k)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_dirs_only_fill_gaps() {
        let home = std::env::temp_dir().join(format!("x-agents-path-{}", std::process::id()));
        for dir in [".local/bin", ".nvm/versions/node/v9.1.0/bin", ".nvm/versions/node/v22.3.0/bin"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let path = with_tool_dirs("/bin:/của/tôi", &home);
        assert!(path.starts_with("/bin:/của/tôi:"));
        assert_eq!(path.split(':').filter(|p| *p == "/bin").count(), 1);
        assert!(path.contains(".local/bin") && path.contains("v22.3.0/bin"));
        assert!(path.find("v22.3.0").unwrap() < path.find("v9.1.0").unwrap());
        assert!(!path.contains(".volta"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
