//! Việc tự động, người làm, và những việc đang chờ có gì đánh thức.

use super::engine::{Call, Ended, How, Owed, Res, lock};
use super::when::Cron;
use super::*;
use crate::chat::Opening;
use crate::os;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_lang::t;

const MOST_RUNS: usize = 200;
/// Lỡ giờ quá lâu, như máy tắt cả tuần, thì chạy bù một lần chứ không chạy bù từng lần.
const LONGEST_SHELL: Duration = Duration::from_secs(30 * 60);

fn one_line(text: &str) -> String {
    crate::chat::first_line(text)
}

impl Bots {
    // ── Việc tự động ──

    /// Lần chạy kế tiếp theo mọi lịch của nó.
    pub(super) fn plan(routine: &Routine, now: u64) -> Option<u64> {
        if !routine.on {
            return None;
        }
        let of = |t: &Trigger| match t {
            Trigger::Cron(cron) => Cron::read(cron)?.next(now),
            Trigger::At(at) => Some((*at).max(now)),
            _ => None,
        };
        routine.triggers.iter().filter_map(of).chain(routine.by).min()
    }

    pub(super) fn start_due(self: &Arc<Self>, now: u64) {
        let due: Vec<(u32, String, bool)> = {
            let mut book = self.lock();
            let ready = |r: &Routine| r.on && r.next.is_some_and(|n| n <= now);
            if !book.state.routines.iter().any(ready) {
                return;
            }
            let paused: Vec<BotId> = book.state.bots.iter().filter(|b| b.paused).map(|b| b.id).collect();
            let mut due = Vec::new();
            for routine in book.routines.iter_mut().filter(|r| ready(r)) {
                let late = routine.by.is_some_and(|by| by <= now)
                    && !routine.triggers.iter().any(|t| matches!(t, Trigger::At(at) if *at <= now));
                if !routine.once {
                    // Giờ hẹn đã tới thì hết nghĩa, không thì nó chạy mãi.
                    routine.triggers.retain(|t| !matches!(t, Trigger::At(at) if *at <= now));
                    routine.on = !routine.triggers.is_empty();
                }
                routine.next = if routine.once { None } else { Self::plan(routine, now) };
                if routine.bot.is_some_and(|b| paused.contains(&b)) {
                    continue;
                }
                let why =
                    if late { t!("the deadline passed").to_owned() } else { t!("on schedule").to_owned() };
                due.push((routine.id, why, late));
            }
            due
        };
        for (id, why, late) in due {
            self.begin(id, &why, if late { LATE } else { "" }, true);
        }
    }

    /// Chạy lệnh kiểm tra trước nếu có. `more`: chuyện vừa xảy ra, đưa kèm lời dặn.
    pub(super) fn begin(self: &Arc<Self>, id: u32, why: &str, more: &str, scheduled: bool) {
        let Some(routine) = self.lock().state.routines.iter().find(|r| r.id == id).cloned() else { return };
        if routine.no_overlap && routine.runs.iter().any(|r| r.state == RunState::Running) {
            return self.skip_run(id, why, t!("The previous run was still going"));
        }
        if !scheduled || routine.check.trim().is_empty() {
            return self.launch(id, why, more);
        }
        let place = self.place_of(&routine);
        let calls = self.calls.clone();
        let (why, limit) = (why.to_owned(), Duration::from_secs(u64::from(routine.check_secs.max(1))));
        std::thread::spawn(move || {
            let go = match shell(&routine.check, &place, limit) {
                Ok((true, _)) => Ok(()),
                Ok((false, said)) => Err(match one_line(&said) {
                    said if said.is_empty() => t!("The check said there is nothing to do").to_owned(),
                    said => said,
                }),
                Err(e) => Err(e),
            };
            let _ = calls.send(Call::Checked { routine: id, why, go });
        });
    }

    /// Thư mục mà lệnh của việc này chạy trong đó.
    fn place_of(&self, routine: &Routine) -> PathBuf {
        match &routine.place {
            Place::Folder(path) => path.clone(),
            Place::Worktree { project, .. } => {
                self.ground.project(project).map_or_else(|| os::home().unwrap_or_default(), |p| p.1)
            }
            _ => {
                let bot = routine.bot.and_then(|b| self.lock().state.bot(b).ok().cloned());
                bot.map_or_else(|| os::home().unwrap_or_default(), |b| self.home(&b))
            }
        }
    }

    pub(super) fn skip_run(&self, id: u32, why: &str, note: &str) {
        let mut book = self.lock();
        let number = book.number();
        let now = crate::status::now();
        if let Ok(routine) = book.routine(id) {
            routine.runs.push(Run {
                id: number,
                at: now,
                ended: Some(now),
                state: RunState::Skipped,
                why: why.into(),
                term: None,
                note: one_line(note),
                cost: 0.,
            });
            trim(&mut routine.runs);
        }
    }

    pub(super) fn launch(self: &Arc<Self>, id: u32, why: &str, more: &str) {
        let now = crate::status::now();
        let (routine, run) = {
            let mut book = self.lock();
            let run = book.number();
            let Ok(routine) = book.routine(id) else { return };
            routine.runs.push(Run {
                id: run,
                at: now,
                ended: None,
                state: RunState::Running,
                why: why.into(),
                term: None,
                note: String::new(),
                cost: 0.,
            });
            trim(&mut routine.runs);
            if routine.once {
                routine.on = false;
            }
            (routine.clone(), run)
        };
        match self.carry_out(&routine, run, why, more) {
            Ok(term) => {
                let mut book = self.lock();
                if let Ok(routine) = book.routine(id)
                    && let Some(run) = routine.runs.iter_mut().find(|r| r.id == run)
                {
                    run.term = term;
                }
            }
            Err(e) => self.end_run(id, run, RunState::Failed, &e, 0.),
        }
    }

    fn carry_out(
        self: &Arc<Self>,
        routine: &Routine,
        run: u32,
        why: &str,
        more: &str,
    ) -> Res<Option<TermId>> {
        let bot = match routine.bot {
            Some(id) => Some(self.lock().state.bot(id)?.clone()),
            None => None,
        };
        let owed = Owed::Run { routine: routine.id, run };
        match &routine.job {
            Job::Say(text) => {
                if let Some(bot) = &bot {
                    self.tell_owner(bot, text)?;
                }
                self.end_run(routine.id, run, RunState::Done, text, 0.);
                Ok(None)
            }
            Job::Shell(line) => {
                let (place, calls) = (self.place_of(routine), self.calls.clone());
                let (line, id) = (line.clone(), routine.id);
                std::thread::spawn(move || {
                    let (ok, text) = match shell(&line, &place, LONGEST_SHELL) {
                        Ok(done) => done,
                        Err(e) => (false, e),
                    };
                    let _ = calls.send(Call::Shell { routine: id, run, ok, text });
                });
                Ok(None)
            }
            Job::Ask(prompt) => {
                let note = if more.is_empty() { String::new() } else { format!("\n\n{more}") };
                let item = routine.item.map(|n| format!(" It is about item {n}.")).unwrap_or_default();
                let head = format!("your automation \"{}\" started: {why}", routine.name);
                let text = format!("[X Agents: {}]\n{prompt}{item}{note}", words::inline(&head));
                let how = How {
                    agent: routine.agent,
                    command: Some(routine.command.clone()),
                    model: routine.model.clone(),
                    effort: routine.effort.clone(),
                    mode: routine.mode,
                };
                let Some(bot) = bot else {
                    // Một cuộc chat thường tự hẹn mình: tin về đúng cuộc đó.
                    if let Place::Chat(term) = routine.place {
                        return self.deliver(None, Some(term), &text, Some(owed)).map(Some);
                    }
                    return self.run_in_project(routine, run, &text, how);
                };
                let term = match &routine.place {
                    Place::Home => self.home_chat(bot.id)?,
                    Place::Chat(term) => *term,
                    Place::Room(room) => {
                        self.post(*room, Who::App, &text, Some(bot.id), (0, 0))?;
                        self.end_run(routine.id, run, RunState::Done, "", 0.);
                        return Ok(None);
                    }
                    _ if bot.one_chat => self.home_chat(bot.id)?,
                    _ => self.open_chat(&bot, Role::Run { bot: bot.id, run }, &routine.name, how)?,
                };
                self.deliver(Some(bot.id), Some(term), &text, Some(owed)).map(Some)
            }
        }
    }

    /// Việc tự động không của bot nào: một agent làm thẳng trong dự án.
    fn run_in_project(
        self: &Arc<Self>,
        routine: &Routine,
        run: u32,
        text: &str,
        how: How,
    ) -> Res<Option<TermId>> {
        let cwd = match &routine.place {
            Place::Folder(path) => path.clone(),
            Place::Worktree { project, base } => self.ground.grow(&NewTree {
                project: project.clone(),
                branch: format!("{}-{}", crate::fold::fold(&routine.name).replace(' ', "-"), run),
                base: base.clone(),
            })?,
            _ => return Err(t!("Choose a folder or a project for this automation").into()),
        };
        let kind = how.agent.unwrap_or(Kind::Claude);
        let command = how.command.filter(|c| !c.is_empty()).unwrap_or_else(|| self.ground.command(kind));
        let term = self.ground.open(Opening {
            cwd,
            kind,
            command,
            session: None,
            title: routine.name.clone(),
            model: how.model,
            effort: how.effort,
            mode: how.mode.unwrap_or_default(),
            role: Some(Role::Run { bot: 0, run }),
        })?;
        self.deliver(None, Some(term), text, Some(Owed::Run { routine: routine.id, run })).map(Some)
    }

    pub(super) fn end_run(self: &Arc<Self>, id: u32, run: u32, state: RunState, note: &str, cost: f64) {
        let now = crate::status::now();
        let (routine, term) = {
            let mut book = self.lock();
            let Ok(routine) = book.routine(id) else { return };
            let Some(one) = routine.runs.iter_mut().find(|r| r.id == run) else { return };
            (one.state, one.ended, one.note, one.cost) = (state, Some(now), one_line(note), cost);
            let term = one.term;
            (routine.clone(), term)
        };
        // Việc chờ đã xong nhiệm vụ của nó; việc trong sổ thì vẫn còn để xem lại kết quả.
        if routine.once && routine.item.is_none() && state == RunState::Done {
            self.lock().routines.retain(|r| r.id != id);
        }
        let Some(bot) = routine.bot.and_then(|b| self.lock().state.bot(b).ok().cloned()) else { return };
        // Kết quả của một lần chạy ở cuộc riêng cũng phải tới được chủ ở nơi họ hay đọc.
        if state == RunState::Failed && bot.telegram.is_some() {
            let _ = self.tell_owner(&bot, &t!("\"{}\" failed: {}", routine.name, one_line(note)));
        }
        if bot.put_away && state == RunState::Done && term.is_some() {
            self.put_away(bot.id);
        }
    }

    /// Bỏ bớt cuộc chat của những lần chạy cũ đã xong: giữ mười cuộc gần nhất của mỗi bot.
    fn put_away(&self, bot: BotId) {
        for term in self.finished_runs(bot).into_iter().rev().skip(10) {
            self.ground.close(term);
        }
    }

    /// Cuộc chat của các lần chạy đã xong mà không việc nào còn mở nhắc tới, cũ trước mới sau.
    pub(super) fn finished_runs(&self, bot: BotId) -> Vec<TermId> {
        let cast = self.ground.cast();
        let book = self.lock();
        let held: Vec<TermId> =
            book.state.items.iter().filter(|i| i.status.is_open()).filter_map(|i| i.chat).collect();
        let busy = |run: u32| {
            let mut all = book.state.routines.iter().flat_map(|r| &r.runs);
            all.any(|r| r.id == run && r.state == RunState::Running)
        };
        let owes = |term: TermId| {
            book.owed.iter().any(|(t, _)| *t == term)
                || book.state.workers.iter().any(|w| w.by == Some(term) && w.state.is_open())
        };
        let mut all: Vec<TermId> = cast
            .into_iter()
            .filter(|(term, role)| {
                matches!(role, Role::Run { bot: b, run } if *b == bot && !busy(*run))
                    && !held.contains(term)
                    && !owes(*term)
            })
            .map(|(term, _)| term)
            .collect();
        all.sort_unstable();
        all
    }

    pub(super) fn hook_called(self: &Arc<Self>, key: &str, body: &str) {
        let found = {
            let book = self.lock();
            let own = |r: &&Routine| r.on && r.hook == key && r.triggers.contains(&Trigger::Hook);
            book.state.routines.iter().find(own).map(|r| r.id)
        };
        let Some(id) = found else { return };
        let more = if body.trim().is_empty() {
            String::new()
        } else {
            words::letter("what the call carried", body, "")
        };
        self.begin(id, t!("a web call"), &more, false);
    }

    pub(super) fn hub_happened(self: &Arc<Self>, rule: &Rule, text: &str, who: &str, _: &str) {
        let found: Vec<u32> = {
            let book = self.lock();
            let mine = |r: &&Routine| {
                r.on && r
                    .triggers
                    .iter()
                    .any(|t| matches!(t, Trigger::Hub(own) if own.matches(rule, text, who)))
            };
            let paused = |r: &&Routine| {
                r.bot.and_then(|b| book.state.bots.iter().find(|o| o.id == b)).is_some_and(|b| b.paused)
            };
            book.state.routines.iter().filter(mine).filter(|r| !paused(r)).map(|r| r.id).collect()
        };
        for id in found {
            self.begin(
                id,
                &format!("{} in {}", rule.event, rule.repo),
                &words::letter("what happened on GitHub", text, ""),
                false,
            );
        }
    }

    // ── Người làm ──

    pub(super) fn start_worker(self: &Arc<Self>, mut worker: Worker, tree: Option<NewTree>) -> Res<u32> {
        if worker.spec.trim().is_empty() {
            return Err(t!("Say what the worker should do").into());
        }
        let deep = self.lock().state.depth;
        if worker.depth > deep {
            return Err(t!("Workers may not start other workers here. Do this part yourself, or change the limit in Bots › Settings.").into());
        }
        let away = !worker.machine.is_empty();
        if away {
            if !self.lock().state.hands.iter().any(|h| h.name == worker.machine) {
                return Err(t!("{} does not take tasks from this machine", worker.machine));
            }
            let tree = tree.ok_or(t!(
                "On another machine a worker needs its own worktree: --new <branch> --project <name>"
            ))?;
            worker.key = crate::chat::new_key();
            worker.base = tree.base;
            (worker.place, worker.tree) = (PathBuf::new(), Some((tree.project, tree.branch)));
        } else if let Some(tree) = tree {
            let place = self.ground.grow(&tree)?;
            (worker.place, worker.tree) = (place, Some((tree.project, tree.branch)));
        }
        if !away && !worker.place.is_dir() {
            return Err(t!("{} is not a folder", worker.place.display()));
        }
        if worker.title.trim().is_empty() {
            worker.title = one_line(&worker.spec).chars().take(70).collect();
        }
        let mut book = self.lock();
        if let Some(&bad) = worker.after.iter().find(|a| !book.state.workers.iter().any(|w| w.id == **a)) {
            return Err(t!("There is no worker {bad}"));
        }
        worker.id = book.number();
        worker.state = WorkerState::Queued;
        worker.created = crate::status::now();
        let (id, item) = (worker.id, worker.item);
        if let Some(n) = item {
            book.link(n, Link::Worker(id), worker.bot)?;
            let one = book.item(n)?;
            if matches!(one.status, Status::Planned | Status::Waiting) {
                one.status = Status::Working;
            }
        }
        book.workers.push(worker);
        drop(book);
        self.start_waiting_workers();
        Ok(id)
    }

    /// Ai đủ điều kiện và còn chỗ thì cho chạy.
    pub(super) fn start_waiting_workers(self: &Arc<Self>) {
        loop {
            let (next, dead) = {
                let mut book = self.lock();
                let all = &book.state.workers;
                let here = |w: &Worker| w.machine.is_empty();
                let running = all.iter().filter(|w| here(w) && w.state == WorkerState::Working).count();
                let of = |id: &u32| all.iter().find(|w| w.id == *id).map(|w| w.state);
                let queued = || all.iter().filter(|w| w.state == WorkerState::Queued);
                // Việc phía trước hỏng thì việc sau không bao giờ tới lượt.
                let dead = queued()
                    .find(|w| {
                        let bad = |s| matches!(s, None | Some(WorkerState::Failed | WorkerState::Stopped));
                        w.after.iter().any(|a| bad(of(a)))
                    })
                    .map(|w| w.id);
                let free = running < book.state.at_once as usize;
                let next = queued()
                    .find(|w| (free || !here(w)) && w.after.iter().all(|a| of(a) == Some(WorkerState::Done)))
                    .cloned();
                // Nhận việc ngay trong lúc giữ sổ: hai luồng cùng tới đây thì chỉ một bên được mở nó.
                if let Some(worker) = next.as_ref().filter(|w| dead.is_none() && w.machine.is_empty())
                    && let Ok(own) = book.worker(worker.id)
                {
                    own.state = WorkerState::Working;
                }
                (next, dead)
            };
            if let Some(id) = dead {
                self.end_worker(id, WorkerState::Stopped, t!("A task it depends on did not finish."));
                continue;
            }
            let Some(worker) = next else { return };
            if let Err(e) = self.launch_worker(&worker) {
                self.end_worker(worker.id, WorkerState::Failed, &e);
            }
        }
    }

    fn launch_worker(self: &Arc<Self>, worker: &Worker) -> Res<()> {
        // Kết quả của những việc phía trước là đầu vào của việc này.
        let mut spec = worker.spec.clone();
        for id in &worker.after {
            if let Ok(before) = self.lock().worker(*id) {
                let head = format!("report of \"{}\", which this task builds on", before.title);
                spec += &format!("\n\n{}", words::letter(&head, &before.report, ""));
            }
        }
        if !worker.machine.is_empty() {
            {
                let mut book = self.lock();
                let own = book.worker(worker.id)?;
                (own.spec, own.state) = (spec, WorkerState::Working);
            }
            self.hurry(&worker.machine);
            return Ok(());
        }
        let command = Some(worker.command.clone()).filter(|c| !c.trim().is_empty());
        let term = self.ground.open(Opening {
            cwd: worker.place.clone(),
            kind: worker.agent,
            command: command.unwrap_or_else(|| self.ground.command(worker.agent)),
            session: None,
            title: worker.title.clone(),
            model: worker.model.clone(),
            effort: worker.effort.clone(),
            mode: worker.mode,
            role: Some(Role::Worker(worker.id)),
        })?;
        let kept = {
            let mut book = self.lock();
            let own = book.worker(worker.id).ok().filter(|w| w.state.is_open());
            own.map(|own| own.term = Some(term)).is_some()
        };
        if !kept {
            // Bị dừng, hoặc bot bị xoá, đúng lúc đang mở.
            self.ground.close(term);
            return Ok(());
        }
        self.ground.send(term, spec)
    }

    pub(super) fn worker_settled(self: &Arc<Self>, id: u32, ended: &Ended) {
        let Ok(worker) = self.lock().worker(id).cloned() else { return };
        if !worker.state.is_open() || !worker.question.is_empty() {
            return;
        }
        // Còn người làm của chính nó thì nó chưa xong.
        if self.lock().state.workers.iter().any(|w| w.by == Some(ended.term) && w.state.is_open()) {
            return;
        }
        let (state, report) = match (ended.failed, ended.stopped) {
            (true, _) => (WorkerState::Failed, &ended.trouble),
            (_, true) => (WorkerState::Stopped, &ended.answer),
            _ => (WorkerState::Done, &ended.answer),
        };
        self.end_worker(id, state, report);
    }

    pub(super) fn end_worker(self: &Arc<Self>, id: u32, state: WorkerState, report: &str) {
        let worker = {
            let mut book = self.lock();
            let Ok(worker) = book.worker(id) else { return };
            if !worker.state.is_open() {
                return;
            }
            worker.state = state;
            worker.report = report.trim().to_owned();
            worker.question.clear();
            worker.ended = Some(crate::status::now());
            worker.clone()
        };
        let mut head = format!("worker {id} \"{}\" {}", worker.title, state.name());
        if let Some(n) = worker.item {
            head += &format!(", item {n}");
        }
        if let Some((_, branch)) = &worker.tree {
            head += &format!(", branch {branch}");
        }
        if !worker.machine.is_empty() {
            head += &format!(", on the machine {}, where its branch and files are", worker.machine);
        }
        let more = if worker.report.is_empty() { "It said nothing." } else { &worker.report };
        let then = "Decide what this means for your owner. Continue the same worker with \
                    `x-agents worker send` if something is missing.";
        let text = words::letter(&head, more, then);
        // Terminal thì không gõ hộ được: người trong đó xem bằng `x-agents worker wait`.
        let by = worker.by.filter(|t| self.ground.report(*t).is_some());
        if by.is_some() || worker.bot.is_some() {
            let _ = self.deliver(worker.bot, by, &text, None);
        }
    }

    pub(super) fn send_worker(self: &Arc<Self>, id: u32, text: &str, now: bool) -> Res<()> {
        let worker = self.lock().worker(id)?.clone();
        if text.trim().is_empty() {
            return Err(t!("There is nothing to send yet").into());
        }
        if worker.state == WorkerState::Queued {
            let mut book = self.lock();
            let own = book.worker(id)?;
            own.spec = format!("{}\n\n{text}", own.spec);
            return Ok(());
        }
        if !worker.machine.is_empty() {
            if let Ok(own) = self.lock().worker(id) {
                own.unsent.push((text.trim().to_owned(), now));
            }
            self.reopen(id);
            self.hurry(&worker.machine);
            return Ok(());
        }
        let term = worker.term.filter(|t| self.ground.report(*t).is_some());
        let head = if worker.question.is_empty() {
            "message from whoever gave you this task"
        } else {
            "answer to your question"
        };
        let text = format!("[X Agents: {head}]\n{}", text.trim());
        let Some(term) = term else {
            // Cuộc chat đã bị dọn: mở cuộc mới ở đúng chỗ cũ, kể lại việc cũ.
            let mut again = worker.clone();
            again.spec = format!(
                "{}\n\nYour last report on this:\n{}\n\n{text}",
                worker.spec,
                words::fence(&worker.report)
            );
            self.reopen(id);
            return self.launch_worker(&again);
        };
        if now {
            self.ground.stop(term);
        }
        self.reopen(id);
        self.ground.send(term, text)
    }

    fn reopen(&self, id: u32) {
        if let Ok(own) = self.lock().worker(id) {
            (own.state, own.ended) = (WorkerState::Working, None);
            own.question.clear();
        }
    }

    pub(super) fn ask_giver(self: &Arc<Self>, id: u32, question: &str) -> Res<()> {
        if question.trim().is_empty() {
            return Err(t!("There is nothing to send yet").into());
        }
        let worker = {
            let mut book = self.lock();
            let own = book.worker(id)?;
            (own.question, own.state) = (question.trim().to_owned(), WorkerState::Asking);
            own.clone()
        };
        let then = format!(
            "It waits. Answer with `x-agents worker send {id} '...'`, or ask your owner first if it is theirs to decide."
        );
        let text = words::letter(&format!("worker {id} \"{}\" asks", worker.title), question, &then);
        let by = worker.by.filter(|t| self.ground.report(*t).is_some());
        if by.is_some() || worker.bot.is_some() {
            self.deliver(worker.bot, by, &text, None)?;
        }
        Ok(())
    }

    // ── Việc trong sổ ──

    pub(super) fn watch_items(self: &Arc<Self>, now: u64) {
        let due: Vec<Item> = {
            let mut book = self.lock();
            let ready = |i: &Item| {
                i.status == Status::Waiting && i.check_back > 0 && i.check_back <= now && i.snooze <= now
            };
            if !book.state.items.iter().any(ready) {
                return;
            }
            // Đã có lịch hay người làm sẽ đánh thức thì không cần hỏi thêm.
            let awake: Vec<u32> =
                book.state.items.iter().filter(|i| book.state.will_wake(i)).map(|i| i.n).collect();
            let mut due = Vec::new();
            for item in book.items.iter_mut().filter(|i| ready(i)) {
                item.check_back = now + CHECK_BACK;
                if !awake.contains(&item.n) {
                    due.push(item.clone());
                }
            }
            due
        };
        for item in due {
            let text = format!(
                "[X Agents: item {} \"{}\" has been waiting for 3 days]\nIt waits on: {}. Nothing is set to wake you \
                 for it. Check where it stands now and update the item.",
                item.n,
                words::inline(&item.title),
                words::inline(&item.note)
            );
            let _ = self.deliver(Some(item.bot), item.chat, &text, None);
        }
    }

    /// Nhắn cho chủ ở ngoài app nếu có nối, không thì để lại một dòng trong cuộc chat chính.
    pub(super) fn tell_owner(&self, bot: &Bot, text: &str) -> Res<()> {
        match bot.telegram.as_ref().and_then(|t| t.owner.as_ref()) {
            Some(owner) => {
                let chat = owner
                    .id
                    .trim_start_matches("telegram:")
                    .parse()
                    .map_err(|_| t!("The owner is not known yet").to_owned())?;
                lock(&self.wires).say(bot.id, chat, 0, text)
            }
            None => Err(t!("This bot has no Telegram to write to. Connect one in its settings.").into()),
        }
    }
}

pub(super) const CHECK_BACK: u64 = 3 * 86_400;
const LATE: &str =
    "Nothing you were waiting for happened before the deadline. Check where things stand yourself, now.";

fn trim(runs: &mut Vec<Run>) {
    let extra = runs.len().saturating_sub(MOST_RUNS);
    runs.drain(..extra);
}

/// Chạy một lệnh, trả về có thoát êm không và những gì nó in ra.
pub(super) fn shell(line: &str, place: &std::path::Path, limit: Duration) -> Res<(bool, String)> {
    let mut env = crate::daemon::plain_env();
    crate::forges::env_at(place).lay_over(&mut env);
    let mut run = os::talk_to(&os::shell_line(line), &[], env);
    run.current_dir(place).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = run.spawn().map_err(|e| t!("Could not run the command: {e}"))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = |from: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(from) = from {
                // Quá nhiều chữ thì phần đầu là đủ, nhưng vẫn phải đọc hết để lệnh không bị kẹt.
                let mut from = from;
                let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut from, 64 * 1024), &mut all);
                let _ = std::io::copy(&mut from, &mut std::io::sink());
            }
            String::from_utf8_lossy(&all).into_owned()
        })
    };
    let out = read(out.map(|o| Box::new(o) as _));
    let err = read(err.map(|e| Box::new(e) as _));
    let since = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if since.elapsed() > limit => {
                os::end_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                return Err(t!("The command did not finish within {} seconds", limit.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let said = if out.trim().is_empty() { err } else { out };
    Ok((status.success(), said.trim().to_owned()))
}

impl State {
    /// Có gì sẽ đánh thức bot vì việc này không.
    pub fn will_wake(&self, item: &Item) -> bool {
        item.links.iter().any(|link| match link {
            Link::Worker(id) => self.workers.iter().any(|w| w.id == *id && w.state.is_open()),
            Link::Routine(id) => self.routines.iter().any(|r| r.id == *id && r.on),
            _ => false,
        }) || self.routines.iter().any(|r| r.on && r.item == Some(item.n))
    }

    pub(super) fn happened(&mut self, n: u32, who: Who, what: What) -> Res<()> {
        self.event += 1;
        let (id, at) = (self.event, crate::status::now());
        let item = self.item(n)?;
        item.version += 1;
        item.events.push(Happened { id, at, who, what });
        Ok(())
    }

    pub(super) fn link(&mut self, n: u32, link: Link, by: Option<BotId>) -> Res<()> {
        if self.item(n)?.links.contains(&link) {
            return Ok(());
        }
        self.item(n)?.links.push(link.clone());
        self.happened(n, by.map_or(Who::Owner, Who::Bot), What::Linked(link))
    }
}
