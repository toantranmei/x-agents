//! Ô gõ nhiều dòng: tự cao lên theo chữ, tới mức nào đó thì cuộn. Gõ được bằng bộ gõ tiếng Việt.

use super::edit::Edit;
use super::input::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::ops::Range;

/// Cao nhất ngần này dòng rồi cuộn.
const TALLEST: f32 = 12.;
const REMEMBER: usize = 200;

pub enum AreaEvent {
    Changed,
    /// Bấm Enter.
    Submit,
    /// Mũi tên lên khi đang ở dòng đầu, xuống khi đang ở dòng cuối.
    Edge(isize),
    /// Dán thứ không phải chữ.
    Paste(ClipboardItem),
}

pub struct TextArea {
    pub focus: FocusHandle,
    edit: Edit,
    placeholder: SharedString,
    drawn: Option<Drawn>,
    /// Đã cuộn xuống bao nhiêu.
    scroll: Pixels,
    /// Con trỏ vừa đổi chỗ: cuộn cho thấy nó.
    follow: bool,
    dragging: bool,
    /// Cột cần giữ khi đi lên đi xuống qua các dòng ngắn dài khác nhau.
    column: Option<Pixels>,
    past: Vec<(String, usize)>,
    /// Lần sửa trước là gõ thêm chữ: gộp vào một lần hoàn tác.
    typing: bool,
}

/// Chữ đã xếp dòng. Mỗi phần tử là một dòng người gõ, có thể gập thành nhiều dòng trên màn hình.
struct Drawn {
    lines: Vec<(usize, Pixels, WrappedLine)>,
    height: Pixels,
    line: Pixels,
    bounds: Bounds<Pixels>,
}

impl Drawn {
    fn place(&self, at: usize) -> Point<Pixels> {
        let row = self.lines.iter().rposition(|(start, ..)| *start <= at).unwrap_or(0);
        let Some((start, top, line)) = self.lines.get(row) else { return Point::default() };
        let spot = line.position_for_index((at - start).min(line.len()), self.line).unwrap_or_default();
        point(spot.x, spot.y + *top)
    }

    /// `at` tính từ góc trên trái của toàn bộ chữ, kể cả phần đã cuộn qua.
    fn index(&self, at: Point<Pixels>) -> usize {
        let y = at.y.max(gpui::px(0.));
        let row = self.lines.iter().rposition(|(_, top, _)| *top <= y).unwrap_or(0);
        let Some((start, top, line)) = self.lines.get(row) else { return 0 };
        let most = line.size(self.line).height - gpui::px(1.);
        let spot = point(at.x.max(gpui::px(0.)), (y - *top).min(most));
        start + line.closest_index_for_position(spot, self.line).unwrap_or_else(|near| near)
    }
}

impl EventEmitter<AreaEvent> for TextArea {}

impl TextArea {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            edit: Edit::default(),
            placeholder: placeholder.into(),
            drawn: None,
            scroll: gpui::px(0.),
            follow: true,
            dragging: false,
            column: None,
            past: Vec::new(),
            typing: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    /// Con trỏ đứng ở đâu, tính theo byte.
    pub fn head(&self) -> usize {
        self.edit.head
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        if self.placeholder != text {
            self.placeholder = text;
            cx.notify();
        }
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace(0..self.edit.text.len(), text, cx);
    }

    /// Thay một đoạn, con trỏ đứng sau chữ mới.
    pub fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let typing = range.is_empty() && !text.contains(char::is_whitespace);
        if self.edit.marked.is_none() && !(typing && self.typing) {
            self.past.push((self.edit.text.clone(), self.edit.head));
            if self.past.len() > REMEMBER {
                self.past.remove(0);
            }
        }
        self.typing = typing;
        self.edit.replace(range, &text.replace("\r\n", "\n").replace('\r', "\n"));
        self.moved(cx);
        cx.emit(AreaEvent::Changed);
    }

    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace(self.edit.selection(), text, cx);
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.column = None;
        self.follow = true;
        cx.notify();
    }

    fn put(&mut self, at: usize, keep_anchor: bool, cx: &mut Context<Self>) {
        self.edit.put(at, keep_anchor);
        self.typing = false;
        self.moved(cx);
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let Some((text, head)) = self.past.pop() else { return };
        self.edit.set(&text);
        self.edit.put(head.min(text.len()), false);
        self.typing = false;
        self.moved(cx);
        cx.emit(AreaEvent::Changed);
    }

    /// Lên hoặc xuống một dòng trên màn hình.
    fn vertical(&mut self, by: isize, extend: bool, cx: &mut Context<Self>) {
        let Some(drawn) = &self.drawn else { return };
        let now = drawn.place(self.edit.head);
        let x = self.column.unwrap_or(now.x);
        let y = now.y + drawn.line * by as f32;
        if y < gpui::px(0.) || y >= drawn.height {
            if !extend {
                cx.emit(AreaEvent::Edge(by));
            }
            return self.put(if by < 0 { 0 } else { self.edit.text.len() }, extend, cx);
        }
        let to = drawn.index(point(x, y + drawn.line / 2.));
        self.put(to, extend, cx);
        self.column = Some(x);
    }

    /// Đầu hoặc cuối dòng đang đứng.
    fn edge(&self, end: bool) -> usize {
        let (text, head) = (&self.edit.text, self.edit.head);
        if end {
            text[head..].find('\n').map_or(text.len(), |i| head + i)
        } else {
            text[..head].rfind('\n').map_or(0, |i| i + 1)
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let sel = self.edit.selection();
        if !sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.edit.text[sel].to_owned()));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let other = item.entries().iter().any(|e| !matches!(e, ClipboardEntry::String(_)));
        match item.text().filter(|t| !t.is_empty() && !other) {
            Some(text) => self.insert(&text, cx),
            None => cx.emit(AreaEvent::Paste(item)),
        }
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        let Some(drawn) = self.drawn.as_ref().filter(|_| !self.edit.text.is_empty()) else { return 0 };
        drawn.index(point(at.x - drawn.bounds.left(), at.y - drawn.bounds.top() + self.scroll))
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.edit.byte_at(range.start)..self.edit.byte_at(range.end);
        *actual = Some(self.edit.to_utf16(&range));
        Some(self.edit.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.edit.to_utf16(&self.edit.selection());
        Some(UTF16Selection { range, reversed: self.edit.head < self.edit.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.edit.marked.as_ref().map(|r| self.edit.to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.edit.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.edit.target(range), text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.edit.target(range);
        self.replace(range.clone(), text, cx);
        self.edit.marked = (!text.is_empty()).then_some(range.start..self.edit.head);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let drawn = self.drawn.as_ref()?;
        let spot = drawn.place(self.edit.byte_at(range.start));
        let at = bounds.origin + point(spot.x, spot.y - self.scroll);
        Some(Bounds::new(at, size(px(2.), drawn.line)))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.edit.to_utf16(&(0..self.index_at(at))).end)
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextArea {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("o-go")
            .key_context("TextArea")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                this.replace(this.edit.doomed(this.edit.step(false)), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                this.replace(this.edit.doomed(this.edit.step(true)), "", cx);
            }))
            .on_action(cx.listener(|this, _: &EraseWord, _, cx| {
                this.replace(this.edit.doomed(this.edit.word(false)), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.put(this.edit.arrow(false), false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.put(this.edit.arrow(true), false, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.put(this.edit.step(false), true, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.put(this.edit.step(true), true, cx)))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| this.put(this.edit.word(false), false, cx)))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| this.put(this.edit.word(true), false, cx)))
            .on_action(
                cx.listener(|this, _: &SelectWordLeft, _, cx| this.put(this.edit.word(false), true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectWordRight, _, cx| this.put(this.edit.word(true), true, cx)),
            )
            .on_action(cx.listener(|this, _: &Home, _, cx| this.put(this.edge(false), false, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.put(this.edge(true), false, cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.vertical(-1, false, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.vertical(1, false, cx)))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.vertical(-1, true, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.vertical(1, true, cx)))
            .on_action(cx.listener(|this, _: &NewLine, _, cx| this.insert("\n", cx)))
            .on_action(cx.listener(|_, _: &Submit, _, cx| cx.emit(AreaEvent::Submit)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.edit.anchor = 0;
                this.put(this.edit.text.len(), true, cx);
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.copy(cx);
                this.insert("", cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.dragging = true;
                    let at = this.index_at(e.position);
                    this.put(at, e.modifiers.shift, cx);
                    if e.click_count == 2 {
                        this.edit.anchor = this.edit.word(false);
                        this.put(this.edit.word(true), true, cx);
                    } else if e.click_count > 2 {
                        this.edit.anchor = this.edge(false);
                        this.put(this.edge(true), true, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging && e.pressed_button == Some(MouseButton::Left) {
                    this.put(this.index_at(e.position), true, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let Some(drawn) = &this.drawn else { return };
                let most = (drawn.height - drawn.bounds.size.height).max(gpui::px(0.));
                let to =
                    (this.scroll - e.delta.pixel_delta(window.line_height()).y).clamp(gpui::px(0.), most);
                if to != this.scroll {
                    this.scroll = to;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(AreaText(cx.entity()))
    }
}

struct AreaText(Entity<TextArea>);

fn shape(area: &TextArea, width: Pixels, window: &Window) -> Vec<(usize, Pixels, WrappedLine)> {
    let style = window.text_style();
    let (text, color) = if area.edit.text.is_empty() {
        (area.placeholder.clone(), tokens::dim().opacity(0.7))
    } else {
        (area.edit.text.clone().into(), style.color)
    };
    let run = |len, marked: bool| TextRun {
        len,
        font: style.font(),
        color,
        background_color: None,
        underline: marked.then(|| UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false }),
        strikethrough: None,
    };
    let marked = area.edit.marked.clone().unwrap_or(0..0);
    let runs: Vec<TextRun> =
        [run(marked.start, false), run(marked.len(), true), run(text.len() - marked.end, false)]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect();
    let font = style.font_size.to_pixels(window.rem_size());
    let lines = window.text_system().shape_text(text, font, &runs, Some(width), None).unwrap_or_default();
    let (mut start, mut top) = (0, gpui::px(0.));
    let mut out = Vec::new();
    for line in lines {
        let (len, height) = (line.len(), line.size(window.line_height()).height);
        out.push((start, top, line));
        start += len + 1;
        top += height;
    }
    out
}

fn height(lines: &[(usize, Pixels, WrappedLine)], line: Pixels) -> Pixels {
    lines.last().map_or(line, |(_, top, l)| *top + l.size(line).height)
}

impl Element for AreaText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let area = self.0.clone();
        let style = Style { size: size(relative(1.).into(), auto()), ..Style::default() };
        // Cỡ chữ chỉ có trong ngữ cảnh lúc này, nên nhớ lại cho lúc đo.
        let (text, line) = (window.text_style(), window.line_height());
        let id = window.request_measured_layout(style, move |known, space, window, cx| {
            let width = known.width.unwrap_or(match space.width {
                AvailableSpace::Definite(width) => width,
                _ => px(400.),
            });
            let refine = TextStyleRefinement {
                font_family: Some(text.font_family.clone()),
                font_size: Some(text.font_size),
                line_height: Some(line.into()),
                ..Default::default()
            };
            let tall = window
                .with_text_style(Some(refine), |window| height(&shape(area.read(cx), width, window), line));
            size(width, tall.min(line * TALLEST))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = window.line_height();
        let lines = shape(self.0.read(cx), bounds.size.width, window);
        let drawn = Drawn { height: height(&lines, line), lines, line, bounds };
        self.0.update(cx, |area, _| {
            let most = (drawn.height - bounds.size.height).max(gpui::px(0.));
            if std::mem::take(&mut area.follow) {
                let y = drawn.place(if area.edit.text.is_empty() { 0 } else { area.edit.head }).y;
                area.scroll = area.scroll.min(y).max(y + line - bounds.size.height);
            }
            area.scroll = area.scroll.clamp(gpui::px(0.), most);
            area.drawn = Some(drawn);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let Some(drawn) = self.0.update(cx, |area, _| area.drawn.take()) else { return };
        let (selection, head, scroll, empty) = {
            let area = self.0.read(cx);
            (area.edit.selection(), area.edit.head, area.scroll, area.edit.text.is_empty())
        };
        let origin = point(bounds.left(), bounds.top() - scroll);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if !selection.is_empty() {
                let (from, to) = (drawn.place(selection.start), drawn.place(selection.end));
                let mut y = from.y;
                while y <= to.y {
                    let left = if y == from.y { from.x } else { gpui::px(0.) };
                    // Dòng trống vẫn cho thấy là nó được bôi.
                    let right = if y == to.y { to.x } else { bounds.size.width };
                    let area =
                        Bounds::from_corners(point(left, y), point(right.max(left + px(3.)), y + drawn.line));
                    window.paint_quad(fill(area + origin, tokens::selection()));
                    y += drawn.line;
                }
            }
            for (_, top, line) in &drawn.lines {
                let at = origin + point(gpui::px(0.), *top);
                let _ = line.paint(at, drawn.line, TextAlign::Left, None, window, cx);
            }
            if focus.is_focused(window) {
                let spot = origin + drawn.place(if empty { 0 } else { head });
                window.paint_quad(fill(Bounds::new(spot, size(px(1.5), drawn.line)), tokens::accent()));
            }
        });
        self.0.update(cx, |area, _| area.drawn = Some(drawn));
    }
}
