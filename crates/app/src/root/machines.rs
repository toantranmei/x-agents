//! Nối tới máy này và các máy khác, giữ kết nối, đưa cổng web của máy khác về đây.

use super::*;
use crate::launcher::Web;
use x_agents_core::os;
use x_agents_core::remote;
use x_agents_core::scope::Scope;
use x_agents_lang::t;
use x_agents_meet::Visitor;

/// Cổng của máy khác đang đưa về máy này, qua SSH hoặc qua đường đã ghép.
pub(crate) enum Way {
    Ssh(remote::Forward),
    Paired(x_agents_meet::Forward),
}

impl Way {
    fn open(paths: &Paths, machine: &Machine, port: u16) -> Result<Self, String> {
        match machine.key() {
            Some(key) => x_agents_meet::forward(visitor(paths), &peer(paths, key)?, port).map(Self::Paired),
            None => remote::forward(machine, port).map(Self::Ssh),
        }
    }

    fn local(&self) -> u16 {
        match self {
            Self::Ssh(way) => way.local,
            Self::Paired(way) => way.local,
        }
    }

    fn alive(&mut self) -> bool {
        match self {
            Self::Ssh(way) => way.alive(),
            // Đứt mạng thì lần bấm sau nó tự nối lại, cổng vẫn giữ.
            Self::Paired(_) => true,
        }
    }
}

fn visitor(paths: &Paths) -> Visitor {
    Visitor::new(meet::book(paths), String::new())
}

fn peer(paths: &Paths, key: &str) -> Result<x_agents_meet::Peer, String> {
    let known = meet::book(paths).peers().into_iter().find(|p| p.id == key);
    known.ok_or_else(|| t!("This machine is no longer in the paired list.").into())
}

/// Nhờ máy đã ghép nhận khoá của phần chạy nền ở đây.
pub(super) fn introduce(paths: &Paths, key: &str) -> Result<(), String> {
    x_agents_meet::introduce(&visitor(paths), &peer(paths, key)?)
}

/// File chạy phần nền. Trên Windows app không có cửa sổ lệnh, nên phần nền là file riêng nằm cạnh nó.
fn daemon_exe() -> PathBuf {
    let own = crate::fresh::own_exe().to_owned();
    let beside = own.with_file_name("bin").join(format!("x-agents{}", std::env::consts::EXE_SUFFIX));
    if cfg!(windows) && beside.is_file() { beside } else { own }
}

/// Bảo phần chạy nền còn cũ đổi sang bản mới. Terminal vẫn sống; không đổi được thì trả `false`.
fn renew(paths: &Paths, remote: Option<&Machine>, old: &Client) -> bool {
    let done = match remote {
        None => old.upgrade(paths, &daemon_exe()),
        // Máy đã ghép tự lo việc cập nhật của nó.
        Some(machine) if machine.key().is_some() => return false,
        Some(_) => old.call(Request::Upgrade { exe: PathBuf::new() }).map(drop),
    };
    if let Err(why) = &done {
        eprintln!("replacing the background process: {why}");
    }
    // Bản quá cũ chưa biết cách đổi: không giữ terminal nào thì tắt để mở lại.
    done.is_ok() || old.call(Request::Shutdown { force: false }).is_ok()
}

/// Bản không tự nói số phiên bản là bản từ trước khi có câu trả lời này.
pub(super) fn is_older(theirs: &str, ours: &str) -> bool {
    theirs.is_empty() || x_agents_update::news::is_newer(ours, theirs)
}

impl Root {
    /// Bắt đầu vòng nối: mất thì nối lại, mãi cho tới khi máy bị bỏ khỏi danh sách.
    pub(crate) fn connect(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let Some(remote) = self.host(machine).map(|h| h.remote.clone()) else { return };
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                let _ = this.update(cx, |this, cx| {
                    if let Some(down) = this.host_mut(machine).and_then(|h| h.down.as_mut()) {
                        (down.next, down.tries) = (None, down.tries + 1);
                        cx.notify();
                    }
                });
                let (paths, remote) = (paths.clone(), remote.clone());
                // Hàng chờ có hạn: app vẽ không kịp thì daemon tự bỏ phần cũ, RAM không phình.
                let (tx, rx) = async_channel::bounded(256);
                let started = apart(move || {
                    let (old, _) = open_link(&paths, remote.as_ref(), |_| {})?;
                    let replaced = !old.is_current() && renew(&paths, remote.as_ref(), &old);
                    drop(old);
                    if replaced {
                        std::thread::sleep(Duration::from_millis(400));
                    }
                    let (client, fast) =
                        open_link(&paths, remote.as_ref(), move |m| drop(tx.send_blocking(m)))?;
                    let Reply::Terms { terms } = client.call(Request::TermList)? else {
                        return Err(t!("Unexpected reply from the daemon").into());
                    };
                    let Reply::Projects { projects } = client.call(Request::ProjectList)? else {
                        return Err(t!("Unexpected reply from the daemon").into());
                    };
                    Ok::<_, String>((client, fast, terms, projects))
                })
                .await;
                let ready = this.update_in(cx, |this, window, cx| match started {
                    Ok((client, fast, terms, projects)) => {
                        if let Some(host) = this.host_mut(machine) {
                            host.fast = fast;
                        }
                        this.connected(machine, client, terms, projects, window, cx);
                        true
                    }
                    Err(e) => {
                        if let Some(host) = this.host_mut(machine) {
                            host.link = Link::Lost(e);
                            host.failed += 1;
                        }
                        this.went_down(machine, cx);
                        cx.notify();
                        false
                    }
                });
                match ready {
                    Ok(true) => pump(machine, &this, &rx, cx).await,
                    Ok(false) => {}
                    // Cửa sổ đã đóng.
                    Err(_) => return,
                }
                // Máy kia tắt thì thử thưa dần, tối đa nửa phút một lần.
                let wait = this.update(cx, |this, cx| {
                    let Some(host) = this.host_mut(machine) else { return lost::pause(0) };
                    let wait = lost::pause(host.failed);
                    if let Some(down) = &mut host.down {
                        down.next = Some(Instant::now() + wait);
                    }
                    cx.notify();
                    wait
                });
                cx.background_executor().timer(wait.unwrap_or_default()).await;
            }
        });
        if let Some(host) = self.host_mut(machine) {
            host._loop = Some(task);
        }
    }

    fn connected(
        &mut self,
        machine: u16,
        client: Arc<Client>,
        terms: Vec<TermInfo>,
        projects: Vec<Project>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.host_mut(machine) else { return };
        let paired = host.remote.as_ref().is_some_and(|m| m.key().is_some());
        host.stale = !paired && !client.is_current();
        host.outdated =
            paired && !client.is_current() && is_older(&client.release(), crate::fresh::version());
        // Các ô đang mở giữ kết nối cũ: đưa đường mới vào đó, để chúng dùng tiếp mà không phải dựng lại.
        let again = host.kept.is_some();
        let kept = match &host.kept {
            Some(kept) => {
                kept.adopt(&client);
                kept.clone()
            }
            None => {
                client.keep();
                client
            }
        };
        crate::serve::reach(machine, kept.clone());
        host.kept = Some(kept.clone());
        host.link = Link::Ready(kept);
        host.failed = 0;
        self.set_projects_of(machine, projects);
        if machine == 0 {
            self.greet(window, cx);
        }
        let theirs = |id: &TermId| machine_of_term(*id) == machine;
        let before: Vec<TermId> = self.terms.keys().copied().filter(theirs).collect();
        self.terms.retain(|id, _| !theirs(id));
        self.terms.extend(terms.into_iter().map(|t| (t.id, t)));
        let own = || self.terms.values().filter(|t| theirs(&t.id) && t.chat.is_none());
        let resting = own().filter(|t| t.resting).count();
        // Tất cả còn nằm im nghĩa là phần chạy nền vừa mới bật, chưa ai xem cái nào.
        if machine == 0 && resting > 0 && resting == own().count() {
            self.say(
                t!("Kept {resting} terminals from before the shutdown. Each one \
                     resumes when you open it."),
                cx,
            );
        } else if machine == 0 && before.iter().any(|id| !self.terms.contains_key(id)) {
            self.say(
                t!("The background process has just restarted and some terminals could not be kept."),
                cx,
            );
        }
        if again {
            self.rejoin(machine, window, cx);
        }
        self.came_back(machine, cx);
        if machine == 0 {
            windows::set_opening(0);
        }
        self.use_theme(window, cx);
        self.ask_usage(machine, window, cx);
        self.watch_volume(machine, window, cx);
        self.look_at_bots(machine, window, cx);
        self.settle(window, cx);
        if machine != 0 {
            self.measure(machine, cx);
        }
        self.find_agents(machine, window, cx);
        self.watch_loads(window, cx);
    }

    /// Daemon coi đây là người mới: xin lại hình của những ô đang mở. Chỗ đang cuộn, chữ đang soạn vẫn y nguyên.
    fn rejoin(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let theirs = |id: &TermId| machine_of_term(*id) == machine;
        let chats = |t: &TermInfo| t.chat.is_some();
        // Không còn bên đó, hoặc đã đổi từ terminal sang chat: ô cũ hết dùng được.
        let terms = &self.terms;
        self.views.retain(|id, _| !theirs(id) || terms.get(id).is_some_and(|t| !chats(t)));
        self.chats.retain(|id, _| !theirs(id) || terms.get(id).is_some_and(chats));
        let views = &self.views;
        self.recent.retain(|id| !theirs(id) || views.contains_key(id));
        for (id, (view, _)) in self.views.iter().filter(|(id, _)| theirs(id)) {
            let info = &self.terms[id];
            let (size, exited) = ((info.cols, info.rows), !info.alive);
            view.update(cx, |v, cx| v.rejoin(size, exited, cx));
        }
        for (_, (pane, _)) in self.chats.iter().filter(|(id, _)| theirs(id)) {
            pane.update(cx, |p, cx| p.rejoin(cx));
        }
        for pane in self.web_panes(machine) {
            pane.update(cx, |p, cx| p.rejoin(cx));
        }
        // Trang mở ở máy này mà đi nhờ cổng của máy kia: đường đưa cổng có thể đã chết theo.
        let through = |(place, extra): &(PathBuf, crate::layout::Extra)| {
            machine_of_path(place) == machine && extra.web_machine(place) != machine
        };
        let pages = self.layout.extras.iter().filter(|(id, e)| self.extras.contains_key(id) && through(e));
        for id in pages.map(|(&id, _)| id).collect::<Vec<_>>() {
            self.restore_port(id, machine, window, cx);
        }
    }

    /// Đo tín hiệu mỗi 3 giây, cho tới khi kết nối này đứt.
    fn measure(&mut self, machine: u16, cx: &mut Context<Self>) {
        let Some(client) = self.client_on(machine).map(Arc::downgrade) else { return };
        let key = self.host(machine).and_then(|h| h.remote.as_ref()?.key().map(str::to_owned));
        let task = cx.spawn(async move |this, cx| {
            loop {
                let Some(client) = client.upgrade() else { return };
                let (tx, rx) = async_channel::unbounded();
                let start = Instant::now();
                let hello = Request::Hello { version: x_agents_core::proto::VERSION, far: false };
                let late = tx.clone();
                client.call_then(hello, move |r| drop(tx.try_send(r.map(|_| Some(start.elapsed())))));
                drop(client);
                let timer = cx.background_executor().timer(Duration::from_secs(3));
                let silent = cx.background_executor().timer(Duration::from_secs(3) + lost::SILENT);
                let alarm = cx.background_spawn(async move {
                    timer.await;
                    let _ = late.try_send(Ok(None));
                    silent.await;
                    let _ = late.try_send(Err(String::new()));
                });
                let trip = loop {
                    match rx.recv().await {
                        Ok(Ok(Some(trip))) => break trip,
                        // Quá lâu chưa thấy trả lời: báo ngay, rồi chờ tiếp.
                        Ok(Ok(None)) => {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(host) = this.host_mut(machine) {
                                    host.signal.stuck = true;
                                    cx.notify();
                                }
                            });
                        }
                        // Im quá lâu: gần như chắc là đường này đã chết mà chưa ai báo.
                        Ok(Err(why)) if why.is_empty() => {
                            let _ = this.update(cx, |this, _| this.drop_line(machine));
                            return;
                        }
                        _ => return,
                    }
                };
                drop(alarm);
                let noted = this.update(cx, |this, cx| {
                    if let Some(host) = this.host_mut(machine) {
                        let before = (host.signal.bars(), host.signal.usual().map(|t| t.as_millis()));
                        host.signal.add(trip);
                        host.signal.direct = key.as_deref().and_then(x_agents_meet::is_direct);
                        if before != (host.signal.bars(), host.signal.usual().map(|t| t.as_millis())) {
                            cx.notify();
                        }
                    }
                });
                if noted.is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
        });
        if let Some(host) = self.host_mut(machine) {
            host._measure = Some(task);
        }
    }

    /// Danh sách máy vừa sửa trong Cài đặt: nối máy mới, bỏ máy đã xoá.
    pub(crate) fn machines_changed(
        &mut self,
        all: Vec<Machine>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gone: Vec<u16> = self
            .hosts
            .iter()
            .filter(|h| {
                h.remote.as_ref().is_some_and(|m| {
                    !all.iter().any(|a| a.id == m.id && a.host == m.host && a.fast == m.fast)
                })
            })
            .map(|h| h.id)
            .collect();
        for id in &gone {
            self.forget_machine(*id);
            if let Some(kept) = self.host(*id).and_then(|h| h.kept.as_ref()) {
                kept.give_up();
            }
        }
        self.hosts.retain(|h| !gone.contains(&h.id));
        self.projects.retain(|p| !gone.contains(&machine_of_project(&p.id)));
        self.terms.retain(|id, _| !gone.contains(&machine_of_term(*id)));
        self.views.retain(|id, _| !gone.contains(&machine_of_term(*id)));
        self.chats.retain(|id, _| !gone.contains(&machine_of_term(*id)));
        self.forwards.retain(|(machine, _), _| !gone.contains(machine));
        for machine in all {
            match self.host_mut(machine.id) {
                Some(host) => (host.name, host.remote) = (machine.name.clone(), Some(machine)),
                None => {
                    let id = machine.id;
                    self.hosts.push(Host::new(Some(machine)));
                    self.connect(id, window, cx);
                }
            }
        }
        self.settle(window, cx);
    }

    /// Số lớn nhất từng cấp cho một máy.
    pub(crate) fn last_machine(&self) -> u16 {
        let used = self.layout.places.keys().map(|p| machine_of_path(p));
        self.hosts.iter().map(|h| h.id).chain(used).max().unwrap_or(0)
    }

    /// Thêm máy vừa ghép, bỏ máy không còn ghép. Có đổi thì lưu lại.
    pub(crate) fn with_paired(&self, mut all: Vec<Machine>) -> Vec<Machine> {
        let before = all.clone();
        let peers = &self.meet.peers;
        all.retain(|m| m.key().is_none_or(|key| peers.iter().any(|p| p.id == key)));
        let mut next = before.iter().map(|m| m.id).max().unwrap_or(0).max(self.last_machine());
        for peer in peers {
            match all.iter_mut().find(|m| m.key() == Some(&peer.id)) {
                Some(known) => known.name.clone_from(&peer.name),
                None => {
                    next += 1;
                    all.push(Machine::paired(next, peer.name.clone(), &peer.id));
                }
            }
        }
        if all != before
            && let Err(e) = settings::save_json(&self.paths.machines(), &all)
        {
            eprintln!("Could not save the machine list: {e}");
        }
        all
    }

    pub(crate) fn paired_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = self.with_paired(self.hosts.iter().filter_map(|h| h.remote.clone()).collect());
        self.machines_changed(all, window, cx);
    }

    /// Cập nhật x-agents trên máy đã ghép, trong một terminal ở máy đó để thấy nó chạy tới đâu.
    pub(crate) fn update_there(&mut self, machine: u16, window: &mut Window, cx: &mut Context<Self>) {
        let place =
            self.projects.iter().find(|p| machine_of_project(&p.id) == machine).map(|p| p.path.clone());
        let Some(cwd) = place else {
            let name = self.host(machine).map_or(String::new(), |h| h.name.clone());
            return self.say(t!("Open X Agents on {name} and update it there."), cx);
        };
        if let Some(host) = self.host_mut(machine) {
            host.later = true;
        }
        // Lệnh thứ hai cho trường hợp bản mới đã tải về sẵn mà phần chạy nền chưa đổi.
        let command = Some("x-agents update; x-agents upgrade".to_owned());
        let request = Request::TermOpen { cwd, command, cols: 100, rows: 30 };
        self.ask_on(machine, request, window, cx, move |this, result, window, cx| {
            match result {
                Ok(Reply::Term { term }) => {
                    let (place, id) = (this.place_for(&term), term.id);
                    this.terms.entry(id).or_insert(term);
                    this.put(Slot::Tab, &place, id, None);
                    this.layout.reveal(id);
                }
                Ok(_) => {}
                Err(e) => this.say(e, cx),
            }
            this.settle(window, cx);
        });
    }

    /// Bấm đổi phần chạy nền của máy này: thử giữ terminal trước, không được mới hỏi.
    pub(crate) fn renew_daemon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client_on(0).cloned() else { return };
        let paths = self.paths.clone();
        let done = cx.background_spawn(async move { client.upgrade(&paths, &daemon_exe()).is_ok() });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if done {
                    return;
                }
                match this.terms.values().filter(|t| t.alive && machine_of_term(t.id) == 0).count() {
                    0 => this.ask_on(0, Request::Shutdown { force: true }, window, cx, |_, _, _, _| {}),
                    terms => this.show_dialog(Kind::Restart { machine: 0, terms }, window, cx),
                }
            });
        })
        .detach();
    }

    /// Mở web đang chạy ở cổng `port` ngay trong app. Trình duyệt chạy trên chính máy có cổng đó, nên `localhost` là
    /// đúng nó, không phải đưa cổng về đây.
    pub(crate) fn open_port(&mut self, machine: u16, port: u16, window: &mut Window, cx: &mut Context<Self>) {
        let url = format!("http://localhost:{port}");
        let here = self.layout.selected.as_ref().map(|p| machine_of_path(p));
        if here == Some(machine) && machine != 0 {
            return self.open_here(Some(url), window, cx);
        }
        if here != Some(machine) {
            return self.open_web(machine, Web { scheme: "http", port, rest: String::new() }, window, cx);
        }
        self.open_inside(url, window, cx);
    }

    /// Mở địa chỉ trong app, ở chỗ đang xem: tab của trình duyệt x-agents, chưa cài thì khung xem Chrome.
    pub(crate) fn open_inside(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_menu(window, cx);
        let machine = self.layout.selected.as_ref().map_or(0, |p| machine_of_path(p));
        if self.has_pages(machine, cx) {
            return self.open_page(Some(url), None, true, window, cx);
        }
        self.show_extra(Extra::Web, window, cx);
        self.open_in_chrome_pane(url, cx);
    }

    pub(crate) fn open_web(&mut self, machine: u16, web: Web, window: &mut Window, cx: &mut Context<Self>) {
        let Web { scheme, port, rest } = web;
        self.close_tab_menu(window, cx);
        let place = self.layout.selected.clone().filter(|p| machine_of_path(p) == machine);
        self.with_port(machine, port, window, cx, move |this, local, window, cx| match local {
            Ok(local) => {
                if local != port {
                    let name = this.host(machine).map_or(String::new(), |h| h.name.clone());
                    this.say(t!("Port {port} on {name} is open at localhost:{local} on this machine."), cx);
                }
                this.open_browser(Some(format!("{scheme}://localhost:{local}{rest}")), window, cx);
                if let Some(place) = place {
                    this.bring_others(machine, place, port, window, cx);
                }
            }
            Err(e) => this.say(e, cx),
        });
    }

    /// Cổng thật ở máy kia, khi `port` là cổng mà app đã đặt cho nó ở đây (cổng trùng số đã có chương trình khác dùng).
    pub(crate) fn port_there(&self, machine: u16, port: u16) -> u16 {
        let mut live = self.forwards.iter().filter(|(key, _)| key.0 == machine);
        let known = live.find(|(_, way)| way.local() == port).map(|(key, _)| key.1);
        known.or_else(|| self.layout.brought.get(&port).copied()).unwrap_or(port)
    }

    /// Đưa cổng `port` của máy kia về máy này rồi làm tiếp với cổng ở đây. Đã đưa về rồi thì dùng lại.
    pub(crate) fn with_port(
        &mut self,
        machine: u16,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<u16, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let key = (machine, port);
        self.forwards.retain(|_, f| f.alive());
        let ready = self.forwards.get(&key).map(Way::local);
        let remote = self.host(machine).and_then(|h| h.remote.clone());
        let (Some(remote), None) = (remote, ready) else {
            return then(self, Ok(ready.unwrap_or(port)), window, cx);
        };
        let paths = self.paths.clone();
        let opening = apart(move || Way::open(&paths, &remote, port));
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let local = opened.map(|forward| {
                    let there = forward.local();
                    if there != port {
                        this.layout.brought.insert(there, port);
                    }
                    // Hai trang cùng xin một cổng: ai xong trước thì dùng của người đó.
                    this.forwards.entry(key).or_insert(forward).local()
                });
                then(this, local, window, cx);
            });
        })
        .detach();
    }
}

/// Làm việc phải chờ mạng ở một luồng riêng. Luồng nền của app chỉ có vài cái: hai máy cùng không trả lời là kẹt hết,
/// kéo theo cả đồng hồ đếm ngược.
async fn apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = async_channel::bounded(1);
    let made = std::thread::Builder::new().name("connect".into()).spawn(move || drop(tx.try_send(work())));
    made.map_err(|e| e.to_string())?;
    rx.recv().await.unwrap_or_else(|e| Err(e.to_string()))
}

/// Một đường nữa tới máy đó, để gửi thứ nặng mà phím đang gõ không phải đứng sau nó.
pub(super) fn side_line(paths: &Paths, machine: &Machine) -> Result<Arc<Client>, String> {
    open_line(paths, Some(machine), true, |_| {}).map(|(client, _)| client)
}

fn open_link(
    paths: &Paths,
    remote: Option<&Machine>,
    on: impl FnMut(Incoming) + Send + 'static,
) -> Result<(Arc<Client>, bool), String> {
    open_line(paths, remote, false, on)
}

/// `behind`: đi sau mọi thứ khác đang chạy tới máy đó.
fn open_line(
    paths: &Paths,
    remote: Option<&Machine>,
    behind: bool,
    on: impl FnMut(Incoming) + Send + 'static,
) -> Result<(Arc<Client>, bool), String> {
    if let Some(machine) = remote {
        if let Some(key) = machine.key() {
            let stream = x_agents_meet::office(&visitor(paths), &peer(paths, key)?, behind)?;
            return over(stream, machine.id, on).map(|c| (c, false)).map_err(|e| e.to_string());
        }
        return x_agents_link::connect(paths, machine, on);
    }
    let exe = daemon_exe();
    Client::connect_or_start(paths, &exe, on).map(|c| (c, false)).map_err(|e| e.to_string())
}

fn over(
    stream: os::Stream,
    machine: u16,
    on: impl FnMut(Incoming) + Send + 'static,
) -> std::io::Result<Arc<Client>> {
    let reader = std::io::BufReader::with_capacity(64 * 1024, stream.try_clone()?);
    let end = stream.try_clone()?;
    let close = move || drop(end.shutdown(std::net::Shutdown::Both));
    Client::over(reader, stream, close, Scope { machine }, on)
}

/// Chuyển tin từ máy đó vào app cho tới khi đứt.
async fn pump(
    machine: u16,
    this: &WeakEntity<Root>,
    rx: &async_channel::Receiver<Incoming>,
    cx: &mut AsyncWindowContext,
) {
    while let Ok(first) = rx.recv().await {
        let more = this.update_in(cx, |this, window, cx| {
            let start = Instant::now();
            let mut next = Some(first);
            while let Some(message) = next {
                if !this.receive(machine, message, window, cx) {
                    return false;
                }
                // Đủ một khung hình thì dừng để vẽ, phần còn lại lượt sau.
                next = (start.elapsed() < Duration::from_millis(6)).then(|| rx.try_recv().ok()).flatten();
            }
            true
        });
        if !matches!(more, Ok(true)) {
            return;
        }
        if !rx.is_empty() {
            cx.background_executor().timer(Duration::from_millis(2)).await;
        }
    }
}
