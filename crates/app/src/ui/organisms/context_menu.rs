//! Menu chuột phải, dùng chung cho mọi chỗ. Nội dung từng menu nằm ở `root/context.rs`.

use crate::layout::Tint;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::rc::Rc;

fn width() -> Pixels {
    px(if cfg!(target_os = "macos") { 256. } else { 292. })
}
fn row() -> Pixels {
    px(28.)
}
fn gap() -> Pixels {
    px(9.)
}

type Paint = Rc<dyn Fn(&mut Root, Option<Tint>, &mut Window, &mut Context<Root>)>;
type Run = Rc<dyn Fn(&mut Root, &mut Window, &mut Context<Root>)>;

pub enum Entry {
    Line,
    /// Hàng ô màu; ô đầu là bỏ màu.
    Tints {
        chosen: Option<Tint>,
        run: Paint,
    },
    Item {
        sign: &'static str,
        text: SharedString,
        hint: Option<String>,
        on: bool,
        danger: bool,
        run: Run,
    },
}

/// Phần đầu của bảng chọn cho một liên kết: nó trỏ tới đâu.
struct About {
    shown: SharedString,
    copied: String,
    copy: &'static str,
    set: &'static str,
    gear: Run,
    /// Vừa chép xong.
    done: bool,
}

pub struct ContextMenu {
    about: Option<About>,
    at: Point<Pixels>,
    pub focus: FocusHandle,
    entries: Vec<Entry>,
    index: Option<usize>,
}

impl ContextMenu {
    pub fn new(at: Point<Pixels>, cx: &App) -> Self {
        Self { about: None, at, focus: cx.focus_handle(), entries: Vec::new(), index: None }
    }

    /// Hiện `shown` ở đầu, kèm nút chép `copied` và nút mở cài đặt.
    pub fn about(
        mut self,
        shown: String,
        copied: String,
        copy: &'static str,
        set: &'static str,
        gear: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> Self {
        self.about = Some(About { shown: shown.into(), copied, copy, set, gear: Rc::new(gear), done: false });
        self
    }

    pub fn item(
        mut self,
        sign: &'static str,
        text: impl Into<SharedString>,
        run: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> Self {
        let run = Rc::new(run);
        self.entries.push(Entry::Item { sign, text: text.into(), hint: None, on: true, danger: false, run });
        self
    }

    pub fn tints(
        mut self,
        chosen: Option<Tint>,
        run: impl Fn(&mut Root, Option<Tint>, &mut Window, &mut Context<Root>) + 'static,
    ) -> Self {
        self.entries.push(Entry::Tints { chosen, run: Rc::new(run) });
        self
    }

    pub fn each<T>(self, all: Vec<T>, then: impl Fn(Self, T) -> Self) -> Self {
        all.into_iter().fold(self, then)
    }

    /// Phím tắt của mục vừa thêm.
    pub fn hint(mut self, keys: Option<String>) -> Self {
        if let Some(Entry::Item { hint, .. }) = self.entries.last_mut() {
            *hint = keys;
        }
        self
    }

    /// Mục vừa thêm hiện mờ nếu lúc này không dùng được.
    pub fn enabled(mut self, yes: bool) -> Self {
        if let Some(Entry::Item { on, .. }) = self.entries.last_mut() {
            *on = yes;
        }
        self
    }

    pub fn danger(mut self) -> Self {
        if let Some(Entry::Item { danger, .. }) = self.entries.last_mut() {
            *danger = true;
        }
        self
    }

    pub fn line(mut self) -> Self {
        if !matches!(self.entries.last(), None | Some(Entry::Line)) {
            self.entries.push(Entry::Line);
        }
        self
    }

    pub fn when(self, yes: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if yes { then(self) } else { self }
    }

    /// Tới mục dùng được kế tiếp, hết thì vòng lại.
    pub fn step(&mut self, by: isize) {
        let len = self.entries.len();
        let mut at = self.index.unwrap_or(if by > 0 { len.saturating_sub(1) } else { 0 });
        for _ in 0..len {
            at = turn(at, len, by);
            if matches!(self.entries[at], Entry::Item { on: true, .. }) {
                self.index = Some(at);
                return;
            }
        }
    }

    pub fn chosen(&self) -> Option<Run> {
        self.run_of(self.index?)
    }

    fn run_of(&self, i: usize) -> Option<Run> {
        match self.entries.get(i)? {
            Entry::Item { on: true, run, .. } => Some(run.clone()),
            _ => None,
        }
    }

    pub fn render(&self, window: &Window, cx: &mut Context<Root>) -> impl IntoElement + use<> {
        let room = window.viewport_size();
        let lines = self.entries.iter().filter(|e| matches!(e, Entry::Line)).count();
        let height = row() * (self.entries.len() - lines) as f32 + gap() * lines as f32 + px(10.);
        let wide = if self.about.is_some() { px(340.) } else { width() };
        // Hết chỗ bên dưới thì mở ngược lên từ con trỏ, như menu của hệ điều hành.
        let below = self.at.y + height <= room.height - px(6.);
        let top = if below { self.at.y } else { (self.at.y - height).max(px(6.)) };
        let right = self.at.x + wide <= room.width - px(6.);
        let left = if right { self.at.x } else { (self.at.x - wide).max(px(6.)) };
        let away = |this: &mut Root, _: &MouseDownEvent, w: &mut Window, cx: &mut Context<Root>| {
            this.close_context(w, cx);
        };
        let rows = self.entries.iter().enumerate().map(|(i, e)| self.row(i, e, cx)).collect::<Vec<_>>();
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(away))
            .on_mouse_down(MouseButton::Right, cx.listener(away))
            .child(
                sheet("chuot-phai", wide)
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .key_context("ContextMenu")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &Cancel, w, cx| this.close_context(w, cx)))
                    .on_action(cx.listener(|this, _: &Confirm, w, cx| {
                        if let Some(run) = this.context.as_ref().and_then(ContextMenu::chosen) {
                            this.run_context(&run, w, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step_context(-1, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step_context(1, cx)))
                    .left(left)
                    .map(|d| match &self.about {
                        // Mở lên trên để không che dòng chữ vừa bấm.
                        Some(_) if self.at.y > height + px(80.) => d.bottom(room.height - self.at.y + px(8.)),
                        Some(_) => d.top(self.at.y + px(12.)),
                        None => d.top(top),
                    })
                    .max_h(room.height - px(12.))
                    .overflow_y_scroll()
                    .p_1()
                    .flex()
                    .flex_col()
                    .children(self.about.as_ref().map(|about| self.about_row(about, cx)))
                    .children(rows),
            )
    }

    fn about_row(&self, about: &About, cx: &mut Context<Root>) -> AnyElement {
        let gear = about.gear.clone();
        let sign = if about.done { icon::CHECK } else { icon::COPY };
        div()
            .flex_none()
            .flex()
            .items_start()
            .gap_1()
            .px_2()
            .pt_1()
            .pb_1p5()
            .mb_1()
            .border_b_1()
            .border_color(tokens::soft_line())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pt_0p5()
                    .font_family(tokens::mono())
                    .text_xs()
                    .text_color(tokens::dim())
                    .line_clamp(3)
                    .child(about.shown.clone()),
            )
            .child(icon_button("chep-lien-ket", sign, about.copy).on_click(cx.listener(|this, _, _, cx| {
                if let Some(about) = this.context.as_mut().and_then(|m| m.about.as_mut()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(about.copied.clone()));
                    about.done = true;
                    cx.notify();
                }
            })))
            .child(
                icon_button("cai-dat-lien-ket", icon::GEAR, about.set)
                    .on_click(cx.listener(move |this, _, w, cx| this.run_context(&gear, w, cx))),
            )
            .into_any_element()
    }

    fn tints_row(&self, chosen: Option<Tint>, run: &Paint, cx: &mut Context<Root>) -> AnyElement {
        let all = std::iter::once(None).chain(Tint::ALL.map(Some)).enumerate();
        let swatches = all.map(|(i, tint)| {
            let run = run.clone();
            swatch(("mau", i), tint.map(tokens::tint), tint == chosen).on_click(cx.listener(
                move |this, _, w, cx| {
                    this.close_context(w, cx);
                    run(this, tint, w, cx);
                },
            ))
        });
        let swatches: Vec<_> = swatches.collect();
        div()
            .flex_none()
            .h(row())
            .px_1p5()
            .flex()
            .items_center()
            .justify_between()
            .children(swatches)
            .into_any_element()
    }

    fn row(&self, i: usize, entry: &Entry, cx: &mut Context<Root>) -> AnyElement {
        if let Entry::Tints { chosen, run } = entry {
            return self.tints_row(*chosen, run, cx);
        }
        let Entry::Item { sign, text, hint, on, danger, run } = entry else {
            return div()
                .flex_none()
                .h(gap())
                .flex()
                .items_center()
                .child(div().w_full().h(px(1.)).bg(tokens::line()))
                .into_any_element();
        };
        let tint = if *danger { tokens::danger() } else { tokens::text() };
        let run = run.clone();
        div()
            .id(("viec", i))
            .flex_none()
            .h(row())
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius())
            .text_color(tint)
            .when(self.index == Some(i), |d| d.bg(tokens::chosen()))
            .child(glyph(sign, if *danger { tint } else { tokens::dim() }))
            .child(div().flex_1().min_w_0().truncate().child(text.clone()))
            .children(hint.clone().map(|h| div().flex_none().text_xs().text_color(tokens::dim()).child(h)))
            .map(|d| {
                if !on {
                    return d.opacity(0.42);
                }
                d.cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = this.context.as_mut().filter(|m| m.index != Some(i)) {
                            menu.index = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| this.run_context(&run, w, cx)))
            })
            .into_any_element()
    }
}

impl Root {
    pub(crate) fn show_context(&mut self, menu: ContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&menu.focus, cx);
        self.context = Some(menu);
        cx.notify();
    }

    pub(crate) fn close_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context = None;
        self.focus_terminal(window, cx);
        cx.notify();
    }

    fn step_context(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.context {
            menu.step(by);
            cx.notify();
        }
    }

    /// Đóng trước rồi mới làm, vì nhiều việc tự đặt con trỏ gõ vào chỗ của nó.
    fn run_context(&mut self, run: &Run, window: &mut Window, cx: &mut Context<Self>) {
        self.close_context(window, cx);
        run(self, window, cx);
    }
}
