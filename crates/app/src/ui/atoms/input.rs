//! Ô nhập một dòng cho các hộp thoại, gõ được bằng bộ gõ tiếng Việt.

use super::edit::Edit;
use super::surface::field_frame;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::ops::Range;

actions!(
    input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectAll,
        Copy,
        Cut,
        Paste,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        EraseWord,
        Up,
        Down,
        SelectUp,
        SelectDown,
        NewLine,
        Undo,
        Submit
    ]
);

pub struct Changed;

const DOT: &str = "•";

pub struct TextInput {
    pub focus: FocusHandle,
    edit: Edit,
    placeholder: SharedString,
    drawn: Option<(ShapedLine, Bounds<Pixels>)>,
    dragging: bool,
    /// Chữ dài hơn ô thì đã trôi sang trái chừng này.
    slide: Pixels,
    /// Con trỏ vừa đổi chỗ: ô phải trôi theo cho thấy nó.
    follow: bool,
    /// Không viền không nền, để đặt vào khung có sẵn.
    bare: bool,
    /// Mật khẩu: hiện chấm, không cho chép ra.
    hidden: bool,
}

impl EventEmitter<Changed> for TextInput {}

pub fn bindings() -> Vec<KeyBinding> {
    let mac = cfg!(target_os = "macos");
    let mut all = Vec::new();
    for here in [Some("TextInput"), Some("TextArea")] {
        all.extend([
            KeyBinding::new("backspace", Backspace, here),
            KeyBinding::new("delete", Delete, here),
            KeyBinding::new("left", Left, here),
            KeyBinding::new("right", Right, here),
            KeyBinding::new("shift-left", SelectLeft, here),
            KeyBinding::new("shift-right", SelectRight, here),
            KeyBinding::new("home", Home, here),
            KeyBinding::new("end", End, here),
            KeyBinding::new("cmd-left", Home, here),
            KeyBinding::new("cmd-right", End, here),
            KeyBinding::new(if mac { "alt-left" } else { "ctrl-left" }, WordLeft, here),
            KeyBinding::new(if mac { "alt-right" } else { "ctrl-right" }, WordRight, here),
            KeyBinding::new(if mac { "alt-shift-left" } else { "ctrl-shift-left" }, SelectWordLeft, here),
            KeyBinding::new(if mac { "alt-shift-right" } else { "ctrl-shift-right" }, SelectWordRight, here),
            KeyBinding::new(if mac { "alt-backspace" } else { "ctrl-backspace" }, EraseWord, here),
            KeyBinding::new(if mac { "cmd-a" } else { "ctrl-a" }, SelectAll, here),
            KeyBinding::new(if mac { "cmd-c" } else { "ctrl-c" }, Copy, here),
            KeyBinding::new(if mac { "cmd-x" } else { "ctrl-x" }, Cut, here),
            KeyBinding::new(if mac { "cmd-v" } else { "ctrl-v" }, Paste, here),
        ]);
    }
    let area = Some("TextArea");
    all.extend([
        KeyBinding::new("up", Up, area),
        KeyBinding::new("down", Down, area),
        KeyBinding::new("shift-up", SelectUp, area),
        KeyBinding::new("shift-down", SelectDown, area),
        KeyBinding::new("enter", Submit, area),
        KeyBinding::new("shift-enter", NewLine, area),
        KeyBinding::new("alt-enter", NewLine, area),
        KeyBinding::new(if mac { "cmd-z" } else { "ctrl-z" }, Undo, area),
    ]);
    all
}

impl TextInput {
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>) {
        self.placeholder = text.into();
    }

    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            edit: Edit::default(),
            placeholder: placeholder.into(),
            drawn: None,
            dragging: false,
            slide: Pixels::ZERO,
            follow: false,
            bare: false,
            hidden: false,
        }
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    /// Chỗ trong chữ được vẽ ứng với chỗ trong chữ thật.
    fn shown_at(&self, at: usize) -> usize {
        if self.hidden { self.edit.text[..at].chars().count() * DOT.len() } else { at }
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit.set(text);
        // Chữ mới từ bên ngoài: cho xem từ đầu, trừ khi đang gõ ở đây.
        (self.slide, self.follow) = (Pixels::ZERO, false);
        cx.notify();
        cx.emit(Changed);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.edit.anchor = 0;
        self.put_cursor(self.edit.text.len(), true, cx);
        // Bôi hết thì vẫn để nhìn thấy phần đầu.
        self.follow = false;
    }

    fn put_cursor(&mut self, at: usize, keep_anchor: bool, cx: &mut Context<Self>) {
        self.edit.put(at, keep_anchor);
        self.follow = true;
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        // Một dòng thôi: chữ dán nhiều dòng thành một dòng.
        self.edit.replace(range, &text.replace(['\n', '\r', '\t'], " "));
        self.follow = true;
        cx.notify();
        cx.emit(Changed);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let sel = self.edit.selection();
        if !sel.is_empty() && !self.hidden {
            cx.write_to_clipboard(ClipboardItem::new_string(self.edit.text[sel].to_owned()));
        }
    }

    /// Trôi tối đa tới khi chữ cuối cùng sát mép phải.
    fn in_reach(&self, slide: Pixels) -> Pixels {
        let most = self.drawn.as_ref().map_or(Pixels::ZERO, |(line, b)| line.width + px(2.) - b.size.width);
        slide.min(most).max(Pixels::ZERO)
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        match &self.drawn {
            Some((line, bounds)) if !self.edit.text.is_empty() => {
                let at = line.closest_index_for_x(at.x - bounds.left() + self.slide);
                match self.hidden {
                    true => {
                        let mut ends = self.edit.text.char_indices().map(|(i, _)| i);
                        ends.nth(at / DOT.len()).unwrap_or(self.edit.text.len())
                    }
                    false => at.min(self.edit.text.len()),
                }
            }
            _ => 0,
        }
    }
}

impl EntityInputHandler for TextInput {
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
        Some(UTF16Selection {
            range: self.edit.to_utf16(&self.edit.selection()),
            reversed: self.edit.head < self.edit.anchor,
        })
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
        let (line, _) = self.drawn.as_ref()?;
        let x =
            |at: usize| bounds.left() - self.slide + line.x_for_index(self.shown_at(self.edit.byte_at(at)));
        Some(Bounds::from_corners(point(x(range.start), bounds.top()), point(x(range.end), bounds.bottom())))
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

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = if self.bare { div() } else { field_frame(self.focus.is_focused(window)) };
        frame
            .key_context("TextInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                let range = this.edit.doomed(this.edit.step(false));
                this.replace(range, "", cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                let range = this.edit.doomed(this.edit.step(true));
                this.replace(range, "", cx);
            }))
            .on_action(
                cx.listener(|this, _: &Left, _, cx| this.put_cursor(this.edit.arrow(false), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Right, _, cx| this.put_cursor(this.edit.arrow(true), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectLeft, _, cx| this.put_cursor(this.edit.step(false), true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectRight, _, cx| this.put_cursor(this.edit.step(true), true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &WordLeft, _, cx| this.put_cursor(this.edit.word(false), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &WordRight, _, cx| this.put_cursor(this.edit.word(true), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectWordLeft, _, cx| {
                    this.put_cursor(this.edit.word(false), true, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectWordRight, _, cx| {
                    this.put_cursor(this.edit.word(true), true, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &EraseWord, _, cx| {
                this.replace(this.edit.doomed(this.edit.word(false)), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.put_cursor(0, false, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.put_cursor(this.edit.text.len(), false, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.copy(cx);
                this.replace(this.edit.selection(), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    this.replace(this.edit.selection(), text.trim_end_matches('\n'), cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.dragging = true;
                    this.put_cursor(this.index_at(e.position), e.modifiers.shift, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging {
                    this.put_cursor(this.index_at(e.position), true, cx);
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                // Chuột chỉ có bánh lăn dọc thì lăn dọc cũng là đi ngang.
                let by = e.delta.pixel_delta(px(20.));
                let by = if by.x.abs() > by.y.abs() { by.x } else { by.y };
                let was = this.slide;
                this.slide = this.in_reach(was - by);
                if this.slide != was {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .w_full()
            .child(div().flex_1().min_w_0().overflow_hidden().child(InputLine(cx.entity())))
    }
}

struct InputLine(Entity<TextInput>);

impl Element for InputLine {
    type RequestLayoutState = ();
    type PrepaintState = ShapedLine;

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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style =
            Style { size: size(relative(1.).into(), window.line_height().into()), ..Style::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ShapedLine {
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if input.edit.text.is_empty() {
            (input.placeholder.clone(), tokens::dim().opacity(0.7))
        } else {
            let text = match input.hidden {
                true => DOT.repeat(input.edit.text.chars().count()),
                false => input.edit.text.clone(),
            };
            (text.into(), style.color)
        };
        let run = |len, marked: bool| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline: marked.then(|| UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false }),
            strikethrough: None,
        };
        let marked = input.edit.marked.clone().unwrap_or(0..0);
        let marked = input.shown_at(marked.start)..input.shown_at(marked.end);
        let runs: Vec<TextRun> =
            [run(marked.start, false), run(marked.len(), true), run(text.len() - marked.end, false)]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        window.text_system().shape_line(text, font_size, &runs, None)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        line: &mut ShapedLine,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, selection, head) = {
            let input = self.0.read(cx);
            let sel = input.edit.selection();
            let sel = input.shown_at(sel.start)..input.shown_at(sel.end);
            (input.focus.clone(), sel, input.shown_at(input.edit.head))
        };
        let empty = self.0.read(cx).edit.text.is_empty();
        let caret = line.x_for_index(if empty { 0 } else { head });
        let slide = self.0.update(cx, |input, _| {
            input.drawn = Some((line.clone(), bounds));
            let mut slide = input.slide;
            if std::mem::take(&mut input.follow) {
                slide = slide.min(caret).max(caret + px(2.) - bounds.size.width);
            }
            input.slide = if empty { Pixels::ZERO } else { input.in_reach(slide) };
            input.slide
        });
        let from = bounds.left() - slide;
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let x = |at| if empty { bounds.left() } else { from + line.x_for_index(at) };
        if !selection.is_empty() {
            let area = Bounds::from_corners(
                point(x(selection.start), bounds.top()),
                point(x(selection.end), bounds.bottom()),
            );
            window.paint_quad(fill(area, tokens::selection()));
        }
        let _ =
            line.paint(point(from, bounds.top()), window.line_height(), TextAlign::Left, None, window, cx);
        if focus.is_focused(window) {
            let caret = Bounds::new(point(x(head), bounds.top()), size(px(1.5), bounds.size.height));
            window.paint_quad(fill(caret, tokens::accent()));
        }
    }
}
