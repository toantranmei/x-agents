//! Làm từng lệnh của app và của `x-agents bot|worker|auto`.

use super::engine::{Bots, How, Owed, Res};
use super::work::CHECK_BACK;
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use x_agents_lang::t;

/// Những việc chỉ chủ mới được quyết. Đây là để agent không làm nhầm, không phải bức tường: agent chạy trên máy của chủ
/// với quyền của chủ.
fn is_owners(act: &Act) -> bool {
    matches!(
        act,
        Act::Set { .. }
            | Act::Remove { .. }
            | Act::Off(_)
            | Act::Limits { .. }
            | Act::Lend { .. }
            | Act::TakeWork { .. }
            | Act::Errand { .. }
            | Act::ItemAnswer { .. }
            | Act::HintSettle { .. }
            | Act::OfferSettle { .. }
            | Act::Telegram { .. }
            | Act::PersonSet { .. }
            | Act::RoomRemove { .. }
            | Act::RoomClear { .. }
            | Act::Import { .. }
            | Act::TidyUndo { .. }
            | Act::Olds
            | Act::Bring { .. }
    )
}

const LARGEST_PICTURE: usize = 128 * 1024;

/// Bot gói thành một file để đưa cho người khác. Không có trí nhớ, mã bí mật hay lịch sử.
#[derive(Serialize, Deserialize)]
struct Parcel {
    x_agents_bot: u32,
    bot: Bot,
    routines: Vec<Routine>,
    files: BTreeMap<String, String>,
}

impl Bots {
    #[allow(clippy::too_many_lines)]
    pub fn act(self: &Arc<Self>, act: Act, from: &Caller) -> Result<Said, String> {
        if is_owners(&act) && matches!(from, Caller::Chat(..)) {
            return Err(t!("Only the owner can do this, in the app.").into());
        }
        let looks = matches!(act, Act::Look);
        let done = self.obey(act, from);
        self.settle();
        if !looks {
            let _ = self.calls.send(super::engine::Call::Nudge);
        }
        done
    }

    #[allow(clippy::too_many_lines)]
    fn obey(self: &Arc<Self>, act: Act, from: &Caller) -> Res<Said> {
        Ok(match act {
            Act::Look => Said::View(Box::new(self.view())),
            Act::New { bot } => match from.bot() {
                // Bot không tự sinh ra bot: chủ phải bấm.
                Some(_) => self.offer(from, &bot.name, &bot.purpose, Some(bot.agent))?,
                None => Said::Number(self.create(*bot, None)?),
            },
            Act::Set { bot } => self.set(*bot)?,
            Act::Remove { bot, files } => self.remove(bot, files)?,
            Act::Copy { bot } => {
                let old = self.lock().state.bot(bot)?.clone();
                let parcel = self.pack(&old);
                let name = t!("{} copy", old.name);
                Said::Number(self.unpack(parcel, Some(name))?)
            }
            Act::Export { bot } => {
                let bot = self.lock().state.bot(bot)?.clone();
                Said::Text(serde_json::to_string_pretty(&self.pack(&bot)).map_err(|e| e.to_string())?)
            }
            Act::Import { text } => {
                let parcel = serde_json::from_str(&text)
                    .map_err(|_| t!("This is not a bot file from X Agents").to_owned())?;
                Said::Number(self.unpack(parcel, None)?)
            }
            Act::Olds => Said::Olds(bring::find(&crate::os::home().unwrap_or_default())),
            Act::Bring { folder, dry } => {
                let load = bring::load(&folder)?;
                if dry {
                    return Ok(Said::Plan(load.plan));
                }
                let id = self.create(Bot { name: load.plan.name, ..Bot::default() }, Some(&load.files))?;
                let mut book = self.lock();
                for mut routine in load.routines {
                    routine.id = book.number();
                    routine.bot = Some(id);
                    routine.hook = outside::new_key();
                    routine.created = crate::status::now();
                    book.routines.push(routine);
                }
                Said::Number(id)
            }
            Act::Tell { bot, text, fresh } => {
                if matches!(from, Caller::Chat(..)) {
                    return self.mail(from, bot, &text, None, fresh);
                }
                let bot = self.awake(bot)?;
                if text.trim().is_empty() {
                    return Err(t!("There is nothing to send yet").into());
                }
                let term = if fresh {
                    let title = crate::chat::first_line(&text);
                    self.open_chat(&bot, Role::Side(bot.id), &title, How::default())?
                } else {
                    self.home_chat(bot.id)?
                };
                self.ground.send(term, text)?;
                Said::Term(term)
            }
            Act::Home { bot } => Said::Term(self.home_chat(bot)?),
            Act::NewHome { bot } => {
                self.lock().bot_mut(bot)?.home = None;
                Said::Term(self.home_chat(bot)?)
            }
            Act::Prune { bot, dry } => {
                let gone = self.finished_runs(bot);
                if !dry {
                    gone.iter().for_each(|t| self.ground.close(*t));
                }
                Said::Number(gone.len() as u32)
            }
            Act::Seen { bot } => {
                let mut book = self.lock();
                let last = book.state.event;
                if book.state.bot(bot)?.seen != last {
                    book.bot_mut(bot)?.seen = last;
                }
                Said::Done
            }
            Act::Off(off) => {
                self.lock().off = off;
                Said::Done
            }
            Act::Limits { at_once, depth } => {
                let mut book = self.lock();
                (book.at_once, book.depth) = (at_once.clamp(1, 32), depth.clamp(1, 3));
                Said::Done
            }

            Act::ItemAdd { item } => Said::Number(self.item_add(*item, from)?),
            Act::ItemSet(change) => self.item_set(*change, from)?,
            Act::ItemAnswer { n, answers, text } => self.item_answer(n, answers, &text)?,
            Act::ItemSay { n, text, files } => {
                if text.trim().is_empty() && files.is_empty() {
                    return Err(t!("There is nothing to send yet").into());
                }
                let item = {
                    let mut book = self.lock();
                    book.item(n)?;
                    book.happened(n, from.who(), What::Said { text: text.clone(), files: files.clone() })?;
                    book.item(n)?.clone()
                };
                if from.bot() != Some(item.bot) {
                    let files: Vec<_> = files.iter().map(|f| format!("\n- {}", f.display())).collect();
                    self.tell_about(&item, from, "wrote on", &format!("{text}{}", files.concat()))?;
                }
                Said::Done
            }
            Act::ItemLink { n, links } => {
                let mut book = self.lock();
                for link in links {
                    book.link(n, link, from.bot())?;
                }
                Said::Done
            }
            Act::ItemGive { n, to, note } => self.item_give(n, to, &note, from)?,
            Act::ItemSnooze { n, until } => {
                self.lock().item(n)?.snooze = until;
                Said::Done
            }

            Act::RoutineSave { routine } => Said::Number(self.routine_save(*routine, from)?),
            Act::RoutineOn { id, on } => {
                let mut routine = self.lock().routine(id)?.clone();
                routine.on = on;
                self.routine_save(routine, from)?;
                Said::Done
            }
            Act::RoutineRun { id } => {
                self.lock().routine(id)?;
                self.begin(id, t!("run by hand"), "", false);
                Said::Done
            }
            Act::RoutineStop { id, run } => {
                let term = {
                    let mut book = self.lock();
                    let run =
                        book.routine(id)?.runs.iter().find(|r| r.id == run).ok_or(t!("This run is gone"))?;
                    run.term
                };
                if let Some(term) = term {
                    self.ground.stop(term);
                }
                self.end_run(id, run, RunState::Stopped, t!("Stopped by hand"), 0.);
                Said::Done
            }
            Act::RoutineRemove { id } => {
                let mut book = self.lock();
                book.routine(id)?;
                book.routines.retain(|r| r.id != id);
                for item in &mut book.items {
                    item.links.retain(|l| *l != Link::Routine(id));
                }
                Said::Done
            }
            Act::RoutineKey { id } => {
                self.lock().routine(id)?.hook = outside::new_key();
                Said::Done
            }

            Act::WorkerStart { worker, tree, same } => {
                Said::Number(self.worker_start(*worker, tree, same, from)?)
            }
            Act::WorkerSend { id, text, now } => {
                self.send_worker(id, &text, now)?;
                Said::Done
            }
            Act::WorkerStop { id } => {
                let (term, machine) = {
                    let mut book = self.lock();
                    let own = book.worker(id)?;
                    let (term, machine, key) = (own.term, own.machine.clone(), own.key.clone());
                    if !machine.is_empty() && own.state.is_open() && own.state != WorkerState::Queued {
                        book.recalls.push((machine.clone(), key));
                    }
                    (term, machine)
                };
                // Ghi sổ trước: lúc cuộc chat dừng thì việc này đã đóng, không báo hai lần.
                self.end_worker(id, WorkerState::Stopped, t!("Stopped by hand"));
                if let Some(term) = term {
                    self.ground.stop(term);
                }
                if !machine.is_empty() {
                    self.hurry(&machine);
                }
                Said::Done
            }
            Act::WorkerKeep { id } => {
                let mut book = self.lock();
                let worker = book.worker(id)?;
                worker.keep = !worker.keep;
                Said::Done
            }
            Act::WorkerAsk { text } => {
                let Caller::Chat(_, Some(Role::Worker(id))) = from else {
                    return Err(t!("Only a worker can ask this way").into());
                };
                self.ask_giver(*id, &text)?;
                Said::Done
            }
            Act::WorkerForget { id } => {
                let gone: Vec<Worker> = {
                    let mut book = self.lock();
                    let goes = |w: &Worker| !w.state.is_open() && (w.id == id || (id == 0 && !w.keep));
                    let gone = book.state.workers.iter().filter(|w| goes(w)).cloned().collect();
                    book.workers.retain(|w| !goes(w));
                    gone
                };
                gone.iter().filter_map(|w| w.term).for_each(|t| self.ground.close(t));
                Said::Number(gone.len() as u32)
            }

            Act::Lend { hand, on } => {
                if hand.name.trim().is_empty() || hand.host.is_empty() {
                    return Err(t!("Give it a name").into());
                }
                let mut book = self.lock();
                book.hands.retain(|h| h.host != hand.host);
                // Hai máy trùng tên thì lệnh giao việc phải phân biệt được.
                let taken = |n: &str| book.state.hands.iter().any(|h| h.name == n);
                let name = std::iter::once(hand.name.clone())
                    .chain((2..).map(|n| format!("{} {n}", hand.name)))
                    .find(|n| !taken(n));
                let hand = Hand { name: name.unwrap_or_default(), ..hand };
                if on {
                    book.hands.push(hand);
                }
                Said::Done
            }
            Act::TakeWork { on } => {
                self.lock().takes_work = on;
                Said::Done
            }
            Act::Errand { worker, tree } => Said::Number(self.take_errand(*worker, tree)?),
            Act::ErrandSend { key, text, now } => {
                let id = self.errand_of(&key).ok_or(t!("The other machine no longer has this task."))?;
                self.send_worker(id, &text, now)?;
                Said::Done
            }
            Act::Errands { keys } => Said::Errands(self.errands(&keys)),
            Act::Recall { key } => match self.errand_of(&key) {
                Some(id) => return self.obey(Act::WorkerStop { id }, from),
                None => Said::Done,
            },

            Act::Mail { to, text, item, fresh } => self.mail(from, to, &text, item, fresh)?,
            Act::RoomSave { room } => {
                let mut room = *room;
                let mut book = self.lock();
                if room.name.trim().is_empty() {
                    return Err(t!("Give it a name").into());
                }
                room.members.retain(|m| book.state.bots.iter().any(|b| b.id == m.bot));
                if room.id == 0 {
                    room.id = book.number();
                    let id = room.id;
                    room.posts.clear();
                    book.rooms.push(room);
                    return Ok(Said::Number(id));
                }
                let old = book.room(room.id)?;
                for member in &mut room.members {
                    let was = old.members.iter().find(|m| m.bot == member.bot);
                    // Người mới vào thì đọc từ lúc này.
                    *member = was.cloned().unwrap_or(Member {
                        bot: member.bot,
                        term: None,
                        read: old.posts.last().map_or(0, |p| p.n),
                    });
                }
                room.posts = std::mem::take(&mut old.posts);
                room.threads = std::mem::take(&mut old.threads);
                let id = room.id;
                *old = room;
                Said::Number(id)
            }
            Act::RoomRemove { id } => {
                let _ = self.stop_room(id);
                let terms: Vec<_> = {
                    let mut book = self.lock();
                    let terms = book.room(id)?.terms();
                    book.rooms.retain(|r| r.id != id);
                    terms
                };
                terms.into_iter().for_each(|t: TermId| self.ground.close(t));
                Said::Done
            }
            Act::RoomPost { id, text, under } => {
                Said::Number(self.post(id, from.who(), &text, None, (under, 0))?)
            }
            Act::RoomStop { id } => {
                self.stop_room(id)?;
                Said::Done
            }
            Act::RoomClear { id } => {
                let terms: Vec<_> = {
                    let mut book = self.lock();
                    let room = book.room(id)?;
                    room.posts.clear();
                    let terms = room.terms();
                    room.threads.clear();
                    room.members.iter_mut().for_each(|m| m.term = None);
                    terms
                };
                for member in &mut self.lock().room(id)?.members {
                    member.read = 0;
                }
                terms.into_iter().for_each(|t| self.ground.close(t));
                Said::Done
            }

            Act::Hint { bot, title, why, ask, link } => {
                let bot = from.bot().unwrap_or(bot);
                if title.trim().is_empty() || ask.trim().is_empty() {
                    return Err(t!("A suggestion needs a title and the message to send").into());
                }
                let mut book = self.lock();
                book.state.bot(bot)?;
                book.suggest(bot, &title, &why, &ask, &link);
                Said::Done
            }
            Act::HintSettle { id, fate } => {
                let hint = {
                    let mut book = self.lock();
                    let one =
                        book.hints.iter_mut().find(|h| h.id == id).ok_or(t!("This suggestion is gone"))?;
                    one.fate = fate;
                    one.clone()
                };
                if fate != Fate::Started {
                    return Ok(Said::Done);
                }
                let link = if hint.link.is_empty() { String::new() } else { format!("\n{}", hint.link) };
                let term = self.home_chat(hint.bot)?;
                self.ground.send(term, format!("{}{link}", hint.ask))?;
                Said::Term(term)
            }
            Act::LookNow { bot } => {
                self.look_now(bot)?;
                Said::Done
            }
            Act::TidyNow { bot } => {
                self.tidy_now(bot)?;
                Said::Done
            }
            Act::TidyUndo { bot } => {
                self.tidy_undo(bot)?;
                Said::Done
            }
            Act::Forget { bot, words } => Said::Number(self.forget(from.bot().unwrap_or(bot), &words)?),
            Act::Offer { name, purpose, agent } => self.offer(from, &name, &purpose, agent)?,
            Act::OfferSettle { id, accept } => self.offer_settle(id, accept)?,

            Act::Telegram { bot, token } => self.connect_telegram(bot, token.trim())?,
            Act::PersonSet { bot, id, allow } => {
                let mut book = self.lock();
                let bot = book.bot_mut(bot)?;
                if allow {
                    bot.people.iter_mut().filter(|p| p.id == id).for_each(|p| p.asking = false);
                } else {
                    bot.people.retain(|p| p.id != id);
                }
                Said::Done
            }
            Act::PostOwner { text } => {
                let bot = from.bot().ok_or(t!("Only a bot can do this"))?;
                let bot = self.lock().state.bot(bot)?.clone();
                self.tell_owner(&bot, &text)?;
                Said::Done
            }
        })
    }

    fn awake(&self, id: BotId) -> Res<Bot> {
        let book = self.lock();
        let bot = book.state.bot(id)?;
        if bot.paused || book.state.off {
            return Err(t!("{} is paused", bot.name));
        }
        Ok(bot.clone())
    }

    // ── Bot ──

    fn create(&self, mut bot: Bot, files: Option<&BTreeMap<String, String>>) -> Res<BotId> {
        bot.name = words::inline(&bot.name);
        if bot.name.is_empty() {
            return Err(t!("Give it a name").into());
        }
        let root = store::root(&self.paths);
        std::fs::create_dir_all(&root).map_err(|e| t!("Could not create {}: {e}", root.display()))?;
        let template = templates::find(&bot.template);
        if let Some(from) = template.as_ref().filter(|_| bot.purpose.trim().is_empty()) {
            bot.purpose = from.about.into();
        }
        if bot.face == Face::default() {
            let n = self.lock().state.bots.len() as u8;
            let look = template.as_ref().map_or((n % 8, n % 8), |t| (t.shape, t.color));
            bot.face = Face { shape: look.0, color: look.1 };
        }
        let repo = bot.project.as_ref().and_then(|p| repo_of(p)).unwrap_or_default();
        let id = {
            let mut book = self.lock();
            let taken = |n: &str| book.state.bots.iter().any(|b| b.name.to_lowercase() == n.to_lowercase());
            // `@Tên` và `x-agents bot ask Tên` phải trỏ đúng một bot.
            if taken(&bot.name) {
                let name = bot.name.clone();
                bot.name = (2..).map(|n| format!("{name} {n}")).find(|n| !taken(n)).unwrap_or(name);
            }
            bot.folder = store::folder_for(&root, &bot.name);
            bot.id = book.number();
            bot.created = crate::status::now();
            bot.order = book.state.bots.iter().map(|b| b.order + 1).max().unwrap_or(0);
            (bot.home, bot.telegram, bot.seen) = (None, None, book.state.event);
            (bot.look.last, bot.upkeep.last) = (bot.created, bot.created);
            bot.people.clear();
            bot.id
        };
        let home = root.join(&bot.folder);
        if let Some(files) = files {
            for (name, text) in files {
                let to = home.join(name);
                std::fs::create_dir_all(to.parent().unwrap_or(&home)).map_err(|e| e.to_string())?;
                std::fs::write(&to, text).map_err(|e| t!("Could not create {}: {e}", to.display()))?;
            }
        }
        let skills: Vec<_> = template.iter().filter_map(|t| t.skill).collect();
        store::build_home(&home, template.as_ref().map_or("", |t| t.purpose), &skills)?;
        let mut book = self.lock();
        book.bots.push(bot);
        for mut routine in template.iter().flat_map(|t| t.routines(id, &repo)) {
            routine.id = book.number();
            routine.hook = outside::new_key();
            routine.created = crate::status::now();
            book.routines.push(routine);
        }
        Ok(id)
    }

    fn set(&self, new: Bot) -> Res<Said> {
        let (bot, tune) = {
            let mut book = self.lock();
            let name = words::inline(&new.name);
            if name.is_empty() {
                return Err(t!("Give it a name").into());
            }
            let same = |b: &Bot| b.id != new.id && b.name.to_lowercase() == name.to_lowercase();
            if book.state.bots.iter().any(same) {
                return Err(t!("There is already a bot named {name}"));
            }
            if new.look.on && when::Cron::read(&new.look.cron).is_none() {
                return Err(t!("\"{}\" is not a schedule", new.look.cron));
            }
            if let Some(bad) = new.tools.iter().find(|g| !g.is_sound()) {
                return Err(t!(
                    "The tool \"{}\" needs a short lowercase name and an address or a command",
                    bad.name
                ));
            }
            let bot = book.bot_mut(new.id)?;
            // Agent khác thì không đọc được cuộc chat cũ: lần sau mở cuộc mới, cuộc cũ vẫn còn trong danh sách.
            if bot.agent != new.agent || bot.command != new.command {
                bot.home = None;
            }
            let tune = (&bot.model, &bot.effort, bot.mode) != (&new.model, &new.effort, new.mode);
            (bot.look.on, bot.look.cron, bot.look.focus) = (new.look.on, new.look.cron, new.look.focus);
            (bot.upkeep.on, bot.upkeep.weekly) = (new.upkeep.on, new.upkeep.weekly);
            bot.upkeep.hour = new.upkeep.hour.min(11);
            (bot.name, bot.purpose, bot.agent, bot.command) = (name, new.purpose, new.agent, new.command);
            (bot.model, bot.effort, bot.mode, bot.face) = (new.model, new.effort, new.mode, new.face);
            (bot.shelf, bot.order, bot.paused, bot.project) = (new.shelf, new.order, new.paused, new.project);
            (bot.put_away, bot.one_chat, bot.tools) = (new.put_away, new.one_chat, new.tools);
            bot.spares = new.spares;
            if new.picture.len() > LARGEST_PICTURE {
                return Err(t!("This picture is too large").into());
            }
            bot.picture = new.picture;
            (bot.clone(), tune)
        };
        if tune {
            for (term, role) in self.ground.cast() {
                if role.bot() == Some(bot.id) && !role.is_hidden() {
                    self.ground.tune(term, &bot);
                }
            }
        }
        Ok(Said::Done)
    }

    fn remove(self: &Arc<Self>, id: BotId, files: bool) -> Res<Said> {
        let bot = self.lock().state.bot(id)?.clone();
        self.cut_wire(id);
        store::keep_secret(&self.paths, id, "").map_err(|e| e.to_string())?;
        let mut terms: Vec<TermId> =
            self.ground.cast().into_iter().filter(|(_, r)| r.bot() == Some(id)).map(|(t, _)| t).collect();
        {
            let mut book = self.lock();
            let own = book.state.workers.iter().filter(|w| w.bot == Some(id));
            terms.extend(own.filter_map(|w| w.term));
            book.workers.retain(|w| w.bot != Some(id));
            book.items.retain(|i| i.bot != id);
            book.routines.retain(|r| r.bot != Some(id));
            book.hints.retain(|h| h.bot != id);
            book.offers.retain(|o| o.by != id);
            for room in &mut book.rooms {
                room.members.retain(|m| m.bot != id);
                room.posts.iter_mut().for_each(|p| p.waits.retain(|b| *b != id));
            }
            book.bots.retain(|b| b.id != id);
        }
        terms.into_iter().for_each(|t| self.ground.close(t));
        // Tên thư mục do máy đặt, nhưng xoá thì vẫn phải chắc là nó nằm ngay dưới gốc.
        let plain = !bot.folder.is_empty() && !bot.folder.contains(['/', '\\', '.']);
        if files && plain {
            let home = self.home(&bot);
            std::fs::remove_dir_all(&home).map_err(|e| t!("Could not delete {}: {e}", home.display()))?;
        }
        Ok(Said::Done)
    }

    fn pack(&self, bot: &Bot) -> Parcel {
        let home = self.home(bot);
        let mut files = BTreeMap::new();
        let mut take = |name: String| {
            if let Ok(text) = std::fs::read_to_string(home.join(&name)) {
                files.insert(name, text);
            }
        };
        take("SOUL.md".into());
        for skill in std::fs::read_dir(home.join("skills")).into_iter().flatten().flatten() {
            take(format!("skills/{}/SKILL.md", skill.file_name().to_string_lossy()));
        }
        let mut routines: Vec<Routine> =
            self.lock().state.routines.iter().filter(|r| r.bot == Some(bot.id) && !r.once).cloned().collect();
        for routine in &mut routines {
            routine.runs.clear();
            (routine.on, routine.item, routine.next) = (false, None, None);
            routine.hook.clear();
            if matches!(routine.place, Place::Chat(_) | Place::Room(_)) {
                routine.place = Place::Home;
            }
        }
        let bot = Bot {
            home: None,
            telegram: None,
            people: Vec::new(),
            project: None,
            command: String::new(),
            template: String::new(),
            // Địa chỉ hay lệnh có thể mang khoá trong đó.
            tools: Vec::new(),
            spares: Vec::new(),
            ..bot.clone()
        };
        Parcel { x_agents_bot: 1, bot, routines, files }
    }

    fn unpack(&self, parcel: Parcel, name: Option<String>) -> Res<BotId> {
        let fits = |name: &str| {
            name == "SOUL.md"
                || name
                    .strip_prefix("skills/")
                    .and_then(|n| n.strip_suffix("/SKILL.md"))
                    .is_some_and(|n| !n.is_empty() && n != ".." && !n.contains(['/', '\\', ':']))
        };
        let files: BTreeMap<_, _> = parcel.files.into_iter().filter(|(n, _)| fits(n)).collect();
        let mine = name.is_some();
        let mut bot =
            Bot { name: name.unwrap_or(parcel.bot.name.clone()), template: String::new(), ..parcel.bot };
        if !mine {
            // File của người khác không được tự cho mình quyền gì, cũng không tự chạy gì.
            bot.mode = Mode::Own;
            (bot.look.on, bot.upkeep.on) = (false, false);
        }
        let id = self.create(bot, Some(&files))?;
        let mut book = self.lock();
        for routine in parcel.routines {
            let number = book.number();
            book.routines.push(Routine {
                id: number,
                bot: Some(id),
                on: false,
                runs: Vec::new(),
                mode: routine.mode.filter(|_| mine),
                command: String::new(),
                hook: outside::new_key(),
                ..routine
            });
        }
        Ok(id)
    }

    fn offer(&self, from: &Caller, name: &str, purpose: &str, agent: Option<Kind>) -> Res<Said> {
        let by = from.bot().ok_or(t!("Only a bot can do this"))?;
        let mut book = self.lock();
        let id = book.number();
        let (name, purpose) = (words::inline(name), purpose.trim().to_owned());
        if name.is_empty() || purpose.is_empty() {
            return Err(t!("Say its name and what it is for").into());
        }
        book.offers.push(Offer { id, by, name, purpose, agent, at: crate::status::now(), settled: false });
        Ok(Said::Text(t!("Offered. Your owner decides in the app.").into()))
    }

    fn offer_settle(&self, id: u32, accept: bool) -> Res<Said> {
        let offer = {
            let mut book = self.lock();
            let one =
                book.offers.iter_mut().find(|o| o.id == id && !o.settled).ok_or(t!("This offer is gone"))?;
            one.settled = true;
            one.clone()
        };
        let head =
            format!("your owner {} the bot \"{}\"", if accept { "created" } else { "declined" }, offer.name);
        let made = if accept {
            let by = self.lock().state.bot(offer.by).ok().cloned().unwrap_or_default();
            let bot = Bot {
                name: offer.name,
                purpose: offer.purpose,
                agent: offer.agent.unwrap_or(by.agent),
                command: if offer.agent.is_none_or(|a| a == by.agent) { by.command } else { String::new() },
                shelf: by.shelf,
                face: Face { shape: (id % 8) as u8, color: (id % 7) as u8 },
                ..Bot::default()
            };
            Said::Number(self.create(bot, None)?)
        } else {
            Said::Done
        };
        let _ = self.deliver(Some(offer.by), None, &words::letter(&head, "", ""), None);
        Ok(made)
    }

    fn connect_telegram(self: &Arc<Self>, id: BotId, token: &str) -> Res<Said> {
        self.lock().state.bot(id)?;
        self.cut_wire(id);
        if token.is_empty() {
            store::keep_secret(&self.paths, id, "").map_err(|e| e.to_string())?;
            self.lock().bot_mut(id)?.telegram = None;
            return Ok(Said::Done);
        }
        if !telegram::is_token(token) {
            return Err(t!("Telegram does not accept this token. Copy it again from @BotFather.").into());
        }
        let username = telegram::who_is(token)?;
        let key = outside::new_key();
        let code =
            format!("xa-{}", key.chars().filter(char::is_ascii_alphanumeric).take(12).collect::<String>());
        store::keep_secret(&self.paths, id, token).map_err(|e| e.to_string())?;
        let mut book = self.lock();
        let bot = book.bot_mut(id)?;
        // Cùng một bot Telegram thì giữ chủ cũ, chỉ thay mã.
        let owner = bot.telegram.take().filter(|t| t.username == username).and_then(|t| t.owner);
        let code = if owner.is_some() { String::new() } else { code };
        bot.telegram = Some(Telegram { username, owner, code, error: String::new() });
        Ok(Said::Done)
    }

    // ── Việc ──

    fn item_add(&self, item: Item, from: &Caller) -> Res<u32> {
        let title = words::inline(&item.title);
        if title.is_empty() {
            return Err(t!("Give it a name").into());
        }
        let bot = from.bot().unwrap_or(item.bot);
        let (n, item) = {
            let mut book = self.lock();
            book.state.bot(bot)?;
            let n = book.number();
            let status = if item.status == Status::NeedsYou { Status::Planned } else { item.status };
            let links = item.links.clone();
            book.items.push(Item {
                n,
                bot,
                title,
                chat: from.bot().and(from.term()),
                about: item.about,
                done_means: item.done_means,
                status,
                note: item.note,
                check_back: if status == Status::Waiting { crate::status::now() + CHECK_BACK } else { 0 },
                ..Item::default()
            });
            book.happened(n, from.who(), What::Added)?;
            for link in links {
                book.link(n, link, from.bot())?;
            }
            let extra: Vec<u32> = {
                let mut closed: Vec<_> = book.state.items.iter().filter(|i| !i.status.is_open()).collect();
                closed.sort_by_key(|i| std::cmp::Reverse(i.events.last().map_or(0, |e| e.id)));
                closed.into_iter().skip(1000).map(|i| i.n).collect()
            };
            book.items.retain(|i| !extra.contains(&i.n));
            let item = book.item(n)?.clone();
            (n, item)
        };
        if from.bot().is_none() {
            let about = [item.about.as_str(), item.done_means.as_str()].join("\n");
            self.tell_about(&item, from, "gave you", &about)?;
        }
        Ok(n)
    }

    /// Báo cho bot giữ việc biết có người vừa làm gì với nó. Lời chủ thì đi nguyên vẹn, lời người khác thì có rào.
    fn tell_about(&self, item: &Item, from: &Caller, did: &str, text: &str) -> Res<()> {
        let who = match from {
            Caller::Chat(term, _) => self.name_of(*term),
            _ => "your owner".into(),
        };
        let head = format!("{who} {did} item {} \"{}\"", item.n, item.title);
        let text = if from.who() == Who::Owner {
            format!("[X Agents: {}]\n{}", words::inline(&head), text.trim())
        } else {
            words::letter(&head, text, "")
        };
        self.deliver(Some(item.bot), item.chat, text.trim_end(), None).map(drop)
    }

    fn item_set(&self, change: ItemChange, from: &Caller) -> Res<Said> {
        let n = change.n;
        let (item, asked) = {
            let mut book = self.lock();
            let busy: Vec<u32> = book
                .state
                .workers
                .iter()
                .filter(|w| w.item == Some(n) && w.state.is_open())
                .map(|w| w.id)
                .collect();
            let old = book.item(n)?.clone();
            if change.version.is_some_and(|v| v != old.version) {
                return Err(t!("Item {n} changed meanwhile. Read it again first."));
            }
            let is_bot = matches!(from, Caller::Chat(..));
            if is_bot && old.mine && !change.force {
                return Err(t!("Your owner took item {n}. You can only comment on it."));
            }
            if is_bot && from.bot() != Some(old.bot) && !change.force {
                return Err(t!("Item {n} belongs to another bot. Comment on it instead."));
            }
            let item = book.item(n)?;
            let mut edited = false;
            for (to, new) in [
                (&mut item.title, change.title.map(|t| words::inline(&t)).filter(|t| !t.is_empty())),
                (&mut item.about, change.about),
                (&mut item.done_means, change.done_means),
            ] {
                if let Some(new) = new {
                    edited |= *to != new;
                    *to = new;
                }
            }
            if edited {
                book.happened(n, from.who(), What::Edited)?;
            }
            if !change.say.trim().is_empty() || !change.files.is_empty() {
                let said = What::Said { text: change.say.trim().into(), files: change.files };
                book.happened(n, from.who(), said)?;
            }
            let mut asked = false;
            if let Some(to) = change.status {
                match to {
                    Status::NeedsYou if change.asks.is_empty() && change.say.trim().is_empty() => {
                        return Err(t!("Say what you need from your owner: --ask or --say").into());
                    }
                    Status::Waiting if change.note.trim().is_empty() => {
                        return Err(t!("Say what it waits for: --note").into());
                    }
                    Status::Done if !busy.is_empty() && !change.force => {
                        return Err(t!("Worker {} is still on item {n}", busy[0]));
                    }
                    _ => {}
                }
                let item = book.item(n)?;
                let moved = item.status != to || !change.note.trim().is_empty();
                item.status = to;
                item.note = change.note.trim().to_owned();
                item.snooze = 0;
                item.check_back = if to == Status::Waiting { crate::status::now() + CHECK_BACK } else { 0 };
                if from.bot() == Some(item.bot) {
                    item.chat = from.term();
                }
                if to == Status::NeedsYou {
                    item.asks = change.asks;
                    let texts: Vec<String> = item.asks.iter().map(|a| a.text.clone()).collect();
                    asked = true;
                    if !texts.is_empty() {
                        book.happened(n, from.who(), What::Asked(texts))?;
                    }
                } else {
                    item.asks.retain(|a| a.answer.is_some());
                }
                if moved {
                    book.happened(n, from.who(), What::Moved { to, why: change.note.trim().into() })?;
                }
                if !to.is_open() {
                    // Việc đã đóng thì những lời hẹn quanh nó cũng thôi.
                    book.routines.retain(|r| !(r.once && r.item == Some(n)));
                }
            } else if !change.asks.is_empty() {
                return Err(t!("A question goes with --status needs-you").into());
            }
            (book.item(n)?.clone(), asked)
        };
        let bot = self.lock().state.bot(item.bot).ok().cloned();
        if let Some(bot) = bot {
            if change.status == Some(Status::Done) {
                memory::journal(&self.home(&bot), &t!("Finished: {}", item.title));
            }
            if asked && bot.telegram.as_ref().is_some_and(|t| t.owner.is_some()) {
                let _ = self.tell_owner(&bot, &question_text(&item, &change.say));
            }
        }
        if matches!(from, Caller::Chat(..)) || change.status.is_none() {
            return Ok(Said::Number(item.version));
        }
        // Chủ kéo việc sang cột khác thì bot phải biết.
        self.tell_about(&item, from, &format!("set to {}:", item.status.name()), &change.note)?;
        Ok(Said::Number(item.version))
    }

    fn item_answer(&self, n: u32, answers: Vec<Option<String>>, text: &str) -> Res<Said> {
        let item = {
            let mut book = self.lock();
            let item = book.item(n)?;
            for (ask, answer) in item.asks.iter_mut().zip(answers) {
                if let Some(answer) = answer.filter(|a| !a.trim().is_empty()) {
                    ask.answer = Some(answer);
                }
            }
            if text.trim().is_empty() && item.asks.iter().all(|a| a.answer.is_none()) {
                return Err(t!("There is nothing to send yet").into());
            }
            item.status = Status::Working;
            item.snooze = 0;
            let mut said: Vec<String> = item
                .asks
                .iter()
                .map(|a| format!("{}\n→ {}", a.text, a.answer.as_deref().unwrap_or(t!("(no answer)"))))
                .collect();
            if !text.trim().is_empty() {
                said.push(text.trim().to_owned());
            }
            item.note = said.join("\n\n");
            let said = item.note.clone();
            book.happened(n, Who::Owner, What::Said { text: said, files: Vec::new() })?;
            let copy = book.item(n)?.clone();
            let item = book.item(n)?;
            item.asks.clear();
            item.note.clear();
            copy
        };
        self.tell_about(&item, &Caller::Owner, "answered", &item.note)?;
        Ok(Said::Done)
    }

    fn item_give(&self, n: u32, to: Option<BotId>, note: &str, from: &Caller) -> Res<Said> {
        let item = {
            let mut book = self.lock();
            let name = match to {
                Some(to) => book.state.bot(to)?.name.clone(),
                None => t!("you").to_owned(),
            };
            let item = book.item(n)?;
            match to {
                Some(to) => (item.bot, item.chat, item.mine) = (to, None, false),
                None => item.mine = true,
            }
            book.happened(n, from.who(), What::Gave { to: name })?;
            book.item(n)?.clone()
        };
        let did = if to.is_some() { "gave you" } else { "took over" };
        if from.bot() != Some(item.bot) {
            self.tell_about(&item, from, did, &[item.about.as_str(), note].join("\n"))?;
        }
        Ok(Said::Done)
    }

    // ── Việc tự động, người làm, thư ──

    fn routine_save(&self, mut new: Routine, from: &Caller) -> Res<u32> {
        let now = crate::status::now();
        if new.job.text().trim().is_empty() {
            return Err(t!("Say what it should do").into());
        }
        if new.name.trim().is_empty() {
            new.name = crate::chat::first_line(new.job.text()).chars().take(60).collect();
        }
        if new.id == 0 && new.bot.is_none() {
            new.bot = from.bot();
        }
        if new.id == 0 && matches!(new.place, Place::Fresh) && (new.once || new.bot.is_none()) {
            // Lời hẹn thì về đúng nơi đã hẹn.
            if let Caller::Chat(term, _) = from {
                new.place = Place::Chat(*term);
            }
        }
        if new.bot.is_none() && matches!(new.job, Job::Say(_)) {
            return Err(t!("Only a bot can send you a message. Choose which bot.").into());
        }
        if new.bot.is_none()
            && matches!(new.job, Job::Ask(_))
            && !matches!(new.place, Place::Folder(_) | Place::Worktree { .. } | Place::Chat(_))
        {
            return Err(t!("Choose a folder or a project for this automation").into());
        }
        for trigger in &mut new.triggers {
            match trigger {
                Trigger::Cron(cron) => *cron = when::normal(cron)?,
                // Mẫu có thể chưa có kho; chỉ khi bật mới cần.
                Trigger::Hub(rule) if new.on || !rule.repo.is_empty() => *rule = Rule::read(&rule.show())?,
                Trigger::Hook if new.on => {
                    self.hooks.ensure().map_err(|e| t!("Could not listen for calls: {e}"))?
                }
                Trigger::At(at) if new.on && *at + 60 < now => return Err(t!("That time has passed").into()),
                _ => {}
            }
        }
        if new.on && new.triggers.is_empty() && new.by.is_none() {
            return Err(t!("Say when it should run").into());
        }
        if new.check_secs == 0 {
            new.check_secs = 60;
        }
        new.next = Self::plan(&new, now);
        let mut book = self.lock();
        if let Some(bot) = new.bot {
            book.state.bot(bot)?;
        }
        if new.id == 0 {
            (new.id, new.created) = (book.number(), now);
            new.hook = outside::new_key();
            new.runs.clear();
            let (id, item) = (new.id, new.item);
            book.routines.push(new);
            if let Some(n) = item {
                book.link(n, Link::Routine(id), from.bot())?;
            }
            return Ok(id);
        }
        let old = book.routine(new.id)?;
        new.runs = std::mem::take(&mut old.runs);
        (new.hook, new.created) = (std::mem::take(&mut old.hook), old.created);
        let id = new.id;
        *old = new;
        Ok(id)
    }

    fn worker_start(
        self: &Arc<Self>,
        mut worker: Worker,
        tree: Option<NewTree>,
        same: bool,
        from: &Caller,
    ) -> Res<u32> {
        worker.by = from.term();
        worker.depth = 1;
        let giver = {
            let book = self.lock();
            if let Caller::Chat(_, Some(Role::Worker(id))) = from
                && let Some(above) = book.state.workers.iter().find(|w| w.id == *id)
            {
                worker.depth = above.depth + 1;
                worker.bot = None;
                Some((above.agent, above.command.clone(), above.mode))
            } else {
                worker.bot = from.bot().or(worker.bot);
                worker.bot.and_then(|b| book.state.bot(b).ok()).map(|b| (b.agent, b.command.clone(), b.mode))
            }
        };
        let giver = giver.or_else(|| {
            let (info, ..) = self.ground.report(from.term()?)?;
            Some((info.kind, info.command, info.mode))
        });
        let away = !worker.machine.is_empty();
        if let Some((agent, command, mode)) = giver {
            if same {
                worker.agent = agent;
            }
            // Tài khoản và alias của máy này không có nghĩa ở máy khác.
            if worker.agent == agent && worker.command.is_empty() && !away {
                worker.command = command;
            }
            if worker.mode == Mode::Own {
                worker.mode = mode;
            }
        }
        // Nhà của bot chỉ có ghi chú; giao việc mã vào đó là nhầm chỗ.
        if !away && tree.is_none() && worker.place.starts_with(store::root(&self.paths)) {
            return Err(
                t!("Say where the worker works: --new <branch> --project <name>, or -C <folder>").into()
            );
        }
        self.start_worker(worker, tree)
    }

    fn mail(
        self: &Arc<Self>,
        from: &Caller,
        to: BotId,
        text: &str,
        item: Option<u32>,
        fresh: bool,
    ) -> Res<Said> {
        let bot = self.awake(to)?;
        if text.trim().is_empty() {
            return Err(t!("There is nothing to send yet").into());
        }
        if from.bot() == Some(to) {
            return Err(t!("This is you. Do it yourself or start a worker.").into());
        }
        let term = if fresh {
            let title = crate::chat::first_line(text);
            self.open_chat(&bot, Role::Side(to), &title, How::default())?
        } else {
            self.home_chat(to)?
        };
        let Caller::Chat(back, _) = from else {
            self.ground.send(term, text.to_owned())?;
            return Ok(Said::Term(term));
        };
        let about = item.map(|n| format!(" about item {n}")).unwrap_or_default();
        let head = format!("message from {}{about}", self.name_of(*back));
        let then = "Your last message goes back to it. Answer with only what it asked for, or NO_REPLY.";
        let owed = Owed::Mail { to: *back, item };
        self.deliver(None, Some(term), &words::letter(&head, text, then), Some(owed)).map(Said::Term)
    }
}

/// Câu hỏi viết ra chữ, cho nơi không có nút.
fn question_text(item: &Item, say: &str) -> String {
    let mut out = t!("I need you: {}", item.title);
    if !say.trim().is_empty() {
        out += &format!("\n{}", say.trim());
    }
    for ask in &item.asks {
        out += &format!("\n\n{}", ask.text);
        for (i, (label, about)) in ask.options.iter().enumerate() {
            let best = if ask.best == i as u32 + 1 { t!(" (recommended)") } else { "" };
            let about = if about.is_empty() { String::new() } else { format!(": {about}") };
            out += &format!("\n{}. {label}{best}{about}", i + 1);
        }
    }
    out
}

/// `chu/kho` của thư mục này trên GitHub.
fn repo_of(place: &std::path::Path) -> Option<String> {
    let mut git = std::process::Command::new("git");
    crate::os::quiet(&mut git);
    let out = git.arg("-C").arg(place).args(["remote", "get-url", "origin"]).output().ok()?;
    let url = String::from_utf8(out.stdout).ok()?;
    let tail = url.trim().split_once("github.com")?.1.trim_start_matches([':', '/']);
    let name = tail.trim_end_matches('/').trim_end_matches(".git");
    github::is_repo(name).then(|| name.to_owned())
}
