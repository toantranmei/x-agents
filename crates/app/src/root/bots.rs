//! Bot nhìn từ cửa sổ: giữ bản mới nhất của sổ, mở trang, và gọi bạn khi có bot cần bạn.
//!
//! Mỗi bot là một chỗ làm việc: thư mục nhà của nó. Nhờ vậy các cuộc chat, trang của bot và ghi chú của nó nằm cùng
//! hàng tab như ở một worktree.

use super::*;
use crate::ui::atoms::icon;
use crate::ui::organisms::bots::{Around, BotsEvent, BotsPane};
use crate::ui::organisms::context_menu::ContextMenu;
use std::rc::Rc;
use x_agents_core::bots::{Act, Bot, BotId, Hand, Role, Said, Status, View};
use x_agents_lang::t;

#[derive(Default)]
pub(crate) struct Known {
    pub view: Rc<View>,
    /// Đang hỏi; có tin mới trong lúc đó thì hỏi thêm một lần sau khi xong.
    asking: bool,
    again: bool,
    /// Việc nào đã gọi bạn rồi.
    called: Option<HashSet<(u32, u32)>>,
}

/// Cuộc chat tự sinh ra, không ai mở: chỉ thành tab khi bạn bấm vào nó ở trang của bot.
pub(crate) fn is_quiet(role: &Role) -> bool {
    !matches!(role, Role::Home(_) | Role::Side(_) | Role::Worker(_))
}

/// Một bot cần được kể ở cột trái.
pub(crate) struct Sign {
    pub needs: usize,
    pub working: bool,
    pub news: bool,
}

pub(crate) fn sign(view: &View, terms: &BTreeMap<TermId, TermInfo>, bot: &Bot, scope: u16) -> Sign {
    use x_agents_core::status::State;
    let now = x_agents_core::status::now();
    let mine = || view.state.items.iter().filter(|i| i.bot == bot.id);
    let asking = |term: TermId| {
        terms
            .get(&term)
            .and_then(|t| t.agent.as_ref())
            .map(|a| a.state)
            .filter(|_| machine_of_term(term) == scope)
    };
    let chats = || view.chats.iter().filter(|c| c.role.bot() == Some(bot.id)).filter_map(|c| asking(c.term));
    let of_worker = |id: u32| view.state.workers.iter().any(|w| w.id == id && w.bot == Some(bot.id));
    let blocked = view.chats.iter().filter(|c| !c.asks.is_empty()).filter(|c| match c.role {
        Role::Worker(id) => of_worker(id),
        ref role => role.bot() == Some(bot.id),
    });
    let blocked = blocked.count();
    let workers = view.state.workers.iter().any(|w| w.bot == Some(bot.id) && w.state.is_open());
    let last = mine().filter_map(|i| i.events.iter().rfind(|e| e.who != x_agents_core::bots::Who::Owner));
    Sign {
        needs: blocked + mine().filter(|i| i.status == Status::NeedsYou && i.snooze <= now).count(),
        working: workers || chats().any(|s| matches!(s, State::Running | State::Monitoring)),
        news: last.map(|e| e.id).max().is_some_and(|id| id > bot.seen),
    }
}

impl Root {
    /// Hỏi lại sổ. Nhiều tin tới dồn thì chỉ hỏi một lần cuối.
    pub(crate) fn look_at_bots(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.bots.entry(machine).or_default();
        if known.asking {
            known.again = true;
            return;
        }
        known.asking = true;
        let look = Request::Bot { act: Box::new(Act::Look), from: None };
        self.ask_on(machine, look, window, cx, move |this, reply, window, cx| {
            if let Ok(Reply::Bot { said: Said::View(view) }) = reply {
                this.bots_moved(machine, *view, window, cx);
            }
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let known = this.bots.entry(machine).or_default();
                    known.asking = false;
                    if std::mem::take(&mut known.again) {
                        this.look_at_bots(machine, window, cx);
                    }
                });
            })
            .detach();
        });
    }

    fn bots_moved(&mut self, machine: u16, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let first = windows::is_first(window.window_handle().window_id());
        let known = self.bots.entry(machine).or_default();
        if *known.view == view {
            return;
        }
        let need = |i: &&x_agents_core::bots::Item| i.status == Status::NeedsYou;
        let now: HashSet<(u32, u32)> = view
            .state
            .items
            .iter()
            .filter(need)
            .map(|i| (i.n, i.events.last().map_or(0, |e| e.id as u32)))
            .collect();
        // Lần đầu thấy sổ thì không gọi: những việc này đã chờ từ trước.
        let old = known.called.replace(now.clone());
        let fresh: Vec<_> =
            old.map(|old| now.difference(&old).map(|(n, _)| *n).collect()).unwrap_or_default();
        known.view = Rc::new(view);
        let view = known.view.clone();
        if first && self.layout.notify {
            for n in fresh {
                let Some(item) = view.state.items.iter().find(|i| i.n == n) else { continue };
                let Some(bot) = view.bot(item.bot) else { continue };
                let body = item.asks.first().map_or_else(|| item.title.clone(), |a| a.text.clone());
                let tag = bot.home.map_or_else(|| format!("bot-{n}"), |t| t.to_string());
                crate::bell::ring(tag, t!("{} needs you", bot.name), body, cx);
            }
        }
        // Bot hay nhóm đã xoá thì trang của nó cũng đi.
        let gone = |place: &PathBuf, extra: &Extra| {
            machine_of_path(place) == machine
                && match extra {
                    Extra::Bot { bot } => view.bot(*bot).is_none(),
                    Extra::Room { room } => !view.state.rooms.iter().any(|r| r.id == *room),
                    _ => false,
                }
        };
        let dead: Vec<TermId> =
            self.layout.extras.iter().filter(|(_, (p, e))| gone(p, e)).map(|(id, _)| *id).collect();
        for id in &dead {
            self.extras.remove(id);
            self.layout.remove(*id);
        }
        for pane in self.bot_panes(machine) {
            pane.update(cx, |p, cx| p.set_view(view.clone(), cx));
        }
        if dead.is_empty() { cx.notify() } else { self.settle(window, cx) }
    }

    fn bot_panes(&self, machine: u16) -> Vec<Entity<BotsPane>> {
        let mine =
            |id: &TermId| self.layout.extras.get(id).is_some_and(|(p, _)| machine_of_path(p) == machine);
        let pane = |(_, (view, _)): (&TermId, &(ExtraView, Vec<Subscription>))| match view {
            ExtraView::Bots(pane) => Some(pane.clone()),
            _ => None,
        };
        self.extras.iter().filter(|(id, _)| mine(id)).filter_map(pane).collect()
    }

    /// Tên và thư mục của các dự án trên một máy, để chọn trong trang bot.
    pub(crate) fn projects_of(&self, machine: u16) -> Vec<(String, String, PathBuf)> {
        let mine = self.projects.iter().filter(|p| machine_of_project(&p.id) == machine);
        let bare = |id: &str| {
            if machine == 0 { id.to_owned() } else { id.split_once(':').map_or(id, |p| p.1).to_owned() }
        };
        mine.map(|p| (bare(&p.id), p.name.clone(), p.path.clone())).collect()
    }

    /// Tài khoản trên máy đó, và những máy khác có thể nhận việc của nó.
    pub(crate) fn around_bots(&self, machine: u16) -> Around {
        let accounts = self.found.get(&machine).map(|f| f.accounts.clone()).unwrap_or_default();
        // Phần chạy nền của máy ở xa không dùng được đường nối của app này.
        let others = self.hosts.iter().filter(|h| machine == 0 && h.id != 0);
        let machines =
            others.filter_map(|h| Some((h.id, h.name.clone(), h.remote.as_ref()?.host.clone()))).collect();
        Around { accounts, machines }
    }

    /// Bật thì máy kia phải đồng ý trước: nó nhận khoá của phần chạy nền ở đây, và bật "nhận việc" trong sổ của nó.
    fn lend(&mut self, machine: u16, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.host(machine) else { return };
        let Some(remote) = host.remote.clone() else { return };
        let name = host.name.clone();
        let there = host.client().cloned();
        if on && there.is_none() {
            return self.say(t!("Connect to {name} first."), cx);
        }
        let paths = self.paths.clone();
        let hand = Hand { name, host: remote.host.clone(), exe: crate::fresh::own_exe().to_owned() };
        let work = cx.background_spawn(async move {
            if let Some(key) = remote.key().filter(|_| on) {
                machines::introduce(&paths, key)?;
            }
            if let Some(there) = there.filter(|_| on) {
                let act = Box::new(Act::TakeWork { on: true });
                there.call(Request::Bot { act, from: None })?;
            }
            Ok::<_, String>(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update_in(cx, |this, window, cx| match done {
                Ok(()) => this.act_bot(0, Act::Lend { hand, on }, window, cx),
                Err(e) => this.say(e, cx),
            });
        })
        .detach();
    }

    /// Chỗ này là nhà của bot nào đó, hoặc nơi để trang chung của các bot.
    pub(crate) fn is_bots_place(&self, place: &Path) -> bool {
        let root = self.bots.get(&machine_of_path(place)).map(|k| &k.view.root);
        root.is_some_and(|root| !root.as_os_str().is_empty() && place.starts_with(root))
    }

    fn view_of(&self, id: TermId) -> Option<&Rc<View>> {
        let (place, _) = self.layout.extras.get(&id)?;
        Some(&self.bots.get(&machine_of_path(place))?.view)
    }

    pub(crate) fn room_named(&self, id: TermId, room: u32) -> Option<String> {
        self.view_of(id)?.state.rooms.iter().find(|r| r.id == room).map(|r| r.name.clone())
    }

    fn show_at(&mut self, place: PathBuf, extra: Extra, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        self.settings = None;
        (self.clean, self.plugins) = (None, None);
        self.peek = false;
        self.layout.select(Some(place));
        self.show_extra(extra, window, cx);
    }

    /// Máy đang làm việc; tạo bot hay xem trang chung là ở máy đó.
    pub(crate) fn bots_here(&self) -> u16 {
        let here = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        if self.client_on(here).is_some() && self.bots.contains_key(&here) { here } else { 0 }
    }

    /// Trang chung: việc đang cần bạn ở mọi bot, gợi ý, người đang làm.
    pub(crate) fn open_board(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let Some(known) = self.bots.get(&machine).filter(|k| !k.view.root.as_os_str().is_empty()) else {
            self.look_at_bots(machine, window, cx);
            return self.say(t!("Not connected to the daemon yet"), cx);
        };
        self.show_at(known.view.root.clone(), Extra::Bots, window, cx);
    }

    pub(crate) fn new_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_board(self.bots_here(), window, cx);
        let pane = self.layout.focused().and_then(|id| self.extras.get(&id));
        if let Some((ExtraView::Bots(pane), _)) = pane {
            pane.clone().update(cx, |p, cx| p.start_making(cx));
        }
    }

    /// Tới bot này. Có việc cần bạn thì tới trang của nó, không thì tới cuộc chat chính.
    pub(crate) fn open_bot(&mut self, machine: u16, id: BotId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.bots.get(&machine).map(|k| k.view.clone()) else { return };
        let Some(bot) = view.bot(id) else { return };
        let needs = sign(&view, &self.terms, bot, machine).needs > 0;
        self.show_at(view.home(bot), Extra::Bot { bot: id }, window, cx);
        self.send_bot(machine, Act::Seen { bot: id });
        if !needs {
            self.open_home(machine, id, window, cx);
        }
    }

    pub(crate) fn open_room(&mut self, machine: u16, room: u32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(known) = self.bots.get(&machine) {
            self.show_at(known.view.root.clone(), Extra::Room { room }, window, cx);
        }
    }

    pub(crate) fn send_bot(&self, machine: u16, act: Act) {
        if let Some(client) = self.client_on(machine) {
            client.call_then(Request::Bot { act: Box::new(act), from: None }, |_| {});
        }
    }

    pub(crate) fn act_bot(&mut self, machine: u16, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let request = Request::Bot { act: Box::new(act), from: None };
        self.ask_on(machine, request, window, cx, |this, reply, window, cx| match reply {
            Ok(Reply::Bot { said: Said::Term(term) }) => this.open_term(term, window, cx),
            Err(e) => this.say(e, cx),
            _ => {}
        });
    }

    fn open_home(&mut self, machine: u16, bot: BotId, window: &mut Window, cx: &mut Context<Self>) {
        self.act_bot(machine, Act::Home { bot }, window, cx);
    }

    /// Mở một cuộc chat, kể cả cuộc chưa có tab. Tin báo nó vừa ra đời có thể tới sau câu trả lời một nhịp.
    pub(crate) fn open_term(&mut self, term: TermId, window: &mut Window, cx: &mut Context<Self>) {
        if self.terms.contains_key(&term) {
            return self.go_to(term, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..40 {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let done = this.update_in(cx, |this, window, cx| {
                    let here = this.terms.contains_key(&term);
                    if here {
                        this.go_to(term, window, cx);
                    }
                    here
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
        })
        .detach();
    }

    pub(crate) fn bots_said(
        &mut self,
        machine: u16,
        event: &BotsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BotsEvent::Say(text) => self.say(text.clone(), cx),
            BotsEvent::Chat(term) => self.open_term(*term, window, cx),
            BotsEvent::Bot(id) => self.open_bot(machine, *id, window, cx),
            BotsEvent::Made(id) => {
                // Sổ mới có thể chưa về tới đây: đợi nó rồi mới mở.
                let id = *id;
                cx.spawn_in(window, async move |this, cx| {
                    for _ in 0..40 {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        let done = this.update_in(cx, |this, window, cx| {
                            let here = this.bots.get(&machine).is_some_and(|k| k.view.bot(id).is_some());
                            if here {
                                this.open_bot(machine, id, window, cx);
                            }
                            here
                        });
                        if !matches!(done, Ok(false)) {
                            return;
                        }
                    }
                })
                .detach();
            }
            BotsEvent::Room(id) => self.open_room(machine, *id, window, cx),
            BotsEvent::Url(url) => cx.open_url(url),
            BotsEvent::Lend(other, on) => self.lend(*other, *on, window, cx),
            BotsEvent::File(path) => self.show_extra(Extra::File { path: path.clone() }, window, cx),
        }
    }

    pub(crate) fn bot_menu(
        &mut self,
        machine: u16,
        id: BotId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.bots.get(&machine).map(|k| k.view.clone()) else { return };
        let Some(bot) = view.bot(id).cloned() else { return };
        let page = view.home(&bot);
        let paused = bot.paused;
        let turned = Bot { paused: !paused, ..bot };
        let menu = ContextMenu::new(at, cx)
            .item(icon::CHAT, t!("Open its chat"), move |this, w, cx| this.open_home(machine, id, w, cx))
            .item(icon::PLUS, t!("Start its chat over"), move |this, w, cx| {
                this.act_bot(machine, Act::NewHome { bot: id }, w, cx);
            })
            .item(icon::BOT, t!("Items, automations and settings"), move |this, w, cx| {
                this.show_at(page.clone(), Extra::Bot { bot: id }, w, cx);
            })
            .line()
            .item(
                if paused { icon::PLAY } else { icon::PAUSE },
                if paused { t!("Resume") } else { t!("Pause") },
                move |this, w, cx| this.act_bot(machine, Act::Set { bot: Box::new(turned.clone()) }, w, cx),
            );
        self.show_context(menu, window, cx);
    }
}
