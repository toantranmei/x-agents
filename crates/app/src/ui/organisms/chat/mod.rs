//! Ô chat với Claude hoặc Codex. Daemon giữ cuộc chat; ô này chỉ là một bản sao để xem và gõ.

mod about;
mod ask;
mod commands;
mod composer;
mod list;

use crate::ask::{ask, unpack};
use crate::code::Code;
use crate::links::{self, Click, How, Target};
use crate::markdown::{self, Block, Rich};
use crate::pictures;
use crate::root::{Copy, SelectAll};
use crate::syntax;
use crate::talk::{self, Row};
use crate::ui::atoms::area::AreaEvent;
use crate::ui::atoms::input::Changed;
use crate::ui::atoms::*;
use crate::ui::molecules::{CodeInks, Touch, part, unpart};
use crate::ui::pick::Pick;
use gpui::{prelude::*, *};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::chat::{
    Act, Change, Does, Item, ItemId, Mirror, OWN_SHELL, Part, Phase, Picture, Ran, Sent, Touched,
};
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request, TermId};
use x_agents_lang::t;

pub enum ChatEvent {
    Say(String),
    /// Bấm vào một liên kết hoặc đường dẫn agent nhắc tới.
    Link {
        target: Target,
        how: How,
    },
    /// Mở tiếp cuộc này trong terminal.
    ToTerminal,
    SignIn,
    /// Mở chính agent này trong terminal, bằng dòng lệnh này.
    OpenAgent(String),
    /// Các thay đổi trong thư mục.
    Changes,
    /// Các phiên cũ.
    History,
    Menu {
        at: Point<Pixels>,
        picked: Option<String>,
        whole: String,
        back: Option<(ItemId, bool)>,
    },
    /// Các việc ít dùng của cuộc chat.
    More {
        at: Point<Pixels>,
    },
    /// Chọn cách quay lại câu này.
    Back {
        /// Trống là chọn bằng phím.
        at: Option<Point<Pixels>>,
        back: (ItemId, bool),
    },
}

/// Nội dung một mẩu đã dựng sẵn để vẽ.
struct Ready {
    /// Độ dài chữ và đã xong chưa: khác đi là phải dựng lại.
    stamp: (usize, bool),
    blocks: Vec<Block>,
    code: Option<Code>,
    /// Các file lượt này đã sửa, ở dòng kết thúc lượt.
    edits: Vec<Edited>,
}

struct Edited {
    path: String,
    gone: bool,
    line: Option<u32>,
    code: Code,
}

struct Attached {
    picture: Picture,
    image: Arc<Image>,
}

/// Bảng nhỏ mở phía trên ô gõ.
enum Popup {
    /// Gõ `/` ở đầu.
    Commands {
        index: usize,
    },
    /// Gõ `@`: dấu đó nằm ở đâu, và các file tìm được.
    Files {
        from: usize,
        found: Vec<PathBuf>,
        index: usize,
    },
    Model,
    Effort,
    Mode,
    /// Quay lại câu nào.
    Back,
}

pub struct ChatPane {
    pub id: TermId,
    client: Arc<Client>,
    place: PathBuf,
    copy: Mirror,
    rows: Vec<Row>,
    list: ListState,
    ready: HashMap<ItemId, Ready>,
    inks: CodeInks,
    images: HashMap<String, Option<Arc<Image>>>,
    /// Ảnh trong câu trả lời còn đang tải: về tới nơi thì dòng chứa nó cao lên.
    awaited: std::cell::RefCell<HashSet<std::path::PathBuf>>,
    /// Dòng đang mở.
    open: HashSet<ItemId>,
    pick: Pick,
    pub area: Entity<TextArea>,
    /// Con trỏ ở phần tin nhắn, để ⌘C chép chữ đang bôi.
    reading: FocusHandle,
    attached: Vec<Attached>,
    popup: Option<Popup>,
    /// Dòng đang sáng trong các bảng chọn không theo chữ đang gõ.
    choice: usize,
    page: Option<about::Page>,
    notice: Option<commands::Notice>,
    /// Câu trông như lệnh mà không có lệnh ấy: Enter lần nữa thì gửi như lời thường.
    doubted: Option<String>,
    steps_open: bool,
    /// Câu hỏi đang trả lời dở.
    asking: Option<ask::Asking>,
    older: bool,
    /// Đang xem lại câu thứ mấy từ dưới lên, khi bấm mũi tên lên ở ô trống.
    recall: usize,
    /// Câu đang quay về, để đưa lại vào ô gõ khi agent làm xong.
    returning: Option<(ItemId, String)>,
    started: bool,
    saving: Option<Task<()>>,
    clock: Option<Task<()>>,
    finding: Option<Task<()>>,
    _changes: Subscription,
}

impl EventEmitter<ChatEvent> for ChatPane {}

/// Số khối dành cho mỗi mẩu khi đánh số đoạn chữ.
const BLOCKS: usize = 1 << 12;
const MOST_PICTURE: usize = 5 * 1024 * 1024;

impl ChatPane {
    pub fn new(id: TermId, place: PathBuf, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let area = cx.new(|cx| TextArea::new("", cx));
        let changes = cx.subscribe(&area, |this, _, event: &AreaEvent, cx| match event {
            AreaEvent::Changed => this.typed(cx),
            AreaEvent::Submit => this.submit(cx),
            AreaEvent::Edge(by) => this.recall(*by, cx),
            AreaEvent::Paste(item) => this.paste(item, cx),
        });
        let list = ListState::new(0, ListAlignment::Top, gpui::px(800.));
        list.set_follow_mode(FollowMode::Tail);
        let own = cx.weak_entity();
        list.set_scroll_handler(move |event, _, cx| {
            let near = event.visible_range.start < 4;
            let _ = own.update(cx, |this, cx| {
                if near {
                    this.load_older(cx);
                }
                // Nút "xuống cuối" hiện hay ẩn theo chỗ đang đứng.
                cx.notify();
            });
        });
        let this = Self {
            id,
            client,
            place,
            copy: Mirror::default(),
            rows: Vec::new(),
            list,
            ready: HashMap::new(),
            inks: CodeInks::new(),
            images: HashMap::new(),
            awaited: Default::default(),
            open: HashSet::new(),
            pick: Pick::default(),
            area,
            reading: cx.focus_handle(),
            attached: Vec::new(),
            popup: None,
            choice: 0,
            page: None,
            notice: None,
            doubted: None,
            steps_open: false,
            asking: None,
            older: false,
            recall: 0,
            returning: None,
            started: false,
            saving: None,
            clock: None,
            finding: None,
            _changes: changes,
        };
        this.act(Act::Watch, cx);
        this
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.area.read(cx).focus.is_focused(window) || self.reading.is_focused(window)
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.area.read(cx).focus.clone()
    }

    /// Nhờ daemon làm; hỏng thì báo ở thanh dưới.
    fn act(&self, act: Act, cx: &mut Context<Self>) {
        let (client, term) = (self.client.clone(), self.id);
        cx.spawn(async move |this, cx| {
            if let Err(why) = ask(&client, Request::Chat { term, act }).await {
                let _ = this.update(cx, |_, cx| cx.emit(ChatEvent::Say(why)));
            }
        })
        .detach();
    }

    /// Vừa nối lại: xin lại cuộc chat. Chữ đang soạn không đụng tới.
    pub fn rejoin(&mut self, cx: &mut Context<Self>) {
        self.act(Act::Watch, cx);
    }

    // ── Tin từ daemon ──

    pub fn receive(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        let busy = self.busy();
        let (mut touched, mut stood) = (Vec::new(), None);
        for change in changes {
            let id = match &change {
                Change::Item(item) => Some(item.id),
                Change::More(id, _) | Change::Gone(id) => Some(*id),
                _ => None,
            };
            match self.copy.apply(change) {
                Touched::All => {
                    // Đang đọc phần trên thì sau khi tải lại vẫn đứng đó. Đếm từ dưới lên vì phần cũ có thể tải ít đi.
                    if !self.list.is_following_tail() && self.list.is_scrolled_to_end() == Some(false) {
                        let top = self.list.logical_scroll_top();
                        stood =
                            Some((self.rows.len() - top.item_ix.min(self.rows.len()), top.offset_in_item));
                    }
                    self.ready.clear();
                    self.rows.clear();
                    self.list.reset(0);
                    self.list.set_follow_mode(FollowMode::Tail);
                }
                Touched::Info | Touched::Nothing => {}
                Touched::One(_) | Touched::New(_) | Touched::Gone(_) => touched.extend(id),
            }
        }
        if !std::mem::replace(&mut self.started, true) && !self.copy.info.draft.is_empty() {
            let draft = self.copy.info.draft.clone();
            self.area.update(cx, |a, cx| a.set(&draft, cx));
        }
        let back =
            self.returning.as_ref().is_some_and(|(id, _)| touched.contains(id) && self.item(*id).is_none());
        if let Some((_, text)) = self.returning.take_if(|_| back) {
            self.area.update(cx, |a, cx| a.set(&text, cx));
        }
        self.lay_out(&touched);
        if let Some((below, offset_in_item)) = stood.filter(|(below, _)| *below <= self.rows.len()) {
            self.list.pause_following_tail();
            self.list.scroll_to(ListOffset { item_ix: self.rows.len() - below, offset_in_item });
        }
        self.follow_ask(cx);
        // Lượt vừa xong thì các con số đã khác.
        if busy && !self.busy() {
            self.ask_page(cx);
        }
        self.tick(cx);
        self.hint(cx);
        cx.notify();
    }

    /// Bỏ câu này và mọi thứ sau nó, rồi đưa nó về ô gõ để sửa.
    pub fn rewind(&mut self, item: ItemId, files: bool, cx: &mut Context<Self>) {
        let Some(Part::User { text, .. }) = self.item(item).map(|i| &i.part) else { return };
        self.returning = Some((item, text.clone()));
        self.act(Act::Rewind { item, files }, cx);
    }

    /// Quay lại câu này được không, và có trả được file không.
    fn can_rewind(&self, id: ItemId) -> Option<(ItemId, bool)> {
        use x_agents_core::agents::Kind;
        let kind = self.copy.info.kind;
        let seen = matches!(self.item(id)?.part, Part::User { state: Sent::Seen, .. });
        (seen && !self.busy() && kind != Kind::Cursor).then_some((id, kind == Kind::Claude))
    }

    /// Đang gõ một lệnh để tự chạy, chứ không phải lời cho agent.
    fn is_command(&self, cx: &App) -> bool {
        self.area.read(cx).text().trim_start().starts_with('!') && self.attached.is_empty()
    }

    fn busy(&self) -> bool {
        self.copy.info.phase != Phase::Idle
    }

    /// Tính lại các dòng, rồi báo cho danh sách đúng khúc đã đổi: chỗ đang đọc đứng yên.
    fn lay_out(&mut self, touched: &[ItemId]) {
        let new = talk::rows(&self.copy.items, &self.open, self.busy());
        let same = self.rows.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let (old_rest, new_rest) = (&self.rows[same..], &new[same..]);
        let tail = old_rest.iter().rev().zip(new_rest.iter().rev()).take_while(|(a, b)| a == b).count();
        let (from, to, count) = (same, self.rows.len() - tail, new.len() - tail - same);
        if from != to || count != 0 {
            self.list.splice(from..to, count);
        }
        self.rows = new;
        for id in touched {
            if let Some(at) = self.rows.iter().rposition(|r| r.has(*id)) {
                self.list.remeasure_items(at..at + 1);
            }
        }
    }

    /// Đồng hồ của lượt đang chạy.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if !self.busy() {
            self.clock = None;
        } else if self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    fn load_older(&mut self, cx: &mut Context<Self>) {
        let Some(first) = self.copy.items.first().map(|i| i.id).filter(|_| self.copy.more && !self.older)
        else {
            return;
        };
        self.older = true;
        let (client, term) = (self.client.clone(), self.id);
        cx.spawn(async move |this, cx| {
            let reply = ask(&client, Request::Chat { term, act: Act::Older(first) }).await;
            let _ = this.update(cx, |this, cx| {
                this.older = false;
                if let Ok(Reply::ChatItems { items, more }) = reply {
                    this.copy.older(items, more);
                    this.lay_out(&[]);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn item(&self, id: ItemId) -> Option<&Item> {
        self.copy.items.binary_search_by_key(&id, |i| i.id).ok().map(|i| &self.copy.items[i])
    }

    // ── Dựng sẵn ──

    fn prepare(&mut self, id: ItemId) {
        let Some(item) = self.item(id) else { return };
        let stamp = match &item.part {
            Part::User { text, .. } => (text.len(), true),
            Part::Say { text, done } | Part::Think { text, done, .. } => (text.len(), *done),
            Part::Tool(t) => (t.output.len() + t.diff.len() * 7 + t.input.len(), t.state != Ran::Running),
            Part::Ask(a) => (a.outcome.as_ref().map_or(0, String::len), true),
            Part::Note { .. } => (0, true),
            // Tải thêm phần cũ thì lượt này có thể dài ra ở đầu.
            Part::End { .. } => (talk::turn(&self.copy.items, id).len(), true),
        };
        if self.ready.get(&id).is_some_and(|r| r.stamp == stamp) {
            return;
        }
        let plain = |text: &str| Block::Text(Rich { text: text.into(), ..Rich::default() });
        let (mut blocks, mut code, mut edits) = (Vec::new(), None, Vec::new());
        match &item.part {
            Part::User { text, .. } => blocks.push(plain(text)),
            Part::Say { text, .. } | Part::Think { text, .. } => blocks = markdown::parse_talk(text),
            Part::Tool(tool) => {
                if tool.title.trim().contains('\n') {
                    blocks.push(Block::Code("bash".into(), tool.title.trim().into()));
                }
                blocks
                    .extend((!tool.input.is_empty()).then(|| Block::Code(String::new(), tool.input.clone())));
                let picture = tool.kind == Does::Read && links::picture(&self.place, &tool.title).is_some();
                if picture {
                    blocks.insert(0, Block::Image(tool.title.clone(), String::new()));
                }
                // Lệnh của bạn còn chạy thì cho thấy mấy dòng mới nhất, như ở terminal.
                let live = tool.name == OWN_SHELL && tool.state == Ran::Running;
                let output = if live { last_lines(&tool.output, 14) } else { &tool.output };
                // Ảnh đã hiện ở trên rồi, khỏi cần chữ "[ảnh]" thay cho nó.
                let stand_in = |o: &str| o.starts_with('[') && o.ends_with(']') && o.len() < 24;
                let output = if picture && stand_in(output) { "" } else { output };
                blocks.extend((!output.is_empty()).then(|| Block::Code(String::new(), output.to_owned())));
                code = (!tool.diff.is_empty())
                    .then(|| Code::diff(crate::diff::parse(&tool.diff), None, Path::new(&tool.title)));
            }
            Part::End { .. } => {
                edits = talk::edited(&self.copy.items, id).into_iter().map(Edited::new).collect();
            }
            _ => {}
        }
        if stamp.1 {
            for (name, code) in blocks.iter().flat_map(Block::codes) {
                if !self.inks.contains_key(code)
                    && let Some(found) = syntax::of_name(name).and_then(|g| syntax::flat(g, code))
                {
                    self.inks.insert(code.to_owned(), found);
                }
            }
        }
        self.ready.insert(id, Ready { stamp, blocks, code, edits });
    }

    fn image(&mut self, name: &str, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        if let Some(known) = self.images.get(name) {
            return known.clone();
        }
        self.images.insert(name.to_owned(), None);
        let (client, term, name) = (self.client.clone(), self.id, name.to_owned());
        cx.spawn(async move |this, cx| {
            let reply = ask(&client, Request::Chat { term, act: Act::Image(name.clone()) }).await;
            if let Ok(Reply::Bytes { data }) = reply {
                let format =
                    format_of(name.rsplit('.').next().unwrap_or_default()).unwrap_or(ImageFormat::Png);
                let image = Arc::new(Image::from_bytes(format, unpack(&data)));
                let _ = this.update(cx, |this, cx| {
                    this.images.insert(name, Some(image));
                    this.list.remeasure();
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    // ── Bôi và chép ──

    fn touched(&mut self, touch: Touch, window: &mut Window, cx: &mut Context<Self>) {
        match touch {
            Touch::Press(id, at, text, clicks, extend) => {
                window.focus(&self.reading, cx);
                self.pick.press(id, at, &text, clicks, extend);
            }
            Touch::Drag(id, at) => {
                if !self.pick.drag(id, at) {
                    return;
                }
            }
            Touch::Link(text) => {
                let m = window.modifiers();
                let held = if cfg!(target_os = "macos") { m.platform } else { m.control };
                let how = match links::click() {
                    _ if held && m.shift => How::Other,
                    _ if held => How::Open,
                    Click::Open => How::Open,
                    _ => How::Ask,
                };
                let target = links::declared(&text).unwrap_or_else(|| Target::File(links::Place::of(&text)));
                return cx.emit(ChatEvent::Link { target, how });
            }
            Touch::Copy(code) => return cx.write_to_clipboard(ClipboardItem::new_string(code)),
        }
        cx.notify();
    }

    /// Thả chuột. Chỉ bấm chứ không bôi gì thì con trỏ về lại ô gõ.
    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick.release();
        if self.pick.is_empty() && self.reading.is_focused(window) {
            window.focus(&self.focus(cx), cx);
        }
    }

    fn picked(&mut self) -> Option<String> {
        if self.pick.is_empty() {
            return None;
        }
        let ((first, _), (last, _)) = self.pick.ends();
        let item = |id: usize| (unpart(id).0 / BLOCKS) as ItemId;
        let ids: Vec<ItemId> = self
            .copy
            .items
            .iter()
            .map(|i| i.id)
            .filter(|id| (item(first)..=item(last)).contains(id))
            .collect();
        let mut parts = Vec::new();
        for id in ids {
            self.prepare(id);
            let Some(ready) = self.ready.get(&id) else { continue };
            for (n, block) in ready.blocks.iter().enumerate() {
                let mut texts = Vec::new();
                block.texts(&mut texts);
                for (k, text) in texts.into_iter().enumerate() {
                    let spot = part(id as usize * BLOCKS + n, k);
                    parts.extend(self.pick.on(spot, text.len()).map(|range| text[range].to_owned()));
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn copy_picked(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.picked() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(first), Some(last)) = (self.copy.items.first(), self.copy.items.last()) else { return };
        self.pick
            .set((part(first.id as usize * BLOCKS, 0), 0), (part((last.id as usize + 1) * BLOCKS, 0), 0));
        cx.notify();
    }

    pub fn copy_everything(&self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(talk::markdown(&self.copy)));
        let part =
            if self.copy.more { t!(" (the loaded part; scroll to the top to load everything)") } else { "" };
        cx.emit(ChatEvent::Say(t!("Copied the chat as Markdown{part}.")));
    }

    /// Trích lời agent vào ô gõ.
    pub fn quote(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let quoted: String = text.trim().lines().map(|l| format!("> {l}\n")).collect();
        self.area.update(cx, |a, cx| {
            let gap = if a.text().is_empty() || a.text().ends_with('\n') { "" } else { "\n" };
            let end = a.text().len();
            a.replace(end..end, &format!("{gap}{quoted}\n"), cx);
        });
        window.focus(&self.focus(cx), cx);
    }

    /// Chữ từ nơi khác gửi tới: đường dẫn từ cây thư mục, dòng mã từ ô diff…
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.area.update(cx, |a, cx| a.insert(text, cx));
        window.focus(&self.focus(cx), cx);
    }

    // ── Ảnh ──

    fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => self.attach(image.clone(), cx),
                ClipboardEntry::ExternalPaths(paths) => self.drop_files(paths, cx),
                ClipboardEntry::String(_) => {}
            }
        }
    }

    fn attach(&mut self, image: Image, cx: &mut Context<Self>) {
        use base64::Engine;
        let format = match image.format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpeg",
            ImageFormat::Gif => "gif",
            ImageFormat::Webp => "webp",
            _ => {
                return cx
                    .emit(ChatEvent::Say(t!("Only PNG, JPEG, GIF and WebP images can be sent.").into()));
            }
        };
        if image.bytes.len() > MOST_PICTURE {
            let size = image.bytes.len() as f32 / 1024. / 1024.;
            return cx.emit(ChatEvent::Say(t!("The image is {size:.1} MB, the limit is 5 MB.")));
        }
        let data = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
        self.attached
            .push(Attached { picture: Picture { format: format.into(), data }, image: Arc::new(image) });
        cx.notify();
    }

    fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        for path in paths.paths() {
            let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
            if let Some(format) = format_of(&end) {
                match std::fs::read(path) {
                    Ok(bytes) => self.attach(Image::from_bytes(format, bytes), cx),
                    Err(e) => cx.emit(ChatEvent::Say(t!("Could not read the image: {e}"))),
                }
                continue;
            }
            let own = x_agents_core::scope::plain(&self.place);
            let near = path.strip_prefix(own).unwrap_or(path).display().to_string();
            self.area.update(cx, |a, cx| a.insert(&format!("@{near} "), cx));
        }
    }

    // ── Gửi ──

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.popup_choose(cx) {
            return;
        }
        let text = self.area.read(cx).text().trim().to_owned();
        if self.attached.is_empty() && self.run_command(&text, cx) {
            return;
        }
        if !self.is_command(cx) && self.answer_with_words(&text, cx) {
            return;
        }
        if text.is_empty() && self.attached.is_empty() {
            return;
        }
        let images = std::mem::take(&mut self.attached).into_iter().map(|a| a.picture).collect();
        self.empty(cx);
        self.list.set_follow_mode(FollowMode::Tail);
        self.act(Act::Send { text, images }, cx);
        cx.notify();
    }

    /// Ô gõ về trống, cả bản nháp đã lưu.
    fn empty(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        self.recall = 0;
        self.area.update(cx, |a, cx| a.set("", cx));
        self.saving = None;
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.copy.info.shells > 0 {
            self.act(Act::Stop, cx);
        }
    }

    /// Rút câu đang chờ về lại ô gõ để sửa.
    fn take_back(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(Part::User { key, text, .. }) = self.item(id).map(|i| i.part.clone()) else { return };
        self.act(Act::Take(key), cx);
        if self.area.read(cx).text().trim().is_empty() {
            self.area.update(cx, |a, cx| a.set(&text, cx));
        }
    }

    /// Mũi tên lên ở ô trống: lấy lại câu trước.
    fn recall(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.popup.is_some() || (self.recall == 0 && !self.area.read(cx).text().is_empty()) {
            return;
        }
        let said: Vec<String> = self
            .copy
            .items
            .iter()
            .rev()
            .filter_map(|i| match &i.part {
                Part::User { text, state, .. } if *state != Sent::Taken && !text.is_empty() => {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        let to = self.recall.saturating_add_signed(-by).min(said.len());
        if to == self.recall {
            return;
        }
        let text = if to == 0 { String::new() } else { said[to - 1].clone() };
        self.area.update(cx, |a, cx| a.set(&text, cx));
        self.recall = to;
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.recall = 0;
        let text = self.area.read(cx).text().to_owned();
        if !text.is_empty() {
            self.notice = None;
        }
        if self.doubted.as_deref().is_some_and(|d| d != text.trim()) {
            self.doubted = None;
        }
        self.find_popup(&text, cx);
        // Bật sẵn agent trong lúc bạn gõ, để câu gửi đi không phải chờ nó khởi động.
        if !text.is_empty() && !text.starts_with('!') && !self.copy.info.live && self.started {
            self.copy.info.live = true;
            self.act(Act::Warm, cx);
        }
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
            let _ = this.update(cx, |this, cx| {
                if this.copy.info.draft != text {
                    this.act(Act::Draft(text), cx);
                }
            });
        }));
        cx.notify();
    }
}

fn last_lines(text: &str, count: usize) -> &str {
    let text = text.trim_end();
    text.rmatch_indices('\n').nth(count - 1).map_or(text, |(at, _)| &text[at + 1..])
}

fn format_of(end: &str) -> Option<ImageFormat> {
    Some(match end {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        _ => return None,
    })
}

impl Edited {
    fn new(from: talk::Edited) -> Self {
        let lines = crate::diff::parse(&from.diff);
        let first = lines
            .iter()
            .position(|l| matches!(l.kind, crate::diff::Kind::Added | crate::diff::Kind::Removed));
        // Chỗ bị xoá thì không còn số dòng; dòng ngay sau nó là gần nhất.
        let line = first.and_then(|at| lines[at..].iter().find_map(|l| l.new));
        let gone = !lines.is_empty()
            && lines.iter().all(|l| l.kind == crate::diff::Kind::Removed)
            && from.diff.contains(" +0,0 @@");
        let code = Code::diff(lines, None, Path::new(&from.path));
        Self { path: from.path, gone, line, code }
    }
}

impl Focusable for ChatPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus(cx)
    }
}

impl Render for ChatPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let before = self.awaited.borrow().len();
        self.awaited
            .borrow_mut()
            .retain(|file| pictures::glimpse(file).is_none() && !pictures::is_broken(file));
        if self.awaited.borrow().len() < before {
            self.list.remeasure();
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Chat")
            .on_action(cx.listener(|this, _: &crate::root::Cancel, _, cx| {
                if this.popup.take().is_some() || this.page.take().is_some() || this.notice.take().is_some() {
                    return cx.notify();
                }
                this.stop(cx);
            }))
            .on_action(cx.listener(|this, _: &crate::root::Confirm, _, cx| this.allow(cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.release(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.release(window, cx)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.drop_files(files, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .key_context("Code")
                    .track_focus(&self.reading)
                    .on_action(cx.listener(Self::copy_picked))
                    // Gõ chữ khi đang đọc thì chữ vào ô gõ, khỏi phải bấm vào đó trước.
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        let held = e.keystroke.modifiers;
                        let typed =
                            e.keystroke.key_char.as_deref().filter(|t| !t.chars().any(char::is_control));
                        if let Some(text) = typed.filter(|_| !held.control && !held.platform && !held.alt) {
                            this.insert(text, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_action(cx.listener(Self::select_all))
                    .child(self.render_list(cx))
                    .children(self.render_jump(cx)),
            )
            .child(self.render_dock(window, cx))
    }
}
