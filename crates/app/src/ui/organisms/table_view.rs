//! Bảng của file CSV, TSV hay một trang tính: hàng đầu đứng yên, bấm một ô để xem trọn chữ và chép, tìm chữ.

use crate::input::Changed;
use crate::root::{Cancel, Copy, FindNext, FindPrevious};
use crate::ui::atoms::*;
use crate::ui::molecules::find_bar;
use crate::ui::tokens;
// Ô phải lớn theo cỡ chữ người dùng chọn.
use crate::ui::tokens::text_px as px;
use gpui::{prelude::*, *};
use std::ops::Range;
use std::sync::Arc;
use x_agents_core::fold::fold;
use x_agents_lang::t;
use x_agents_view::table;

/// Bảng đã đọc xong. Tính ở luồng nền.
pub struct Sheet {
    head: Vec<SharedString>,
    rows: Arc<Vec<Vec<SharedString>>>,
    /// Bề rộng từng cột, và cột nào toàn số.
    columns: Vec<(f32, bool)>,
}

impl Sheet {
    pub fn read(text: &str, tabs: bool) -> Option<Self> {
        let mut rows = table::rows(text, table::separator(text, tabs), usize::MAX).into_iter();
        let head = rows.next()?;
        Some(Self::of(neat(head), rows.map(neat).collect()))
    }

    /// Trang tính: hàng đầu là A, B, C để số dòng khớp với Excel.
    pub fn plain(rows: Vec<Vec<String>>) -> Self {
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        Self::of((0..count).map(|i| letters(i).into()).collect(), rows.into_iter().map(neat).collect())
    }

    fn of(head: Vec<SharedString>, rows: Vec<Vec<SharedString>>) -> Self {
        let count = rows.iter().map(Vec::len).max().unwrap_or(0).max(head.len());
        let columns = (0..count).map(|at| {
            // Vài trăm dòng đầu là đủ biết cột rộng chừng nào.
            let some = || rows.iter().take(400).filter_map(|r| r.get(at)).filter(|c| !c.is_empty());
            let longest = some().map(|c| c.chars().take(60).count()).max().unwrap_or(0);
            let longest = longest.max(head.get(at).map_or(0, |h| h.chars().count()));
            let numbers = some().next().is_some() && some().all(|c| table::is_number(c));
            ((longest as f32 * 7.4 + 26.).clamp(56., 380.), numbers)
        });
        let columns = columns.collect();
        Self { head, rows: Arc::new(rows), columns }
    }
}

fn neat(row: Vec<String>) -> Vec<SharedString> {
    row.into_iter().map(SharedString::from).collect()
}

/// Tên cột như Excel: A tới Z rồi AA, AB…
fn letters(mut at: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (at % 26) as u8);
        if at < 26 {
            break;
        }
        at = at / 26 - 1;
    }
    name.iter().rev().map(|b| *b as char).collect()
}

struct Find {
    input: Entity<TextInput>,
    /// Hàng và cột, hàng đầu của bảng là 0.
    found: Vec<(usize, usize)>,
    now: usize,
    _typed: Subscription,
    _seeking: Task<()>,
}

const MOST_FOUND: usize = 10_000;

pub struct TableView {
    pub focus: FocusHandle,
    sheet: Sheet,
    scroll: UniformListScrollHandle,
    /// Hàng và cột đang chọn; hàng 0 là hàng đầu của bảng.
    picked: Option<(usize, usize)>,
    find: Option<Find>,
}

const ROW: f32 = 26.;

impl TableView {
    pub fn new(sheet: Sheet, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            sheet,
            scroll: UniformListScrollHandle::new(),
            picked: None,
            find: None,
        }
    }

    /// File vừa đổi: thay nội dung, vẫn đứng ở chỗ đang xem.
    pub fn show(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        self.sheet = sheet;
        self.seek(cx);
        cx.notify();
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| TextInput::new(t!("Find in table"), cx).bare());
            let typed = cx.subscribe(&input, |this, _, _: &Changed, cx| {
                this.seek(cx);
            });
            let _seeking = Task::ready(());
            self.find = Some(Find { input, found: Vec::new(), now: 0, _typed: typed, _seeking });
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

    /// Không phân biệt hoa thường và dấu. Bảng lớn mất một lúc nên làm ở luồng nền.
    fn seek(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let wanted = fold(find.input.read(cx).text().trim());
        if wanted.is_empty() {
            (find.found, find.now, find._seeking) = (Vec::new(), 0, Task::ready(()));
            return cx.notify();
        }
        let rows = self.sheet.rows.clone();
        let work = cx.background_spawn(async move {
            let cells =
                rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().map(move |c| (r, c)));
            let hits = cells.filter(|(_, (_, text))| fold(text).contains(&wanted));
            hits.map(|(r, (c, _))| (r + 1, c)).take(MOST_FOUND).collect::<Vec<_>>()
        });
        find._seeking = cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(find) = &mut this.find else { return };
                (find.found, find.now) = (found, 0);
                this.step(0, cx);
            });
        });
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        find.now = crate::root::turn(find.now, find.found.len(), by);
        if let Some(&(row, column)) = find.found.get(find.now) {
            self.picked = Some((row, column));
            self.reveal(row, column);
        }
        cx.notify();
    }

    /// Cuộn dọc rồi ngang, chỉ khi ô chưa nằm trong khung.
    fn reveal(&self, row: usize, column: usize) {
        self.scroll.scroll_to_item(row - 1, ScrollStrategy::Center);
        let handle = self.scroll.0.borrow().base_handle.clone();
        let from: f32 = self.sheet.columns[..column].iter().map(|c| c.0).sum();
        let (left, right) = (px(from), px(from + self.sheet.columns[column].0 + 80.));
        let (at, wide) = (handle.offset(), handle.bounds().size.width);
        if left < -at.x || right > wide - at.x {
            handle.set_offset(point((wide / 3. - left).min(Pixels::ZERO), at.y));
        }
    }

    fn finder(&self, find: &Find, cx: &mut Context<Self>) -> Div {
        let count = match (find.input.read(cx).text().trim().is_empty(), find.found.len()) {
            (true, _) => String::new(),
            (_, 0) => t!("none").into(),
            (_, all) => format!("{}/{all}{}", find.now + 1, if all == MOST_FOUND { "+" } else { "" }),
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
                quiet_icon_button("dong-tim", icon::CLOSE)
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }

    fn cell(&self, (row, column): (usize, usize)) -> Option<&SharedString> {
        let row = if row == 0 { &self.sheet.head } else { self.sheet.rows.get(row - 1)? };
        row.get(column)
    }

    /// Những cột đang nhìn thấy, và khoảng trống trước chúng.
    fn visible(&self) -> (Range<usize>, f32) {
        let handle = &self.scroll.0.borrow().base_handle;
        let from = f32::from(-handle.offset().x) / f32::from(px(1.));
        let wide = f32::from(handle.bounds().size.width) / f32::from(px(1.));
        // Lần đầu chưa biết khung rộng bao nhiêu.
        let to = from + if wide > 1. { wide } else { 1600. };
        let (mut at, mut first, mut before, mut last) = (0., None, 0., 0);
        for (i, (width, _)) in self.sheet.columns.iter().enumerate() {
            if at + width >= from && at <= to {
                if first.is_none() {
                    (first, before) = (Some(i), at);
                }
                last = i + 1;
            }
            at += width;
        }
        (first.unwrap_or(0)..last, before)
    }

    fn line(&self, row: usize, cx: &mut Context<Self>) -> Div {
        let (columns, before) = self.visible();
        let whole: f32 = self.sheet.columns.iter().map(|c| c.0).sum();
        let digits = self.sheet.rows.len().to_string().len() as f32;
        let cells = columns.map(|column| {
            let (width, number) = self.sheet.columns[column];
            let text = self.cell((row, column)).cloned().unwrap_or_default();
            // Ô nhiều dòng thì trong bảng chỉ hiện dòng đầu.
            let text = text.lines().next().map_or(SharedString::default(), |l| l.to_owned().into());
            let chosen = self.picked == Some((row, column));
            div()
                .id(("o", row * 4096 + column))
                .flex_none()
                .w(px(width))
                .h_full()
                .px_2()
                .flex()
                .items_center()
                .border_r_1()
                .border_color(tokens::line())
                .when(number, |d| d.justify_end())
                .when(chosen, |d| d.bg(tokens::selection()))
                .child(div().min_w_0().truncate().child(text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.picked = Some((row, column));
                    cx.notify();
                }))
        });
        div()
            .h(px(ROW))
            .min_w(px(whole + 20. + 8. * digits))
            .flex()
            .border_b_1()
            .border_color(tokens::line())
            .whitespace_nowrap()
            .child(
                div()
                    .flex_none()
                    .w(px(20. + 8. * digits))
                    .h_full()
                    .pr_2()
                    .flex()
                    .items_center()
                    .justify_end()
                    .border_r_1()
                    .border_color(tokens::line())
                    .text_color(tokens::ring())
                    .when(row > 0, |d| d.child(row.to_string())),
            )
            .child(div().flex_none().w(px(before)))
            .children(cells)
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.picked.and_then(|at| self.cell(at)) {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }
}

impl Render for TableView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = cx.processor(|this, range: Range<usize>, _, cx| {
            range.map(|row| this.line(row + 1, cx)).collect::<Vec<_>>()
        });
        let body = uniform_list("hang", self.sheet.rows.len(), rows)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(Some(0))
            .track_scroll(&self.scroll)
            .size_full();
        // Hàng đầu nằm ngoài danh sách nên tự đi ngang theo nó.
        let across = self.scroll.0.borrow().base_handle.offset().x;
        let head = self.line(0, cx).absolute().left(across).top_0();
        let (rows, columns) = (self.sheet.rows.len(), self.sheet.columns.len());
        let picked = self.picked.and_then(|at| self.cell(at)).cloned();
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .key_context("Code")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::copy))
            .text_size(px(13.))
            .child(
                div()
                    .flex_none()
                    .relative()
                    .h(px(ROW))
                    .overflow_hidden()
                    .bg(tokens::panel())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(head),
            )
            .child(div().flex_1().min_h_0().child(body))
            .child(
                div()
                    .id("tron-o")
                    .flex_none()
                    .max_h(px(140.))
                    .overflow_y_scroll()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(tokens::line())
                    .child(match picked {
                        Some(text) => div().child(text).into_any_element(),
                        None => note(t!("{rows} rows, {columns} columns")).text_xs().into_any_element(),
                    }),
            )
            .children(self.find.as_ref().map(|f| self.finder(f, cx)))
    }
}
