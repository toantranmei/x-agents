//! Giữ các cuộc chat và tiến trình agent của chúng.

use super::*;
use crate::bots::Gear;
use crate::os;
use crate::paths::Paths;
use crate::proto::{Event, TermId, TermInfo};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child as Process, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use x_agents_lang::t;

/// Gộp chữ chảy về trong khoảng này thành một tin: 60 hình/giây cũng chỉ cần ngần ấy.
const GATHER: Duration = Duration::from_millis(25);
/// Rảnh lâu hơn thế thì tắt tiến trình cho nhẹ máy; gửi câu tiếp là bật lại đúng phiên.
const REST: Duration = Duration::from_secs(10 * 60);
/// Số mẩu gửi lúc mới mở; cũ hơn thì cuộn tới mới lấy.
const PAGE: usize = 120;

pub trait Watcher: Send + Sync {
    fn id(&self) -> u64;
    fn send(&self, event: Event);
}

type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// Lời dặn và tuỳ chọn riêng cho cuộc chat có vai.
#[derive(Default)]
pub struct Brief {
    pub text: String,
    /// Tuỳ chọn thêm cho Claude.
    pub flags: Vec<String>,
    /// Công cụ MCP thêm cho cuộc này.
    pub tools: Vec<crate::bots::Gear>,
}

/// Ai lo các cuộc chat có vai. Gọi khi đang giữ khoá của cuộc chat, nên không được gọi ngược lại nó.
pub trait Keeper: Send + Sync {
    fn brief(&self, term: TermId, info: &Info, cwd: &Path) -> Brief;
    /// Vừa hết việc, hoặc vừa dừng để hỏi.
    fn settled(&self, term: TermId);
}

pub struct Chats {
    paths: Paths,
    all: Mutex<BTreeMap<TermId, Arc<Chat>>>,
    /// Báo cho mọi app, kể cả app không xem cuộc này.
    tell: Tell,
    /// Danh sách model và lệnh lần gần nhất của từng loại, để cuộc mới có ngay.
    menus: Arc<Mutex<Vec<(Kind, Menu)>>>,
    keeper: Arc<dyn Keeper>,
}

pub struct Chat {
    keeper: Arc<dyn Keeper>,
    id: TermId,
    cwd: PathBuf,
    paths: Paths,
    dir: PathBuf,
    own: Weak<Chat>,
    tell: Tell,
    menus: Arc<Mutex<Vec<(Kind, Menu)>>>,
    inner: Mutex<Inner>,
}

struct Inner {
    talk: Talk,
    /// Đã đọc các mẩu từ đĩa chưa.
    loaded: bool,
    live: Option<Live>,
    /// Số thứ tự của lần bật, để tin từ tiến trình cũ không lẫn vào lần sau.
    run: u64,
    viewers: Vec<Arc<dyn Watcher>>,
    touched: Instant,
    /// Lần báo gần nhất cho danh sách agent.
    told: Option<(AgentInfo, String)>,
    /// Đổi mức quyền cần bật lại, chờ hết lượt.
    renew: bool,
    /// Lần trước tắt giữa chừng, chưa kịp nói với bạn.
    cut: bool,
    /// Lệnh `!` đang chạy: mẩu của nó và tiến trình.
    shells: Vec<(ItemId, u32)>,
    /// Đang quay ngược về trước mẩu này.
    back: Option<Back>,
}

struct Back {
    item: ItemId,
    files: bool,
    /// Riêng Claude: chỗ rẽ trong phiên cũ.
    point: Option<(String, String)>,
}

struct Live {
    pid: u32,
    brain: Box<dyn Brain>,
    /// Bỏ cái này là đóng đầu vào, agent tự thoát.
    lines: mpsc::Sender<Vec<u8>>,
    errors: Arc<Mutex<String>>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Opening {
    pub cwd: PathBuf,
    pub kind: Kind,
    pub command: String,
    pub session: Option<String>,
    pub title: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
    pub role: Option<crate::bots::Role>,
}

impl Chats {
    /// Đọc lại các cuộc chat đã lưu. Trả về số lớn nhất đã dùng.
    pub fn open(
        paths: Paths,
        keeper: Arc<dyn Keeper>,
        tell: impl Fn(Event) + Send + Sync + 'static,
    ) -> (Self, TermId) {
        let all = Mutex::default();
        let chats = Self { paths, all, tell: Arc::new(tell), menus: Arc::default(), keeper };
        let mut last = 0;
        for entry in std::fs::read_dir(chats.root()).into_iter().flatten().flatten() {
            let id = entry.file_name().to_str().and_then(|n| n.parse::<TermId>().ok());
            let (Some(id), Some(head)) = (id, keep::load_head(&entry.path())) else { continue };
            last = last.max(id);
            let chat = chats.put(id, head.cwd, Talk::new(head.info), false);
            lock(&chat.inner).cut = head.cut;
        }
        (chats, last)
    }

    fn root(&self) -> PathBuf {
        self.paths.home.join("chats")
    }

    fn put(&self, id: TermId, cwd: PathBuf, talk: Talk, loaded: bool) -> Arc<Chat> {
        let chat = Arc::new_cyclic(|own| Chat {
            id,
            cwd,
            paths: self.paths.clone(),
            dir: self.root().join(id.to_string()),
            own: own.clone(),
            tell: self.tell.clone(),
            menus: self.menus.clone(),
            keeper: self.keeper.clone(),
            inner: Mutex::new(Inner {
                talk,
                loaded,
                live: None,
                run: 0,
                viewers: Vec::new(),
                touched: Instant::now(),
                told: None,
                renew: false,
                cut: false,
                shells: Vec::new(),
                back: None,
            }),
        });
        lock(&self.all).insert(id, chat.clone());
        chat
    }

    pub fn list(&self) -> Vec<TermInfo> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().map(|c| c.term(&lock(&c.inner).talk)).collect()
    }

    pub fn get(&self, id: TermId) -> Option<Arc<Chat>> {
        lock(&self.all).get(&id).cloned()
    }

    pub fn start(&self, id: TermId, opening: Opening) -> Result<TermInfo, String> {
        let cwd = os::real(&opening.cwd).map_err(|e| t!("Could not open {}: {e}", opening.cwd.display()))?;
        let old = opening.session.as_ref().and_then(|s| {
            let all: Vec<_> = lock(&self.all).values().cloned().collect();
            all.into_iter().find(|c| lock(&c.inner).talk.info.session.as_ref() == Some(s))
        });
        // Một phiên chỉ có một chủ: hai tiến trình cùng ghi một phiên thì nó rẽ làm đôi.
        if let Some(chat) = old {
            return Ok(chat.term(&lock(&chat.inner).talk));
        }
        let mut talk = Talk::new(Info {
            kind: opening.kind,
            command: opening.command,
            title: opening.title,
            session: opening.session,
            model: opening.model,
            effort: opening.effort,
            mode: opening.mode,
            role: opening.role,
            ..Info::default()
        });
        if let (Kind::Claude, Some(session)) = (opening.kind, &talk.info.session) {
            let file = os::home().and_then(|user| import::find(&user, session));
            let file = file.ok_or(t!("This session is no longer on disk"))?;
            let size = import::claude(&file, &cwd.to_string_lossy(), &mut talk)
                .map_err(|e| t!("Could not read the session: {e}"))?;
            if let Some(warning) = codex::heavy(size) {
                talk.note(Tone::Warn, warning, None);
            }
        }
        if let Some((_, menu)) = lock(&self.menus).iter().find(|(k, _)| *k == opening.kind) {
            talk.menu(menu.clone());
        }
        talk.info(|i| i.live = false);
        let old_codex = opening.kind == Kind::Codex && talk.info.session.is_some();
        let chat = self.put(id, cwd, talk, true);
        let inner = &mut *lock(&chat.inner);
        inner.talk.info_dirty = true;
        let term = chat.term(&inner.talk);
        (self.tell)(Event::TermOpened { term: term.clone() });
        chat.flush(inner);
        // Phiên Codex cũ thì chính Codex mới đọc lại được.
        if old_codex {
            chat.wake(inner)?;
        }
        Ok(term)
    }

    pub fn act(&self, id: TermId, act: Act, viewer: &Arc<dyn Watcher>) -> Result<Done, String> {
        let chat = self.get(id).ok_or(t!("This chat is closed"))?;
        chat.act(act, viewer)
    }

    pub fn close(&self, id: TermId) -> bool {
        let Some(chat) = lock(&self.all).remove(&id) else { return false };
        let inner = &mut *lock(&chat.inner);
        chat.sleep(inner, true);
        end_shells(inner);
        let _ = std::fs::remove_dir_all(&chat.dir);
        (self.tell)(Event::TermClosed { term: id });
        true
    }

    pub fn leave(&self, viewer: u64) {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().for_each(|c| lock(&c.inner).viewers.retain(|v| v.id() != viewer));
    }

    /// Có agent nào đang làm dở không.
    pub fn working(&self) -> Option<String> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().find_map(|c| c.busy().filter(|_| !lock(&c.inner).talk.info.rests()))
    }

    /// Như trên, tính cả lệnh `!` của bạn: tắt daemon là cắt ngang nó.
    pub fn busy(&self) -> Option<String> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().find_map(|c| c.busy())
    }

    /// Tiến trình của những cuộc đang bật.
    pub fn roots(&self) -> Vec<crate::load::Root> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        let root = |c: &Arc<Chat>| {
            let pid = lock(&c.inner).live.as_ref()?.pid;
            Some(crate::load::Root { pid, term: c.id, cwd: c.cwd.clone() })
        };
        all.iter().filter_map(root).collect()
    }

    /// Tên của những cuộc có vai, và câu nó đang dừng lại để hỏi.
    pub fn signs(&self) -> Vec<(TermId, String, String)> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        let sign = |c: &Arc<Chat>| {
            let inner = lock(&c.inner);
            let info = &inner.talk.info;
            info.role.as_ref()?;
            let asks = if info.phase == Phase::Waiting { inner.talk.agent().note } else { String::new() };
            Some((c.id, info.title.clone(), asks))
        };
        all.iter().filter_map(sign).collect()
    }

    /// Mọi cuộc có vai.
    pub fn cast(&self) -> Vec<(TermId, crate::bots::Role)> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().filter_map(|c| Some((c.id, lock(&c.inner).talk.info.role.clone()?))).collect()
    }

    pub fn is_running(&self) -> bool {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().any(|c| lock(&c.inner).live.is_some())
    }

    /// Tắt tiến trình của những cuộc đã nghỉ lâu. Đang chạy công cụ, dù lâu mấy, thì không phải là nghỉ.
    pub fn tidy(&self) {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        for chat in all {
            let inner = &mut *lock(&chat.inner);
            let info = &inner.talk.info;
            let resting = info.phase == Phase::Idle && info.children.is_empty();
            if inner.live.is_some() && resting && inner.touched.elapsed() > REST {
                chat.sleep(inner, false);
                chat.flush(inner);
            }
        }
    }

    pub fn stop_all(&self) {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        for chat in all {
            let inner = &mut *lock(&chat.inner);
            chat.sleep(inner, false);
            end_shells(inner);
            chat.flush(inner);
        }
    }
}

/// Kết quả của một việc.
pub enum Done {
    Nothing,
    Items(Vec<Item>, bool),
    Bytes(Vec<u8>),
}

impl Chat {
    /// Trạng thái, câu trả lời gần nhất, và vì sao hỏng.
    pub fn report(&self) -> (Info, String, String) {
        let inner = &mut *lock(&self.inner);
        self.load(inner);
        (inner.talk.info.clone(), inner.talk.answer(), inner.talk.trouble())
    }

    /// Những câu người dùng tự gõ sau giây `since`, mới nhất đứng cuối.
    pub fn typed(&self, since: u64) -> Vec<String> {
        let inner = &mut *lock(&self.inner);
        self.load(inner);
        let all = inner.talk.items.iter().filter(|i| i.at > since).filter_map(|i| match &i.part {
            Part::User { text, .. } if !text.starts_with("[X Agents: ") => Some(text.clone()),
            _ => None,
        });
        all.collect()
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Đang làm dở thì tên của nó, để hỏi lại trước khi đóng.
    pub fn busy(&self) -> Option<String> {
        let info = &lock(&self.inner).talk.info;
        if info.rests() && info.shells > 0 {
            return Some(t!("Command you ran yourself").into());
        }
        (!info.rests()).then(|| info.kind.label().to_owned())
    }

    fn term(&self, talk: &Talk) -> TermInfo {
        let title = if talk.info.title.is_empty() {
            format!("{} chat", talk.info.kind.label())
        } else {
            talk.info.title.clone()
        };
        TermInfo {
            id: self.id,
            cwd: self.cwd.clone(),
            command: None,
            title,
            cols: 80,
            rows: 24,
            alive: true,
            agent: Some(talk.agent()),
            chat: Some(talk.info.kind),
            resting: false,
            role: talk.info.role.clone(),
        }
    }

    fn load(&self, inner: &mut Inner) {
        if !std::mem::replace(&mut inner.loaded, true) {
            keep::load_items(&self.dir, &mut inner.talk);
            if std::mem::take(&mut inner.cut) {
                let text = t!("X Agents or the machine was turned off while the agent was working. \
                 Choose Try again to resend the last message.");
                inner.talk.note(Tone::Warn, text, Some(Fix::Retry));
            }
            if inner.talk.menu == Menu::default()
                && let Some((_, menu)) = lock(&self.menus).iter().find(|(k, _)| *k == inner.talk.info.kind)
            {
                inner.talk.menu(menu.clone());
            }
        }
    }

    /// Gửi thay đổi cho người xem, ghi xuống đĩa, và báo danh sách agent nếu trạng thái đổi.
    fn flush(&self, inner: &mut Inner) {
        let changes = inner.talk.take();
        if changes.is_empty() {
            return;
        }
        if let Err(e) = keep::save(&self.dir, &self.cwd, &inner.talk, &changes) {
            eprintln!("Could not save the chat {}: {e}", self.id);
        }
        for change in &changes {
            if let Change::Menu(menu) = change {
                let mut menus = lock(&self.menus);
                menus.retain(|(k, _)| *k != inner.talk.info.kind);
                menus.push((inner.talk.info.kind, menu.clone()));
            }
        }
        // Chữ đang chảy về thì trạng thái không đổi, khỏi tính lại.
        if changes.iter().any(|c| !matches!(c, Change::More(..))) {
            let term = self.term(&inner.talk);
            let mut agent = term.agent.clone().unwrap_or_else(|| inner.talk.agent());
            if let Some((old, _)) = &inner.told
                && old.state == agent.state
            {
                agent.since = old.since;
            }
            let now = (agent.clone(), term.title.clone());
            let was = inner.told.as_ref().map(|(a, _)| a.state);
            let rests = |s: State| !matches!(s, State::Running | State::Ready | State::Monitoring);
            if was.is_some_and(|s| !rests(s)) && rests(agent.state) {
                self.keeper.settled(self.id);
            }
            if inner.told.as_ref() != Some(&now) {
                inner.told = Some(now);
                (self.tell)(Event::TermChanged { term: TermInfo { agent: Some(agent), ..term } });
            }
        }
        for viewer in &inner.viewers {
            viewer.send(Event::Chat { term: self.id, changes: changes.clone() });
        }
    }

    fn act(&self, act: Act, viewer: &Arc<dyn Watcher>) -> Result<Done, String> {
        let inner = &mut *lock(&self.inner);
        self.load(inner);
        let result = self.run(inner, act, viewer);
        self.flush(inner);
        result
    }

    fn run(&self, inner: &mut Inner, act: Act, viewer: &Arc<dyn Watcher>) -> Result<Done, String> {
        match act {
            Act::Watch => {
                // Cái gì chưa gửi thì đã nằm trong ảnh chụp dưới đây, nên gửi cho người khác trước.
                self.flush(inner);
                inner.viewers.retain(|v| v.id() != viewer.id());
                let from = inner.talk.items.len().saturating_sub(PAGE);
                let changes = vec![
                    Change::Info(Box::new(inner.talk.info.clone())),
                    Change::Menu(inner.talk.menu.clone()),
                    Change::Reset { items: inner.talk.items[from..].to_vec(), more: from > 0 },
                ];
                viewer.send(Event::Chat { term: self.id, changes });
                inner.viewers.push(viewer.clone());
            }
            Act::Unwatch => inner.viewers.retain(|v| v.id() != viewer.id()),
            Act::Older(before) => {
                let to = inner.talk.items.partition_point(|i| i.id < before);
                let from = to.saturating_sub(PAGE);
                return Ok(Done::Items(inner.talk.items[from..to].to_vec(), from > 0));
            }
            Act::Warm => self.wake(inner)?,
            Act::Send { text, images } => self.send(inner, text, &images)?,
            Act::Take(key) => {
                if inner.live.is_none() {
                    inner.talk.sent(&key, Sent::Taken);
                }
                self.with(inner, |b, t| b.take(&key, false, t));
            }
            Act::Hurry(key) => self.with(inner, |b, t| b.take(&key, true, t)),
            Act::Again(key) => self.again(inner, key)?,
            Act::Stop => {
                if inner.talk.info.phase == Phase::Idle {
                    end_shells(inner);
                    return Ok(Done::Nothing);
                }
                // Đã bảo dừng mà không nghe, hoặc chưa kịp bật xong: tắt hẳn.
                if matches!(inner.talk.info.phase, Phase::Stopping | Phase::Starting) {
                    self.sleep(inner, true);
                    inner.talk.settle();
                    inner.talk.phase(Phase::Idle);
                    inner.talk.info(|i| i.stopped = true);
                    return Ok(Done::Nothing);
                }
                self.with(inner, |b, t| b.stop(t));
                inner.talk.phase(Phase::Stopping);
                inner.talk.doing(t!("Stopping"));
            }
            Act::Answer { item, answer } => {
                let live = inner
                    .live
                    .as_mut()
                    .ok_or(t!("The agent has stopped and is no longer waiting for this"))?;
                let out = live.brain.answer(item, answer, &mut inner.talk)?;
                live.write(&out);
            }
            Act::SetModel(model) => {
                inner.talk.info(|i| {
                    // Tên agent báo là của model cũ, dùng model mới rồi nó sẽ báo lại. Riêng khi về mặc định, chỉ
                    // Claude thật sự đổi về; hai agent kia chạy tiếp bằng model đang dùng.
                    if model.is_some() || i.kind == Kind::Claude {
                        i.using.clear();
                    }
                    i.model = model;
                });
                self.with(inner, |b, t| b.set_model(t));
            }
            Act::SetEffort(effort) => {
                inner.talk.info(|i| i.effort = effort);
                self.with(inner, |b, t| b.set_effort(t));
            }
            Act::SetMode(mode) => {
                let old = inner.talk.info.mode;
                inner.talk.info(|i| i.mode = mode);
                // Claude chỉ nhận hai mức này lúc mới bật.
                let fresh = |m| matches!(m, Mode::Full | Mode::Own);
                if inner.talk.info.kind == Kind::Claude && (fresh(mode) || fresh(old)) {
                    inner.renew = true;
                    self.renew(inner);
                } else {
                    self.with(inner, |b, t| b.set_mode(t));
                }
            }
            Act::Draft(text) => inner.talk.info(|i| i.draft = text),
            Act::Rename(title) => inner.talk.info(|i| (i.title, i.named) = (title, true)),
            Act::Image(name) => {
                let plain = !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
                if !plain || name.starts_with('.') {
                    return Err(t!("The image name is not valid").into());
                }
                let bytes =
                    std::fs::read(self.dir.join(name)).map_err(|e| t!("Could not read the image: {e}"))?;
                return Ok(Done::Bytes(bytes));
            }
            Act::Look(subject) => {
                self.wake(inner)?;
                self.with(inner, |b, t| b.look(subject, t));
            }
            Act::Clear => {
                if inner.talk.info.phase != Phase::Idle {
                    return Err(t!("The agent is still working, stop it first").into());
                }
                end_shells(inner);
                self.sleep(inner, false);
                inner.back = None;
                inner.talk.wipe();
                inner.talk.info(|i| {
                    (i.session, i.back) = (None, None);
                    // Tên lấy từ câu đầu tiên thì đi theo câu đó; tên của bot thì giữ.
                    if i.role.is_none() {
                        i.title.clear();
                        i.named = false;
                    }
                });
            }
            Act::Rewind { item, files } => self.rewind(inner, item, files)?,
            Act::Release => {
                if inner.talk.info.phase != Phase::Idle {
                    return Err(t!("The agent is still working, stop it first").into());
                }
                self.sleep(inner, true);
            }
            Act::Move { kind, command, why } => self.move_to(inner, kind, command, why)?,
        }
        inner.touched = Instant::now();
        Ok(Done::Nothing)
    }

    fn with(&self, inner: &mut Inner, f: impl FnOnce(&mut dyn Brain, &mut Talk) -> Vec<Value>) {
        if let Some(live) = &mut inner.live {
            let out = f(&mut *live.brain, &mut inner.talk);
            live.write(&out);
        }
    }

    fn send(&self, inner: &mut Inner, said: String, images: &[Picture]) -> Result<(), String> {
        let said = said.trim().to_owned();
        if said.is_empty() && images.is_empty() {
            return Err(t!("There is nothing to send yet").into());
        }
        if let Some(line) = said.strip_prefix('!').map(str::trim).filter(|_| images.is_empty()) {
            return if line.is_empty() {
                Err(t!("Type a command after !").into())
            } else {
                self.shell(inner, line)
            };
        }
        if inner.back.is_some() {
            return Err(t!("Going back, one moment").into());
        }
        let mut kept = Vec::new();
        for picture in images {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&picture.data)
                .map_err(|_| t!("The attached image is damaged").to_owned())?;
            let format = ["png", "jpeg", "gif", "webp"].into_iter().find(|f| *f == picture.format);
            let format = format.ok_or(t!("Only PNG, JPEG, GIF and WebP images can be sent"))?;
            let name = format!("anh-{}.{format}", &new_key()[..8]);
            let file = self.dir.join(&name);
            std::fs::create_dir_all(&self.dir)
                .and_then(|()| std::fs::write(&file, bytes))
                .map_err(|e| t!("Could not save the image: {e}"))?;
            kept.push((name, file.to_string_lossy().into_owned()));
        }
        if inner.talk.info.title.is_empty() && !said.starts_with('/') {
            let title: String = first_line(&said).chars().take(60).collect();
            inner.talk.info(|i| i.title = title);
        }
        inner.talk.info(|i| i.draft.clear());
        let key = new_key();
        inner.talk.add(Part::User {
            key: key.clone(),
            text: said.clone(),
            images: kept.iter().map(|(name, _)| name.clone()).collect(),
            state: Sent::Waiting,
        });
        let with: Vec<_> = images.iter().cloned().zip(kept.into_iter().map(|(_, file)| file)).collect();
        self.deliver(inner, &key, &said, &with)
    }

    fn deliver(
        &self,
        inner: &mut Inner,
        key: &str,
        said: &str,
        images: &[(Picture, String)],
    ) -> Result<(), String> {
        if let Err(e) = self.wake(inner) {
            inner.talk.sent(key, Sent::Failed(e.clone()));
            return Err(e);
        }
        if inner.talk.info.phase == Phase::Idle {
            inner.talk.phase(Phase::Starting);
            inner.talk.doing(t!("Sending"));
        }
        let mut said = said.to_owned();
        if !said.starts_with('/') {
            said += &inner.talk.shells_before(key);
        }
        self.with(inner, |b, t| b.send(key, &said, images, t));
        Ok(())
    }

    // ── Lệnh bạn tự chạy ──

    /// Chạy ngay ở thư mục của cuộc chat, kể cả khi agent đang bận. Agent được nghe kể ở câu bạn gửi kế tiếp.
    fn shell(&self, inner: &mut Inner, line: &str) -> Result<(), String> {
        let mut env = crate::daemon::plain_env();
        crate::forges::env_at(&self.cwd).lay_over(&mut env);
        let mut run = os::talk_to(&os::shell_line(line), &[], env);
        run.current_dir(&self.cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = run.spawn().map_err(|e| t!("Could not run the command: {e}"))?;
        let (Some(output), Some(errors)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(t!("Could not talk to the command").into());
        };
        inner.talk.info(|i| {
            i.draft.clear();
            i.shells += 1;
        });
        let tool = Tool {
            name: OWN_SHELL.into(),
            kind: Does::Run,
            title: line.into(),
            state: Ran::Running,
            ..Tool::default()
        };
        let item = inner.talk.add(Part::Tool(Box::new(tool)));
        inner.shells.push((item, child.id()));
        let me = self.own.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            let noise = Arc::new(Mutex::new(String::new()));
            let tail = noise.clone();
            // Lời than của chính shell, chẳng hạn gõ sai cú pháp; lẫn cả rác từ cấu hình nên chỉ dùng khi cần.
            let listen = std::thread::spawn(move || keep_tail(errors, &tail));
            let all = follow(&me, item, output);
            let code = child.wait().ok().and_then(|s| s.code());
            let _ = listen.join();
            let Some(chat) = me.upgrade() else { return };
            let inner = &mut *lock(&chat.inner);
            // Không còn trong danh sách nghĩa là bạn đã bấm dừng.
            let stopped = !inner.shells.iter().any(|s| s.0 == item);
            inner.shells.retain(|s| s.0 != item);
            let left = inner.shells.len() as u32;
            inner.talk.info(|i| i.shells = left);
            inner.talk.edit(item, |part| {
                if let Part::Tool(tool) = part {
                    let mut out = all.trim_end().to_owned();
                    if out.is_empty() && code != Some(0) {
                        out = lock(&noise).trim().lines().last().unwrap_or_default().to_owned();
                    }
                    if let Some(code) = code.filter(|c| *c != 0 && !stopped) {
                        out += &t!("{}[exit code {code}]", if out.is_empty() { "" } else { "\n" });
                    }
                    tool.output = clip(&out);
                    tool.secs = start.elapsed().as_secs_f32();
                    tool.state = match code {
                        _ if stopped => Ran::Stopped,
                        Some(0) => Ran::Done,
                        _ => Ran::Failed,
                    };
                }
            });
            chat.flush(inner);
        });
        Ok(())
    }

    // ── Quay ngược ──

    fn rewind(&self, inner: &mut Inner, item: ItemId, files: bool) -> Result<(), String> {
        let kind = inner.talk.info.kind;
        if kind == Kind::Cursor {
            return Err(t!("Cursor does not let other apps rewind a conversation yet").into());
        }
        if inner.talk.info.phase != Phase::Idle || !inner.talk.info.children.is_empty() {
            return Err(t!("The agent is still working, stop it first").into());
        }
        if inner.back.is_some() {
            return Err(t!("Already going back").into());
        }
        let key = match inner.talk.get(item) {
            Some(Part::User { key, state: Sent::Seen, .. }) => key.clone(),
            // Câu chưa tới nơi thì agent không biết gì về nó.
            Some(Part::User { .. }) => {
                inner.talk.cut(item);
                return Ok(());
            }
            _ => return Err(t!("This message can no longer be found").into()),
        };
        let mut back = Back { item, files, point: None };
        if kind == Kind::Claude {
            let session = inner.talk.info.session.clone().unwrap_or_default();
            let user = os::home().unwrap_or_default();
            // Vừa quay ngược mà chưa hỏi gì thêm thì phiên mới chưa có trên đĩa; phiên gốc vẫn đủ.
            let old = inner.talk.info.back.clone().map(|b| b.0);
            let found =
                [Some(session), old].into_iter().flatten().find_map(|s| Some((import::find(&user, &s)?, s)));
            let (file, session) = found.ok_or(t!("This session is no longer on disk"))?;
            back.point = import::before(&file, &key)?.map(|point| (session, point));
            if !files {
                inner.back = Some(back);
                self.rewound(inner, Ok(String::new()));
                return Ok(());
            }
        } else if files {
            return Err(t!("Codex keeps no old copies of files; discard the changes with Git").into());
        }
        self.wake(inner)?;
        inner.back = Some(back);
        self.with(inner, |b, t| b.rewind(&key, files, t));
        self.after(inner);
        Ok(())
    }

    /// Agent vừa trả lời chuyện quay ngược thì làm nốt.
    fn after(&self, inner: &mut Inner) {
        if let Some(result) = inner.talk.rewound.take() {
            self.rewound(inner, result);
        }
    }

    fn rewound(&self, inner: &mut Inner, result: Result<String, String>) {
        let Some(back) = inner.back.take() else { return };
        let mut note = match result {
            Ok(note) => note,
            Err(why) => return inner.talk.note(Tone::Warn, why, None),
        };
        let gone = inner.talk.cut(back.item);
        if inner.talk.info.kind == Kind::Claude {
            self.sleep(inner, false);
            inner.talk.info(|i| (i.session, i.back) = (None, back.point));
        }
        let touched =
            |i: &Item| matches!(&i.part, Part::Tool(t) if t.kind == Does::Edit && t.state == Ran::Done);
        if !back.files && gone.iter().any(touched) {
            note = t!("Went back. Files the agent changed after that stay as they are now.").into();
        }
        if !note.is_empty() {
            inner.talk.note(Tone::Info, note, None);
        }
        inner.talk.info(|i| {
            (i.failed, i.stopped, i.context) = (false, false, (0, 0));
            i.todo.clear();
            i.said.clear();
        });
    }

    fn again(&self, inner: &mut Inner, key: Option<String>) -> Result<(), String> {
        let found = inner.talk.items.iter().rev().find_map(|i| match &i.part {
            Part::User { key: k, text, images, state } if key.as_ref().is_none_or(|key| key == k) => {
                Some((k.clone(), text.clone(), images.clone(), state.clone()))
            }
            _ => None,
        });
        let (old, said, names, state) = found.ok_or(t!("The message to resend could not be found"))?;
        let mut images = Vec::new();
        for name in names.iter().filter(|n| !n.is_empty()) {
            use base64::Engine;
            let file = self.dir.join(name);
            let bytes = std::fs::read(&file).map_err(|e| t!("Could not read the image again: {e}"))?;
            let format = name.rsplit('.').next().unwrap_or_default().to_owned();
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            images.push((Picture { format, data }, file.to_string_lossy().into_owned()));
        }
        // Câu chưa tới nơi thì dùng lại chính mẩu đó; câu đã đọc mà lượt hỏng thì hỏi thêm một lần.
        let new = new_key();
        if matches!(state, Sent::Failed(_) | Sent::Taken) {
            let id = inner.talk.user(&old).unwrap_or_default();
            inner.talk.edit(id, |part| {
                if let Part::User { key, state, .. } = part {
                    (*key, *state) = (new.clone(), Sent::Waiting);
                }
            });
        } else {
            inner.talk.add(Part::User {
                key: new.clone(),
                text: said.clone(),
                images: names,
                state: Sent::Waiting,
            });
        }
        self.deliver(inner, &new, &said, &images)
    }

    /// Cùng loại agent thì mang cả phiên theo; khác loại thì đưa lại bằng chữ những gì đã nói.
    fn move_to(&self, inner: &mut Inner, kind: Kind, command: String, why: String) -> Result<(), String> {
        if inner.talk.info.phase != Phase::Idle {
            return Err(t!("The agent is still working, stop it first").into());
        }
        let user = os::home().unwrap_or_default();
        let same = kind == inner.talk.info.kind;
        let own = crate::settings::Settings::load(&self.paths.settings()).shell;
        let shell = if own.is_empty() { os::login_shell() } else { own };
        // Không mang được phiên theo thì vẫn nói tiếp được, bằng bản ghi.
        let whole = same
            && match &inner.talk.info.session {
                None => true,
                Some(session) => {
                    let accounts = crate::accounts::all(&user, &shell);
                    crate::accounts::home_of(&accounts, &user, kind, &command)
                        .is_some_and(|to| import::carry(&user, kind, session, &to).is_ok())
                }
            };
        let letter = match whole {
            true => {
                "[X Agents: moved to another account]\nThe account you were running on reached its usage \
                     limit or was changed by your owner. Nothing else changed. Continue what you \
                     were doing when it stopped."
                    .to_owned()
            }
            false => {
                let file = self.dir.join("ban-giao.md");
                std::fs::create_dir_all(&self.dir)
                    .and_then(|()| std::fs::write(&file, inner.talk.transcript()))
                    .map_err(|e| t!("Could not write {}: {e}", file.display()))?;
                inner.talk.handover(&file)
            }
        };
        self.sleep(inner, false);
        inner.talk.info(|i| {
            if !whole {
                (i.session, i.back, i.context) = (None, None, (0, 0));
            }
            if !same {
                (i.model, i.effort) = (None, None);
                i.using.clear();
            }
            (i.kind, i.command, i.failed, i.until) = (kind, command, false, 0);
        });
        let menu = lock(&self.menus).iter().find(|(k, _)| *k == kind).map(|(_, m)| m.clone());
        if !same {
            inner.talk.menu(menu.unwrap_or_default());
        }
        inner.talk.note(Tone::Info, why, None);
        self.send(inner, letter, &[])
    }

    fn renew(&self, inner: &mut Inner) {
        if inner.renew && inner.talk.info.phase == Phase::Idle && inner.talk.info.children.is_empty() {
            inner.renew = false;
            self.sleep(inner, false);
        }
    }

    // ── Tiến trình ──

    fn wake(&self, inner: &mut Inner) -> Result<(), String> {
        if inner.live.is_some() {
            return Ok(());
        }
        inner.renew = false;
        let info = inner.talk.info.clone();
        let cwd = self.cwd.to_string_lossy().into_owned();
        let folders = crate::store::folders_at(&self.paths, &self.cwd);
        let brief = self.keeper.brief(self.id, &info, &self.cwd);
        let mut session = None;
        let (mut brain, args): (Box<dyn Brain>, Vec<String>) = match info.kind {
            Kind::Claude => {
                // Phiên chỉ có trên đĩa sau câu đầu tiên; chưa có mà đòi mở lại là lỗi.
                let user = os::home().unwrap_or_default();
                let resume = info.session.as_ref().is_some_and(|s| import::find(&user, s).is_some());
                let new = new_key();
                if resume {
                    inner.talk.info(|i| i.back = None);
                } else {
                    session = Some(new.clone());
                }
                let mut flags = claude::flags(&info, resume, &new);
                for folder in &folders {
                    flags.extend(["--add-dir".into(), folder.display().to_string()]);
                }
                if !brief.text.is_empty() {
                    // Qua file: dòng lệnh trên Windows không chứa nổi chừng ấy chữ.
                    let file = self.dir.join("dan-do.md");
                    std::fs::create_dir_all(&self.dir)
                        .and_then(|()| std::fs::write(&file, &brief.text))
                        .map_err(|e| t!("Could not write {}: {e}", file.display()))?;
                    flags.extend(["--append-system-prompt-file".into(), file.display().to_string()]);
                }
                if !brief.tools.is_empty() {
                    let file = self.dir.join("cong-cu.json");
                    let body = Gear::claude(&brief.tools).to_string();
                    std::fs::create_dir_all(&self.dir)
                        .and_then(|()| std::fs::write(&file, body))
                        .map_err(|e| t!("Could not write {}: {e}", file.display()))?;
                    flags.extend(["--mcp-config".into(), file.display().to_string()]);
                }
                flags.extend(brief.flags);
                (Box::new(claude::Claude::new(&cwd)), flags)
            }
            Kind::Cursor => (
                Box::new(cursor::Cursor::new(&cwd).briefed(&brief.text, Gear::acp(&brief.tools))),
                vec!["acp".into()],
            ),
            Kind::Codex => {
                let mut flags = Gear::codex(&brief.tools);
                flags.push("app-server".into());
                (Box::new(codex::Codex::new(&cwd, &folders).briefed(&brief.text)), flags)
            }
        };
        let mut child = start(&info.command, &args, &self.cwd, self.id, &self.paths)
            .map_err(|e| t!("Could not start {}: {e}", info.kind.label()))?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(t!("Could not talk to the agent").into());
        };
        inner.run += 1;
        let run = inner.run;
        let kept = Arc::new(Mutex::new(String::new()));
        let (lines, writing) = mpsc::channel::<Vec<u8>>();
        let pid = child.id();
        std::thread::spawn(move || write_all(input, &writing));
        let (tail, said) = (kept.clone(), kept.clone());
        let noise = std::thread::spawn(move || keep_tail(errors, &tail));
        let me = self.own.clone();
        std::thread::spawn(move || {
            pump(&me, run, output, &said);
            // Đầu ra đã đóng mà tiến trình còn nán lại thì không chờ mãi.
            let code = wait(&mut child, Duration::from_secs(5));
            let _ = noise.join();
            if let Some(chat) = me.upgrade() {
                chat.exited(run, code);
            }
        });
        if let Some(id) = session {
            inner.talk.info(|i| i.session = Some(id));
        }
        let hello = brain.hello(&mut inner.talk);
        let live = Live { pid, brain, lines, errors: kept };
        live.write(&hello);
        inner.live = Some(live);
        inner.talk.info(|i| i.live = true);
        Ok(())
    }

    /// Tắt tiến trình. `now`: không chờ nó dọn dẹp.
    fn sleep(&self, inner: &mut Inner, now: bool) {
        let Some(live) = inner.live.take() else { return };
        // Tin của nó từ đây trở đi không còn nghĩa gì.
        inner.run += 1;
        inner.talk.info(|i| {
            i.live = false;
            i.children.clear();
        });
        let pid = live.pid;
        drop(live);
        std::thread::spawn(move || {
            // Đóng đầu vào là lời chào tạm biệt; agent ghi nốt phiên rồi tự thoát.
            if !now {
                std::thread::sleep(Duration::from_secs(3));
            }
            os::end_group(pid);
        });
    }

    fn heard(&self, run: u64, lines: &[Value]) -> bool {
        let inner = &mut *lock(&self.inner);
        if inner.run != run {
            return false;
        }
        for line in lines {
            self.with(inner, |b, t| b.hear(line, t));
        }
        self.after(inner);
        if inner.talk.info.phase != Phase::Idle {
            inner.touched = Instant::now();
        }
        self.renew(inner);
        self.flush(inner);
        true
    }

    /// Agent tự tắt: nói rõ vì sao, và không để câu nào treo lơ lửng.
    fn exited(&self, run: u64, code: Option<i32>) {
        let inner = &mut *lock(&self.inner);
        if inner.run != run {
            return;
        }
        let Some(live) = inner.live.take() else { return };
        let name = inner.talk.info.kind.label();
        let errors = lock(&live.errors).clone();
        let last: Vec<&str> = errors.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let last = last[last.len().saturating_sub(6)..].join("\n");
        let working = inner.talk.info.phase != Phase::Idle || inner.back.take().is_some();
        inner.talk.settle();
        let waiting: Vec<String> = inner.talk.waiting().map(|(_, k)| k.to_owned()).collect();
        for key in &waiting {
            inner.talk.sent(key, Sent::Failed(t!("{name} stopped before reading this message")));
        }
        if working || code != Some(0) {
            let missing =
                code == Some(127) || last.contains("command not found") || last.contains("is not recognized");
            let head = match code {
                _ if missing => t!(
                    "The command `{}` was not found on this machine. Install {name}, \
                     or change the command in Settings › Agents.",
                    inner.talk.info.command
                ),
                Some(code) => t!("{name} stopped halfway (code {code})."),
                None => t!("{name} was stopped halfway."),
            };
            let info = &inner.talk.info;
            // Cursor chỉ hỏi "có tin thư mục này không" ở terminal. Đó là việc của bạn, app không trả lời thay.
            let untrusted = last.contains("Workspace Trust Required");
            let (text, fix) = if untrusted {
                let text = t!("{name} is not allowed to work in this folder yet. Open it once in \
                     a terminal to answer, then come back here.");
                (text, Some(Fix::Open))
            } else if !live.brain.has_answered() && !missing {
                let text = t!(
                    "{name} quit as soon as it started, so chat is not possible. \
                     Usually `{}` on this machine is too old to talk to other apps: run `{} \
                     update` and try again. If that does not help, open it in a terminal to see \
                     what it says.",
                    info.command,
                    info.command
                );
                (text, Some(Fix::Retry))
            } else if last.is_empty() || missing {
                (head, (!missing).then_some(Fix::Retry))
            } else {
                (format!("{head}\n{last}"), Some(Fix::Retry))
            };
            inner.talk.note(Tone::Bad, text, fix);
            inner.talk.info(|i| i.failed = true);
        }
        let failed = inner.talk.info.failed;
        inner.talk.phase(Phase::Idle);
        inner.talk.info(|i| {
            i.live = false;
            i.failed = failed;
            i.children.clear();
        });
        self.flush(inner);
    }
}

impl Live {
    fn write(&self, lines: &[Value]) {
        for line in lines {
            let mut bytes = line.to_string().into_bytes();
            bytes.push(b'\n');
            let _ = self.lines.send(bytes);
        }
    }
}

fn end_shells(inner: &mut Inner) {
    for (_, pid) in inner.shells.drain(..) {
        std::thread::spawn(move || os::end_group(pid));
    }
}

/// Đưa kết quả của lệnh lên màn hình theo nhịp `GATHER`. Trả về tất cả, lệnh quá nhiều lời thì chỉ giữ hai đầu.
fn follow(chat: &Weak<Chat>, item: ItemId, mut output: impl Read) -> String {
    let (mut all, mut half, mut buffer) = (String::new(), Vec::new(), vec![0; 32 * 1024]);
    while let Ok(n @ 1..) = output.read(&mut buffer) {
        half.extend_from_slice(&buffer[..n]);
        // Một chữ có dấu có thể bị cắt đôi giữa hai lần đọc.
        let whole = match std::str::from_utf8(&half) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => half.len(),
        };
        let new = claude::plain(&String::from_utf8_lossy(&half[..whole]));
        half.drain(..whole);
        if new.is_empty() {
            continue;
        }
        all += &new;
        if all.len() > 1024 * 1024 {
            all = clip(&all);
        }
        let Some(chat) = chat.upgrade() else { break };
        {
            let inner = &mut *lock(&chat.inner);
            inner.talk.more(item, &new);
            chat.flush(inner);
        }
        drop(chat);
        std::thread::sleep(GATHER);
    }
    all
}

fn write_all(mut input: impl Write, lines: &mpsc::Receiver<Vec<u8>>) {
    for line in lines {
        if input.write_all(&line).and_then(|()| input.flush()).is_err() {
            return;
        }
    }
}

/// Vài KB cuối của những gì agent than phiền.
fn keep_tail(errors: impl Read, tail: &Mutex<String>) {
    let mut errors = BufReader::new(errors);
    let mut line = Vec::new();
    while errors.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        keep(tail, &line);
        line.clear();
    }
}

fn keep(tail: &Mutex<String>, line: &[u8]) {
    let line = claude::plain(&String::from_utf8_lossy(line));
    // Có agent vẽ cả bức tranh bằng ký tự lúc chào; chỉ giữ dòng đọc được.
    let line = line.trim();
    let words = line.chars().filter(|c| c.is_alphanumeric() || *c == ' ').count();
    if words * 2 < line.chars().count() {
        return;
    }
    let mut tail = lock(tail);
    tail.push_str(line);
    tail.push('\n');
    if tail.len() > 8192 {
        let cut = tail.ceil_char_boundary(tail.len() - 4096);
        tail.drain(..cut);
    }
}

/// Chữ đầu tiên đi ngay; những chữ sau gộp lại theo nhịp `GATHER`.
fn pump(chat: &Weak<Chat>, run: u64, output: impl Read + Send + 'static, noise: &Arc<Mutex<String>>) {
    let noise = noise.clone();
    let (tx, rx) = mpsc::sync_channel::<Value>(1024);
    std::thread::spawn(move || {
        let mut output = BufReader::with_capacity(64 * 1024, output);
        let mut line = Vec::new();
        while output.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            // Chỉ nhận dòng JSON. Dòng khác thường là lời than lúc agent không bật nổi, nên giữ lại.
            let value = serde_json::from_slice::<Value>(&line).ok().filter(Value::is_object);
            if value.is_none() {
                keep(&noise, &line);
            }
            line.clear();
            if value.is_some_and(|v| tx.send(v).is_err()) {
                return;
            }
        }
    });
    let mut last = Instant::now() - GATHER;
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        while batch.len() < 500
            && let Ok(line) = rx.recv_timeout(GATHER.saturating_sub(last.elapsed()))
        {
            batch.push(line);
        }
        last = Instant::now();
        let Some(chat) = chat.upgrade() else { return };
        if !chat.heard(run, &batch) {
            return;
        }
    }
}

fn wait(child: &mut Process, limit: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                return child.wait().ok().and_then(|s| s.code());
            }
        }
    }
}

/// Shell của người dùng trên Unix tự hiểu alias. `cmd` của Windows thì không.
fn runnable(command: &str, paths: &Paths) -> String {
    if !cfg!(windows) {
        return command.to_owned();
    }
    let own = crate::settings::Settings::load(&paths.settings()).shell;
    let shell = if own.is_empty() { os::login_shell() } else { own };
    let user = os::home().unwrap_or_default();
    let all = crate::accounts::all(&user, &shell);
    crate::agents::KINDS
        .into_iter()
        .map(|kind| crate::accounts::plain(&all, &user, kind, command))
        .find(|line| line != command)
        .unwrap_or_else(|| command.to_owned())
}

fn start(command: &str, args: &[String], cwd: &Path, id: TermId, paths: &Paths) -> std::io::Result<Process> {
    if !cwd.is_dir() {
        return Err(std::io::Error::other(t!("{} is gone", cwd.display())));
    }
    let mut env = crate::daemon::plain_env();
    // Lệnh `x-agents` gọi từ trong cuộc chat biết mình là ai và nói với đúng daemon này.
    env.push(("X_AGENTS_CHAT".into(), id.to_string()));
    env.push(("X_AGENTS_HOME".into(), paths.home.display().to_string()));
    if let Some((_, path)) = env.iter_mut().find(|(k, _)| k == "PATH") {
        let dirs = std::env::split_paths(path).chain([paths.home.join("bin")]).collect::<Vec<_>>();
        *path = os::join_dirs(dirs);
    }
    // Claude giữ bản cũ của file nó sửa, để trả về được khi bạn quay ngược.
    env.push(("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING".into(), "1".into()));
    // Bot có sổ nhớ riêng trong nhà nó. Để Claude ghi vào sổ của Claude thì điều cần nhớ nằm lạc ở chỗ khác.
    if os::real(&crate::bots::homes(paths)).is_ok_and(|homes| cwd.starts_with(homes)) {
        env.push(("CLAUDE_CODE_DISABLE_AUTO_MEMORY".into(), "1".into()));
    }
    crate::forges::env_at(cwd).lay_over(&mut env);
    let command = runnable(command, paths);
    let mut run = os::talk_to(&command, args, env);
    run.current_dir(cwd);
    run.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
}
