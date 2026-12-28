//! Đọc mã nguồn hoặc diff: tô màu, bôi chép, tìm. Chỉ dựng những dòng đang nhìn thấy.

use crate::code::Code;
use crate::diff::{Kind, Line};
use crate::root::{Cancel, Copy, FindNext, FindPrevious, SelectAll};
use crate::syntax::Colors;
use crate::ui::atoms::input::Changed;
use crate::ui::atoms::*;
use crate::ui::molecules::find_bar;
use crate::ui::pick::Pick;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use std::ops::Range;
use x_agents_lang::t;

/// Dòng dài hơn thế này (file đã nén) chỉ hiện phần đầu; chép vẫn được cả dòng.
const LONGEST: usize = 2000;
const MOST_FOUND: usize = 5000;

/// Bấm chuột phải: đang bôi gì, thuộc những dòng nào của file.
#[derive(Clone)]
pub struct CodeMenu {
    pub at: Point<Pixels>,
    pub text: Option<String>,
    pub lines: Option<(u32, u32)>,
}

struct Find {
    input: Entity<TextInput>,
    found: Vec<(usize, Range<usize>)>,
    now: usize,
    _changes: Subscription,
}

pub struct CodeView {
    pub focus: FocusHandle,
    code: Code,
    widest: Option<usize>,
    pick: Pick,
    find: Option<Find>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<CodeMenu> for CodeView {}

/// Phần của dòng được đưa lên màn hình.
fn shown(text: &SharedString) -> SharedString {
    if text.len() <= LONGEST {
        return text.clone();
    }
    let end = (0..=LONGEST).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    text[..end].to_owned().into()
}

/// Mọi chỗ khớp, không phân biệt hoa thường.
fn search(lines: &[Line], wanted: &str) -> Vec<(usize, Range<usize>)> {
    let wanted: Vec<char> = wanted.chars().flat_map(char::to_lowercase).collect();
    let Some(&first) = wanted.first() else { return Vec::new() };
    let mut out = Vec::new();
    for (row, line) in lines.iter().enumerate().filter(|(_, l)| !matches!(l.kind, Kind::Hunk | Kind::Note)) {
        let mut from = 0;
        while let Some(at) = line.text[from..].find(|c: char| c.to_lowercase().next() == Some(first)) {
            let start = from + at;
            let (mut left, mut end) = (&wanted[..], start);
            for c in line.text[start..].chars() {
                let lower: Vec<char> = c.to_lowercase().collect();
                let Some(rest) = left.strip_prefix(lower.as_slice()) else { break };
                (left, end) = (rest, end + c.len_utf8());
                if left.is_empty() {
                    break;
                }
            }
            if left.is_empty() {
                out.push((row, start..end));
                if out.len() == MOST_FOUND {
                    return out;
                }
                from = end;
            } else {
                from = start + line.text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    out
}

impl CodeView {
    pub fn new(diff: bool, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            code: Code::empty(diff),
            widest: None,
            pick: Pick::default(),
            find: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn show(&mut self, code: Code, cx: &mut Context<Self>) {
        self.widest = (0..code.lines.len()).max_by_key(|&i| code.lines[i].text.len().min(LONGEST));
        // Nội dung đổi thì vùng bôi cũ không còn nghĩa; giống hệt thì giữ.
        if self.code.lines != code.lines {
            self.pick.clear();
        }
        self.code = code;
        self.seek(false, cx);
        cx.notify();
    }

    pub fn refine(&mut self, colors: Colors, cx: &mut Context<Self>) {
        self.code.refine(colors);
        cx.notify();
    }

    pub fn to_top(&self) {
        self.scroll.0.borrow().base_handle.set_offset(Point::default());
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Tới dòng này của file và bôi sẵn nó.
    pub fn go_to(&mut self, line: u32, cx: &mut Context<Self>) {
        let Some(row) = self.code.lines.iter().position(|l| l.new == Some(line)) else { return };
        self.pick.set((row, 0), (row, self.code.lines[row].text.len()));
        self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        cx.notify();
    }

    fn text(&self) -> Option<String> {
        if self.pick.is_empty() {
            return None;
        }
        let ((first, _), (last, _)) = self.pick.ends();
        let rows = first..=last.min(self.code.lines.len().checked_sub(1)?);
        let parts = rows.map(|row| {
            let whole = &self.code.lines[row].text;
            let seen = shown(whole).len();
            let range = self.pick.on(row, seen).unwrap_or(0..0);
            // Bôi tới hết phần nhìn thấy của dòng bị cắt là muốn cả dòng.
            let end = if range.end == seen { whole.len() } else { range.end };
            whole.get(range.start..end).unwrap_or_default().to_owned()
        });
        Some(parts.collect::<Vec<_>>().join("\n"))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.code.lines.last() {
            self.pick.set((0, 0), (self.code.lines.len() - 1, last.text.len()));
            cx.notify();
        }
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| TextInput::new(t!("Find in file"), cx).bare());
            let changes = cx.subscribe(&input, |this, _, _: &Changed, cx| this.seek(true, cx));
            self.find = Some(Find { input, found: Vec::new(), now: 0, _changes: changes });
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

    /// Tìm lại. `jump` khi chữ cần tìm vừa đổi: nhảy tới chỗ khớp đầu tiên từ dòng đang xem trở xuống.
    fn seek(&mut self, jump: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        find.found = search(&self.code.lines, find.input.read(cx).text());
        find.now = find.now.min(find.found.len().saturating_sub(1));
        if jump {
            let above = -self.scroll.0.borrow().base_handle.offset().y;
            let top = (above / text_px(20.)).max(0.) as usize;
            find.now = find.found.iter().position(|(row, _)| *row >= top).unwrap_or(0);
            self.reveal_found();
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        find.now = crate::root::turn(find.now, find.found.len(), by);
        self.reveal_found();
        cx.notify();
    }

    fn reveal_found(&self) {
        if let Some((row, _)) = self.find.as_ref().and_then(|f| f.found.get(f.now)) {
            self.scroll.scroll_to_item(*row, ScrollStrategy::Center);
        }
    }

    fn menu(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let ((mut first, start), (last, end)) = self.pick.ends();
        // Bôi từ cuối dòng trước thì dòng đó chưa thật sự được chọn.
        if last > first && self.code.lines.get(first).is_some_and(|l| start >= l.text.len()) {
            first += 1;
        }
        // Tới đầu dòng sau cũng vậy.
        let last = if end == 0 && last > first { last - 1 } else { last };
        let rows = if self.pick.is_empty() || row < first || row > last { row..=row } else { first..=last };
        let mut numbers = self.code.lines[rows.clone()].iter().filter_map(|l| l.new);
        let lines = numbers.next().map(|a| (a, numbers.next_back().unwrap_or(a)));
        let text = self.text().filter(|_| !self.pick.is_empty() && rows.contains(&last));
        cx.emit(CodeMenu { at, text, lines });
    }

    fn row(&self, row: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let line = &self.code.lines[row];
        let text = shown(&line.text);
        let inks = self.code.inks(row, &text).into_iter();
        let mut looks: Looks = inks.map(|(r, ink)| (r, HighlightStyle::from(ink_color(ink)))).collect();
        if let Some(find) = &self.find {
            let from = find.found.partition_point(|(r, _)| *r < row);
            let here = find.found[from..].iter().take_while(|(r, _)| *r == row).enumerate();
            let marks = here.filter(|(_, (_, r))| r.end <= text.len()).map(|(i, (_, r))| {
                let strength = if from + i == find.now { 0.75 } else { 0.3 };
                (r.clone(), back(tokens::calling().opacity(strength)))
            });
            looks = combine_highlights(looks, marks.collect::<Looks>()).collect();
        }
        if let Some(range) = self.pick.on(row, text.len()) {
            looks = combine_highlights(looks, [(range, back(tokens::selection()))]).collect();
        }
        let cut = line.text.len() - text.len();
        let body = StyledText::new(text.clone()).with_highlights(looks);
        let (press, drag) = (body.layout().clone(), body.layout().clone());
        // Bấm vào khoảng trống trên dưới chữ vẫn tính là dòng này.
        let spot = |layout: &TextLayout, at: Point<Pixels>| {
            let at = point(at.x, layout.bounds().center().y);
            layout.index_for_position(at).unwrap_or_else(|near| near)
        };
        let number = |n: Option<u32>, width: Pixels| {
            div()
                .flex_none()
                .w(width)
                .pr_2()
                .flex()
                .justify_end()
                .text_color(tokens::ring())
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        let (sign, tint) = match line.kind {
            Kind::Added => ("+", Some(tokens::good())),
            Kind::Removed => ("−", Some(tokens::danger())),
            _ => (" ", None),
        };
        div()
            .id(row)
            .min_w_full()
            .flex()
            .h(text_px(20.))
            .whitespace_nowrap()
            .cursor_text()
            .when_some(tint, |d, tint| d.bg(tint.opacity(0.13)))
            .when(line.kind == Kind::Hunk, |d| d.bg(tokens::panel()).text_color(tokens::busy()))
            .when(line.kind == Kind::Note, |d| d.text_color(tokens::dim()))
            .map(|d| {
                if !self.code.diff {
                    let digits = self.code.lines.len().to_string().len() as f32;
                    return d.child(number(line.new, text_px(20. + 8. * digits)));
                }
                d.child(number(line.old, text_px(42.))).child(number(line.new, text_px(42.))).child(
                    div().flex_none().w(px(16.)).children(tint.map(|t| div().text_color(t).child(sign))),
                )
            })
            .child(div().flex_none().pl_1().pr_4().child(body))
            .when(cut > 0, |d| d.child(note(t!("… {cut} more characters")).flex_none().pr_4()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.pick.press(row, spot(&press, e.position), &text, e.click_count, e.modifiers.shift);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) && this.pick.drag(row, spot(&drag, e.position))
                {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.menu(row, e.position, cx);
                }),
            )
    }

    fn finder(&self, find: &Find, cx: &mut Context<Self>) -> Div {
        let count = match (find.input.read(cx).text().is_empty(), find.found.len()) {
            (true, _) => String::new(),
            (_, 0) => t!("not found").into(),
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
                quiet_icon_button("x-agents", icon::DOWN)
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(
                quiet_icon_button("dong", icon::CLOSE)
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }
}

impl Render for CodeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = cx.processor(|this, range: Range<usize>, _, cx| {
            range.map(|row| this.row(row, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("dong", self.code.lines.len(), rows)
            // Dòng dài thì cuộn ngang, theo bề rộng của dòng dài nhất.
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(self.widest)
            .track_scroll(&self.scroll)
            .size_full()
            .when(!self.code.diff, |l| l.py_2());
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
            // Phông đặt ở ngoài: danh sách đo bề rộng dòng trước khi nó kịp áp phông của chính mình.
            .child(div().size_full().font_family(tokens::mono()).text_size(text_px(13.)).child(list))
            .children(self.find.as_ref().map(|f| self.finder(f, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, search, shown};
    use crate::code::Code;
    use gpui::SharedString;

    #[test]
    fn finds_without_caring_about_case() {
        let lines = Code::file("Mở ĐÂY\nđây đây\n\nkhông", "a".as_ref()).lines;
        let found = search(&lines, "đây");
        assert_eq!(found.len(), 3);
        assert_eq!(&lines[0].text[found[0].1.clone()], "ĐÂY");
        assert!(search(&lines, "").is_empty());
        assert_eq!(search(&Code::file("aaa", "a".as_ref()).lines, "aa").len(), 1);
    }

    #[test]
    fn long_lines_are_cut_between_letters() {
        let long: SharedString = "ặ".repeat(3000).into();
        assert!(shown(&long).len() <= LONGEST && long.starts_with(shown(&long).as_ref()));
    }
}
