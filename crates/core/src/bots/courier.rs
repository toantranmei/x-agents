//! Giao việc cho người làm ở máy khác.
//!
//! Sổ ở máy này giữ một bản của việc, máy kia giữ bản thật. Mỗi việc có một mã riêng, nên hỏi lại sau khi đứt mạng
//! không bao giờ tạo ra hai người làm. Mỗi máy kia có một luồng đưa thư, sống khi còn việc đang chờ ở đó.

use super::engine::{Bots, Res, lock};
use super::*;
use crate::client::{Client, Incoming};
use crate::proto::{Event, Reply, Request};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use x_agents_lang::t;

/// Không có tin gì thì vẫn hỏi lại sau chừng này, phòng khi một lời báo bị lạc.
const ASK_AGAIN: Duration = Duration::from_secs(30);
const LONGEST_REST: u64 = 60;

/// Vì sao một vòng hỏi không xong.
enum Trouble {
    Lost(String),
    /// Máy kia có nghe và nói không.
    Refused(String),
}

impl Bots {
    /// Đánh thức luồng đưa thư tới máy này, mở nó nếu chưa có.
    pub(super) fn hurry(self: &Arc<Self>, machine: &str) {
        let mut all = lock(&self.couriers);
        if all.get(machine).is_some_and(|c| c.send(()).is_ok()) {
            return;
        }
        let (wake, woken) = channel();
        all.insert(machine.to_owned(), wake.clone());
        let (me, machine) = (Arc::downgrade(self), machine.to_owned());
        std::thread::spawn(move || {
            if let Some(me) = me.upgrade() {
                me.courier(&machine, &wake, &woken);
            }
        });
    }

    /// Việc nào đang chờ ở máy khác thì phải có người đưa thư.
    pub(super) fn keep_couriers(self: &Arc<Self>) {
        let mut away: Vec<String> = {
            let book = self.lock();
            let open =
                |w: &&Worker| !w.machine.is_empty() && w.state.is_open() && w.state != WorkerState::Queued;
            book.state.workers.iter().filter(open).map(|w| w.machine.clone()).collect()
        };
        away.sort();
        away.dedup();
        let running: Vec<String> = lock(&self.couriers).keys().cloned().collect();
        away.iter().filter(|m| !running.contains(m)).for_each(|m| self.hurry(m));
    }

    /// Còn việc mở ở đó, và còn gì phải nói với nó không.
    fn business(&self, machine: &str) -> (bool, bool) {
        let book = self.lock();
        let open = |w: &Worker| w.machine == machine && w.state.is_open() && w.state != WorkerState::Queued;
        let open = book.state.workers.iter().any(open);
        (open, open || book.state.recalls.iter().any(|(m, _)| m == machine))
    }

    fn courier(self: &Arc<Self>, machine: &str, wake: &Sender<()>, woken: &Receiver<()>) {
        let mut rest = 2;
        loop {
            while woken.try_recv().is_ok() {}
            {
                // Giữ khoá này khi quyết định nghỉ, để lời gọi tới đúng lúc đó không bị rơi.
                let mut all = lock(&self.couriers);
                if !self.business(machine).1 {
                    all.remove(machine);
                    return;
                }
            }
            let hand = self.lock().state.hands.iter().find(|h| h.name == machine).cloned();
            let Some(hand) = hand else {
                self.give_up(machine, t!("This machine no longer takes tasks from here."));
                lock(&self.couriers).remove(machine);
                return;
            };
            let bell = wake.clone();
            let ring = move |message| {
                if matches!(message, Incoming::Event(Event::BotsChanged) | Incoming::Closed) {
                    let _ = bell.send(());
                }
            };
            let why = match self.ground.reach(&hand, Box::new(ring)) {
                Err(why) => why,
                Ok(client) => {
                    rest = 2;
                    let why = self.visit(machine, &client, woken);
                    client.cut();
                    match why {
                        Ok(()) => continue,
                        Err(why) => why,
                    }
                }
            };
            self.trouble(machine, &why);
            if !self.business(machine).0 {
                lock(&self.couriers).remove(machine);
                return;
            }
            let _ = woken.recv_timeout(Duration::from_secs(rest));
            rest = (rest * 2).min(LONGEST_REST);
        }
    }

    /// Đã nối: đưa và nhận cho tới khi hết việc (`Ok`) hoặc đứt.
    fn visit(self: &Arc<Self>, machine: &str, client: &Client, woken: &Receiver<()>) -> Res<()> {
        loop {
            while woken.try_recv().is_ok() {}
            match self.round(machine, client) {
                Ok(()) => {}
                Err(Trouble::Lost(why)) => return Err(why),
                Err(Trouble::Refused(why)) => {
                    self.give_up(machine, &why);
                    return Ok(());
                }
            }
            if !self.business(machine).1 {
                return Ok(());
            }
            let _ = woken.recv_timeout(ASK_AGAIN);
            if client.is_lost() {
                return Err(t!("Lost the connection to the other machine").into());
            }
        }
    }

    fn round(self: &Arc<Self>, machine: &str, client: &Client) -> Result<(), Trouble> {
        let ask = |act: Act| match client.call(Request::Bot { act: Box::new(act), from: None }) {
            Ok(Reply::Bot { said }) => Ok(said),
            Ok(_) => Err(Trouble::Refused(t!("Update X Agents on that machine first.").into())),
            Err(why) if client.is_lost() => Err(Trouble::Lost(why)),
            Err(why) => Err(Trouble::Refused(why)),
        };
        let recalls: Vec<String> = {
            let book = self.lock();
            book.state.recalls.iter().filter(|(m, _)| m == machine).map(|(_, k)| k.clone()).collect()
        };
        for key in recalls {
            ask(Act::Recall { key: key.clone() })?;
            self.lock().recalls.retain(|(_, k)| *k != key);
        }
        let open: Vec<Worker> = {
            let book = self.lock();
            let mine =
                |w: &&Worker| w.machine == machine && w.state.is_open() && w.state != WorkerState::Queued;
            book.state.workers.iter().filter(mine).cloned().collect()
        };
        for worker in &open {
            if worker.away.is_none() {
                let errand = Worker {
                    by: None,
                    bot: None,
                    item: None,
                    term: None,
                    tree: None,
                    after: Vec::new(),
                    machine: String::new(),
                    unsent: Vec::new(),
                    ..worker.clone()
                };
                let (project, branch) = worker.tree.clone().unwrap_or_default();
                let tree = NewTree { project, branch, base: worker.base.clone() };
                match ask(Act::Errand { worker: Box::new(errand), tree }) {
                    Ok(Said::Number(id)) => {
                        if let Ok(own) = self.lock().worker(worker.id) {
                            own.away = Some(id);
                            own.trouble.clear();
                        }
                    }
                    Ok(_) => {}
                    // Chỉ việc này không giao được; việc khác ở máy đó vẫn chạy.
                    Err(Trouble::Refused(why)) => {
                        self.end_worker(worker.id, WorkerState::Failed, &why);
                        continue;
                    }
                    Err(lost) => return Err(lost),
                }
            }
            loop {
                let next = self.lock().worker(worker.id).ok().and_then(|w| w.unsent.first().cloned());
                let Some((text, now)) = next else { break };
                ask(Act::ErrandSend { key: worker.key.clone(), text, now })?;
                if let Ok(own) = self.lock().worker(worker.id) {
                    own.unsent.remove(0);
                }
            }
        }
        let Said::Errands(there) = ask(Act::Errands { keys: open.iter().map(|w| w.key.clone()).collect() })?
        else {
            return Ok(());
        };
        for worker in &open {
            let found = there.iter().find(|(w, _)| w.key == worker.key);
            let (id, asked) = {
                let mut book = self.lock();
                let Ok(own) = book.worker(worker.id) else { continue };
                // Vừa có câu mới phải đưa sang: trạng thái vừa hỏi đã cũ.
                if !own.state.is_open() || own.away.is_none() || !own.unsent.is_empty() {
                    continue;
                }
                own.trouble = found.map(|(_, asks)| asks.clone()).unwrap_or_default();
                (own.id, own.question.clone())
            };
            match found {
                None => {
                    self.end_worker(
                        id,
                        WorkerState::Failed,
                        t!("The other machine no longer has this task."),
                    );
                }
                Some((w, _)) if !w.state.is_open() => self.end_worker(id, w.state, &w.report),
                Some((w, _)) if w.state == WorkerState::Asking && w.question != asked => {
                    let _ = self.ask_giver(id, &w.question);
                }
                Some(_) => {}
            }
        }
        self.settle();
        Ok(())
    }

    fn trouble(&self, machine: &str, why: &str) {
        {
            let mut book = self.lock();
            if !book
                .state
                .workers
                .iter()
                .any(|w| w.machine == machine && w.state.is_open() && w.trouble != why)
            {
                return;
            }
            let open = |w: &&mut Worker| w.machine == machine && w.state.is_open();
            book.workers.iter_mut().filter(open).for_each(|w| w.trouble = why.to_owned());
        }
        self.settle();
    }

    fn give_up(self: &Arc<Self>, machine: &str, why: &str) {
        let open: Vec<u32> = {
            let mut book = self.lock();
            book.recalls.retain(|(m, _)| m != machine);
            let mine =
                |w: &&Worker| w.machine == machine && w.state.is_open() && w.state != WorkerState::Queued;
            book.state.workers.iter().filter(mine).map(|w| w.id).collect()
        };
        open.iter().for_each(|id| self.end_worker(*id, WorkerState::Failed, why));
        self.settle();
    }

    // ── Phía máy nhận việc ──

    /// Nhận một việc. Hỏi lại cùng một mã thì trả về đúng người làm đã có.
    pub(super) fn take_errand(self: &Arc<Self>, mut worker: Worker, tree: NewTree) -> Res<u32> {
        if worker.key.is_empty() {
            return Err(t!("Say what the worker should do").into());
        }
        {
            let book = self.lock();
            if let Some(old) = book.state.workers.iter().find(|w| w.key == worker.key) {
                return Ok(old.id);
            }
            if !book.state.takes_work {
                return Err(t!(
                    "That machine does not take tasks from others. Turn it on there, in the bots overview."
                )
                .into());
            }
        }
        (worker.by, worker.bot, worker.item, worker.term, worker.away) = (None, None, None, None, None);
        (worker.after, worker.machine) = (Vec::new(), String::new());
        worker.depth = worker.depth.min(self.lock().state.depth);
        self.start_worker(worker, Some(tree))
    }

    pub(super) fn errands(&self, keys: &[String]) -> Vec<(Worker, String)> {
        let signs = self.ground.signs();
        let book = self.lock();
        let ours = book.state.workers.iter().filter(|w| !w.key.is_empty() && keys.contains(&w.key));
        ours.map(|w| {
            let asks = signs.iter().find(|(t, ..)| Some(*t) == w.term).map(|(.., a)| a.clone());
            (w.clone(), asks.unwrap_or_default())
        })
        .collect()
    }

    pub(super) fn errand_of(&self, key: &str) -> Option<u32> {
        self.lock().state.workers.iter().find(|w| !key.is_empty() && w.key == key).map(|w| w.id)
    }
}
