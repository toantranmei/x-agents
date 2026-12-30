//! Đọc một file PDF: chỉ vẽ những trang gần chỗ đang xem.

use crate::input::Changed;
use crate::root::{Cancel, Copy, FindNext, FindPrevious, SelectAll};
use crate::ui::atoms::*;
use crate::ui::molecules::find_bar;
use crate::ui::organisms::code_view::CodeMenu;
use crate::ui::pick::Pick;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use x_agents_lang::t;
use x_agents_view::pdf::Book;
use x_agents_view::text::{Area, Found, Text, whole};

/// Chữ của những trang đã đọc.
type Texts = HashMap<usize, Arc<Text>>;

struct Find {
    input: Entity<TextInput>,
    /// Trang nào, và những dòng nào trên trang đó.
    found: Vec<(usize, Found)>,
    now: usize,
    /// Đã tìm qua hết các trang.
    done: bool,
    /// Có trang nào có chữ không: sách quét chỉ toàn ảnh thì phải nói ra.
    words: bool,
    _changes: Subscription,
    _seeking: Task<()>,
}

pub struct BookView {
    pub focus: FocusHandle,
    book: Arc<Book>,
    list: ListState,
    /// Trang đã vẽ, và nó rộng bao nhiêu điểm ảnh.
    pages: HashMap<usize, (u32, Arc<RenderImage>)>,
    drawing: HashSet<usize>,
    texts: Texts,
    reading: HashSet<usize>,
    pick: Pick,
    find: Option<Find>,
    /// Trang không vẽ được.
    broken: HashSet<usize>,
    zoom: f32,
    /// Khung rộng bao nhiêu. Đo trước khi vẽ, vì trong lúc vẽ thì danh sách không cho hỏi.
    room: Pixels,
    /// Đổi file thì hình đang vẽ dở của file cũ phải bỏ.
    round: u64,
}

/// Giữ chừng này trang trong bộ nhớ.
const KEPT: usize = 12;
/// Trang rộng nhất khi vừa khung.
const WIDEST: f32 = 880.;

impl EventEmitter<CodeMenu> for BookView {}

/// Khoảng trống trên và dưới mỗi trang.
const GAP: f32 = 6.;
/// Tìm tới khi có chừng này chỗ thì thôi.
const MOST_FOUND: usize = 2000;

/// Dòng thứ `line` của trang `page`, để `Pick` coi cả cuốn là một dãy dòng.
fn row(page: usize, line: usize) -> usize {
    (page << 32) | line
}

fn page_of(row: usize) -> usize {
    row >> 32
}

/// Chữ được bôi, từ những trang đã đọc.
fn picked(pick: &Pick, texts: &Texts) -> String {
    let (from, to) = pick.ends();
    let mut out = Vec::new();
    for page in page_of(from.0)..=page_of(to.0) {
        let Some(text) = texts.get(&page) else { continue };
        for (n, line) in text.lines.iter().enumerate() {
            out.extend(pick.on(row(page, n), line.text.len()).and_then(|r| line.text.get(r)));
        }
    }
    whole(&out.join("\n"))
}

impl BookView {
    pub fn new(book: Book, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            let old: Vec<_> = this.pages.drain().map(|(_, (_, image))| image).collect();
            cx.defer(move |cx| old.into_iter().for_each(|image| cx.drop_image(image, None)));
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            list: ListState::new(book.sizes.len(), ListAlignment::Top, gpui::px(400.)),
            book: Arc::new(book),
            pages: HashMap::new(),
            drawing: HashSet::new(),
            texts: Texts::new(),
            reading: HashSet::new(),
            pick: Pick::default(),
            find: None,
            broken: HashSet::new(),
            zoom: 1.,
            room: Pixels::ZERO,
            round: 0,
        }
    }

    /// File vừa đổi: vẫn đứng ở trang đang đọc.
    pub fn show(&mut self, book: Book, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top();
        self.list.reset(book.sizes.len());
        if top.item_ix < book.sizes.len() {
            self.list.scroll_to(top);
        }
        self.book = Arc::new(book);
        self.round += 1;
        self.drawing.clear();
        self.broken.clear();
        self.texts.clear();
        self.reading.clear();
        self.pick.clear();
        self.seek(false, cx);
        // Hình cũ để lại cho tới khi có hình mới, đỡ nháy trắng.
        self.pages.values_mut().for_each(|(width, _)| *width = 0);
        cx.notify();
    }

    /// `by` là 1, -1, hoặc 0 để vừa khung.
    pub fn zoom_by(&mut self, by: i8, cx: &mut Context<Self>) {
        self.set_zoom(if by == 0 { 1. } else { self.zoom * 1.25f32.powi(by.into()) }, cx);
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.25, 4.);
        self.list.remeasure_items(0..self.book.sizes.len());
        cx.notify();
    }

    /// Bề rộng một trang trên màn hình.
    fn width(&self) -> Pixels {
        let room = if self.room > gpui::px(1.) { self.room - px(32.) } else { px(700.) };
        room.min(px(WIDEST)).max(px(120.)) * self.zoom
    }

    fn page(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (w, h) = self.book.sizes.get(at).copied().unwrap_or((1., 1.));
        let width = self.width();
        let height = width * (h / w.max(1.));
        let want = (f32::from(width) * window.scale_factor()).round() as u32;
        let have = self.pages.get(&at);
        let fits = have.is_some_and(|(drawn, _)| drawn.abs_diff(want) <= 2);
        if !fits && !self.broken.contains(&at) && self.drawing.insert(at) {
            self.draw(at, want, window, cx);
        }
        self.read(at, cx);
        let image = self.pages.get(&at).map(|(_, image)| image.clone());
        let scale = f32::from(width) / w.max(1.);
        let mark = |[left, top, right, bottom]: Area, color: Hsla| {
            let long = |v: f32| gpui::px(v * scale);
            div()
                .absolute()
                .left(long(left))
                .top(long(top))
                .w(long(right - left))
                .h(long(bottom - top))
                .bg(color)
        };
        let mut marks = Vec::new();
        let text = self.texts.get(&at).cloned();
        if let Some(text) = &text {
            if let Some(find) = &self.find {
                let from = find.found.partition_point(|(page, _)| *page < at);
                let here = find.found.iter().enumerate().skip(from).take_while(|(_, (page, _))| *page == at);
                for (i, (_, found)) in here {
                    // Giấy luôn trắng nên màu ở đây không theo giao diện sáng hay tối.
                    let color =
                        if i == find.now { hsla(0.08, 1., 0.5, 0.5) } else { hsla(0.14, 1., 0.5, 0.4) };
                    let spans = found.iter().filter_map(|(n, r)| text.lines.get(*n)?.span(r));
                    marks.extend(spans.map(|area| mark(area, color)));
                }
            }
            for (n, line) in text.lines.iter().enumerate() {
                let range = self.pick.on(row(at, n), line.text.len());
                let area = range.and_then(|r| line.span(&r));
                marks.extend(area.map(|area| mark(area, hsla(0.59, 0.9, 0.5, 0.3))));
            }
        }
        let has_words = text.is_some_and(|t| !t.lines.is_empty());
        div()
            .w_full()
            .flex()
            .justify_center()
            .py(px(GAP))
            .child(
                div()
                    .id(("trang", at))
                    .relative()
                    .flex_none()
                    .w(width)
                    .h(height)
                    .when(has_words, |d| d.cursor_text())
                    .bg(gpui::white())
                    .shadow_md()
                    .children(image.map(|image| img(image).size_full()))
                    .children(marks)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            if let Some((n, byte)) = this.spot(at, e.position) {
                                let text = this.texts[&at].lines[n].text.clone();
                                this.pick.press(row(at, n), byte, &text, e.click_count, e.modifiers.shift);
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button == Some(MouseButton::Left)
                            && let Some((n, byte)) = this.spot(at, e.position)
                            && this.pick.drag(row(at, n), byte)
                        {
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let text = (!this.pick.is_empty()).then(|| picked(&this.pick, &this.texts));
                            cx.emit(CodeMenu { at: e.position, text, lines: None });
                        }),
                    ),
            )
            .into_any_element()
    }

    /// Chỗ `at` trên màn hình là dòng nào, byte thứ mấy của trang `page`.
    fn spot(&self, page: usize, at: Point<Pixels>) -> Option<(usize, usize)> {
        let (text, room) = (self.texts.get(&page)?, self.list.bounds_for_item(page)?);
        let scale = f32::from(self.width()) / self.book.sizes.get(page)?.0.max(1.);
        let left = room.center().x - self.width() / 2.;
        text.spot(f32::from(at.x - left) / scale, f32::from(at.y - room.top() - px(GAP)) / scale)
    }

    fn read(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.texts.contains_key(&at) || !self.reading.insert(at) {
            return;
        }
        let (book, round) = (self.book.clone(), self.round);
        cx.spawn(async move |this, cx| {
            let text = cx.background_spawn(async move { book.text(at).unwrap_or_default() }).await;
            let _ = this.update(cx, |this, cx| {
                if this.round == round {
                    this.reading.remove(&at);
                    this.texts.insert(at, Arc::new(text));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.pick.is_empty() {
            return;
        }
        // Trang ở xa chưa được đọc, nhất là khi chọn cả cuốn: đọc nốt rồi mới chép.
        let (book, pick, mut texts) = (self.book.clone(), self.pick.clone(), self.texts.clone());
        let work = cx.background_spawn(async move {
            let (from, to) = pick.ends();
            for page in page_of(from.0)..=page_of(to.0).min(book.sizes.len() - 1) {
                texts.entry(page).or_insert_with(|| Arc::new(book.text(page).unwrap_or_default()));
            }
            picked(&pick, &texts)
        });
        cx.spawn(async move |_, cx| {
            let text = work.await;
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
        })
        .detach();
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.pick.set((0, 0), (row(self.book.sizes.len() - 1, u32::MAX as usize), usize::MAX));
        cx.notify();
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| TextInput::new(t!("Find in file"), cx).bare());
            let changes = cx.subscribe(&input, |this, _, _: &Changed, cx| this.seek(true, cx));
            self.find = Some(Find {
                input,
                found: Vec::new(),
                now: 0,
                done: true,
                words: true,
                _changes: changes,
                _seeking: Task::ready(()),
            });
        }
        let Some(find) = &self.find else { return };
        find.input.clone().update(cx, |i, cx| i.select_all(cx));
        window.focus(&find.input.read(cx).focus.clone(), cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Tìm lại từ đầu, ở luồng nền, có chỗ nào hiện chỗ đó. `jump`: nhảy tới chỗ khớp đầu tiên từ trang đang xem.
    fn seek(&mut self, jump: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let wanted = find.input.read(cx).text().to_owned();
        find.found.clear();
        (find.now, find.done, find.words) = (0, wanted.trim().is_empty(), true);
        cx.notify();
        if find.done {
            find._seeking = Task::ready(());
            return;
        }
        let (book, texts) = (self.book.clone(), self.texts.clone());
        let (here, all) = (self.list.logical_scroll_top().item_ix, book.sizes.len());
        let (tx, rx) = async_channel::bounded(4);
        let work = cx.background_spawn(async move {
            for page in 0..all {
                let text = texts.get(&page).cloned();
                let text = text.unwrap_or_else(|| Arc::new(book.text(page).unwrap_or_default()));
                let found = text.find(&wanted);
                if tx.send((page, text, found)).await.is_err() {
                    return;
                }
            }
        });
        find._seeking = cx.spawn(async move |this, cx| {
            let (_work, mut jump, mut words) = (work, jump, false);
            while let Ok(first) = rx.recv().await {
                let mut news = vec![first];
                news.extend(std::iter::from_fn(|| rx.try_recv().ok()));
                let going = this.update(cx, |this, cx| {
                    let Some(find) = &mut this.find else { return false };
                    let mut last = 0;
                    for (page, text, found) in news {
                        words |= !text.lines.is_empty();
                        this.texts.insert(page, text);
                        find.found.extend(found.into_iter().map(|f| (page, f)));
                        last = page;
                    }
                    let first = find.found.iter().position(|(page, _)| *page >= here);
                    if let Some(at) = first.filter(|_| jump) {
                        (find.now, jump) = (at, false);
                        this.reveal_found();
                    }
                    let Some(find) = &mut this.find else { return false };
                    find.done = last + 1 == all || find.found.len() >= MOST_FOUND;
                    find.words = words || !find.done;
                    let (done, none_after) = (find.done, jump && !find.found.is_empty());
                    if done && none_after {
                        // Phía sau không có thì quay lại chỗ đầu tiên của cuốn.
                        jump = false;
                        this.reveal_found();
                    }
                    cx.notify();
                    !done
                });
                if !going.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        find.now = crate::root::turn(find.now, find.found.len(), by);
        self.reveal_found();
        cx.notify();
    }

    fn reveal_found(&self) {
        let Some((page, found)) = self.find.as_ref().and_then(|f| f.found.get(f.now)) else { return };
        let line = found.first().and_then(|(n, _)| self.texts.get(page)?.lines.get(*n));
        let scale = f32::from(self.width()) / self.book.sizes[*page].0.max(1.);
        // Chừa một khoảng ở trên để thấy cả đoạn quanh nó.
        let down = line.map_or(0., |l| l.area[1] * scale - 140.).max(0.);
        self.list.scroll_to(ListOffset { item_ix: *page, offset_in_item: gpui::px(down) });
    }

    fn finder(&self, find: &Find, cx: &mut Context<Self>) -> Div {
        let count = match (find.input.read(cx).text().trim().is_empty(), find.found.len()) {
            (true, _) => String::new(),
            (_, 0) if !find.done => "…".into(),
            (_, 0) if !find.words => t!("only pictures, no text").into(),
            (_, 0) => t!("not found").into(),
            (_, all) => {
                let more = !find.done || all >= MOST_FOUND;
                format!("{}/{all}{}", find.now + 1, if more { "+" } else { "" })
            }
        };
        find_bar(find.input.clone(), count)
            .key_context("FindFile")
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.close_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step(-1, cx)))
            .child(
                quiet_icon_button("len", icon::UP).on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(
                quiet_icon_button("xuong", icon::DOWN)
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(
                quiet_icon_button("dong", icon::CLOSE)
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }

    fn draw(&mut self, at: usize, want: u32, window: &mut Window, cx: &mut Context<Self>) {
        let (book, round) = (self.book.clone(), self.round);
        let drawing = cx.background_spawn(async move {
            let mut page = book.draw(at, want as f32).ok()?;
            // Card đồ hoạ nhận thứ tự lam, lục, đỏ.
            page.pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
            let image = image::RgbaImage::from_raw(page.width, page.height, page.pixels)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
        });
        cx.spawn_in(window, async move |this, cx| {
            let drawn = drawing.await;
            let _ = this.update(cx, |this, cx| {
                if this.round != round {
                    return;
                }
                this.drawing.remove(&at);
                let mut old = Vec::new();
                match drawn {
                    Some(image) => old.extend(this.pages.insert(at, (want, image)).map(|p| p.1)),
                    None => drop(this.broken.insert(at)),
                }
                // Xa chỗ đang xem nhất thì bỏ trước.
                let here = this.list.logical_scroll_top().item_ix;
                while this.pages.len() > KEPT {
                    let Some(&far) = this.pages.keys().max_by_key(|p| p.abs_diff(here)) else { break };
                    old.extend(this.pages.remove(&far).map(|p| p.1));
                }
                old.into_iter().for_each(|image| cx.drop_image(image, None));
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for BookView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Phóng to thì danh sách rộng hơn khung, nên giữ số đo lúc chưa phóng.
        if self.zoom <= 1. {
            self.room = self.list.viewport_bounds().size.width;
        }
        let render = cx.processor(|this: &mut Self, at: usize, window, cx| this.page(at, window, cx));
        let (now, all) = (self.list.logical_scroll_top().item_ix + 1, self.book.sizes.len());
        let zoom = format!("{} %", (self.zoom * 100.).round());
        // Trang rộng hơn khung thì cuộn ngang.
        let across = self.zoom.max(1.);
        div()
            .size_full()
            .relative()
            .key_context("Code")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step(1, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.pick.release()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.pick.release()))
            .bg(tokens::side())
            .child(
                div().id("trang-pdf").size_full().overflow_x_scroll().child(
                    div()
                        .h_full()
                        .when(across <= 1., |d| d.w_full())
                        .when(across > 1., |d| d.w(self.width() + px(32.)).min_w_full())
                        .child(list(self.list.clone(), render).size_full()),
                ),
            )
            .child(
                div().absolute().bottom(px(12.)).w_full().flex().justify_center().child(
                    div()
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .map(floating)
                        .text_xs()
                        .child(note(format!("{} / {all}", now.min(all))).px_1())
                        .child(
                            chip("nho-lai", "−", false)
                                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom / 1.25, cx))),
                        )
                        .child(
                            chip("vua-khung", zoom, false)
                                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(1., cx))),
                        )
                        .child(
                            chip("to-ra", "+", false)
                                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom * 1.25, cx))),
                        ),
                ),
            )
            .children(self.find.as_ref().map(|f| self.finder(f, cx)))
    }
}
