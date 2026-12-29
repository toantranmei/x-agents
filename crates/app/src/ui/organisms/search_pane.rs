//! Tìm chữ trong cả chỗ làm việc. Gõ tới đâu tìm tới đó, bấm vào một dòng là mở file ở đúng dòng ấy.

use crate::ask::ask;
use crate::root::{Confirm, MenuDown, MenuUp};
use crate::ui::atoms::input::Changed;
use crate::ui::atoms::*;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::grep::{Found, Query};
use x_agents_core::proto::{Reply, Request};
use x_agents_core::scope::plain;
use x_agents_lang::t;

pub enum SearchEvent {
    /// Đường dẫn tính từ chỗ làm việc, và dòng.
    Open(String, u32),
    Menu {
        path: String,
        at: Point<Pixels>,
    },
}

/// Một dòng đang hiện: tên file, hoặc chỗ khớp thứ mấy của file đó.
#[derive(Clone, Copy)]
struct Row {
    file: usize,
    spot: Option<usize>,
}

pub struct SearchPane {
    pub input: Entity<TextInput>,
    place: PathBuf,
    client: Arc<Client>,
    asker: u64,
    query: Query,
    found: Vec<Found>,
    more: bool,
    /// Câu đang có kết quả trên màn hình; khác `query` là đang tìm.
    shown: Option<Query>,
    error: Option<String>,
    folded: HashSet<String>,
    rows: Vec<Row>,
    index: usize,
    visible: bool,
    scroll: UniformListScrollHandle,
    looking: Option<Task<()>>,
    _changes: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPane {}

impl SearchPane {
    pub fn new(place: PathBuf, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(t!("Search all files"), cx).bare());
        let changes = cx.subscribe(&input, |this, input, _: &Changed, cx| {
            this.query.text = input.read(cx).text().to_owned();
            // Đợi tay ngừng một nhịp, để không tìm từng chữ cái đầu.
            this.look(Duration::from_millis(90), cx);
        });
        // Mỗi ô một số riêng, kể cả ô ở cửa sổ hay ở app khác đang nối vào cùng daemon.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let asker = (u64::from(std::process::id()) << 32) | NEXT.fetch_add(1, Relaxed);
        Self {
            input,
            place,
            client,
            asker,
            query: Query::default(),
            found: Vec::new(),
            more: false,
            shown: None,
            error: None,
            folded: HashSet::new(),
            rows: Vec::new(),
            index: 0,
            visible: true,
            scroll: UniformListScrollHandle::new(),
            looking: None,
            _changes: changes,
        }
    }

    /// Quay lại ô này thì tìm lại: agent có thể vừa sửa gì đó.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible && !self.visible {
            self.look(Duration::ZERO, cx);
        }
        self.visible = visible;
    }

    fn look(&mut self, wait: Duration, cx: &mut Context<Self>) {
        cx.notify();
        if self.query.text.is_empty() {
            (self.found, self.rows, self.more) = Default::default();
            (self.shown, self.error, self.looking) = (None, None, None);
            return;
        }
        let (client, query) = (self.client.clone(), self.query.clone());
        let request =
            Request::TextFind { place: self.place.clone(), query: query.clone(), asker: self.asker };
        // Thay việc cũ là bỏ nó; daemon cũng tự dừng câu cũ khi nhận câu mới.
        self.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                let again = this.shown.as_ref() == Some(&query);
                match result {
                    Ok(Reply::Texts { found, more }) => {
                        (this.found, this.more, this.error) = (found, more, None);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        (this.found, this.more, this.error) = (Vec::new(), false, Some(e));
                    }
                }
                this.shown = Some(query);
                this.arrange();
                // Tìm lại đúng câu cũ thì vẫn đứng ở chỗ đang đọc.
                if !again {
                    this.index = usize::from(this.rows.len() > 1);
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            });
        }));
    }

    fn arrange(&mut self) {
        self.rows.clear();
        for (file, found) in self.found.iter().enumerate() {
            self.rows.push(Row { file, spot: None });
            if !self.folded.contains(&found.path) {
                self.rows.extend((0..found.spots.len()).map(|i| Row { file, spot: Some(i) }));
            }
        }
        self.index = self.index.min(self.rows.len().saturating_sub(1));
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.index = crate::root::turn(self.index, self.rows.len(), by);
        self.scroll.scroll_to_item(self.index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).copied() else { return };
        self.index = index;
        let found = &self.found[row.file];
        match row.spot {
            Some(spot) => cx.emit(SearchEvent::Open(found.path.clone(), found.spots[spot].line)),
            None => {
                let path = found.path.clone();
                if !self.folded.remove(&path) {
                    self.folded.insert(path);
                }
                self.arrange();
            }
        }
        cx.notify();
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let row = self.rows[i];
        let found = &self.found[row.file];
        let path = found.path.clone();
        let base = div()
            .id(("thay", i))
            .w_full()
            .h(text_px(24.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius_small())
            .cursor_pointer()
            .map(
                |d| if i == self.index { d.bg(tokens::chosen()) } else { d.hover(|s| s.bg(tokens::hover())) },
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open(i, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SearchEvent::Menu { path: path.clone(), at: e.position });
                }),
            );
        let Some(spot) = row.spot.map(|s| &found.spots[s]) else {
            let shown = plain(std::path::Path::new(&found.path)).to_string_lossy();
            let (dir, name) = shown.rsplit_once('/').unwrap_or(("", &shown));
            let sign = if self.folded.contains(&found.path) { icon::CHEVRON } else { icon::DOWN };
            return base
                .child(glyph(sign, tokens::dim()).size(px(12.)))
                .child(div().flex_none().max_w(relative(0.6)).truncate().child(name.to_owned()))
                .child(note(dir.to_owned()).flex_1().min_w_0().truncate().text_xs())
                .child(note(found.spots.len().to_string()).flex_none().text_xs());
        };
        let mark = HighlightStyle {
            background_color: Some(tokens::calling().opacity(0.35)),
            ..HighlightStyle::default()
        };
        let looks = spot.marks.iter().map(|&(a, b)| (a..b, mark));
        base.child(
            div()
                .flex_none()
                .w(text_px(48.))
                .flex()
                .justify_end()
                .text_xs()
                .text_color(tokens::ring())
                .child(spot.line.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .font_family(tokens::mono())
                .text_size(text_px(12.))
                .child(StyledText::new(spot.text.clone()).with_highlights(looks)),
        )
    }

    fn summary(&self) -> String {
        let count: usize = self.found.iter().map(|f| f.spots.len()).sum();
        match (&self.shown, count) {
            (None, _) if self.query.text.is_empty() => String::new(),
            (None, _) => t!("Searching…").into(),
            (_, 0) => t!("Nothing found.").into(),
            _ if self.more => {
                t!(
                    "More than {count} lines, showing the first {} files. Type more to \
                 narrow it down.",
                    self.found.len()
                )
            }
            _ => t!("{count} lines in {} files", self.found.len()),
        }
    }
}

impl Render for SearchPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.input.read(cx).focus.is_focused(window);
        let toggle = |id: &'static str, label: &'static str, hint: &'static str, on: bool| {
            chip(id, label, on)
                .flex_none()
                .text_xs()
                .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
        };
        let rows = cx
            .processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>());
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Grep")
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.open(this.index, cx)))
            .child(
                div()
                    .flex_none()
                    .p_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        field_frame(focused)
                            .child(glyph(icon::SEARCH, tokens::dim()))
                            .child(div().flex_1().min_w_0().child(self.input.clone()))
                            .child(toggle("hoa", "Aa", t!("Match case"), self.query.exact).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.query.exact = !this.query.exact;
                                    this.look(Duration::ZERO, cx);
                                }),
                            ))
                            .child(
                                toggle("mau", ".*", t!("Use regular expression"), self.query.pattern)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.query.pattern = !this.query.pattern;
                                        this.look(Duration::ZERO, cx);
                                    })),
                            ),
                    )
                    .child(match &self.error {
                        Some(e) => error(e.clone()).text_xs(),
                        None => note(self.summary()).text_xs().min_h(px(16.)),
                    }),
            )
            .child(div().flex_1().min_h_0().px_2().pb_1().child(
                uniform_list("thay-chu", self.rows.len(), rows).track_scroll(&self.scroll).size_full(),
            ))
    }
}
