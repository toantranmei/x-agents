//! Bot: một agent có tên, có việc, có trí nhớ và có lịch, sống trong thư mục riêng `~/.x-agents/bots/<tên>`.
//!
//! Bot nói chuyện bằng chính các cuộc chat của app (`chat`), nên mở bot nào ra cũng thấy đủ những gì nó đang làm. Phần
//! này lo những thứ quanh cuộc chat: việc cần theo dõi, lịch và sự kiện, giao việc cho agent khác, nhóm bot, trí nhớ,
//! và đường nhắn từ ngoài vào. Sổ (`state.json`) nằm ngoài thư mục của bot để agent không sửa nhầm.

mod bring;
mod courier;
mod engine;
mod github;
mod group;
mod memory;
mod orders;
mod outside;
mod store;
mod telegram;
pub mod templates;
pub mod when;
mod words;
mod work;

pub use bring::{Old, Plan};
pub use engine::{Bots, Ground};
pub use github::EVENTS as GITHUB_EVENTS;
pub use words::{QUIET, watch_pr};

use crate::agents::Kind;
use crate::chat::Mode;
use crate::proto::TermId;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type BotId = u32;

/// Nơi chứa nhà của mọi bot.
pub fn homes(paths: &crate::paths::Paths) -> PathBuf {
    store::root(paths)
}

/// Một cuộc chat đang giữ vai gì. Chat thường thì không có vai.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Cuộc trò chuyện chính của bot.
    Home(BotId),
    /// Cuộc riêng cho một việc, do người dùng mở hoặc bot khác nhờ.
    Side(BotId),
    /// Một lần chạy của việc tự động.
    Run { bot: BotId, run: u32 },
    /// Chỗ ngồi của bot trong một nhóm; `under` là luồng riêng mở từ bài nào, 0 là nhóm chung.
    Seat {
        bot: BotId,
        room: u32,
        #[serde(default)]
        under: u32,
    },
    /// Trò chuyện qua Telegram với một người hay một nhóm.
    Far { bot: BotId, chat: i64 },
    /// Chạy ngầm, chỉ đọc: tìm việc đang chờ chủ.
    Look(BotId),
    /// Chạy ngầm, không có công cụ: dọn trí nhớ.
    Tidy(BotId),
    /// Người làm được giao một việc.
    Worker(u32),
}

impl Role {
    pub fn bot(&self) -> Option<BotId> {
        match self {
            Self::Home(bot)
            | Self::Side(bot)
            | Self::Run { bot, .. }
            | Self::Seat { bot, .. }
            | Self::Far { bot, .. }
            | Self::Look(bot)
            | Self::Tidy(bot) => Some(*bot),
            Self::Worker(_) => None,
        }
    }

    /// Chạy ngầm: không hiện thành tab, không giữ lại sau khi xong.
    pub fn is_hidden(&self) -> bool {
        matches!(self, Self::Look(_) | Self::Tidy(_))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bot {
    pub id: BotId,
    pub name: String,
    /// Tên thư mục nhà trong `~/.x-agents/bots`.
    pub folder: String,
    pub purpose: String,
    pub agent: Kind,
    /// Lệnh gọi agent, để mỗi bot dùng một tài khoản. Trống là lệnh mặc định của agent.
    pub command: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
    pub face: Face,
    /// Ảnh của bạn thay cho khuôn mặt vẽ sẵn: PNG nhỏ, base64. Đi cùng sổ nên máy khác xem cũng có ngay.
    pub picture: String,
    /// Ngăn trong thanh bên. Trống là không nằm ngăn nào.
    pub shelf: String,
    pub order: u32,
    pub paused: bool,
    /// Dự án bot này lo. Trống là không gắn với dự án nào.
    pub project: Option<PathBuf>,
    pub home: Option<TermId>,
    pub look: Look,
    pub upkeep: Upkeep,
    pub telegram: Option<Telegram>,
    /// Ai được nhắn cho bot, ngoài chủ.
    pub people: Vec<Person>,
    /// Công cụ MCP riêng của bot, thêm vào những gì agent đã có.
    pub tools: Vec<Gear>,
    /// Hết hạn mức thì nói tiếp bằng những cái này, theo thứ tự. Trống là đợi nạp lại.
    pub spares: Vec<Spare>,
    /// Tự cất cuộc chat của những lần chạy đã xong.
    pub put_away: bool,
    /// Gộp mọi việc tự động vào cuộc chat chính thay vì mỗi lần một cuộc.
    pub one_chat: bool,
    pub template: String,
    pub created: u64,
    /// Sự kiện mới nhất chủ đã xem.
    pub seen: u64,
}

impl Default for Bot {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            folder: String::new(),
            purpose: String::new(),
            agent: Kind::Claude,
            command: String::new(),
            model: None,
            effort: None,
            mode: Mode::Own,
            face: Face::default(),
            picture: String::new(),
            shelf: String::new(),
            order: 0,
            paused: false,
            project: None,
            home: None,
            look: Look::default(),
            upkeep: Upkeep::default(),
            telegram: None,
            people: Vec::new(),
            tools: Vec::new(),
            spares: Vec::new(),
            put_away: true,
            one_chat: false,
            template: String::new(),
            created: 0,
            seen: 0,
        }
    }
}

/// Một tài khoản hay agent dự phòng.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spare {
    pub agent: Kind,
    /// Lệnh gọi nó. Trống là lệnh mặc định của agent.
    #[serde(default)]
    pub command: String,
}

/// Một máy chủ MCP: địa chỉ web, hoặc lệnh bật nó lên.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gear {
    pub name: String,
    pub at: String,
}

impl Gear {
    /// Tên thành một phần của tên công cụ và của khoá cấu hình, nên chỉ nhận chữ thường.
    pub fn is_sound(&self) -> bool {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
        (1..=32).contains(&self.name.len()) && self.name.chars().all(plain) && !self.at.trim().is_empty()
    }

    fn is_web(&self) -> bool {
        self.at.starts_with("https://") || self.at.starts_with("http://")
    }

    /// Lệnh thì để shell đọc, như lúc người dùng gõ nó.
    fn line(&self) -> (&'static str, [&str; 2]) {
        if cfg!(windows) { ("cmd", ["/c", &self.at]) } else { ("/bin/sh", ["-lc", &self.at]) }
    }

    /// Cho `--mcp-config` của Claude.
    pub fn claude(all: &[Self]) -> serde_json::Value {
        let one = |g: &Self| {
            let (command, args) = g.line();
            let body = match g.is_web() {
                true => serde_json::json!({"type": "http", "url": g.at}),
                false => serde_json::json!({"command": command, "args": args}),
            };
            (g.name.clone(), body)
        };
        serde_json::json!({"mcpServers": all.iter().map(one).collect::<serde_json::Map<_, _>>()})
    }

    /// Tuỳ chọn `-c` của Codex. Chuỗi JSON cũng là chuỗi TOML hợp lệ.
    pub fn codex(all: &[Self]) -> Vec<String> {
        let text = |t: &str| serde_json::Value::from(t).to_string();
        let mut out = Vec::new();
        for g in all {
            let key = format!("mcp_servers.{}", g.name);
            if g.is_web() {
                out.extend(["-c".into(), format!("{key}.url={}", text(&g.at))]);
                continue;
            }
            let (command, [flag, line]) = g.line();
            out.extend(["-c".into(), format!("{key}.command={}", text(command))]);
            out.extend(["-c".into(), format!("{key}.args=[{}, {}]", text(flag), text(line))]);
        }
        out
    }

    /// Cho `mcpServers` của giao thức ACP mà Cursor nói.
    pub fn acp(all: &[Self]) -> serde_json::Value {
        let one = |g: &Self| {
            let (command, args) = g.line();
            match g.is_web() {
                true => serde_json::json!({"type": "http", "name": g.name, "url": g.at, "headers": []}),
                false => serde_json::json!({"name": g.name, "command": command, "args": args, "env": []}),
            }
        };
        all.iter().map(one).collect()
    }
}

/// Khuôn mặt: một hình vẽ sẵn và một màu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Face {
    pub shape: u8,
    pub color: u8,
}

/// Tự nhìn quanh vài lần mỗi ngày rồi gợi ý việc nên làm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub on: bool,
    /// Năm cột cron.
    pub cron: String,
    pub focus: String,
    pub last: u64,
    pub error: String,
}

impl Default for Look {
    fn default() -> Self {
        // Tắt sẵn: việc này tốn hạn mức của người dùng, nên phải do họ bật.
        Self {
            on: false,
            cron: "0 8,12,16,20 * * 1-5".into(),
            focus: String::new(),
            last: 0,
            error: String::new(),
        }
    }
}

/// Dọn trí nhớ ban đêm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Upkeep {
    pub on: bool,
    pub weekly: bool,
    pub hour: u32,
    pub last: u64,
    /// Lần gần nhất đã đổi gì, để xem và lùi lại.
    pub report: Option<Tidied>,
    pub error: String,
}

impl Default for Upkeep {
    fn default() -> Self {
        Self { on: false, weekly: false, hour: 3, last: 0, report: None, error: String::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tidied {
    pub at: u64,
    pub merged: u32,
    pub retired: u32,
    pub moved: u32,
    pub undone: bool,
}

/// Bot Telegram nối với bot này. Mã bí mật nằm ở file riêng, không bao giờ đi cùng sổ.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Telegram {
    pub username: String,
    /// Chủ: người đầu tiên gửi đúng mã ghép.
    pub owner: Option<Person>,
    /// Mã để nhận ra chủ, khi chưa có chủ.
    pub code: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    /// `telegram:12345`, `github:ten`.
    pub id: String,
    pub name: String,
    /// Đang chờ chủ cho phép.
    pub asking: bool,
}

// ── Việc ──

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NeedsYou,
    Working,
    Waiting,
    #[default]
    Planned,
    Done,
    Canceled,
}

impl Status {
    pub const ALL: [Self; 6] =
        [Self::NeedsYou, Self::Working, Self::Waiting, Self::Planned, Self::Done, Self::Canceled];

    pub fn is_open(self) -> bool {
        !matches!(self, Self::Done | Self::Canceled)
    }

    /// Tên trong dòng lệnh.
    pub fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs-you",
            Self::Working => "in-progress",
            Self::Waiting => "waiting",
            Self::Planned => "planned",
            Self::Done => "done",
            Self::Canceled => "canceled",
        }
    }

    pub fn read(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub n: u32,
    pub bot: BotId,
    /// Cuộc chat đang lo việc này; câu trả lời của chủ về đúng đây.
    pub chat: Option<TermId>,
    pub title: String,
    pub about: String,
    /// Thế nào là xong.
    pub done_means: String,
    pub status: Status,
    /// Đang chờ gì.
    pub note: String,
    pub links: Vec<Link>,
    pub asks: Vec<Ask>,
    pub events: Vec<Happened>,
    /// Tăng mỗi lần đổi, để hai bên không ghi đè lên nhau.
    pub version: u32,
    /// Chủ hoãn tới lúc này.
    pub snooze: u64,
    /// Lúc hỏi lại bot nếu việc đang chờ mà không có gì sẽ đánh thức nó.
    pub check_back: u64,
    /// Chủ giữ việc này, bot chỉ được bình luận.
    pub mine: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Worker(u32),
    Routine(u32),
    Url(String),
    File(PathBuf),
}

/// Một câu hỏi cho chủ, có sẵn vài nút để bấm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub text: String,
    /// Chữ trên nút và lời giải thích.
    pub options: Vec<(String, String)>,
    /// Nút bot khuyên chọn, tính từ 1; 0 là không khuyên.
    pub best: u32,
    pub many: bool,
    pub answer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Happened {
    /// Tăng dần trong cả sổ, để biết chủ đã xem tới đâu.
    pub id: u64,
    pub at: u64,
    pub who: Who,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    Owner,
    Bot(BotId),
    App,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Added,
    Moved { to: Status, why: String },
    Said { text: String, files: Vec<PathBuf> },
    Asked(Vec<String>),
    Linked(Link),
    Edited,
    Gave { to: String },
}

// ── Việc tự động ──

/// Một việc bot (hoặc một agent trong dự án) tự làm theo lịch, theo sự kiện, hoặc một lần rồi thôi.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routine {
    pub id: u32,
    /// `None`: không của bot nào, chạy thẳng trong một dự án.
    pub bot: Option<BotId>,
    pub name: String,
    pub job: Job,
    pub triggers: Vec<Trigger>,
    /// Chạy một lần rồi tự xoá: lời nhắc, hoặc chờ một điều xảy ra.
    pub once: bool,
    /// Với việc chờ: tới lúc này mà chưa xảy ra thì cũng gọi dậy.
    pub by: Option<u64>,
    pub place: Place,
    /// Lệnh chạy trước mỗi lần theo lịch; thoát khác 0 là bỏ qua lần đó.
    pub check: String,
    pub check_secs: u32,
    /// Lần trước chưa xong thì bỏ lần này.
    pub no_overlap: bool,
    pub agent: Option<Kind>,
    pub command: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<Mode>,
    pub item: Option<u32>,
    pub on: bool,
    pub next: Option<u64>,
    pub runs: Vec<Run>,
    /// Đuôi địa chỉ nhận lời gọi từ ngoài, nếu có `Trigger::Hook`.
    pub hook: String,
    pub created: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    /// Lời dặn cho agent.
    Ask(String),
    /// Một lệnh chạy thẳng, không tốn hạn mức của agent nào.
    Shell(String),
    /// Chỉ nhắn đúng câu này.
    Say(String),
}

impl Default for Job {
    fn default() -> Self {
        Self::Ask(String::new())
    }
}

impl Job {
    pub fn text(&self) -> &str {
        match self {
            Self::Ask(t) | Self::Shell(t) | Self::Say(t) => t,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// Năm cột cron.
    Cron(String),
    At(u64),
    Hub(Rule),
    Hook,
}

/// Một điều xảy ra trên GitHub.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// Tên trong `GITHUB_EVENTS`.
    pub event: String,
    /// `chu/kho`.
    pub repo: String,
    /// Chỉ một pull request hay issue.
    pub number: Option<u32>,
    pub label: String,
    pub from: Vec<String>,
    pub except: Vec<String>,
    pub contains: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Cuộc chat chính của bot.
    Home,
    /// Mỗi lần một cuộc mới.
    #[default]
    Fresh,
    /// Một cuộc đã có.
    Chat(TermId),
    Room(u32),
    /// Mỗi lần một worktree mới của dự án này.
    Worktree {
        project: String,
        base: Option<String>,
    },
    /// Thư mục có sẵn.
    Folder(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub id: u32,
    pub at: u64,
    pub ended: Option<u64>,
    pub state: RunState,
    /// Vì sao chạy: lịch, sự kiện, bấm tay.
    pub why: String,
    pub term: Option<TermId>,
    /// Kết quả hoặc lý do hỏng, một dòng.
    pub note: String,
    #[serde(default)]
    pub cost: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    Done,
    Failed,
    /// Lệnh kiểm tra nói chưa cần, hoặc lần trước còn chạy.
    Skipped,
    Stopped,
}

// ── Người làm ──

/// Một agent được giao một việc, và phải báo lại cho ai đã giao.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worker {
    pub id: u32,
    /// Cuộc chat hoặc terminal đã giao việc.
    pub by: Option<TermId>,
    pub bot: Option<BotId>,
    pub item: Option<u32>,
    pub term: Option<TermId>,
    pub title: String,
    pub spec: String,
    pub agent: Kind,
    pub command: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
    pub place: PathBuf,
    /// Worktree tạo riêng cho nó: dự án và nhánh.
    pub tree: Option<(String, String)>,
    /// Phải xong những việc này trước.
    pub after: Vec<u32>,
    pub state: WorkerState,
    pub report: String,
    /// Đang hỏi người giao.
    pub question: String,
    pub created: u64,
    pub ended: Option<u64>,
    /// Người dùng muốn giữ cuộc chat lại trên màn hình.
    pub keep: bool,
    /// Bao nhiêu tầng giao việc phía trên nó.
    #[serde(default)]
    pub depth: u32,
    /// Làm ở máy khác, tên trong `State::hands`. Trống là máy này.
    #[serde(default)]
    pub machine: String,
    /// Nhánh gốc của worktree, khi máy kia là bên tạo nó.
    #[serde(default)]
    pub base: Option<String>,
    /// Mã chung của việc này ở hai máy.
    #[serde(default)]
    pub key: String,
    /// Số của nó ở máy kia; `None` là chưa giao tới.
    #[serde(default)]
    pub away: Option<u32>,
    /// Lời nhắn chưa đưa tới máy kia, và có cắt ngang việc đang làm không.
    #[serde(default)]
    pub unsent: Vec<(String, bool)>,
    /// Chưa liên lạc được với máy kia, hoặc bên đó đang dừng để hỏi điều này.
    #[serde(default)]
    pub trouble: String,
}

/// Một máy khác nhận việc từ máy này.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hand {
    pub name: String,
    /// Như `remote::Machine::host`.
    pub host: String,
    /// Chương trình biết nối tới máy ghép bằng mã.
    pub exe: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    /// Chờ việc khác xong, hoặc chờ có chỗ trống.
    Queued,
    Working,
    /// Hỏi người giao rồi đang đợi.
    Asking,
    Done,
    Failed,
    Stopped,
}

impl WorkerState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Queued | Self::Working | Self::Asking)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Working => "working",
            Self::Asking => "asking",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

// ── Nhóm, gợi ý ──

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    pub id: u32,
    pub name: String,
    pub members: Vec<Member>,
    pub posts: Vec<Post>,
    /// Không nhắc tên ai thì mọi bot đều trả lời; tắt thì không ai trả lời.
    pub all_reply: bool,
    /// Lời dặn chung cho cả nhóm.
    pub rules: String,
    pub shelf: String,
    pub threads: Vec<Thread>,
}

impl Room {
    /// Mọi cuộc chat của nhóm, cả trong các luồng riêng.
    pub fn terms(&self) -> Vec<TermId> {
        self.members
            .iter()
            .chain(self.threads.iter().flat_map(|t| &t.members))
            .filter_map(|m| m.term)
            .collect()
    }
}

/// Luồng riêng trong nhóm: mỗi bot có một cuộc chat khác, nên hai chuyện không lẫn vào nhau.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thread {
    /// Mở ra từ bài này.
    pub root: u32,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub bot: BotId,
    pub term: Option<TermId>,
    /// Đã đọc tới bài nào.
    pub read: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub n: u32,
    pub at: u64,
    pub who: Who,
    pub text: String,
    /// Bot đang được mời trả lời bài này mà chưa xong.
    pub waits: Vec<BotId>,
    /// Bài này nối từ câu của chủ nào, để đếm số lượt chuyền nhau.
    pub hops: u32,
    /// Nằm trong luồng riêng của bài này; 0 là nhóm chung.
    #[serde(default)]
    pub under: u32,
}

/// Một việc nên làm mà bot tìm thấy lúc nhìn quanh.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hint {
    pub id: u32,
    pub bot: BotId,
    pub title: String,
    pub why: String,
    /// Câu sẽ gửi cho bot nếu chủ đồng ý.
    pub ask: String,
    pub link: String,
    pub at: u64,
    pub fate: Fate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    #[default]
    Open,
    Started,
    Dismissed,
}

/// Bot này đề nghị tạo một bot khác; chỉ tạo khi chủ bấm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub id: u32,
    pub by: BotId,
    pub name: String,
    pub purpose: String,
    pub agent: Option<Kind>,
    pub at: u64,
    pub settled: bool,
}

/// Cả sổ.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub bots: Vec<Bot>,
    pub items: Vec<Item>,
    pub routines: Vec<Routine>,
    pub workers: Vec<Worker>,
    pub rooms: Vec<Room>,
    pub hints: Vec<Hint>,
    pub offers: Vec<Offer>,
    /// Số kế tiếp cho từng thứ có số.
    pub next: u32,
    pub event: u64,
    /// Bao nhiêu người làm được chạy cùng lúc.
    pub at_once: u32,
    /// Người làm được giao tiếp cho người khác mấy tầng.
    pub depth: u32,
    /// Dừng mọi bot.
    pub off: bool,
    /// Agent và lệnh nào đã hết hạn mức, tới giây nào.
    pub spent: Vec<(Kind, String, u64)>,
    /// Những máy nhận việc từ đây.
    pub hands: Vec<Hand>,
    /// Máy này nhận việc của máy khác.
    pub takes_work: bool,
    /// Việc đã bỏ mà máy kia chưa biết: tên máy và mã việc.
    pub recalls: Vec<(String, String)>,
}

/// Một cuộc chat của bot, như danh sách hiện.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatRow {
    pub term: TermId,
    pub role: Role,
    #[serde(default)]
    pub title: String,
    /// Đang dừng lại xin phép hay hỏi bạn điều này.
    #[serde(default)]
    pub asks: String,
}

/// Thứ app vẽ. Việc đã đóng và lịch sử dài thì chỉ kèm phần gần đây.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub state: State,
    pub chats: Vec<ChatRow>,
    /// Gốc của mọi thư mục nhà.
    pub root: PathBuf,
    /// Địa chỉ máy này nhận lời gọi từ ngoài.
    pub hooks: String,
    pub hub: String,
}

impl View {
    pub fn home(&self, bot: &Bot) -> PathBuf {
        self.root.join(&bot.folder)
    }

    pub fn bot(&self, id: BotId) -> Option<&Bot> {
        self.state.bots.iter().find(|b| b.id == id)
    }
}

// ── Lệnh ──

/// Việc app hay `x-agents bot …` nhờ làm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    Look,
    /// Tạo bot. `template` trống là từ đầu.
    New {
        bot: Box<Bot>,
    },
    /// Đổi cài đặt. Chỉ những gì người dùng đặt được mới đổi, phần máy tự ghi thì giữ nguyên.
    Set {
        bot: Box<Bot>,
    },
    /// `files`: xoá luôn thư mục nhà.
    Remove {
        bot: BotId,
        files: bool,
    },
    Copy {
        bot: BotId,
    },
    /// Nhắn cho bot, ở cuộc chat chính hoặc một cuộc mới.
    Tell {
        bot: BotId,
        text: String,
        fresh: bool,
    },
    /// Mở (hoặc tạo) cuộc chat chính.
    Home {
        bot: BotId,
    },
    /// Quên cuộc chat chính hiện tại, giữ trí nhớ.
    NewHome {
        bot: BotId,
    },
    /// Bỏ các cuộc chat đã xong của bot. `dry`: chỉ đếm.
    Prune {
        bot: BotId,
        dry: bool,
    },
    Seen {
        bot: BotId,
    },
    Off(bool),
    Limits {
        at_once: u32,
        depth: u32,
    },

    ItemAdd {
        item: Box<Item>,
    },
    ItemSet(Box<ItemChange>),
    /// Chủ trả lời: mỗi câu hỏi một câu trả lời, hoặc lời riêng.
    ItemAnswer {
        n: u32,
        answers: Vec<Option<String>>,
        text: String,
    },
    ItemSay {
        n: u32,
        text: String,
        files: Vec<PathBuf>,
    },
    ItemLink {
        n: u32,
        links: Vec<Link>,
    },
    ItemGive {
        n: u32,
        to: Option<BotId>,
        note: String,
    },
    ItemSnooze {
        n: u32,
        until: u64,
    },

    RoutineSave {
        routine: Box<Routine>,
    },
    RoutineOn {
        id: u32,
        on: bool,
    },
    RoutineRun {
        id: u32,
    },
    RoutineStop {
        id: u32,
        run: u32,
    },
    RoutineRemove {
        id: u32,
    },
    /// Đổi khoá của địa chỉ nhận lời gọi.
    RoutineKey {
        id: u32,
    },

    /// `same`: dùng đúng agent và tài khoản của người giao.
    WorkerStart {
        worker: Box<Worker>,
        tree: Option<NewTree>,
        same: bool,
    },
    WorkerSend {
        id: u32,
        text: String,
        now: bool,
    },
    WorkerStop {
        id: u32,
    },
    WorkerKeep {
        id: u32,
    },
    /// Người làm hỏi người giao.
    WorkerAsk {
        text: String,
    },
    /// Dọn những người làm đã xong. Worktree thì không đụng tới.
    WorkerForget {
        id: u32,
    },

    /// Cho máy này nhận việc từ đây, hoặc thôi.
    Lend {
        hand: Hand,
        on: bool,
    },
    /// Máy này nhận việc của máy khác.
    TakeWork {
        on: bool,
    },
    /// Từ máy khác: làm việc này.
    Errand {
        worker: Box<Worker>,
        tree: NewTree,
    },
    ErrandSend {
        key: String,
        text: String,
        now: bool,
    },
    Errands {
        keys: Vec<String>,
    },
    Recall {
        key: String,
    },

    /// Bot nhờ hay hỏi bot khác.
    Mail {
        to: BotId,
        text: String,
        item: Option<u32>,
        fresh: bool,
    },
    RoomSave {
        room: Box<Room>,
    },
    RoomRemove {
        id: u32,
    },
    RoomPost {
        id: u32,
        text: String,
        #[serde(default)]
        under: u32,
    },
    RoomStop {
        id: u32,
    },
    RoomClear {
        id: u32,
    },

    Hint {
        bot: BotId,
        title: String,
        why: String,
        ask: String,
        link: String,
    },
    HintSettle {
        id: u32,
        fate: Fate,
    },
    LookNow {
        bot: BotId,
    },
    TidyNow {
        bot: BotId,
    },
    TidyUndo {
        bot: BotId,
    },
    /// Quên một điều trong `MEMORY.md`.
    Forget {
        bot: BotId,
        words: String,
    },
    Offer {
        name: String,
        purpose: String,
        agent: Option<Kind>,
    },
    OfferSettle {
        id: u32,
        accept: bool,
    },

    /// Nối Telegram bằng mã của @BotFather. Trống là gỡ.
    Telegram {
        bot: BotId,
        token: String,
    },
    PersonSet {
        bot: BotId,
        id: String,
        allow: bool,
    },
    /// Nhắn cho chủ ở Telegram.
    PostOwner {
        text: String,
    },

    /// Lời dặn, kỹ năng và việc tự động, không có trí nhớ. Nội dung đi qua đường nối vì file nằm ở máy đang mở app.
    Export {
        bot: BotId,
    },
    Import {
        text: String,
    },
    /// Bot của app khác trên máy này.
    Olds,
    /// Đưa bot trong thư mục này sang. `dry`: chỉ nói sẽ mang gì.
    Bring {
        folder: PathBuf,
        dry: bool,
    },
}

/// Thay đổi của một việc; `None` là giữ nguyên.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemChange {
    pub n: u32,
    /// Chỉ đổi nếu việc còn ở đúng bản này.
    pub version: Option<u32>,
    pub title: Option<String>,
    pub about: Option<String>,
    pub done_means: Option<String>,
    pub status: Option<Status>,
    pub note: String,
    pub say: String,
    pub files: Vec<PathBuf>,
    pub asks: Vec<Ask>,
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewTree {
    pub project: String,
    pub branch: String,
    pub base: Option<String>,
}

/// Câu trả lời cho một lệnh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    View(Box<View>),
    /// Số của thứ vừa tạo hay vừa đổi.
    Number(u32),
    Term(TermId),
    Text(String),
    /// Việc của máy khác, kèm điều nó đang dừng để hỏi.
    Errands(Vec<(Worker, String)>),
    Olds(Vec<Old>),
    Plan(Plan),
    Done,
}

/// Gọi từ đâu: từ app thì là chủ, từ một agent thì là chính nó.
#[derive(Clone, Debug, PartialEq)]
pub enum Caller {
    Owner,
    /// Từ một terminal: chủ gõ, hoặc một agent chạy trong đó. Không gửi tin lại vào đó được.
    Term(TermId),
    Chat(TermId, Option<Role>),
}

impl Caller {
    fn term(&self) -> Option<TermId> {
        match self {
            Self::Owner => None,
            Self::Term(term) | Self::Chat(term, _) => Some(*term),
        }
    }

    fn bot(&self) -> Option<BotId> {
        match self {
            Self::Chat(_, Some(role)) => role.bot(),
            _ => None,
        }
    }

    fn who(&self) -> Who {
        match self {
            Self::Chat(_, role) => role.as_ref().and_then(Role::bot).map_or(Who::App, Who::Bot),
            _ => Who::Owner,
        }
    }
}
