//! Trang của các bot: trang chung, trang riêng từng bot, và nhóm.
//!
//! Trang chỉ vẽ lại bản sổ mà `Root` đưa cho; mọi thay đổi đều gửi về daemon rồi chờ bản sổ mới.

mod auto;
mod board;
mod items;
mod make;
mod page;
mod room;
mod setup;
mod side;

use crate::ask::ask;
use crate::ui::atoms::*;
use crate::ui::molecules::{CodeInks, Prose, Touch};
use crate::ui::pick;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use x_agents_core::bots::{Act, BotId, Old, Plan, Said, View};
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request, TermId};
use x_agents_lang::t;

/// Trang này nói về ai.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Board,
    Bot(BotId),
    Room(u32),
}

pub enum BotsEvent {
    Say(String),
    Chat(TermId),
    Bot(BotId),
    /// Vừa tạo xong bot này.
    Made(BotId),
    Room(u32),
    Url(String),
    File(PathBuf),
    /// Cho máy này nhận việc, hoặc thôi.
    Lend(u16, bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Work,
    Automations,
    Settings,
}

/// Những gì trang bot chọn được mà sổ của bot không có.
#[derive(Clone, Default)]
pub struct Around {
    /// Tài khoản và lệnh gọi agent tìm được trên máy này.
    pub accounts: Vec<x_agents_core::accounts::Account>,
    /// Máy khác có thể nhận việc: số, tên, địa chỉ.
    pub machines: Vec<(u16, String, String)>,
}

/// Số, tên và thư mục của một dự án.
type Projects = Vec<(String, String, PathBuf)>;

pub struct BotsPane {
    pub focus: FocusHandle,
    page: Page,
    client: Arc<Client>,
    view: Rc<View>,
    projects: Projects,
    /// Tên máy, khi app đang nối nhiều máy.
    whose: String,
    around: Around,
    part: Part,
    visible: bool,
    scroll: ScrollHandle,
    making: Option<make::Making>,
    form: Option<auto::Form>,
    setup: Option<setup::Setup>,
    group: Option<room::Edit>,
    /// Đang xem luồng riêng mở từ bài này; 0 là nhóm chung.
    thread: u32,
    /// Bot của app khác tìm thấy trên máy, và cái đang xem trước khi mang sang.
    olds: Vec<Old>,
    plan: Option<(PathBuf, Plan)>,
    /// Trả lời đang viết dở cho từng việc.
    drafts: HashMap<u32, items::Draft>,
    add: Entity<TextInput>,
    say: Entity<TextArea>,
    /// Mục nào đang mở ra xem.
    open: HashSet<(char, u32)>,
    /// Đang hỏi lại trước khi xoá thứ này.
    sure: Option<(char, u32)>,
    /// Đang chờ daemon trả lời.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BotsEvent> for BotsPane {}

impl BotsPane {
    pub fn new(
        page: Page,
        client: Arc<Client>,
        view: Rc<View>,
        projects: Projects,
        whose: String,
        around: Around,
        cx: &mut Context<Self>,
    ) -> Self {
        let add = cx.new(|cx| TextInput::new(t!("Add something for it to do, then press Enter"), cx));
        let say = cx.new(|cx| TextArea::new(t!("Write to the group. @Name asks that bot to answer"), cx));
        let submit = cx.subscribe(&say, |this, _, event: &area::AreaEvent, cx| {
            if matches!(event, area::AreaEvent::Submit) {
                this.post(cx);
            }
        });
        Self {
            focus: cx.focus_handle(),
            page,
            client,
            view,
            projects,
            whose,
            around,
            thread: 0,
            olds: Vec::new(),
            plan: None,
            part: Part::default(),
            visible: true,
            scroll: ScrollHandle::new(),
            making: None,
            form: None,
            setup: None,
            group: None,
            drafts: HashMap::new(),
            add,
            say,
            open: HashSet::new(),
            sure: None,
            busy: false,
            _subscriptions: vec![submit],
        }
    }

    pub fn set_view(&mut self, view: Rc<View>, cx: &mut Context<Self>) {
        self.drafts.retain(|n, _| view.state.items.iter().any(|i| i.n == *n && i.status.is_open()));
        self.view = view;
        self.seen();
        cx.notify();
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible && !self.visible {
            cx.notify();
        }
        self.visible = visible;
        self.seen();
    }

    /// Đang nhìn trang này thì chuyện mới cũng coi như đã xem.
    fn seen(&self) {
        let Page::Bot(id) = self.page else { return };
        if self.visible && self.view.bot(id).is_some_and(|b| b.seen < self.view.state.event) {
            let request = Request::Bot { act: Box::new(Act::Seen { bot: id }), from: None };
            self.client.call_then(request, |_| {});
        }
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        self.act_then(act, cx, |_, said, cx| {
            if let Said::Term(term) = said {
                cx.emit(BotsEvent::Chat(term));
            }
        });
    }

    fn act_then(
        &mut self,
        act: Act,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Said, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        self.sure = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let reply = ask(&client, Request::Bot { act: Box::new(act), from: None }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match reply {
                    Ok(Reply::Bot { said }) => then(this, said, cx),
                    Ok(_) => {}
                    Err(e) => cx.emit(BotsEvent::Say(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle(&mut self, key: (char, u32), cx: &mut Context<Self>) {
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        cx.notify();
    }

    /// Cuộc chat đang dừng lại xin phép hay hỏi: mở đúng chỗ đó để trả lời.
    fn render_blocked(&self, bot: Option<BotId>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mine = |role: &x_agents_core::bots::Role| match role {
            x_agents_core::bots::Role::Worker(id) => {
                self.view.state.workers.iter().find(|w| w.id == *id).and_then(|w| w.bot)
            }
            role => role.bot(),
        };
        let rows = self.view.chats.iter().filter(|c| !c.asks.is_empty());
        let rows = rows.filter(|c| bot.is_none_or(|b| mine(&c.role) == Some(b)));
        rows.map(|c| {
            let term = c.term;
            let who = mine(&c.role).and_then(|b| self.view.bot(b));
            card()
                .p_3()
                .border_color(Hsla { a: 0.5, ..tokens::calling() })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .children(who.map(|b| crate::ui::molecules::bot_face(b, 20.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(c.asks.clone()))
                                .child(note(page::role_look(&c.role).0).text_xs()),
                        )
                        .child(
                            button(("tra-loi", term as usize), t!("Answer"), Some(tokens::accent()))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Chat(term)))),
                        ),
                )
                .into_any_element()
        })
        .collect()
    }

    /// Nút xoá: bấm lần đầu chỉ hỏi lại, bấm lần nữa mới làm.
    fn danger(
        &self,
        key: (char, u32),
        label: &'static str,
        sure: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let asked = self.sure == Some(key);
        let id = SharedString::from(format!("xoa-{}-{}", key.0, key.1));
        button(id, if asked { sure } else { label }, asked.then(tokens::danger)).on_click(cx.listener(
            move |this, _, _, cx| {
                if this.sure == Some(key) {
                    return this.act(act.clone(), cx);
                }
                this.sure = Some(key);
                cx.notify();
            },
        ))
    }

    /// Chữ do agent viết, theo markdown.
    fn prose(text: &str, number: usize) -> Div {
        let (none, inks, pick) = (HashMap::new(), CodeInks::new(), pick::Pick::default());
        let blocks = crate::markdown::parse_talk(text);
        let quiet = Rc::new(|_: Touch, _: &mut Window, _: &mut App| {});
        let all = blocks.iter().enumerate();
        let all = all.map(|(n, b)| {
            Prose::new((1 << 41) + number * 512 + n.min(511), &none, &inks, &pick, quiet.clone()).block(b)
        });
        div().min_w_0().flex().flex_col().gap_2().children(all.collect::<Vec<_>>())
    }

    fn title(&self, text: &'static str) -> Div {
        div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(strong(text).text_size(px(18.)))
            .when(!self.whose.is_empty(), |d| d.child(note(self.whose.clone())))
    }

    /// Tiêu đề một khối trong trang.
    fn heading(text: impl Into<SharedString>, about: impl Into<SharedString>) -> Div {
        let about = about.into();
        div().pt_3().child(strong(text)).when(!about.is_empty(), |d| d.child(note(about).text_xs()))
    }
}

impl Render for BotsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            _ if self.making.is_some() => self.render_making(cx).into_any_element(),
            Page::Board => self.render_board(cx).into_any_element(),
            Page::Bot(id) => self.render_bot(id, cx).into_any_element(),
            Page::Room(id) => return self.render_room(id, window, cx).into_any_element(),
        };
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(
                div().id("trang-bot").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(
                    div()
                        .w_full()
                        .max_w(px(820.))
                        .mx_auto()
                        .px_5()
                        .pt_4()
                        .pb(px(60.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(body),
                ),
            )
            .into_any_element()
    }
}
