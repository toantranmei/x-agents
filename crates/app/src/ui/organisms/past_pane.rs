//! Các cuộc trò chuyện cũ với agent ở chỗ đang xem. Bấm để mở tiếp, hoặc kéo ra khung bạn muốn.

use crate::ask::{ask, rest};
use crate::layout::Carried;
use crate::root::chat::can_swap;
use crate::ui::atoms::input::Changed;
use crate::ui::atoms::*;
use crate::ui::molecules::Ghost;
use crate::ui::organisms::tab_menu::session_hint;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::fold::fold;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::sessions::Session;

pub enum PastEvent {
    /// Mở tiếp; `true` là bằng chat.
    Open(Session, bool),
    /// Vừa được nhấc lên để kéo.
    Held(Session),
    Close,
}

pub struct PastPane {
    all: Option<Vec<Session>>,
    /// Vị trí trong `all` của những phiên khớp ô tìm.
    shown: Vec<usize>,
    search: Entity<TextInput>,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
    _watch: Task<()>,
}

impl EventEmitter<PastEvent> for PastPane {}

impl PastPane {
    /// `every`: bao lâu hỏi lại một lần. Máy ở xa thì thưa hơn, vì danh sách nặng hơn một lần gõ phím nhiều.
    pub fn new(request: Request, every: Duration, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Tìm phiên cũ", cx));
        let typed = cx.subscribe(&search, |this, _, _: &Changed, cx| this.sift(cx));
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let found = match ask(&client, request.clone()).await {
                    Ok(Reply::Sessions { sessions }) => sessions,
                    _ => Vec::new(),
                };
                let kept = this.update(cx, |this, cx| {
                    if this.all.as_ref() != Some(&found) {
                        this.all = Some(found);
                        this.sift(cx);
                    }
                });
                if kept.is_err() {
                    return;
                }
                rest(every, cx).await;
            }
        });
        let scroll = UniformListScrollHandle::new();
        Self { all: None, shown: Vec::new(), search, scroll, _typed: typed, _watch: watch }
    }

    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus.is_focused(window)
    }

    fn sift(&mut self, cx: &mut Context<Self>) {
        let typed = fold(self.search.read(cx).text().trim());
        let words: Vec<&str> = typed.split_whitespace().collect();
        let fits = |s: &Session| {
            let text =
                fold(&format!("{} {} {}", s.title, s.kind.label(), s.account.as_deref().unwrap_or("")));
            words.iter().all(|w| text.contains(w))
        };
        let all = self.all.iter().flatten().enumerate();
        self.shown = all.filter(|(_, s)| words.is_empty() || fits(s)).map(|(i, _)| i).collect();
        cx.notify();
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.all.as_ref()?.get(*self.shown.get(i)?)?.clone();
        let (go, chat, held) = (session.clone(), session.clone(), session.clone());
        let pane = cx.weak_entity();
        let ghost = SharedString::from(session.title.clone());
        let group = SharedString::from(format!("phien-{i}"));
        let about = SharedString::from(session.title.clone());
        let row = div()
            .id(("phien", i))
            .group(group.clone())
            .w_full()
            .h(px(46.))
            .pl_2()
            .pr_1()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius())
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .tooltip(move |_, cx| cx.new(|_| Hint(about.clone())).into())
            .child(agent_mark(session.kind, 14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(session.title.clone()))
                    .child(note(session_hint(&session)).text_xs().truncate()),
            )
            .when(can_swap(session.kind), |d| {
                d.child(
                    icon_button(format!("phien-chat-{i}"), icon::CHAT, "Mở bằng chat")
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(PastEvent::Open(chat.clone(), true));
                        })),
                )
            })
            .on_drag(Carried::New, move |_, _, _, cx| {
                let _ = pane.update(cx, |_, cx| cx.emit(PastEvent::Held(held.clone())));
                cx.new(|_| Ghost(ghost.clone()))
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(PastEvent::Open(go.clone(), false))));
        Some(row.into_any_element())
    }
}

impl Render for PastPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = match &self.all {
            None => Some("Đang tìm…"),
            Some(all) if all.is_empty() => Some("Chưa có cuộc trò chuyện nào ở đây."),
            Some(_) if self.shown.is_empty() => Some("Không có phiên nào khớp."),
            Some(_) => None,
        };
        let list = uniform_list(
            "phien-cu",
            self.shown.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(34.))
                    .pl_3()
                    .pr_2()
                    .flex()
                    .items_center()
                    .child(note("Phiên cũ").flex_1().text_xs())
                    .child(
                        icon_button("dong-phien", icon::CLOSE, "Đóng danh sách phiên cũ")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PastEvent::Close))),
                    ),
            )
            .child(div().flex_none().px_2().pb_2().child(self.search.clone()))
            .children(empty.map(|text| note(text).px_3().py_2().text_xs()))
            .child(list.track_scroll(&self.scroll).flex_1().min_h_0().px_1())
    }
}
