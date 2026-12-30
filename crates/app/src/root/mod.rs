//! Trạng thái của cửa sổ và đường nối với daemon. Các tệp bên cạnh chia theo việc;
//! phần nhìn thấy nằm ở `ui`, và `Render` dưới đây chỉ xếp các vùng vào khung.

use crate::launcher::{self, Item};
use crate::layout::{Axis, Carried, Extra, FONT, Layout, Place, Spot};
use crate::signal::Signal;
use crate::ui::atoms::TextInput;
use crate::ui::atoms::input::Changed;
use crate::ui::molecules::{NoGhost, grab_line};
use crate::ui::organisms::context_menu::ContextMenu;
use crate::ui::organisms::dialog::{Dialog, Kind};
use crate::ui::organisms::settings::SettingsPage;
use crate::ui::organisms::tab_menu::{Side, TabMenu};
use crate::ui::organisms::tab_strip::inner_strip;
use crate::ui::organisms::terminal::{TermEvent, TermView};
use crate::ui::organisms::web_pane::WebPane;
use crate::ui::organisms::window_frame::{own_edges, resize_edges};
use crate::ui::tokens;
use gpui::{prelude::*, *};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_core::agents::{self, Commands};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::fold::fold;
use x_agents_core::paths::{Paths, write_atomic};
use x_agents_core::proto::{Event, Project, Reply, Request, TermId, TermInfo, Worktree, place_of};
use x_agents_core::quick::Quick;
use x_agents_core::remote::Machine;
use x_agents_core::scope::{machine_of, machine_of_path, machine_of_project, machine_of_term, plain};
use x_agents_lang::t;

mod actions;
mod attention;
pub(crate) mod begin;
pub(crate) mod bots;
pub(crate) mod carry;
pub(crate) mod chat;
pub(crate) mod clean;
mod context;
mod dialogs;
pub(crate) mod disk;
pub(crate) mod extras;
pub(crate) mod far;
pub(crate) mod home;
pub(crate) mod jump;
mod layout;
mod links;
pub(crate) mod loads;
mod logins;
mod lost;
mod machines;
pub(crate) mod meet;
mod menu;
mod notice;
mod part;
pub(crate) mod quota;
mod settings;
pub(crate) mod side;
mod tabs;
pub(crate) mod trail;
pub(crate) mod windows;

pub(crate) use attention::{News, news_tint};
use carry::Column;
use extras::ExtraView;
pub(crate) use links::is_page;

actions!(
    x_agents,
    [
        NewTab,
        CloseTerminal,
        SplitRight,
        SplitDown,
        NewWorktree,
        AddProject,
        ToggleSidebar,
        Copy,
        Paste,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ScaleUp,
        ScaleDown,
        ScaleReset,
        FullScreen,
        Minimize,
        HideApp,
        HideOthers,
        NewWindow,
        NextPane,
        PreviousPane,
        NextTab,
        PreviousTab,
        NextPlace,
        PreviousPlace,
        Cancel,
        Confirm,
        NextField,
        NewAgent,
        MenuUp,
        MenuDown,
        OpenSettings,
        ReopenTab,
        RenameTab,
        ZoomPane,
        EvenPanes,
        TabLeft,
        TabRight,
        RecentTab,
        RecentTabBack,
        PlaceBack,
        PlaceForward,
        PopOut,
        ShowPast,
        ShowChanges,
        ShowWeb,
        ShowHistory,
        FindInFiles,
        SwitchBranch,
        PinTab,
        FindText,
        FindNext,
        FindPrevious,
        Jump,
        ToggleTree,
        CleanUp,
        ShowBots,
        ClearTerminal,
        SelectAll,
        ToggleItem,
        Quit
    ]
);

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = x_agents, no_json)]
pub struct GoToTab {
    pub index: usize,
}

/// Số terminal đang khuất vẫn được cập nhật, để chuyển qua lại không phải chờ.
const KEEP_WARM: usize = 6;

/// Kết thúc nhanh hơn mức này thì gần như chắc là lỗi: giữ lại cho người dùng đọc.
const FAILED_FAST: Duration = Duration::from_secs(2);

pub(crate) enum Link {
    Connecting,
    Ready(Arc<Client>),
    Lost(String),
}

/// Một máy app đang nối tới. Đứng đầu danh sách luôn là máy này.
pub(crate) struct Host {
    pub id: u16,
    pub name: String,
    /// `None` là máy này.
    pub remote: Option<Machine>,
    pub link: Link,
    /// Daemon đang chạy là bản build khác app.
    pub stale: bool,
    /// Máy đã ghép đang chạy bản cũ hơn máy này.
    pub outdated: bool,
    /// Đang đi đường UDP.
    pub fast: bool,
    pub signal: Signal,
    /// Người dùng đã bảo để việc khởi động lại phần chạy nền lúc khác.
    pub later: bool,
    /// Số lần nối hỏng liên tiếp, để thử thưa dần.
    pub failed: u32,
    /// Đang mất kết nối.
    pub down: Option<lost::Down>,
    _clock: Option<Task<()>>,
    /// Đang đo tín hiệu của lần nối này.
    _measure: Option<Task<()>>,
    /// Các ô giữ cái này để hỏi daemon. Nối lại thì vẫn là nó.
    kept: Option<Arc<Client>>,
    /// Bỏ đi thì vòng nối dừng.
    pub _loop: Option<Task<()>>,
}

impl Host {
    pub fn new(remote: Option<Machine>) -> Self {
        let (id, name) = remote.as_ref().map_or((0, t!("This machine").into()), |m| (m.id, m.name.clone()));
        Self {
            id,
            name,
            remote,
            link: Link::Connecting,
            stale: false,
            outdated: false,
            fast: false,
            signal: Signal::default(),
            later: false,
            failed: 0,
            down: None,
            _clock: None,
            _measure: None,
            kept: None,
            _loop: None,
        }
    }

    pub fn client(&self) -> Option<&Arc<Client>> {
        match &self.link {
            Link::Ready(client) => Some(client),
            _ => None,
        }
    }
}

/// Terminal vừa mở thì đặt vào đâu.
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Tab,
    Split(TermId, Axis),
    /// Nơi vừa được kéo tới.
    At(Spot),
}

/// Chỗ, tab đang mở, số tab, bề rộng hàng tab.
type TabView = (Option<PathBuf>, usize, usize, Pixels);

/// Hàng tab của một nhóm đang cuộn tới đâu.
#[derive(Default)]
pub(crate) struct Strip {
    pub scroll: ScrollHandle,
    pub shown: Option<TabView>,
}

pub struct Root {
    pub(crate) paths: Paths,
    pub(crate) hosts: Vec<Host>,
    /// Cổng của máy khác đang đưa về máy này.
    pub(crate) forwards: HashMap<(u16, u16), machines::Way>,
    pub(crate) projects: Vec<Project>,
    pub(crate) terms: BTreeMap<TermId, TermInfo>,
    pub(crate) opened: HashMap<TermId, Instant>,
    pub(crate) views: HashMap<TermId, (Entity<TermView>, [Subscription; 2])>,
    pub(crate) chats: chat::Chats,
    /// Mới xem gần đây nhất đứng đầu.
    pub(crate) recent: Vec<TermId>,
    /// Những ô đang hiện ở lần đổi bố cục trước.
    pub(crate) on_screen: Vec<TermId>,
    pub(crate) layout: Layout,
    pub(crate) saved: Layout,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) notice: Option<notice::Notice>,
    pub(crate) loads: HashMap<u16, x_agents_core::load::Load>,
    pub(crate) load_panel: Option<loads::LoadPanel>,
    /// Đang hỏi máy nào.
    pub(crate) load_watch: Option<(u16, Task<()>)>,
    /// Terminal vừa kêu chuông mà bạn chưa xem.
    pub(crate) calling: HashSet<TermId>,
    pub(crate) id: WindowId,
    /// Phần chung với các cửa sổ khác ở lần báo gần nhất.
    pub(crate) common: Layout,
    /// Chỗ hiện ở cửa sổ này sau lần đổi gần nhất.
    pub(crate) shown: windows::View,
    /// Hẹn giờ lưu cỡ cửa sổ.
    pub(crate) moving: Option<Task<()>>,
    parts: Option<part::Parts>,
    /// Cửa sổ hẹp: cột dự án đang trượt ra đè lên vùng làm việc.
    pub(crate) peek: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) search: Entity<TextInput>,
    /// Đang giữ chuột trên thanh trên cùng: rê đi là kéo cửa sổ.
    pub(crate) grabbing: bool,
    pub(crate) _searching: Subscription,
    _plugins: Subscription,
    pub(crate) menu: Option<TabMenu>,
    pub(crate) strips: RefCell<HashMap<u64, Strip>>,
    /// Đang kéo gì và sẽ thả vào đâu.
    pub(crate) aim: Option<(Carried, Spot)>,
    /// Thứ đang nằm trên con trỏ, kể cả khi đã ra ngoài cửa sổ.
    pub(crate) held: Option<Carried>,
    /// Phiên cũ đang được kéo ra.
    pub(crate) lifted: Option<x_agents_core::sessions::Session>,
    /// Ô vừa dùng, mới nhất đứng trước.
    pub(crate) trail: Vec<TermId>,
    pub(crate) steps: trail::Steps,
    pub(crate) switcher: Option<trail::Switcher>,
    pub(crate) past: Option<side::Past>,
    /// Đang kéo đổi cỡ, chưa lưu.
    pub(crate) resizing: bool,
    /// Menu chuột phải đang mở.
    pub(crate) context: Option<ContextMenu>,
    pub(crate) commands: Commands,
    pub(crate) settings: Option<SettingsPage>,
    /// Hẹn giờ khởi động sẵn shell; đổi chỗ thì hẹn lại từ đầu.
    pub(crate) warming: Option<Task<()>>,
    pub(crate) closed: Vec<tabs::Closed>,
    pub(crate) renaming: Option<tabs::Renaming>,
    pub(crate) find: Option<tabs::Find>,
    pub(crate) quick: Vec<Quick>,
    pub(crate) extras: HashMap<TermId, (extras::ExtraView, Vec<Subscription>)>,
    pub(crate) jump: Option<jump::Palette>,
    /// Bot của từng máy.
    pub(crate) bots: HashMap<u16, bots::Known>,
    pub(crate) clean: Option<clean::CleanPage>,
    /// Trình duyệt của từng máy.
    pub(crate) webs: HashMap<u16, x_agents_core::web::WebState>,
    pub(crate) plugins: Option<crate::ui::organisms::plugins::PluginsPage>,
    /// Chỗ trống của ổ ở từng máy.
    pub(crate) volumes: HashMap<u16, x_agents_core::disk::Volume>,
    volume_watch: HashMap<u16, Task<()>>,
    /// Đang gỡ hay xoá gì ở từng máy. Nằm ngoài trang Ổ đĩa, để đóng trang rồi mở lại vẫn thấy.
    leaving: HashMap<u16, disk::Leaving>,
    pub(crate) newest: logins::Newest,
    pub(crate) tree: Option<side::Tree>,
    pub(crate) meet: meet::Meet,
    /// Hạn mức agent của từng máy.
    pub(crate) usage: HashMap<u16, Vec<x_agents_core::usage::Account>>,
    /// Lần gần nhất hỏi thẳng Claude về một tài khoản.
    pub(crate) quota_asked: HashMap<(u16, Option<PathBuf>), u64>,
    pub(crate) quota_panel: Option<quota::QuotaPanel>,
    /// Agent đang được xem đủ mọi agent con ở cột trái.
    pub(crate) unfolded: HashSet<TermId>,
    /// Agent có trên từng máy.
    pub(crate) found: HashMap<u16, begin::Found>,
    /// Dấu của lần ghi nhớ gần nhất về từng máy khác.
    pub(crate) noted: HashMap<u16, u64>,
    pub(crate) starter: begin::Starter,
    /// Con trỏ khi vùng làm việc trống, để chọn việc bằng phím.
    pub(crate) start: FocusHandle,
    pub(crate) welcome: Option<begin::Welcome>,
    pub(crate) _activation: Subscription,
    _appearance: Subscription,
    _bounds: Subscription,
}

impl Root {
    pub(crate) fn new(paths: Paths, layout: Layout, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let commands = Commands::load(&paths.agents());
        let quick = Quick::load(&paths.quick());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search = cx.new(|cx| TextInput::new(t!("Search"), cx).bare());
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if let Some(id) = this.layout.focused().filter(|_| window.is_window_active())
                && this.calling.remove(&id)
            {
                cx.notify();
            }
            if window.is_window_active() {
                this.hurry(window, cx);
            }
        });
        let appearance = cx.observe_window_appearance(window, |this, window, cx| this.use_theme(window, cx));
        // Cho số phút trong danh sách agent tự nhích; không có agent thì không vẽ gì.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(15)).await;
                let tick = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    let busy =
                        this.terms.values().filter(|t| t.agent.is_some()).map(|t| machine_of_term(t.id));
                    let busy: HashSet<u16> = busy.collect();
                    if !busy.is_empty() {
                        cx.notify();
                    }
                    for machine in busy {
                        this.ask_usage(machine, window, cx);
                    }
                    if windows::is_first(window.window_handle().window_id()) {
                        this.note_machines();
                    }
                };
                if this.update_in(cx, tick).is_err() {
                    return;
                }
            }
        })
        .detach();
        let searching = cx.subscribe(&search, |_, _, _: &Changed, cx| cx.notify());
        let root = cx.weak_entity();
        let plugin_news = crate::plugins::on_change(cx, move |news, cx| {
            let _ = root.update(cx, |this, cx| this.plugin_changed(news, cx));
        });
        let mut this = Self {
            meet: meet::Meet::load(&paths),
            paths,
            hosts: vec![Host::new(None)],
            forwards: HashMap::new(),
            projects: Vec::new(),
            terms: BTreeMap::new(),
            opened: HashMap::new(),
            views: HashMap::new(),
            chats: HashMap::new(),
            recent: Vec::new(),
            on_screen: Vec::new(),
            saved: layout.clone(),
            dialog: None,
            notice: None,
            loads: HashMap::new(),
            load_panel: None,
            load_watch: None,
            calling: HashSet::new(),
            id: window.window_handle().window_id(),
            common: layout.common(),
            shown: (None, None),
            moving: None,
            parts: None,
            peek: false,
            focus,
            search,
            grabbing: false,
            _searching: searching,
            _plugins: plugin_news,
            menu: None,
            strips: RefCell::default(),
            aim: None,
            held: None,
            lifted: None,
            trail: Vec::new(),
            steps: trail::Steps::default(),
            switcher: None,
            past: None,
            resizing: false,
            context: None,
            commands,
            settings: None,
            warming: None,
            closed: Vec::new(),
            renaming: None,
            find: None,
            quick,
            extras: HashMap::new(),
            jump: None,
            bots: HashMap::new(),
            clean: None,
            plugins: None,
            webs: HashMap::new(),
            volumes: HashMap::new(),
            volume_watch: HashMap::new(),
            leaving: HashMap::new(),
            newest: logins::Newest::default(),
            tree: None,
            usage: HashMap::new(),
            quota_asked: HashMap::new(),
            quota_panel: None,
            unfolded: HashSet::new(),
            found: HashMap::new(),
            noted: HashMap::new(),
            starter: begin::Starter::default(),
            start: cx.focus_handle(),
            welcome: None,
            _activation: activation,
            _appearance: appearance,
            _bounds: cx.observe_window_bounds(window, Self::window_moved),
            layout,
        };
        this.use_sizes(window, cx);
        this.use_theme(window, cx);
        for machine in this.with_paired(Machine::load(&this.paths.machines())) {
            this.recall_machine(machine.id);
            this.hosts.push(Host::new(Some(machine)));
        }
        for id in this.hosts.iter().map(|h| h.id).collect::<Vec<_>>() {
            this.connect(id, window, cx);
        }
        this
    }

    /// Trả về `false` khi kết nối đã đứt.
    pub(crate) fn receive(
        &mut self,
        machine: u16,
        message: Incoming,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match message {
            Incoming::Data(id, bytes) => self.with_view(id, cx, |v, cx| v.feed(&bytes, cx)),
            Incoming::Picture(jpeg) => self.web_picture(machine, jpeg, cx),
            Incoming::Closed => {
                if let Some(host) = self.host_mut(machine) {
                    host.link = Link::Lost(t!("connection lost, reconnecting…").into());
                    host.signal.clear();
                    host._measure = None;
                }
                self.went_down(machine, cx);
                cx.notify();
                return false;
            }
            Incoming::Event(event) => match event {
                Event::Chat { term, changes } => {
                    if let Some((pane, _)) = self.chats.get(&term) {
                        pane.clone().update(cx, |p, cx| p.receive(changes, cx));
                    }
                }
                Event::TermReset { term, cols, rows } => {
                    self.with_view(term, cx, |v, cx| v.reset(cols, rows, cx));
                }
                Event::TermOpened { term } => {
                    self.opened.insert(term.id, Instant::now());
                    self.terms.insert(term.id, term);
                    self.settle(window, cx);
                }
                Event::TermChanged { term } => {
                    self.with_view(term.id, cx, |v, cx| v.resized(term.cols, term.rows, cx));
                    let old = self.terms.insert(term.id, term.clone());
                    self.agent_moved(old.and_then(|t| t.agent), &term, window, cx);
                    cx.notify();
                }
                Event::TermExited { term, .. } => {
                    if let Some(info) = self.terms.get_mut(&term) {
                        info.alive = false;
                    }
                    if self.opened.get(&term).is_some_and(|at| at.elapsed() < FAILED_FAST) {
                        self.with_view(term, cx, TermView::set_exited);
                    } else {
                        self.send(Request::TermClose { term });
                    }
                    cx.notify();
                }
                Event::TermClosed { term } => self.term_gone(term, window, cx),
                Event::TermBell { term } => {
                    // Agent có hook đã báo rõ hơn tiếng chuông.
                    let told = self.terms.get(&term).and_then(|t| t.agent.as_ref()).is_some_and(|a| a.hooked);
                    if told {
                        return true;
                    }
                    if !windows::watched(term, cx) {
                        self.calling.insert(term);
                        cx.notify();
                    }
                }
                Event::TermPictures { term, pictures } => {
                    self.with_view(term, cx, |v, cx| v.add_pictures(pictures, cx));
                }
                Event::TermCopy { term, text } => {
                    // Chỉ terminal đang dùng mới được ghi clipboard.
                    if self.layout.focused() == Some(term) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                }
                Event::WebChanged { state } => self.web_changed(machine, state, window, cx),
                Event::BotsChanged => self.look_at_bots(machine, window, cx),
                Event::ProjectsChanged => self.reload_projects(machine, window, cx),
                Event::Cloning { text, .. } => self.clone_told(text, cx),
            },
        }
        true
    }

    pub(crate) fn with_view(
        &self,
        id: TermId,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut TermView, &mut Context<TermView>),
    ) {
        if let Some((view, _)) = self.views.get(&id) {
            view.update(cx, f);
        }
    }

    pub(crate) fn host(&self, id: u16) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == id)
    }

    pub(crate) fn host_mut(&mut self, id: u16) -> Option<&mut Host> {
        self.hosts.iter_mut().find(|h| h.id == id)
    }

    pub(crate) fn client_on(&self, machine: u16) -> Option<&Arc<Client>> {
        self.host(machine)?.client()
    }

    /// Đường tới máy mà yêu cầu này nhắc đến; không nhắc máy nào là máy này.
    pub(crate) fn client_for(&self, request: &Request) -> Option<&Arc<Client>> {
        self.client_on(machine_of(request).unwrap_or(0))
    }

    /// Gửi mà không cần biết kết quả: mọi thay đổi đều quay lại dưới dạng sự kiện.
    pub(crate) fn send(&self, request: Request) {
        if let Some(client) = self.client_for(&request) {
            client.call_then(request, |_| {});
        }
    }

    pub(crate) fn ask(
        &mut self,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Reply, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let machine = machine_of(&request).unwrap_or(0);
        self.ask_on(machine, request, window, cx, then);
    }

    /// Như `ask`, cho yêu cầu không nhắc tới thứ gì để biết là của máy nào.
    pub(crate) fn ask_on(
        &mut self,
        machine: u16,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Reply, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(client) = self.client_on(machine).cloned() else {
            let name = self.host(machine).map_or(t!("that machine"), |h| h.name.as_str());
            let why = if machine == 0 {
                t!("Not connected to the daemon yet").into()
            } else {
                t!("Not connected to {name} yet")
            };
            return then(self, Err(why), window, cx);
        };
        let (tx, rx) = async_channel::bounded(1);
        client.call_then(request, move |result| drop(tx.try_send(result)));
        cx.spawn_in(window, async move |this, cx| {
            let result =
                rx.recv().await.unwrap_or_else(|_| Err(t!("Lost the connection to the daemon").into()));
            let _ = this.update_in(cx, |this, window, cx| then(this, result, window, cx));
        })
        .detach();
    }
}

impl Root {
    /// Các nhóm tab đang có và chiều cao hàng tab của chúng. Chưa mở gì thì vẫn có hàng trống số 0.
    fn strip_heights(&self) -> Vec<(u64, Pixels)> {
        let Some(place) = self.layout.current() else { return vec![(0, tokens::bar())] };
        let height = |id| match place.area().edges(id) {
            Some(edges) if !edges.top => inner_strip(),
            _ => tokens::bar(),
        };
        place.area().terms().into_iter().map(|id| (id, height(id))).collect()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Hộp thoại đang mở thì phím tắt phía sau không được làm gì.
        let page = self.settings.is_some()
            || self.clean.is_some()
            || self.plugins.is_some()
            || self.welcome.is_some();
        let free = self.dialog.is_none()
            && self.menu.is_none()
            && self.context.is_none()
            && self.jump.is_none()
            && self.load_panel.is_none()
            && !page;
        let items = self.tab_menu_items(cx);
        let strips = self.strip_heights();
        self.strips.borrow_mut().retain(|id, _| strips.iter().any(|(own, _)| own == id));
        let side_width = tokens::px(self.layout.side_width);
        let tree_width = tokens::px(self.layout.tree_width);
        let parts = self.parts.get_or_insert_with(|| part::Parts::new(cx));
        let (sidebar, status) = (parts.sidebar(side_width), parts.status());
        let strips = parts.strips(&strips, cx);
        let side_open = self.side_open(window) && self.settings.is_none() && self.welcome.is_none();
        let working = !page;
        let docked = self.tree_docked(window);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(tokens::frame())
            .text_color(tokens::text())
            .text_size(tokens::px(13.))
            .line_height(relative(1.45))
            .track_focus(&self.focus)
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Column>, window, cx| {
                this.drag_column(*e.drag(cx), e.event.position.x, window, cx);
            }))
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Carried>, _, cx| {
                this.held = Some(*e.drag(cx));
            }))
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, window, cx| {
                this.settle_switch(&e.modifiers, window, cx);
            }))
            // Hai chỗ này gộp lại mới bắt được mọi lần nhả chuột, kể cả ngoài cửa sổ.
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.let_go(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.let_go(window, cx)))
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key != "escape" {
                    return;
                }
                if cx.has_active_drag() {
                    this.give_up_drag(window, cx);
                } else if this.switcher.is_some() && this.cancel_switch(cx) {
                    cx.stop_propagation();
                }
            }))
            // Gắn ở đây chứ không ở riêng tấm giữa: bấm chuột vào cột trái rồi thì mũi tên vẫn phải chạy.
            .when(free && !self.layout.current().is_some_and(|p| p.tab().is_some()), |d| {
                d.key_context("Starter")
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step_start(-1, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step_start(1, cx)))
                    .on_action(cx.listener(Self::confirm_start))
            })
            .when(free, |d| {
                d.on_action(cx.listener(|this, _: &NewTab, w, cx| this.open(Slot::Tab, None, w, cx)))
                    .on_action(cx.listener(|this, _: &NewAgent, w, cx| match this.main_agent() {
                        Some(kind) => this.open_agent(kind, w, cx),
                        None => this.open_settings(w, cx),
                    }))
                    .on_action(cx.listener(|this, _: &SplitRight, w, cx| this.split(Axis::Row, w, cx)))
                    .on_action(cx.listener(|this, _: &SplitDown, w, cx| this.split(Axis::Column, w, cx)))
                    .on_action(cx.listener(|this, _: &CloseTerminal, w, cx| {
                        let Some(tab) = this.layout.current().and_then(|p| p.tab()) else { return };
                        // Ghim là để khỏi đóng nhầm; tab chia ô thì đóng bớt một ô vẫn được.
                        if tab.pinned && tab.pane.terms().len() == 1 {
                            return this.say(t!("This tab is pinned. Unpin it before closing."), cx);
                        }
                        this.close(tab.focus, w, cx);
                    }))
                    .on_action(cx.listener(|this, _: &AddProject, w, cx| this.add_project(w, cx)))
                    .on_action(cx.listener(|this, _: &NewWorktree, w, cx| {
                        if let Some(id) = this.selected_project().map(|p| p.id.clone()) {
                            this.new_worktree(&id, w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ToggleSidebar, w, cx| {
                        this.toggle_sidebar(w, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NewWindow, w, cx| {
                        if let Some(place) = this.layout.selected.clone() {
                            this.move_to_window(place, w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ScaleUp, w, cx| this.zoom_here(1, w, cx)))
                    .on_action(cx.listener(|this, _: &ScaleDown, w, cx| this.zoom_here(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &ScaleReset, w, cx| this.zoom_here(0, w, cx)))
                    .on_action(|_: &FullScreen, w, _| w.toggle_fullscreen())
                    .on_action(|_: &Minimize, w, _| w.minimize_window())
                    .on_action(cx.listener(|this, _: &Jump, w, cx| this.open_jump(w, cx)))
                    .on_action(cx.listener(|this, _: &ToggleTree, w, cx| this.toggle_tree(w, cx)))
                    .on_action(
                        cx.listener(|this, _: &CleanUp, w, cx| this.open_clean(disk::Tab::Overview, w, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &ShowBots, w, cx| this.open_board(this.bots_here(), w, cx)),
                    )
                    .on_action(cx.listener(|this, _: &OpenSettings, w, cx| this.open_settings(w, cx)))
                    .on_action(cx.listener(|this, _: &ReopenTab, w, cx| this.reopen_tab(w, cx)))
                    .on_action(cx.listener(|this, _: &RenameTab, w, cx| {
                        if let Some(focus) = this.layout.focused() {
                            this.start_rename(focus, w, cx);
                        }
                    }))
                    .on_action(
                        cx.listener(|this, _: &ShowChanges, w, cx| this.show_extra(Extra::Changes, w, cx)),
                    )
                    .on_action(cx.listener(|this, _: &ShowHistory, w, cx| {
                        this.show_extra(Extra::History { file: None }, w, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FindInFiles, w, cx| this.find_in_files(w, cx)))
                    .on_action(cx.listener(|this, _: &SwitchBranch, w, cx| this.open_branches(w, cx)))
                    .on_action(cx.listener(|this, _: &PinTab, w, cx| {
                        if let Some((group, index)) =
                            this.layout.current().map(|p| (p.focus(), p.group().active))
                        {
                            this.layout.pin_tab(group, index);
                            this.changed(w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ShowWeb, w, cx| this.show_web(w, cx)))
                    .on_action(cx.listener(|this, _: &EvenPanes, w, cx| {
                        this.layout.even_panes();
                        this.changed(w, cx);
                    }))
                    .on_action(cx.listener(|this, _: &RecentTab, w, cx| this.switch_tab(1, w, cx)))
                    .on_action(cx.listener(|this, _: &RecentTabBack, w, cx| this.switch_tab(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &PlaceBack, w, cx| this.walk(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &PlaceForward, w, cx| this.walk(1, w, cx)))
                    .on_action(cx.listener(|this, _: &PopOut, w, cx| {
                        if let Some(focus) = this.layout.focused() {
                            this.pop_out(Carried::Tab(focus), None, w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ShowPast, w, cx| this.toggle_column(true, w, cx)))
                    .on_action(cx.listener(|this, _: &TabLeft, w, cx| this.shift_tab(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &TabRight, w, cx| this.shift_tab(1, w, cx)))
                    .on_action(cx.listener(|this, _: &ZoomPane, w, cx| this.toggle_zoom(w, cx)))
                    .on_action(cx.listener(|this, _: &FindText, w, cx| this.open_find(w, cx)))
                    .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(false, cx)))
                    .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(true, cx)))
                    .on_action(cx.listener(|this, _: &NextTab, w, cx| this.move_tab(1, w, cx)))
                    .on_action(cx.listener(|this, _: &PreviousTab, w, cx| this.move_tab(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &NextPane, w, cx| this.move_pane(1, w, cx)))
                    .on_action(cx.listener(|this, _: &PreviousPane, w, cx| this.move_pane(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &NextPlace, w, cx| this.move_place(1, w, cx)))
                    .on_action(cx.listener(|this, _: &PreviousPlace, w, cx| this.move_place(-1, w, cx)))
                    .on_action(cx.listener(|this, go: &GoToTab, w, cx| {
                        let group = this.layout.current_mut().map(Place::group_mut);
                        if let Some(group) = group.filter(|g| go.index < g.tabs.len()) {
                            group.active = go.index;
                            this.changed(w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ZoomIn, w, cx| this.zoom_app(1, w, cx)))
                    .on_action(cx.listener(|this, _: &ZoomOut, w, cx| this.zoom_app(-1, w, cx)))
                    .on_action(cx.listener(|this, _: &ZoomReset, w, cx| this.zoom_app(0, w, cx)))
                    .on_action(cx.listener(|this, _: &Copy, _, cx| {
                        let Some(id) = this.layout.focused() else { return };
                        if let Some((ExtraView::Web(web), _)) = this.extras.get(&id) {
                            return web.clone().update(cx, |v, cx| v.copy(cx));
                        }
                        this.with_view(id, cx, |v, cx| v.copy(cx));
                    }))
                    .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                        if let Some(id) = this.layout.focused() {
                            this.with_view(id, cx, TermView::select_all);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ClearTerminal, _, _| {
                        if let Some(term) = this.layout.focused().filter(|id| this.views.contains_key(id)) {
                            this.send(Request::TermClear { term });
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Paste, _, cx| {
                        let Some(id) = this.layout.focused() else { return };
                        if let Some((ExtraView::Web(web), _)) = this.extras.get(&id) {
                            return web.clone().update(cx, WebPane::paste);
                        }
                        this.with_view(id, cx, TermView::paste);
                    }))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .children(self.settings.as_ref().map(|page| self.render_settings_nav(page, window, cx)))
                    .when(side_open, |d| {
                        d.child(sidebar).on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                            // Thả thư mục ra ngoài terminal nghĩa là thêm dự án.
                            for path in files.paths().iter().filter(|p| p.is_dir()) {
                                this.add_folder(path.clone(), window, cx);
                            }
                        }))
                    })
                    .child(
                        // Vùng làm việc là một tấm tối đặt lên khung.
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(tokens::base())
                            .border_b_1()
                            .border_color(tokens::line())
                            .when(
                                self.welcome.is_none() && (self.side_open(window) || self.settings.is_some()),
                                |d| d.border_l_1().rounded_bl(tokens::radius_large()),
                            )
                            .overflow_hidden()
                            .map(|d| match (&self.settings, &self.clean) {
                                _ if self.welcome.is_some() => d.child(self.render_welcome(window, cx)),
                                (Some(page), _) => d.child(self.render_settings(page, window, cx)),
                                (None, Some(page)) => d.child(self.render_clean(page, window, cx)),
                                (None, None) if self.plugins.is_some() => d.children(
                                    self.plugins.as_ref().map(|p| self.render_plugins(p, window, cx)),
                                ),
                                (None, None) => d.child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .relative()
                                        .flex()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .child(self.render_work(strips, cx)),
                                        )
                                        .children(self.side_view().map(|view| {
                                            let view = div().flex_1().min_h_0().child(view);
                                            div()
                                                .flex_none()
                                                .w(tree_width)
                                                .flex()
                                                .flex_col()
                                                .border_l_1()
                                                .border_color(tokens::line())
                                                .map(|d| match docked {
                                                    true => d.h_full().child(self.tree_bar(window, cx)),
                                                    // Hết chỗ thì đè lên trên, đừng bóp vùng làm việc.
                                                    false => d
                                                        .absolute()
                                                        .top(tokens::bar())
                                                        .bottom_0()
                                                        .right_0()
                                                        .occlude()
                                                        .bg(tokens::base())
                                                        .shadow_lg(),
                                                })
                                                .child(view)
                                        })),
                                ),
                            })
                            .relative()
                            .children(self.render_lost(cx))
                            .children(self.render_fresh(cx).map(|card| {
                                div().absolute().bottom(tokens::px(12.)).right(tokens::px(12.)).child(card)
                            }))
                            .children(self.render_notice(cx).map(|card| {
                                div()
                                    .absolute()
                                    .top(tokens::bar() + tokens::px(8.))
                                    .right(tokens::px(12.))
                                    .child(card)
                            })),
                    )
                    .children(side_open.then(|| {
                        grab_line("keo-cot-trai", true)
                            .left(side_width - px(4.))
                            .on_drag(Column::Sidebar, |_, _, _, cx| cx.new(|_| NoGhost))
                            .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                                if e.click_count() == 2 {
                                    this.layout.set_side_width(Layout::default().side_width);
                                    this.changed(window, cx);
                                }
                            }))
                    }))
                    .children((working && self.side_view().is_some()).then(|| {
                        grab_line("keo-cay", true)
                            .right(tree_width - px(4.))
                            .on_drag(Column::Tree, |_, _, _, cx| cx.new(|_| NoGhost))
                            .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                                if e.click_count() == 2 {
                                    this.layout.set_tree_width(Layout::default().tree_width);
                                    this.changed(window, cx);
                                }
                            }))
                    })),
            )
            .when(self.welcome.is_none(), |d| d.child(status))
            .when(own_edges(window), |d| d.border_1().border_color(tokens::line()).children(resize_edges()))
            .children(
                (self.peek && self.settings.is_none() && self.welcome.is_none() && self.narrow(window))
                    .then(|| self.drawer(window, cx)),
            )
            .children(self.load_panel.as_ref().map(|p| self.render_loads(p, window, cx)))
            .children(self.quota_panel.as_ref().map(|p| self.render_quota(p, window, cx)))
            .children(self.menu.as_ref().map(|m| m.render(&items, window, cx)))
            .children(self.context.as_ref().map(|m| m.render(window, cx)))
            .children(self.jump.as_ref().map(|j| self.render_jump(j, window, cx)))
            .children(self.switcher.as_ref().filter(|s| s.shown).map(|s| self.render_switcher(s, window, cx)))
            .children(self.dialog.as_ref().map(|d| d.render(window, cx)))
    }
}

/// Worktree cần hiện khi đang tìm `wanted`; `None` là ẩn cả dự án.
pub(crate) fn shown_trees<'a>(p: &'a Project, wanted: &str) -> Option<Vec<&'a Worktree>> {
    if fold(&p.name).contains(wanted) {
        return Some(p.worktrees.iter().collect());
    }
    let trees: Vec<_> = p.worktrees.iter().filter(|w| fold(&branch_name(w)).contains(wanted)).collect();
    (!trees.is_empty()).then_some(trees)
}

pub(crate) fn branch_name(w: &Worktree) -> String {
    w.branch.clone().unwrap_or_else(|| format!("commit {}", w.head.get(..8).unwrap_or(&w.head)))
}

pub(crate) fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

pub(crate) fn turn(now: usize, len: usize, by: isize) -> usize {
    if len == 0 { 0 } else { (now as isize + by).rem_euclid(len as isize) as usize }
}
