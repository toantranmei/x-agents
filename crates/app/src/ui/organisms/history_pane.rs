//! Lịch sử commit của cả kho hoặc của một file: chọn commit, chọn file trong đó, xem diff.

use crate::ask::{ask, rest};
use crate::code::Code;
use crate::diff;
use crate::launcher::ago;
use crate::root::{MenuDown, MenuUp, turn};
use crate::ui::atoms::*;
use crate::ui::molecules::change_mark;
use crate::ui::organisms::code_view::{CodeMenu, CodeView};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::history::{Detail, Entry, PAGE};
use x_agents_core::proto::{Change, Reply, Request};
use x_agents_lang::t;

pub enum HistoryEvent {
    /// Bấm chuột phải vào một commit.
    Menu {
        entry: Entry,
        at: Point<Pixels>,
    },
    /// Bấm chuột phải vào một file của commit.
    File {
        path: String,
        at: Point<Pixels>,
    },
    Code(PathBuf, CodeMenu),
}

pub struct HistoryPane {
    pub focus: FocusHandle,
    place: PathBuf,
    file: Option<String>,
    client: Arc<Client>,
    entries: Vec<Entry>,
    /// Đã tới commit đầu tiên của kho.
    done: bool,
    fetching: bool,
    loaded: bool,
    error: Option<String>,
    chosen: Option<String>,
    detail: Option<Detail>,
    path: Option<String>,
    code: Entity<CodeView>,
    pub visible: bool,
    scroll: UniformListScrollHandle,
    /// Chọn cái khác thì việc cũ bị bỏ.
    looking: Option<Task<()>>,
    reading: Option<Task<()>>,
    _watch: Task<()>,
    _menu: Subscription,
}

impl EventEmitter<HistoryEvent> for HistoryPane {}

impl HistoryPane {
    pub fn new(place: PathBuf, file: Option<String>, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let Ok(visible) = this.read_with(cx, |this, _| this.visible) else { return };
                if visible {
                    top(&this, cx).await;
                }
                rest(Duration::from_secs(3), cx).await;
            }
        });
        let code = cx.new(|cx| CodeView::new(true, cx));
        let menu = cx.subscribe(&code, |this, _, menu: &CodeMenu, cx| {
            if let Some(path) = &this.path {
                cx.emit(HistoryEvent::Code(PathBuf::from(path), menu.clone()));
            }
        });
        Self {
            focus: cx.focus_handle(),
            place,
            file,
            client,
            entries: Vec::new(),
            done: false,
            fetching: false,
            loaded: false,
            error: None,
            chosen: None,
            detail: None,
            path: None,
            code,
            visible: true,
            scroll: UniformListScrollHandle::new(),
            looking: None,
            reading: None,
            _watch: watch,
            _menu: menu,
        }
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.code.update(cx, |code, cx| code.open_find(window, cx));
    }

    fn request(&self, skip: usize) -> Request {
        Request::Log { place: self.place.clone(), path: self.file.clone(), skip }
    }

    /// Cuộn gần tới đáy thì lấy trang sau.
    fn more(&mut self, cx: &mut Context<Self>) {
        if self.done || self.fetching || !self.loaded {
            return;
        }
        self.fetching = true;
        let (client, request, had) =
            (self.client.clone(), self.request(self.entries.len()), self.entries.len());
        cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                this.fetching = false;
                // Danh sách vừa được thay từ đầu thì trang này không còn nối vào đúng chỗ.
                if let Ok(Reply::Log { entries }) = result
                    && this.entries.len() == had
                {
                    this.done = entries.len() < PAGE;
                    this.entries.extend(entries);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, hash: String, cx: &mut Context<Self>) {
        if self.chosen.as_ref() == Some(&hash) {
            return;
        }
        self.chosen = Some(hash.clone());
        let request = Request::CommitLook { place: self.place.clone(), hash };
        let client = self.client.clone();
        self.looking = Some(cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Reply::CommitInfo { detail }) => {
                        // Đang xem lịch sử của một file thì mở đúng file đó, dù lúc ấy nó mang tên khác.
                        let own = this.file.as_ref().and_then(|f| {
                            let same = |c: &&Change| c.path == *f || c.old.as_ref() == Some(f);
                            detail.changes.iter().find(same)
                        });
                        let first = own.or(detail.changes.first()).map(|c| c.path.clone());
                        (this.detail, this.error) = (Some(detail), None);
                        this.read(first, cx);
                    }
                    Ok(_) => {}
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Hiện diff của file này trong commit đang chọn.
    fn read(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.path = path.clone();
        cx.notify();
        let change = self.detail.iter().flat_map(|d| &d.changes).find(|c| Some(&c.path) == path.as_ref());
        let (Some(change), Some(hash)) = (change, self.chosen.clone()) else {
            return self.code.update(cx, |view, cx| view.show(Code::empty(true), cx));
        };
        let (path, old) = (change.path.clone(), change.old.clone());
        let request = Request::CommitDiff { place: self.place.clone(), hash, path: path.clone(), old };
        let client = self.client.clone();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let (text, after) = match result {
                Ok(Reply::CommitDiff { diff, after }) => (diff, after),
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error = Some(e);
                        cx.notify();
                    });
                    return;
                }
                Ok(_) => return,
            };
            let of = PathBuf::from(path);
            let work = async move { Code::diff(diff::parse(&text), after.as_deref().or(Some("")), &of) };
            let code = cx.background_spawn(work).await;
            let _ = this.update(cx, |this, cx| {
                this.code.update(cx, |view, cx| {
                    view.to_top();
                    view.show(code, cx);
                });
            });
        }));
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let now = self.entries.iter().position(|e| Some(&e.hash) == self.chosen.as_ref()).unwrap_or(0);
        let next = turn(now, self.entries.len(), by);
        if let Some(entry) = self.entries.get(next) {
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            self.choose(entry.hash.clone(), cx);
        }
    }

    fn entry(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let entry = &self.entries[i];
        let (hash, about) = (entry.hash.clone(), entry.clone());
        let here = self.chosen.as_ref() == Some(&entry.hash);
        div()
            .id(("lan", i))
            .w_full()
            .h(px(46.))
            .px_2()
            .flex()
            .flex_col()
            .justify_center()
            .rounded(tokens::radius())
            .cursor_pointer()
            .map(selectable(here))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(entry.merge, |d| d.child(glyph(icon::BRANCH, tokens::dim()).size(px(12.))))
                    .child(div().flex_1().min_w_0().truncate().child(entry.subject.clone())),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .child(note(format!("{} · {}", entry.author, day(entry))).min_w_0().truncate())
                    .children(entry.refs.iter().take(3).map(|name| {
                        div()
                            .flex_shrink(1.)
                            .min_w(px(28.))
                            .max_w(px(120.))
                            .px_1()
                            .rounded(tokens::radius_small())
                            .bg(tokens::accent().opacity(0.16))
                            .text_color(tokens::accent())
                            .truncate()
                            .child(name.clone())
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.choose(hash.clone(), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(HistoryEvent::Menu { entry: about.clone(), at: e.position });
                }),
            )
    }

    fn file(&self, i: usize, change: &Change, cx: &mut Context<Self>) -> Stateful<Div> {
        let (path, about) = (change.path.clone(), change.path.clone());
        let here = self.path.as_ref() == Some(&change.path);
        let (letter, tint) = change_mark(change.kind);
        let (dir, name) = change.path.rsplit_once('/').unwrap_or(("", &change.path));
        let hint = match &change.old {
            Some(old) => format!("{old} → {}", change.path),
            None => change.path.clone(),
        };
        let count = |n: u32, sign: &str, tint: Hsla| {
            (n > 0).then(|| div().flex_none().text_xs().text_color(tint).child(format!("{sign}{n}")))
        };
        div()
            .id(("file-cu", i))
            .flex_none()
            .h(px(26.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius())
            .cursor_pointer()
            .map(selectable(here))
            .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into())).into())
            .child(div().flex_none().w(px(10.)).text_xs().text_color(tint).child(letter))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap_1p5()
                    .child(div().flex_none().max_w_full().truncate().child(name.to_owned()))
                    .child(note(dir.to_owned()).min_w_0().truncate().text_xs().pt(px(2.))),
            )
            .children(count(change.added, "+", tokens::good()))
            .children(count(change.removed, "−", tokens::danger()))
            .on_click(cx.listener(move |this, _, _, cx| this.read(Some(path.clone()), cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(HistoryEvent::File { path: about.clone(), at: e.position });
                }),
            )
    }

    fn head(&self) -> Option<impl IntoElement + use<>> {
        let detail = self.detail.as_ref()?;
        let entry = self.entries.iter().find(|e| Some(&e.hash) == self.chosen.as_ref())?;
        let (title, body) = detail.message.split_once('\n').unwrap_or((&detail.message, ""));
        let body = body.trim().to_owned();
        let short = entry.hash.get(..8).unwrap_or(&entry.hash);
        Some(
            div()
                .flex_none()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1()
                .border_b_1()
                .border_color(tokens::line())
                .child(strong(title.to_owned()))
                .child(
                    note(format!("{} <{}> · {} · {short}", detail.author, detail.email, entry.day)).text_xs(),
                )
                .when(!body.is_empty(), |d| {
                    d.child(
                        div()
                            .id("loi")
                            .max_h(px(120.))
                            .overflow_y_scroll()
                            .text_color(tokens::dim())
                            .child(body),
                    )
                }),
        )
    }
}

/// Mới thì nói cách đây bao lâu, cũ thì nói ngày.
fn day(entry: &Entry) -> String {
    let old = x_agents_core::status::now().saturating_sub(entry.at) > 30 * 86400;
    if old { entry.day.split(' ').next().unwrap_or_default().to_owned() } else { ago(entry.at) }
}

/// Lấy lại trang đầu. Có commit mới, hoặc nhánh vừa đổi chỗ, thì thay cả danh sách.
async fn top(this: &WeakEntity<HistoryPane>, cx: &mut AsyncApp) {
    let Ok((client, request)) = this.read_with(cx, |this, _| (this.client.clone(), this.request(0))) else {
        return;
    };
    let result = ask(&client, request).await;
    let _ = this.update(cx, |this, cx| {
        match result {
            Ok(Reply::Log { entries }) => {
                let first = !this.loaded;
                (this.loaded, this.error) = (true, None);
                if !first && this.entries.starts_with(&entries) && this.entries.len() >= entries.len() {
                    return;
                }
                this.done = entries.len() < PAGE;
                this.entries = entries;
                // Commit đang xem vẫn còn đó dù danh sách đổi; chỉ chọn giúp khi chưa chọn gì.
                if this.chosen.is_none()
                    && let Some(entry) = this.entries.first()
                {
                    this.choose(entry.hash.clone(), cx);
                }
            }
            Ok(_) => {}
            Err(e) => (this.loaded, this.error) = (true, Some(e)),
        }
        cx.notify();
    });
}

impl Render for HistoryPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.entries.is_empty() {
            let text = match (&self.error, self.loaded) {
                (Some(e), _) => e.clone(),
                (None, true) => t!("No commits yet.").into(),
                (None, false) => String::new(),
            };
            let empty = div().size_full().flex().items_center().justify_center().p_4();
            return empty.track_focus(&self.focus).child(note(text)).into_any_element();
        }
        let rows = cx.processor(|this, range: Range<usize>, _, cx| {
            if range.end + 30 > this.entries.len() {
                this.more(cx);
            }
            range.map(|i| this.entry(i, cx)).collect::<Vec<_>>()
        });
        // Commit chạm hàng nghìn file thì chỉ dựng chừng này; diff từng file vẫn xem được ở git.
        const MOST: usize = 400;
        let changes = self.detail.as_ref().map(|d| d.changes.clone()).unwrap_or_default();
        let files: Vec<_> = changes.iter().take(MOST).enumerate().map(|(i, c)| self.file(i, c, cx)).collect();
        let left = changes.len().saturating_sub(MOST);
        let title = match &self.file {
            Some(file) => t!("History of {file}"),
            None => "Commit".into(),
        };
        let caption = |text: String| {
            note(text).flex_none().h(px(28.)).px_4().flex().items_center().truncate().text_xs()
        };
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(relative(0.4))
                    .min_w(px(220.))
                    .max_w(px(340.))
                    .flex_none()
                    .h_full()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(tokens::line())
                    .child(caption(title))
                    .child(
                        div()
                            .key_context("Changes")
                            .track_focus(&self.focus)
                            .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step(-1, cx)))
                            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step(1, cx)))
                            .flex_1()
                            .min_h_0()
                            .px_2()
                            .child(
                                uniform_list("ds-commit", self.entries.len(), rows)
                                    .track_scroll(&self.scroll)
                                    .size_full(),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_h(relative(0.42))
                            .flex()
                            .flex_col()
                            .border_t_1()
                            .border_color(tokens::line())
                            .child(caption(format!("{} file", changes.len())))
                            .child(
                                div()
                                    .id("ds-file-cu")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px_2()
                                    .pb_2()
                                    .children(files)
                                    .when(left > 0, |d| {
                                        d.child(note(t!("and {left} more files")).px_2().text_xs())
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .children(self.head())
                    .children(self.error.clone().map(|e| error(e).px_3().py_1().text_xs()))
                    .child(div().flex_1().min_h_0().child(self.code.clone())),
            )
            .into_any_element()
    }
}
