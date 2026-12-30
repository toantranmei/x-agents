//! Chat với Claude, Codex và Cursor.
//!
//! Không đọc chữ trên màn hình terminal: daemon chạy agent ở chế độ nói chuyện bằng JSON, rồi dịch ba giao thức
//! khác nhau (`claude`, `codex`, `cursor`) về cùng một sổ ghi (`Talk`). Sổ nằm ở daemon nên đóng app hay rớt mạng thì agent
//! vẫn làm tiếp, và máy khác mở vào thấy đúng những gì đang diễn ra.

mod about;
mod claude;
mod codex;
mod cursor;
mod host;
pub(crate) mod import;
mod keep;
mod look;

pub use about::{Filled, Limit, Looks, Server, Share, Spent, Subject, Used};
pub use host::{Brief, Chats, Done, Keeper, Opening, Watcher};

use crate::agents::Kind;
use crate::status::{self, AgentInfo, Child, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use x_agents_lang::t;

pub type ItemId = u64;

/// Một mẩu trong cuộc chat, xếp theo thứ tự xuất hiện.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    /// Giây Unix.
    pub at: u64,
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Lời bạn gửi. `key` do ta đặt và agent trả lại nguyên vẹn, nên không bao giờ phải so chữ để biết nó đã nhận.
    User {
        key: String,
        text: String,
        images: Vec<String>,
        state: Sent,
    },
    Say {
        text: String,
        done: bool,
    },
    Think {
        text: String,
        done: bool,
        secs: u32,
    },
    Tool(Box<Tool>),
    Ask(Box<Ask>),
    Note {
        tone: Tone,
        text: String,
        fix: Option<Fix>,
    },
    /// Hết một lượt.
    End {
        secs: u32,
        tokens: u64,
        cost: f64,
        stopped: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sent {
    /// Đã đưa cho agent, nó đang bận việc trước.
    Waiting,
    Seen,
    /// Bạn rút lại trước khi agent đọc.
    Taken,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Info,
    Warn,
    Bad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    /// Gửi lại câu cuối.
    Retry,
    /// Mở terminal để đăng nhập.
    SignIn,
    /// Mở chính agent đó trong terminal, vì có việc nó chỉ hỏi ở đấy.
    Open,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub key: String,
    pub name: String,
    pub kind: Does,
    /// Lệnh, đường dẫn hoặc điều cần tìm.
    pub title: String,
    /// Agent tự tả nó định làm gì.
    pub about: String,
    /// Tham số của công cụ lạ.
    pub input: String,
    pub output: String,
    /// Dạng unified diff.
    pub diff: String,
    pub state: Ran,
    pub secs: f32,
    /// Việc agent con đã làm.
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Run,
    Read,
    Edit,
    Find,
    Web,
    Agent,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ran {
    #[default]
    Running,
    Done,
    Failed,
    Denied,
    /// Dừng giữa chừng, hoặc agent tắt trước khi báo kết quả.
    Stopped,
}

/// Agent đang chờ bạn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub what: What,
    /// Bạn đã trả lời gì; `None` là còn chờ.
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Allow {
        kind: Does,
        /// "Chạy lệnh", "Sửa file"…
        verb: String,
        title: String,
        about: String,
        /// Vì sao phải hỏi.
        why: String,
        diff: String,
        /// Phạm vi nếu chọn "luôn cho phép"; `None` là không có lựa chọn đó.
        always: Option<String>,
        /// Lựa chọn đó được agent ghi lại mãi, chứ không chỉ trong phiên này.
        #[serde(default)]
        forever: bool,
    },
    Questions(Vec<Question>),
    Plan(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub head: String,
    pub text: String,
    pub many: bool,
    /// Tên và lời giải thích.
    pub options: Vec<(String, String)>,
    /// Câu trả lời không được hiện hay lưu lại.
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Allow,
    AllowAlways,
    /// Từ chối, có thể kèm lời dặn.
    Deny(String),
    /// Mã câu hỏi → những gì đã chọn hoặc gõ. Câu bỏ qua thì không có mặt.
    Choices(BTreeMap<String, Vec<String>>),
    /// Đồng ý kế hoạch, và từ đây làm theo mức quyền này.
    Go(Mode),
}

/// Agent được tự làm tới đâu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Theo cấu hình riêng của bạn cho agent đó.
    #[default]
    Own,
    Ask,
    /// Tự sửa file, còn lệnh thì hỏi.
    Edits,
    Plan,
    /// Một AI khác duyệt thay bạn.
    Auto,
    /// Không hỏi gì.
    Full,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    /// Đang bật agent.
    Starting,
    Working,
    Waiting,
    Stopping,
}

/// Trạng thái chung của cuộc chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub kind: Kind,
    /// Lệnh gọi agent, chưa kèm tuỳ chọn.
    pub command: String,
    pub title: String,
    /// Tên do bạn đặt, chứ không phải lấy từ câu đầu tiên.
    pub named: bool,
    pub session: Option<String>,
    pub phase: Phase,
    /// Giây Unix lúc lượt này bắt đầu.
    pub since: u64,
    /// Đang làm gì, một dòng.
    pub doing: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
    /// Model agent báo là đang dùng thật.
    pub using: String,
    /// Đã dùng bao nhiêu ngữ cảnh, trên tổng số.
    pub context: (u64, u64),
    pub cost: f64,
    pub todo: Vec<Step>,
    /// Agent con và việc chạy nền còn sống.
    pub children: Vec<Child>,
    /// Lượt cuối hỏng vì lỗi.
    pub failed: bool,
    /// Bạn đã bấm dừng ở lượt cuối.
    pub stopped: bool,
    /// Câu bạn gửi gần nhất và lời cuối của agent, mỗi thứ một dòng, để hiện mà không cần đọc cả cuộc chat.
    pub task: String,
    pub said: String,
    /// Chữ đang gõ dở, để đóng app hay đổi máy vẫn còn.
    pub draft: String,
    /// Tiến trình agent đang bật.
    pub live: bool,
    /// Số lệnh `!` của bạn đang chạy.
    pub shells: u32,
    /// Cuộc này của bot nào, giữ vai gì.
    pub role: Option<crate::bots::Role>,
    /// Hết hạn mức tới lúc này; 0 là không.
    pub until: u64,
    /// Vừa quay ngược: phiên gốc, và chỗ trong đó mà phiên mới sẽ rẽ ra.
    pub back: Option<(String, String)>,
}

impl Info {
    /// Agent không làm gì cả.
    pub fn rests(&self) -> bool {
        self.phase == Phase::Idle && self.children.is_empty()
    }
}

impl Default for Info {
    fn default() -> Self {
        Self {
            kind: Kind::Claude,
            command: String::new(),
            title: String::new(),
            named: false,
            session: None,
            phase: Phase::Idle,
            since: 0,
            doing: String::new(),
            model: None,
            effort: None,
            mode: Mode::Own,
            using: String::new(),
            context: (0, 0),
            cost: 0.,
            todo: Vec::new(),
            children: Vec::new(),
            failed: false,
            stopped: false,
            task: String::new(),
            said: String::new(),
            draft: String::new(),
            live: false,
            shells: 0,
            role: None,
            until: 0,
            back: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub text: String,
    pub state: Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Todo,
    Doing,
    Done,
}

/// Những gì chọn được, do chính agent khai.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    pub models: Vec<Model>,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub label: String,
    pub about: String,
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub about: String,
    /// Tham số nó nhận: `<bắt buộc>`, `[tuỳ ý]`.
    #[serde(default)]
    pub hint: String,
}

/// Ảnh dán kèm lời nhắn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// `png`, `jpeg`, `gif`, `webp`.
    pub format: String,
    /// Base64.
    pub data: String,
}

/// Việc app nhờ làm với một cuộc chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Gửi toàn bộ hiện trạng, rồi mọi thay đổi sau đó.
    Watch,
    Unwatch,
    /// Các mẩu đứng trước mẩu này.
    Older(ItemId),
    /// Bật sẵn agent, vì bạn bắt đầu gõ.
    Warm,
    Send {
        text: String,
        images: Vec<Picture>,
    },
    /// Rút lại câu đang chờ.
    Take(String),
    /// Dừng việc đang làm và đọc ngay câu đang chờ.
    Hurry(String),
    /// Gửi lại câu đã hỏng, hoặc câu cuối.
    Again(Option<String>),
    /// Dừng lượt này. Gọi lần nữa khi nó không chịu dừng thì tắt hẳn tiến trình.
    Stop,
    Answer {
        item: ItemId,
        answer: Answer,
    },
    SetModel(Option<String>),
    SetEffort(Option<String>),
    SetMode(Mode),
    Rename(String),
    Draft(String),
    Image(String),
    /// Bỏ câu này cùng mọi thứ sau nó, để hỏi lại cách khác. `files`: trả cả file agent đã sửa về lúc đó.
    Rewind {
        item: ItemId,
        files: bool,
    },
    /// Hỏi agent về chính cuộc chat; câu trả lời về qua `Change::Looks`.
    Look(Subject),
    /// Bỏ cuộc đang nói, bắt đầu lại từ trang trắng ngay trong ô này. Phiên cũ vẫn còn trên đĩa.
    Clear,
    /// Tắt tiến trình để nơi khác (terminal) mở tiếp phiên này.
    Release,
    /// Nói tiếp cuộc này bằng tài khoản hay agent khác. `why` ghi lại trong cuộc chat.
    Move {
        kind: Kind,
        command: String,
        why: String,
    },
}

/// Thay đổi gửi cho người đang xem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Bỏ hết cái cũ, dựng lại từ đây. `more`: phía trước còn nữa.
    Reset {
        items: Vec<Item>,
        more: bool,
    },
    /// Mẩu mới, hoặc bản mới của mẩu đã có.
    Item(Item),
    /// Thêm chữ vào cuối một mẩu.
    More(ItemId, String),
    /// Mẩu này không còn, hoặc đã dời xuống cuối dưới số khác.
    Gone(ItemId),
    Info(Box<Info>),
    Menu(Menu),
    Looks(Box<Looks>),
}

/// Bản sao của cuộc chat ở phía người xem, dựng từ các thay đổi.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mirror {
    pub info: Info,
    pub menu: Menu,
    pub looks: Looks,
    pub items: Vec<Item>,
    /// Phía trước còn mẩu chưa lấy.
    pub more: bool,
}

/// Thay đổi vừa áp đụng tới đâu, để người vẽ chỉ làm lại đúng chỗ đó.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touched {
    All,
    /// Mẩu ở vị trí này đổi.
    One(usize),
    /// Có mẩu mới ở vị trí này.
    New(usize),
    /// Mẩu ở vị trí này biến mất.
    Gone(usize),
    /// Chỉ trạng thái chung.
    Info,
    Nothing,
}

impl Mirror {
    fn at(&self, id: ItemId) -> Result<usize, usize> {
        self.items.binary_search_by_key(&id, |i| i.id)
    }

    pub fn apply(&mut self, change: Change) -> Touched {
        match change {
            Change::Reset { items, more } => {
                (self.items, self.more) = (items, more);
                Touched::All
            }
            Change::Item(item) => match self.at(item.id) {
                Ok(i) => {
                    self.items[i] = item;
                    Touched::One(i)
                }
                // Mẩu cũ chưa cuộn tới thì thôi, lúc lấy sẽ có bản mới.
                Err(0) if self.more => Touched::Nothing,
                Err(i) => {
                    self.items.insert(i, item);
                    Touched::New(i)
                }
            },
            Change::More(id, new) => {
                let Ok(i) = self.at(id) else { return Touched::Nothing };
                match &mut self.items[i].part {
                    Part::Say { text, .. } | Part::Think { text, .. } => text.push_str(&new),
                    Part::Tool(tool) => tool.output.push_str(&new),
                    _ => return Touched::Nothing,
                }
                Touched::One(i)
            }
            Change::Gone(id) => match self.at(id) {
                Ok(i) => {
                    self.items.remove(i);
                    Touched::Gone(i)
                }
                Err(_) => Touched::Nothing,
            },
            Change::Info(info) => {
                self.info = *info;
                Touched::Info
            }
            Change::Menu(menu) => {
                self.menu = menu;
                Touched::Info
            }
            Change::Looks(looks) => {
                self.looks = *looks;
                Touched::Info
            }
        }
    }

    /// Ghép trang cũ vào đầu. Trả về số mẩu đã thêm.
    pub fn older(&mut self, mut items: Vec<Item>, more: bool) -> usize {
        let first = self.items.first().map_or(ItemId::MAX, |i| i.id);
        items.retain(|i| i.id < first);
        let count = items.len();
        self.items.splice(..0, items);
        self.more = more;
        count
    }
}

/// Chữ dài nhất giữ lại cho kết quả của một công cụ.
const LONGEST: usize = 48 * 1024;

/// Giữ đầu và cuối, bỏ khúc giữa.
pub(crate) fn clip(text: &str) -> String {
    clip_to(text, LONGEST)
}

fn clip_to(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let head = text.floor_char_boundary(most / 4);
    let tail = text.ceil_char_boundary(text.len() - most * 3 / 4);
    let hidden = text[head..tail].lines().count();
    t!("{}\n… {hidden} lines left out …\n{}", &text[..head], &text[tail..])
}

/// Mở đầu phần kể lại lệnh `!`, luôn đứng sau lời của bạn.
const RAN: &str = "\n\n<bash-input>";

/// Lời bạn thật sự gõ, không kèm phần kể lại đó.
fn own_words(text: &str) -> &str {
    text.find(RAN).map_or(text, |at| &text[..at])
}

enum Dirty {
    Whole,
    More(String),
    Gone,
}

/// Sổ ghi của một cuộc chat, và những gì đã đổi từ lần gửi trước.
#[derive(Default)]
pub struct Talk {
    pub info: Info,
    pub menu: Menu,
    pub items: Vec<Item>,
    next: ItemId,
    dirty: BTreeMap<ItemId, Dirty>,
    info_dirty: bool,
    menu_dirty: bool,
    pub looks: Looks,
    looks_dirty: bool,
    /// Agent đã quay ngược xong hay không được. Người giữ cuộc chat lấy ra để làm nốt.
    pub(crate) rewound: Option<Result<String, String>>,
}

/// Tên công cụ dành cho lệnh `!` bạn tự chạy.
pub const OWN_SHELL: &str = "!";

impl Talk {
    pub fn new(info: Info) -> Self {
        Self { info, ..Self::default() }
    }

    pub fn load(&mut self, items: Vec<Item>) {
        self.next = items.last().map_or(0, |i| i.id + 1);
        self.items = items;
        self.dirty.clear();
    }

    pub fn add(&mut self, part: Part) -> ItemId {
        self.add_at(part, status::now())
    }

    pub fn add_at(&mut self, part: Part, at: u64) -> ItemId {
        let id = self.next;
        self.next += 1;
        if let Part::User { text, .. } = &part {
            let task = first_line(text);
            self.info(|i| i.task = task);
        }
        self.items.push(Item { id, at, part });
        self.dirty.insert(id, Dirty::Whole);
        id
    }

    pub fn note(&mut self, tone: Tone, text: impl Into<String>, fix: Option<Fix>) {
        self.add(Part::Note { tone, text: text.into(), fix });
    }

    /// Lấy hết các mẩu ra khỏi sổ.
    fn clear(&mut self) -> Vec<Item> {
        let all = std::mem::take(&mut self.items);
        self.dirty.extend(all.iter().map(|i| (i.id, Dirty::Gone)));
        all
    }

    /// Bỏ mẩu này và mọi mẩu sau nó.
    fn cut(&mut self, from: ItemId) -> Vec<Item> {
        let at = self.items.partition_point(|i| i.id < from);
        let gone = self.items.split_off(at);
        self.dirty.extend(gone.iter().map(|i| (i.id, Dirty::Gone)));
        let last = self.items.iter().rev().find_map(|i| match &i.part {
            Part::User { text, .. } => Some(first_line(text)),
            _ => None,
        });
        self.info(|i| i.task = last.unwrap_or_default());
        gone
    }

    /// Những lệnh `!` đã xong mà agent chưa được nghe kể, tính tới câu này.
    fn shells_before(&self, key: &str) -> String {
        let Some(at) = self.user(key).and_then(|id| self.at(id)) else { return String::new() };
        // Lệnh gạch chéo không mang theo được gì, nên coi như chưa kể.
        let told =
            |p: &Part| matches!(p, Part::User { text, state: Sent::Seen, .. } if !text.starts_with('/'));
        let from = self.items[..at].iter().rposition(|i| told(&i.part)).map_or(0, |i| i + 1);
        let mut out = String::new();
        for item in &self.items[from..at] {
            if let Part::Tool(t) = &item.part
                && t.name == OWN_SHELL
                && t.state != Ran::Running
            {
                let said = clip_to(&t.output, LONGEST / 3);
                out += &format!("{RAN}{}</bash-input>\n<bash-stdout>{said}</bash-stdout>", t.title);
            }
        }
        out
    }

    fn at(&self, id: ItemId) -> Option<usize> {
        self.items.binary_search_by_key(&id, |i| i.id).ok()
    }

    pub fn get(&self, id: ItemId) -> Option<&Part> {
        self.at(id).map(|i| &self.items[i].part)
    }

    pub fn edit(&mut self, id: ItemId, change: impl FnOnce(&mut Part)) {
        if let Some(i) = self.at(id) {
            change(&mut self.items[i].part);
            self.dirty.insert(id, Dirty::Whole);
        }
    }

    /// Thêm chữ mới chảy về.
    pub fn more(&mut self, id: ItemId, new: &str) {
        let Some(i) = self.at(id) else { return };
        let text = match &mut self.items[i].part {
            Part::Say { text, .. } | Part::Think { text, .. } => text,
            Part::Tool(tool) if tool.output.len() < LONGEST => &mut tool.output,
            _ => return,
        };
        text.push_str(new);
        match self.dirty.entry(id).or_insert_with(|| Dirty::More(String::new())) {
            Dirty::More(text) => text.push_str(new),
            Dirty::Whole | Dirty::Gone => {}
        }
    }

    pub fn tool(&mut self, key: &str, change: impl FnOnce(&mut Tool)) -> bool {
        let found = self.items.iter().rev().find(|i| matches!(&i.part, Part::Tool(t) if t.key == key));
        let Some(id) = found.map(|i| i.id) else { return false };
        self.edit(id, |part| {
            if let Part::Tool(tool) = part {
                change(tool);
            }
        });
        true
    }

    pub fn user(&self, key: &str) -> Option<ItemId> {
        self.items
            .iter()
            .rev()
            .find(|i| matches!(&i.part, Part::User { key: k, .. } if k == key))
            .map(|i| i.id)
    }

    /// Đổi trạng thái một câu đã gửi. Câu phải chờ rồi mới được đọc thì dời xuống cuối: nó thuộc về lúc agent thấy nó.
    pub fn sent(&mut self, key: &str, to: Sent) -> bool {
        let Some(at) = self.user(key).and_then(|id| self.at(id)) else { return false };
        let last = at + 1 == self.items.len();
        let Part::User { state, .. } = &mut self.items[at].part else { return false };
        let late = *state == Sent::Waiting && to == Sent::Seen && !last;
        *state = to;
        let id = self.items[at].id;
        if late {
            let part = self.items.remove(at).part;
            self.dirty.insert(id, Dirty::Gone);
            self.add(part);
        } else {
            self.dirty.insert(id, Dirty::Whole);
        }
        true
    }

    pub fn waiting(&self) -> impl Iterator<Item = (ItemId, &str)> {
        self.items.iter().filter_map(|i| match &i.part {
            Part::User { key, state: Sent::Waiting, .. } => Some((i.id, key.as_str())),
            _ => None,
        })
    }

    pub fn open_ask(&self) -> Option<ItemId> {
        self.items.iter().rev().find(|i| matches!(&i.part, Part::Ask(a) if a.outcome.is_none())).map(|i| i.id)
    }

    pub fn answered(&mut self, id: ItemId, outcome: impl Into<String>) {
        self.edit(id, |part| {
            if let Part::Ask(ask) = part {
                ask.outcome.get_or_insert(outcome.into());
            }
        });
        if self.open_ask().is_none() && self.info.phase == Phase::Waiting {
            self.phase(Phase::Working);
        }
    }

    pub fn info(&mut self, change: impl FnOnce(&mut Info)) {
        let before = self.info.clone();
        change(&mut self.info);
        self.info_dirty |= before != self.info;
    }

    pub fn menu(&mut self, menu: Menu) {
        self.menu_dirty |= self.menu != menu;
        self.menu = menu;
    }

    /// Vừa biết thêm, hoặc biết là không hỏi được.
    pub fn look(&mut self, subject: Subject, change: Result<impl FnOnce(&mut Looks), String>) {
        self.looks_dirty = true;
        match change {
            Ok(change) => {
                self.looks.trouble.remove(&subject);
                change(&mut self.looks);
            }
            Err(why) => drop(self.looks.trouble.insert(subject, why)),
        }
    }

    /// Về trang trắng.
    fn wipe(&mut self) {
        self.clear();
        self.looks = Looks::default();
        self.looks_dirty = true;
        self.info(|i| {
            (i.context.0, i.cost) = (0, 0.);
            i.todo.clear();
            i.task.clear();
            i.said.clear();
            (i.failed, i.stopped, i.until) = (false, false, 0);
        });
    }

    pub fn phase(&mut self, to: Phase) {
        if to == Phase::Idle {
            let said = self.items.iter().rev().find_map(|i| match &i.part {
                Part::Say { text, .. } if !text.trim().is_empty() => Some(last_line(text)),
                _ => None,
            });
            self.info(|i| i.said = said.unwrap_or_default());
        }
        self.info(|i| {
            let busy = |p| !matches!(p, Phase::Idle);
            if !busy(i.phase) && busy(to) {
                i.since = status::now();
                i.failed = false;
                i.stopped = false;
                i.until = 0;
            }
            if to == Phase::Idle {
                i.doing.clear();
            }
            i.phase = to;
        });
    }

    pub fn doing(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.info(|i| i.doing = text);
    }

    /// Lượt đã hết hoặc agent đã tắt: không còn gì được phép trông như đang chạy.
    pub fn settle(&mut self) {
        let open: Vec<ItemId> = self
            .items
            .iter()
            .filter(|i| match &i.part {
                Part::Say { done, .. } | Part::Think { done, .. } => !done,
                Part::Tool(t) => t.state == Ran::Running && t.name != OWN_SHELL,
                Part::Ask(a) => a.outcome.is_none(),
                _ => false,
            })
            .map(|i| i.id)
            .collect();
        for id in open {
            self.edit(id, |part| match part {
                Part::Say { done, .. } | Part::Think { done, .. } => *done = true,
                Part::Tool(t) => t.state = Ran::Stopped,
                Part::Ask(a) => a.outcome = Some(t!("No answer needed anymore").into()),
                _ => {}
            });
        }
    }

    /// Những gì đã đổi, gộp lại: chữ chảy về hàng chục mẩu mỗi khung hình vẫn chỉ thành một tin.
    pub fn take(&mut self) -> Vec<Change> {
        let mut out = Vec::new();
        for (id, dirty) in std::mem::take(&mut self.dirty) {
            match dirty {
                Dirty::More(text) => out.push(Change::More(id, text)),
                Dirty::Gone => out.push(Change::Gone(id)),
                Dirty::Whole => out.extend(self.at(id).map(|i| Change::Item(self.items[i].clone()))),
            }
        }
        if std::mem::take(&mut self.menu_dirty) {
            out.push(Change::Menu(self.menu.clone()));
        }
        if std::mem::take(&mut self.looks_dirty) {
            out.push(Change::Looks(Box::new(self.looks.clone())));
        }
        if std::mem::take(&mut self.info_dirty) {
            out.push(Change::Info(Box::new(self.info.clone())));
        }
        out
    }

    /// Mọi lời agent nói từ câu cuối cùng gửi cho nó: đó là câu trả lời. Chữ trước một công cụ chỉ là lời dẫn.
    pub fn answer(&self) -> String {
        let mut out: Vec<&str> = Vec::new();
        for item in self.items.iter().rev() {
            match &item.part {
                Part::Say { text, .. } if !text.trim().is_empty() => out.push(text.trim()),
                Part::User { .. } | Part::Tool(_) if !out.is_empty() => break,
                Part::User { state: Sent::Seen, .. } => break,
                _ => {}
            }
        }
        out.reverse();
        out.join("\n\n")
    }

    /// Cả cuộc chat thành chữ, để agent khác đọc. Quá dài thì giữ phần cuối.
    pub fn transcript(&self) -> String {
        const MOST: usize = 200_000;
        let mut parts: Vec<String> = Vec::new();
        let mut size = 0;
        for item in self.items.iter().rev() {
            let part = match &item.part {
                Part::User { text, state, .. } if *state != Sent::Taken => format!("## User\n\n{text}"),
                Part::Say { text, .. } => format!("## Agent\n\n{text}"),
                Part::Tool(t) => {
                    let diff = if t.diff.is_empty() { String::new() } else { format!("\n\n{}", t.diff) };
                    format!("- {} {}{diff}", t.name, t.title)
                }
                _ => continue,
            };
            size += part.len();
            if size > MOST {
                parts.push("(earlier part left out)".into());
                break;
            }
            parts.push(part);
        }
        parts.reverse();
        parts.join("\n\n") + "\n"
    }

    /// Lời giao lại cuộc này cho một agent loại khác. `file`: bản ghi đầy đủ.
    pub fn handover(&self, file: &std::path::Path) -> String {
        let short = |t: &str| -> String {
            let cut: String = t.chars().take(1500).collect();
            if cut.len() < t.len() { cut + " …" } else { cut }
        };
        let asked: Vec<String> = self
            .items
            .iter()
            .rev()
            .filter_map(|i| match &i.part {
                Part::User { text, state, .. } if *state != Sent::Taken => Some(short(text)),
                _ => None,
            })
            .take(4)
            .collect();
        let mut files: Vec<&str> = Vec::new();
        for item in &self.items {
            if let Part::Tool(t) = &item.part
                && t.kind == Does::Edit
                && t.state == Ran::Done
                && !files.contains(&t.title.as_str())
            {
                files.push(&t.title);
            }
        }
        let mut out = format!(
            "[X Agents: you are taking over this chat]\n{} was working here and reached its usage limit. Go on \
             from where it stopped, in the same folder. Everything said and done so far is in {}: read it when \
             the summary below is not enough, and check the files themselves before you rely on it.",
            self.info.kind.label(),
            file.display()
        );
        out += "\n\nWhat was asked, oldest first:";
        for text in asked.iter().rev() {
            out += &format!("\n\n<<<\n{text}\n>>>");
        }
        let said = self.answer();
        if !said.is_empty() {
            out += &format!("\n\nThe last thing it said:\n\n<<<\n{}\n>>>", short(&said));
        }
        let left: Vec<&str> =
            self.info.todo.iter().filter(|s| s.state != Progress::Done).map(|s| s.text.as_str()).collect();
        if !left.is_empty() {
            out += &format!("\n\nStill on its list:\n- {}", left.join("\n- "));
        }
        if !files.is_empty() {
            let from = files.len().saturating_sub(40);
            out += &format!("\n\nFiles it changed:\n- {}", files[from..].join("\n- "));
        }
        out
    }

    /// Vì sao lượt cuối hỏng.
    pub fn trouble(&self) -> String {
        let last = self.items.iter().rev().take(20).find_map(|i| match &i.part {
            Part::Note { tone: Tone::Bad | Tone::Warn, text, .. } => Some(first_line(text)),
            _ => None,
        });
        last.unwrap_or_default()
    }

    /// Trạng thái để hiện ở danh sách agent, giống agent chạy trong terminal.
    pub fn agent(&self) -> AgentInfo {
        let i = &self.info;
        let state = match i.phase {
            Phase::Waiting => State::Waiting,
            Phase::Starting | Phase::Working | Phase::Stopping => State::Running,
            Phase::Idle if i.failed => State::Failed,
            Phase::Idle if i.stopped => State::Interrupted,
            Phase::Idle if !i.children.is_empty() => State::Monitoring,
            Phase::Idle if i.since == 0 => State::Ready,
            Phase::Idle => State::Done,
        };
        let mut agent = AgentInfo::new(i.kind.name(), state, true);
        agent.session = i.session.clone();
        // Tên bạn đặt thì hơn câu cuối; tên của bot cũng vậy, vì câu cuối của nó hay là tin do app gửi.
        let named = (i.role.is_some() || i.named) && !i.title.is_empty();
        agent.task = if named { i.title.clone() } else { i.task.clone() };
        agent.note = match state {
            State::Waiting => self.open_ask().and_then(|id| self.get(id)).map_or(String::new(), asked),
            State::Running => i.doing.clone(),
            _ => i.said.clone(),
        };
        agent.children = i.children.clone();
        agent
    }
}

fn asked(part: &Part) -> String {
    match part {
        Part::Ask(ask) => match &ask.what {
            What::Allow { verb, title, .. } => format!("{verb}: {}", first_line(title)),
            What::Questions(all) => all.first().map_or(String::new(), |q| q.text.clone()),
            What::Plan(_) => t!("Approve the plan").into(),
        },
        _ => String::new(),
    }
}

pub(crate) fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    line.chars().take(160).collect()
}

/// Dòng lời cuối cùng, không tính bảng và mã.
fn last_line(text: &str) -> String {
    let (mut inside, mut last) = (false, "");
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") {
            inside = !inside;
        } else if !inside && !line.is_empty() && !line.starts_with('|') {
            last = line;
        }
    }
    last.trim_start_matches(['#', '-', '*', '>', ' '])
        .replace("**", "")
        .replace('`', "")
        .chars()
        .take(160)
        .collect()
}

/// Mã ngẫu nhiên dạng UUID, cho lời nhắn và phiên mới.
/// `2026-12-26T20:16:11Z` → giây Unix.
pub(crate) fn iso(stamp: &Value) -> Option<u64> {
    claude::when(stamp)
}

pub fn new_key() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let half = || RandomState::new().build_hasher().finish();
    let (a, b) = (half(), half());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        (b >> 48) & 0x3fff | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

pub(crate) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Bộ dịch của từng loại agent. Chỉ biến tin thành sổ ghi và tin trả lời, không đụng tới tiến trình, nên thử được
/// bằng bản ghi có sẵn.
pub(crate) trait Brain: Send {
    /// Lời chào lúc mới bật.
    fn hello(&mut self, talk: &mut Talk) -> Vec<Value>;
    fn hear(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value>;
    /// Sổ đã có mẩu của câu này rồi.
    fn send(&mut self, key: &str, text: &str, images: &[(Picture, String)], talk: &mut Talk) -> Vec<Value>;
    fn take(&mut self, _: &str, _hurry: bool, _: &mut Talk) -> Vec<Value> {
        Vec::new()
    }
    fn stop(&mut self, talk: &mut Talk) -> Vec<Value>;
    fn answer(&mut self, item: ItemId, answer: Answer, talk: &mut Talk) -> Result<Vec<Value>, String>;
    fn set_model(&mut self, _: &mut Talk) -> Vec<Value> {
        Vec::new()
    }
    fn set_effort(&mut self, _: &mut Talk) -> Vec<Value> {
        Vec::new()
    }
    fn set_mode(&mut self, _: &mut Talk) -> Vec<Value> {
        Vec::new()
    }
    /// Hỏi về chính cuộc chat. Trả lời xong thì ghi vào `talk.look`.
    fn look(&mut self, subject: Subject, talk: &mut Talk) -> Vec<Value> {
        let why = t!("This agent does not tell other apps about this.").to_owned();
        talk.look(subject, Err::<fn(&mut Looks), _>(why));
        Vec::new()
    }
    /// Agent đã đáp lời chào chưa. Chưa mà đã tắt thì nhiều khả năng nó không biết nói chuyện kiểu này.
    fn has_answered(&self) -> bool {
        true
    }
    /// Quay về trước câu `key`. Xong hay hỏng thì ghi vào `talk.rewound`.
    fn rewind(&mut self, _: &str, _files: bool, _: &mut Talk) -> Vec<Value> {
        Vec::new()
    }
}

fn blocks(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_text_goes_out_once_and_small() {
        let mut talk = Talk::default();
        let id = talk.add(Part::Say { text: String::new(), done: false });
        talk.more(id, "xin ");
        assert!(
            matches!(&talk.take()[..], [Change::Item(i)] if matches!(&i.part, Part::Say { text, .. } if text == "xin "))
        );
        for word in ["chào ", "bạn"] {
            talk.more(id, word);
        }
        assert_eq!(talk.take(), [Change::More(id, "chào bạn".into())]);
        assert!(talk.take().is_empty());
    }

    #[test]
    fn long_output_keeps_both_ends() {
        let long: String = (0..20_000).map(|n| format!("dòng {n}\n")).collect();
        let short = clip(&long);
        assert!(short.len() < LONGEST + 100);
        assert!(
            short.starts_with("dòng 0\n")
                && short.ends_with("dòng 19999\n")
                && short.contains("lines left out")
        );
        assert_eq!(clip("ngắn"), "ngắn");
    }

    #[test]
    fn the_last_words_are_words() {
        assert_eq!(last_line("Xong.\n\n- **hai** việc\n```rs\n}\n```\n\n| a | b |"), "hai việc");
        assert_eq!(last_line(""), "");
    }

    #[test]
    fn keys_look_like_uuids() {
        let (a, b) = (new_key(), new_key());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(a.as_bytes()[14], b'4');
        assert!(b"89ab".contains(&a.as_bytes()[19]));
    }
}
