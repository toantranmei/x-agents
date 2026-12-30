//! Máy chạy bot: nhận lệnh, đưa tin tới đúng cuộc chat, gọi việc tự động đúng giờ.
//!
//! Thứ tự khoá: không bao giờ gọi `Ground` khi đang giữ `state`, vì `Ground` khoá các cuộc chat, và cuộc chat lại hỏi
//! ngược về đây lúc bật agent.

use super::outside::Hooks;
use super::*;
use crate::chat::{Brief, Info, Keeper, Opening, Phase};
use crate::paths::Paths;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use x_agents_lang::t;

pub(super) type Res<T> = Result<T, String>;

/// Những gì bot cần ở phần còn lại của x-agents.
pub trait Ground: Send + Sync {
    fn open(&self, opening: Opening) -> Res<TermId>;
    fn send(&self, term: TermId, text: String) -> Res<()>;
    /// Nói tiếp cuộc này bằng tài khoản hay agent khác.
    fn shift(&self, term: TermId, kind: Kind, command: String, why: String) -> Res<()>;
    /// Tài khoản này đã hết hạn mức tới giây nào, theo con số gần nhất biết được.
    fn spent(&self, kind: Kind, command: &str) -> Option<u64>;
    /// Nối tới phần chạy nền của máy khác.
    fn reach(
        &self,
        hand: &Hand,
        on: Box<dyn FnMut(crate::client::Incoming) + Send>,
    ) -> Res<Arc<crate::client::Client>>;
    /// Dừng việc đang làm.
    fn stop(&self, term: TermId);
    fn close(&self, term: TermId);
    /// Đổi model, mức nghĩ, quyền của một cuộc đang mở.
    fn tune(&self, term: TermId, bot: &Bot);
    /// Trạng thái, câu trả lời gần nhất, vì sao hỏng.
    fn report(&self, term: TermId) -> Option<(Info, String, String)>;
    fn typed(&self, term: TermId, since: u64) -> Vec<String>;
    fn cast(&self) -> Vec<(TermId, Role)>;
    /// Tên từng cuộc, và câu nó đang dừng lại để hỏi.
    fn signs(&self) -> Vec<(TermId, String, String)>;
    fn command(&self, kind: Kind) -> String;
    /// Tạo worktree; trả về thư mục.
    fn grow(&self, tree: &NewTree) -> Res<PathBuf>;
    /// Dự án theo số hay tên.
    fn project(&self, name: &str) -> Option<(String, PathBuf)>;
    /// Sổ vừa đổi.
    fn changed(&self);
}

pub(super) enum Call {
    /// Một cuộc chat vừa ngừng làm.
    Settled(TermId),
    /// Có lời gọi hay tin nhắn từ ngoài.
    Hook {
        key: String,
        body: String,
    },
    Hub {
        rule: Rule,
        text: String,
        who: String,
        key: String,
    },
    HubTrouble(String),
    Telegram(BotId, telegram::Update),
    TelegramTrouble(BotId, String),
    /// Việc chạy ở luồng khác vừa xong.
    Shell {
        routine: u32,
        run: u32,
        ok: bool,
        text: String,
    },
    Checked {
        routine: u32,
        why: String,
        go: Result<(), String>,
    },
    /// Sổ vừa có thứ mới phải canh.
    Nudge,
    Stop,
}

/// Cuộc chat này đang nợ ai một câu trả lời.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owed {
    Run {
        routine: u32,
        run: u32,
    },
    /// Bot khác đang đợi, ở cuộc chat này.
    Mail {
        to: TermId,
        item: Option<u32>,
    },
    Post {
        room: u32,
        n: u32,
    },
    Telegram {
        chat: i64,
        message: i64,
    },
}

pub struct Bots {
    pub(super) paths: Paths,
    pub(super) ground: Arc<dyn Ground>,
    pub(super) state: Mutex<Book>,
    pub(super) calls: Sender<Call>,
    inbox: Mutex<Option<Receiver<Call>>>,
    pub(super) hooks: Hooks,
    pub(super) hub: Mutex<github::Watch>,
    pub(super) wires: Mutex<telegram::Wires>,
    /// Luồng đưa thư tới từng máy khác.
    pub(super) couriers: Mutex<std::collections::HashMap<String, Sender<()>>>,
}

/// Sổ cùng những thứ chỉ cần nhớ giữa các lượt.
pub(super) struct Book {
    pub state: State,
    pub owed: Vec<(TermId, Owed)>,
    dirty: bool,
}

impl Book {
    fn state_owed(&self, term: TermId) -> Vec<Owed> {
        self.owed.iter().filter(|(t, _)| *t == term).map(|(_, o)| o.clone()).collect()
    }
}

impl std::ops::Deref for Book {
    type Target = State;
    fn deref(&self) -> &State {
        &self.state
    }
}

impl std::ops::DerefMut for Book {
    fn deref_mut(&mut self) -> &mut State {
        self.dirty = true;
        &mut self.state
    }
}

impl State {
    pub(super) fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub fn bot(&self, id: BotId) -> Res<&Bot> {
        self.bots.iter().find(|b| b.id == id).ok_or_else(|| t!("This bot no longer exists").into())
    }

    pub(super) fn bot_mut(&mut self, id: BotId) -> Res<&mut Bot> {
        self.bots.iter_mut().find(|b| b.id == id).ok_or_else(|| t!("This bot no longer exists").into())
    }

    pub(super) fn item(&mut self, n: u32) -> Res<&mut Item> {
        self.items.iter_mut().find(|i| i.n == n).ok_or_else(|| t!("There is no item {n}"))
    }

    pub(super) fn routine(&mut self, id: u32) -> Res<&mut Routine> {
        self.routines.iter_mut().find(|r| r.id == id).ok_or_else(|| t!("There is no automation {id}"))
    }

    pub(super) fn worker(&mut self, id: u32) -> Res<&mut Worker> {
        self.workers.iter_mut().find(|w| w.id == id).ok_or_else(|| t!("There is no worker {id}"))
    }

    pub(super) fn room(&mut self, id: u32) -> Res<&mut Room> {
        self.rooms.iter_mut().find(|r| r.id == id).ok_or_else(|| t!("This group no longer exists").into())
    }
}

impl Bots {
    pub fn open(paths: Paths, ground: Arc<dyn Ground>) -> Arc<Self> {
        let state = store::load(&paths);
        let (calls, inbox) = channel();
        let hooks = Hooks::open(&paths, calls.clone());
        Arc::new(Self {
            paths,
            ground,
            state: Mutex::new(Book { state, owed: Vec::new(), dirty: false }),
            calls,
            inbox: Mutex::new(Some(inbox)),
            hooks,
            hub: Mutex::default(),
            wires: Mutex::default(),
            couriers: Mutex::default(),
        })
    }

    /// Chạy ở luồng riêng tới khi được bảo dừng.
    pub fn run(self: &Arc<Self>) {
        let Some(inbox) = self.inbox.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        self.recover();
        loop {
            // Không có gì phải canh thì ngủ yên; lệnh kế tiếp sẽ đánh thức.
            let wait = match self.is_needed() {
                true => 2,
                false if self.lock().state.bots.is_empty() => 3600,
                // Vẫn để ý cuộc chat nào vừa được nạp lại hạn mức.
                false => 30,
            };
            match inbox.recv_timeout(Duration::from_secs(wait)) {
                Ok(Call::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(call) => self.heed(call),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick(crate::status::now());
            self.settle();
        }
        lock(&self.wires).stop_all();
    }

    pub fn stop(&self) {
        let _ = self.calls.send(Call::Stop);
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Book> {
        lock(&self.state)
    }

    /// Có việc phải canh thì daemon không được tự tắt lúc vắng người.
    pub fn is_needed(&self) -> bool {
        let s = self.lock();
        !s.off
            && (s.routines.iter().any(|r| r.on)
                || s.workers.iter().any(|w| w.state.is_open())
                || s.bots.iter().any(|b| !b.paused && (b.telegram.is_some() || b.look.on || b.upkeep.on)))
    }

    pub fn view(&self) -> View {
        let state = {
            let book = self.lock();
            let mut state = book.state.clone();
            // Phần dài thì chỉ gửi đoạn gần đây; muốn xem hết đã có dòng lệnh.
            for routine in &mut state.routines {
                let from = routine.runs.len().saturating_sub(20);
                routine.runs.drain(..from);
            }
            for room in &mut state.rooms {
                let from = room.posts.len().saturating_sub(200);
                room.posts.drain(..from);
            }
            let mut closed = 0;
            state.items.sort_by_key(|i| std::cmp::Reverse(i.events.last().map_or(0, |e| e.id)));
            state.items.retain(|i| {
                closed += u32::from(!i.status.is_open());
                i.status.is_open() || closed <= 100
            });
            state
        };
        let signs: std::collections::HashMap<TermId, (String, String)> =
            self.ground.signs().into_iter().map(|(id, title, asks)| (id, (title, asks))).collect();
        let row = |(term, role): (TermId, Role)| {
            let (title, asks) = signs.get(&term).cloned().unwrap_or_default();
            (!role.is_hidden()).then_some(ChatRow { term, role, title, asks })
        };
        View {
            state,
            chats: self.ground.cast().into_iter().filter_map(row).collect(),
            root: store::root(&self.paths),
            hooks: self.hooks.address(),
            hub: lock(&self.hub).trouble.clone(),
        }
    }

    /// Ghi xuống đĩa và báo app, nếu có gì đổi.
    pub(super) fn settle(&self) {
        {
            let mut book = self.lock();
            if !std::mem::take(&mut book.dirty) {
                return;
            }
            if let Err(e) = store::save(&self.paths, &book.state) {
                eprintln!("Could not save the bots: {e}");
            }
        }
        self.ground.changed();
    }

    pub(super) fn home(&self, bot: &Bot) -> PathBuf {
        store::root(&self.paths).join(&bot.folder)
    }

    // ── Cuộc chat ──

    /// Mở một cuộc cho bot theo cài đặt của nó.
    pub(super) fn open_chat(&self, bot: &Bot, role: Role, title: &str, how: How) -> Res<TermId> {
        let mut how = how;
        if how.agent.is_none() && how.command.as_ref().is_none_or(String::is_empty) && !bot.spares.is_empty()
        {
            let own = Spare { agent: bot.agent, command: self.line(bot.agent, &bot.command) };
            if self.is_spent(&own)
                && let Some(next) = self.next_spare(&own, &bot.spares)
            {
                // Model riêng của lần này là của agent cũ.
                if next.agent != bot.agent {
                    (how.model, how.effort) = (None, None);
                }
                (how.agent, how.command) = (Some(next.agent), Some(next.command));
            }
        }
        let agent = how.agent.unwrap_or(bot.agent);
        let own = if bot.command.trim().is_empty() || agent != bot.agent {
            self.ground.command(agent)
        } else {
            bot.command.clone()
        };
        // Model của agent này không có nghĩa với agent khác.
        let same = agent == bot.agent;
        self.ground.open(Opening {
            cwd: self.home(bot),
            kind: agent,
            command: how.command.filter(|c| !c.is_empty()).unwrap_or(own),
            session: None,
            title: title.chars().take(80).collect(),
            model: how.model.or_else(|| bot.model.clone().filter(|_| same)),
            effort: how.effort.or_else(|| bot.effort.clone().filter(|_| same)),
            mode: how.mode.unwrap_or(bot.mode),
            role: Some(role),
        })
    }

    fn line(&self, agent: Kind, command: &str) -> String {
        match command.trim() {
            "" => self.ground.command(agent),
            own => own.to_owned(),
        }
    }

    fn is_spent(&self, one: &Spare) -> bool {
        let now = crate::status::now();
        let told = self
            .lock()
            .spent
            .iter()
            .any(|(k, c, until)| (*k, c) == (one.agent, &one.command) && *until > now);
        told || self.ground.spent(one.agent, &one.command).is_some_and(|until| until > now)
    }

    /// Cái đầu tiên còn hạn mức, trừ `now` là cái vừa hết.
    fn next_spare(&self, now: &Spare, all: &[Spare]) -> Option<Spare> {
        let full = all.iter().map(|s| Spare { agent: s.agent, command: self.line(s.agent, &s.command) });
        full.into_iter().find(|s| s != now && !self.is_spent(s))
    }

    /// Cuộc này vừa hết hạn mức: ghi lại, rồi nói tiếp bằng cái dự phòng. `false` là không còn cái nào.
    fn move_on(&self, term: TermId, info: &Info) -> bool {
        let Some(role) = &info.role else { return false };
        let now = crate::status::now();
        let own = Spare { agent: info.kind, command: info.command.clone() };
        let until = self.ground.spent(own.agent, &own.command).filter(|u| *u > now).unwrap_or(info.until);
        let list = {
            let mut book = self.lock();
            book.spent.retain(|(k, c, u)| *u > now && (*k, c) != (own.agent, &own.command));
            book.spent.push((own.agent, own.command.clone(), until.max(now + 300)));
            let worker = match role {
                Role::Worker(id) => book.worker(*id).ok().cloned(),
                _ => None,
            };
            let bot = role.bot().or(worker.as_ref().and_then(|w| w.bot));
            let Some(bot) = bot.and_then(|b| book.state.bot(b).ok()) else { return false };
            if bot.spares.is_empty() {
                return false;
            }
            let first = match &worker {
                Some(w) => Spare { agent: w.agent, command: w.command.clone() },
                None => Spare { agent: bot.agent, command: bot.command.clone() },
            };
            std::iter::once(first).chain(bot.spares.iter().cloned()).collect::<Vec<_>>()
        };
        let Some(next) = self.next_spare(&own, &list) else { return false };
        let name = |s: &Spare| {
            if s.command == s.agent.default_command() {
                s.agent.label().to_owned()
            } else {
                s.command.clone()
            }
        };
        let why = t!("{} reached its usage limit, so this chat goes on with {}.", name(&own), name(&next));
        if let Err(e) = self.ground.shift(term, next.agent, next.command.clone(), why) {
            eprintln!("Could not move chat {term} to {}: {e}", next.command);
            return false;
        }
        if let Role::Worker(id) = role
            && let Ok(worker) = self.lock().worker(*id)
        {
            (worker.agent, worker.command) = (next.agent, next.command);
        }
        true
    }

    /// Cuộc chat chính, tạo nếu chưa có hoặc đã bị đóng.
    pub(super) fn home_chat(&self, id: BotId) -> Res<TermId> {
        let bot = self.lock().bot(id)?.clone();
        if let Some(term) = bot.home.filter(|t| self.ground.report(*t).is_some()) {
            return Ok(term);
        }
        let term = self.open_chat(&bot, Role::Home(id), &bot.name, How::default())?;
        self.lock().bot_mut(id)?.home = Some(term);
        Ok(term)
    }

    /// Nhắn vào một cuộc. Cuộc chat không còn nữa thì tới cuộc chat chính của bot đó.
    pub(super) fn deliver(
        &self,
        bot: Option<BotId>,
        term: Option<TermId>,
        text: &str,
        owed: Option<Owed>,
    ) -> Res<TermId> {
        let alive = term.filter(|t| self.ground.report(*t).is_some());
        let to = match (alive, bot) {
            (Some(term), _) => term,
            (None, Some(bot)) => self.home_chat(bot)?,
            (None, None) => return Err(t!("The chat that asked for this is closed").into()),
        };
        if let Some(owed) = owed {
            self.lock().owed.push((to, owed.clone()));
            if let Err(e) = self.ground.send(to, text.to_owned()) {
                self.lock().owed.retain(|(t, o)| !(*t == to && *o == owed));
                return Err(e);
            }
            return Ok(to);
        }
        self.ground.send(to, text.to_owned())?;
        Ok(to)
    }

    // ── Vòng chạy ──

    fn heed(self: &Arc<Self>, call: Call) {
        match call {
            Call::Settled(term) => self.settled_now(term),
            Call::Hook { key, body } => self.hook_called(&key, &body),
            Call::Hub { rule, text, who, key } => self.hub_happened(&rule, &text, &who, &key),
            Call::HubTrouble(why) => {
                lock(&self.hub).trouble = why;
                self.ground.changed();
            }
            Call::Telegram(bot, update) => self.telegram_said(bot, update),
            Call::TelegramTrouble(bot, why) => {
                if let Ok(Some(t)) = self.lock().bot_mut(bot).map(|b| b.telegram.as_mut()) {
                    t.error = why;
                }
            }
            Call::Shell { routine, run, ok, text } => {
                let state = if ok { RunState::Done } else { RunState::Failed };
                self.end_run(routine, run, state, &text, 0.);
            }
            Call::Checked { routine, why, go } => match go {
                Ok(()) => self.launch(routine, &why, ""),
                Err(note) => self.skip_run(routine, &why, &note),
            },
            Call::Nudge | Call::Stop => {}
        }
    }

    fn tick(self: &Arc<Self>, now: u64) {
        if self.lock().off {
            lock(&self.wires).stop_all();
            return;
        }
        self.start_due(now);
        self.start_waiting_workers();
        self.keep_couriers();
        self.watch_items(now);
        self.watch_limits(now);
        self.background(now);
        self.watch_hub(now);
        self.keep_wires();
    }

    /// Daemon vừa bật lại: chuyện gì đang dở lúc tắt thì nói cho rõ là đã đứt.
    fn recover(self: &Arc<Self>) {
        let now = crate::status::now();
        let open: Vec<Worker> = self.lock().workers.iter().filter(|w| w.state.is_open()).cloned().collect();
        for worker in open {
            if worker.state == WorkerState::Queued || !worker.machine.is_empty() {
                continue;
            }
            let working = worker.term.and_then(|t| self.ground.report(t)).is_some_and(|(i, ..)| !i.rests());
            if !working && worker.state == WorkerState::Working {
                self.end_worker(
                    worker.id,
                    WorkerState::Stopped,
                    t!("X Agents was turned off while it was working."),
                );
            }
        }
        let hooked = |r: &Routine| r.on && r.triggers.contains(&Trigger::Hook);
        if self.lock().state.routines.iter().any(hooked)
            && let Err(e) = self.hooks.ensure()
        {
            eprintln!("Could not listen for calls: {e}");
        }
        let mut book = self.lock();
        let mut cut = false;
        for routine in &book.state.routines {
            cut |= routine.runs.iter().any(|r| r.state == RunState::Running);
        }
        if cut {
            for run in
                book.routines.iter_mut().flat_map(|r| &mut r.runs).filter(|r| r.state == RunState::Running)
            {
                (run.state, run.ended) = (RunState::Stopped, Some(now));
                run.note = t!("X Agents was turned off while it was running").into();
            }
        }
    }

    /// Một cuộc chat có vai vừa ngừng.
    fn settled_now(self: &Arc<Self>, term: TermId) {
        let Some((info, answer, trouble)) = self.ground.report(term) else { return };
        // Vừa nhận thêm câu mới thì chờ lượt sau.
        if !info.rests() {
            if info.phase == Phase::Waiting {
                // Chạy ngầm thì không có ai trả lời lời xin phép.
                if info.role.as_ref().is_some_and(Role::is_hidden) {
                    self.ground.stop(term);
                }
                // Người đang đợi ở điện thoại không thấy hộp xin phép trên máy.
                let far = |o: &Owed| matches!(o, Owed::Telegram { .. });
                let waits = self.lock().state_owed(term).into_iter().find(far);
                if let (Some(Owed::Telegram { chat, .. }), Some(bot)) =
                    (waits, info.role.and_then(|r| r.bot()))
                {
                    let text =
                        t!("I need your permission to go on. Open X Agents on the computer to answer.");
                    let _ = lock(&self.wires).say(bot, chat, 0, text);
                }
                self.ground.changed();
            }
            return;
        }
        // Ai đang đợi câu trả lời thì vẫn đợi: cuộc này sẽ nói tiếp bằng cái dự phòng.
        if info.failed && info.until > crate::status::now() && self.move_on(term, &info) {
            self.ground.changed();
            return;
        }
        let ended =
            Ended { term, failed: info.failed, stopped: info.stopped, answer, trouble, cost: info.cost };
        let owed: Vec<Owed> = {
            let mut book = self.lock();
            let (now, rest) = std::mem::take(&mut book.owed).into_iter().partition(|(t, _)| *t == term);
            book.owed = rest;
            let now: Vec<(TermId, Owed)> = now;
            now.into_iter().map(|(_, o)| o).collect()
        };
        for owed in owed {
            self.pay(&owed, &ended);
        }
        match info.role {
            Some(Role::Worker(id)) => self.worker_settled(id, &ended),
            Some(Role::Look(bot)) => self.looked(bot, &ended),
            Some(Role::Tidy(bot)) => self.tidied(bot, &ended),
            _ => {}
        }
        self.ground.changed();
    }

    fn pay(self: &Arc<Self>, owed: &Owed, ended: &Ended) {
        let quiet = words::is_quiet(&ended.answer);
        match owed {
            Owed::Run { routine, run } => {
                let state = match (ended.failed, ended.stopped) {
                    (true, _) => RunState::Failed,
                    (_, true) => RunState::Stopped,
                    _ => RunState::Done,
                };
                let note = if ended.failed { &ended.trouble } else { &ended.answer };
                self.end_run(
                    *routine,
                    *run,
                    state,
                    if quiet && !ended.failed { "" } else { note },
                    ended.cost,
                );
            }
            Owed::Mail { to, item } => {
                let from = self.name_of(ended.term);
                if ended.failed {
                    let text =
                        words::letter(&format!("{from} could not finish your request"), &ended.trouble, "");
                    let _ = self.ground.send(*to, text);
                } else if !quiet {
                    let about = item.map(|n| format!(" about item {n}")).unwrap_or_default();
                    let text = words::letter(&format!("answer from {from}{about}"), &ended.answer, "");
                    let _ = self.ground.send(*to, text);
                }
            }
            Owed::Post { room, n } => self.seat_answered(*room, *n, ended),
            Owed::Telegram { chat, message } => self.telegram_answer(*chat, *message, ended),
        }
    }

    /// Tên để ký dưới một tin.
    pub(super) fn name_of(&self, term: TermId) -> String {
        let role = self.ground.report(term).and_then(|(i, ..)| i.role);
        let book = self.lock();
        match role {
            Some(Role::Worker(id)) => format!("worker {id}"),
            Some(role) => role
                .bot()
                .and_then(|b| book.bot(b).ok())
                .map_or_else(|| "a bot".into(), |b| format!("the bot {}", b.name)),
            None => "an agent".into(),
        }
    }

    /// Hết hạn mức thì đợi tới lúc nạp lại rồi gửi lại đúng câu đang dở, thay vì để bot nằm im.
    fn watch_limits(&self, now: u64) {
        for (term, role) in self.ground.cast() {
            if role.is_hidden() {
                continue;
            }
            let Some((info, ..)) = self.ground.report(term) else { continue };
            // Chỉ thử lại trong nửa giờ đầu sau khi nạp lại, để không tự dậy vì một lỗi đã cũ.
            if info.rests()
                && info.failed
                && info.until > 0
                && (info.until + 60..info.until + 1800).contains(&now)
            {
                let _ = self.ground.send(
                    term,
                    words::letter(
                        "the usage limit has reset",
                        "",
                        "Continue what you were doing when it stopped.",
                    ),
                );
            }
        }
    }
}

/// Khác với cài đặt của bot ở chỗ nào.
#[derive(Default)]
pub(super) struct How {
    pub agent: Option<Kind>,
    pub command: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<Mode>,
}

/// Một cuộc chat đã ngừng ra sao.
pub(super) struct Ended {
    pub term: TermId,
    pub failed: bool,
    pub stopped: bool,
    pub answer: String,
    pub trouble: String,
    pub cost: f64,
}

pub(super) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

const OWN_BRANCH: [&str; 6] = [
    "Bash(git status:*)",
    "Bash(git diff:*)",
    "Bash(git log:*)",
    "Bash(git show:*)",
    "Bash(git add:*)",
    "Bash(git commit:*)",
];

/// Lệnh chỉ đọc mà lần nhìn quanh được chạy.
const READS: &[&str] = &[
    "Read",
    "Grep",
    "Glob",
    "Bash(git log:*)",
    "Bash(git show:*)",
    "Bash(git diff:*)",
    "Bash(git status:*)",
    "Bash(gh pr view:*)",
    "Bash(gh pr list:*)",
    "Bash(gh pr checks:*)",
    "Bash(gh pr diff:*)",
    "Bash(gh issue view:*)",
    "Bash(gh issue list:*)",
    "Bash(gh run view:*)",
    "Bash(gh run list:*)",
    "Bash(x-agents bot item list:*)",
    "Bash(x-agents bot item show:*)",
    "Bash(x-agents ls:*)",
];

impl Keeper for Bots {
    fn brief(&self, _: TermId, info: &Info, cwd: &Path) -> Brief {
        let Some(role) = &info.role else {
            return Brief { text: words::delegating().into(), ..Brief::default() };
        };
        let own = |tools: &[&str]| {
            let mut flags = vec!["--allowedTools".to_owned()];
            flags.push(tools.join(","));
            flags
        };
        if let Role::Worker(id) = role {
            let mut book = self.lock();
            let deep = book.state.depth;
            let text = book.state.worker(*id).map(|w| words::worker(w, w.depth < deep)).unwrap_or_default();
            let mut tools = vec!["Bash(x-agents worker:*)"];
            // Đã cho tự sửa file trong worktree riêng của nó thì ghi lại vào nhánh đó cũng khỏi hỏi. Đẩy đi vẫn hỏi.
            if info.mode == Mode::Edits && book.state.worker(*id).is_ok_and(|w| w.tree.is_some()) {
                tools.extend(OWN_BRANCH);
            }
            return Brief { text, flags: own(&tools), ..Brief::default() };
        }
        let flags = match role {
            // Không hỏi ai được nên cái gì chưa cho phép là từ chối luôn.
            Role::Look(_) => {
                let mut flags = own(READS);
                flags.extend(["--disallowedTools".into(), "Write,Edit,NotebookEdit,WebFetch,Task".into()]);
                flags.extend(["--permission-mode".into(), "dontAsk".into()]);
                flags
            }
            Role::Tidy(_) => {
                return Brief {
                    flags: ["--tools", "", "--permission-mode", "dontAsk"].map(str::to_owned).into(),
                    ..Brief::default()
                };
            }
            // Lệnh của x-agents chỉ ghi vào sổ của chính app: khỏi phải bấm cho phép từng lần.
            _ => own(&[
                "Bash(x-agents bot:*)",
                "Bash(x-agents worker:*)",
                "Bash(x-agents auto:*)",
                "Bash(x-agents ls:*)",
            ]),
        };
        let book = self.lock();
        let Some(bot) = role.bot().and_then(|b| book.state.bot(b).ok()) else { return Brief::default() };
        let room = match role {
            Role::Seat { room, .. } => book.state.rooms.iter().find(|r| r.id == *room),
            _ => None,
        };
        let members: Vec<&Bot> = room
            .into_iter()
            .flat_map(|r| &r.members)
            .filter_map(|m| book.state.bots.iter().find(|b| b.id == m.bot))
            .collect();
        let notes = store::notes(cwd);
        // Lần nhìn quanh chỉ được đọc, mà công cụ ngoài thì không biết cái nào chỉ đọc.
        let tools = if role.is_hidden() { Vec::new() } else { bot.tools.clone() };
        let mut text = words::preamble(bot, cwd, &notes, room.map(|r| (r, &members[..])));
        text += &words::machines(&book.state.hands);
        Brief { text, flags, tools }
    }

    fn settled(&self, term: TermId) {
        let _ = self.calls.send(Call::Settled(term));
    }
}
