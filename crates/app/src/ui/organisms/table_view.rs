//! Bảng của file CSV hay TSV: hàng đầu đứng yên, bấm một ô để xem trọn chữ và chép.

use crate::root::Copy;
use crate::ui::atoms::*;
use crate::ui::tokens;
// Ô phải lớn theo cỡ chữ người dùng chọn.
use crate::ui::tokens::text_px as px;
use gpui::{prelude::*, *};
use std::ops::Range;
use x_agents_lang::t;
use x_agents_view::table;

/// Bảng đã đọc xong. Tính ở luồng nền.
pub struct Sheet {
    head: Vec<SharedString>,
    rows: Vec<Vec<SharedString>>,
    /// Bề rộng từng cột, và cột nào toàn số.
    columns: Vec<(f32, bool)>,
}

impl Sheet {
    pub fn read(text: &str, tabs: bool) -> Option<Self> {
        let mut rows = table::rows(text, table::separator(text, tabs), usize::MAX).into_iter();
        let head = rows.next()?;
        let neat = |row: Vec<String>| row.into_iter().map(SharedString::from).collect::<Vec<_>>();
        let rows: Vec<_> = rows.map(neat).collect();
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
        Some(Self { head: neat(head), rows, columns })
    }
}

pub struct TableView {
    pub focus: FocusHandle,
    sheet: Sheet,
    scroll: UniformListScrollHandle,
    /// Hàng và cột đang chọn; hàng 0 là hàng đầu của bảng.
    picked: Option<(usize, usize)>,
}

const ROW: f32 = 26.;

impl TableView {
    pub fn new(sheet: Sheet, cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), sheet, scroll: UniformListScrollHandle::new(), picked: None }
    }

    /// File vừa đổi: thay nội dung, vẫn đứng ở chỗ đang xem.
    pub fn show(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        self.sheet = sheet;
        cx.notify();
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
    }
}
