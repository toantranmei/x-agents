//! Vẽ các khối Markdown.

use crate::highlight::{self, Inks};
use crate::markdown::{Block, Rich};
use crate::pictures::Look;
use crate::ui::atoms::{Looks, back, icon, icon_button, ink_color, looks_of, note};
use crate::ui::molecules::coming_line;
use crate::ui::pick::Pick;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use x_agents_lang::t;

/// Mỗi khối ngoài cùng có tối đa ngần này đoạn chữ được đánh số riêng.
const PARTS: usize = 1 << 16;

pub fn part(block: usize, text: usize) -> usize {
    block * PARTS + text.min(PARTS - 1)
}

/// Số khối và số đoạn trong khối, ngược lại của `part`.
pub fn unpart(id: usize) -> (usize, usize) {
    (id / PARTS, id % PARTS)
}

/// Chuột làm gì trên chữ.
pub enum Touch {
    /// Bấm: đoạn, vị trí, chữ của đoạn, số lần bấm, có giữ Shift không.
    Press(usize, usize, SharedString, usize, bool),
    Drag(usize, usize),
    Link(String),
    Copy(String),
}

/// Màu đã tính sẵn của từng đoạn mã.
pub type CodeInks = HashMap<String, Inks>;

type OnTouch = Rc<dyn Fn(Touch, &mut Window, &mut App)>;

/// Đã về bao nhiêu trên cả thảy bao nhiêu byte.
type Far = Option<(u64, u64)>;

pub struct Prose<'a> {
    images: &'a HashMap<String, Arc<Image>>,
    inks: &'a CodeInks,
    pick: &'a Pick,
    on_touch: OnTouch,
    coming: Option<&'a HashMap<String, Far>>,
    looks: Option<&'a HashMap<String, Look>>,
    /// Số của đoạn kế tiếp.
    next: usize,
}

impl<'a> Prose<'a> {
    pub fn new(
        block: usize,
        images: &'a HashMap<String, Arc<Image>>,
        inks: &'a CodeInks,
        pick: &'a Pick,
        on_touch: OnTouch,
    ) -> Self {
        Self { images, inks, pick, on_touch, coming: None, looks: None, next: part(block, 0) }
    }

    /// Những ảnh còn đang tải.
    pub fn coming(mut self, coming: &'a HashMap<String, Far>) -> Self {
        self.coming = Some(coming);
        self
    }

    /// Ảnh lấy từ kho chung, bấm vào thì mở. Dành cho lời agent: ảnh nằm rải rác trên máy của nó.
    pub fn looks(mut self, looks: &'a HashMap<String, Look>) -> Self {
        self.looks = Some(looks);
        self
    }

    /// Ảnh trong lời agent. Chưa hiện được thì chữ thay cho nó vẫn bấm được.
    fn shot(&mut self, looks: &HashMap<String, Look>, path: &str, alt: &str) -> AnyElement {
        let id = self.next;
        self.next += 1;
        // Đường dẫn đủ thì viết kiểu `file://`, để `%20` trong đó được hiểu là dấu cách.
        let url = if path.starts_with('/') { format!("file://{path}") } else { path.to_owned() };
        let open = self.on_touch.clone();
        let shell = div()
            .id(("anh", id))
            .cursor_pointer()
            .on_click(move |_, window, cx| open(Touch::Link(url.clone()), window, cx));
        match looks.get(path) {
            Some(Look::Ready(image)) => {
                // Hình chụp màn hình dài thì thu cho vừa mắt, bấm vào mới xem đủ.
                let size = image.size(0);
                // GPUI vẽ SVG to gấp đôi cho nét.
                let dense = if path.to_lowercase().ends_with(".svg") { 2. } else { 1. };
                let side = |px: DevicePixels| (px.0 as f32 / dense).max(1.);
                let (w, h) = (side(size.width), side(size.height));
                let fit = (640. / w).min(420. / h).min(1.);
                let mut room = shell.max_w_full().w(px(w * fit));
                room.style().aspect_ratio = Some(w / h);
                room.child(
                    img(image.clone()).size_full().object_fit(ObjectFit::Contain).rounded(tokens::radius()),
                )
                .into_any_element()
            }
            Some(Look::Loading(far)) => waiting(*far),
            _ => shell
                .text_color(tokens::busy())
                .child(t!("[image: {}]", if alt.is_empty() { path } else { alt }))
                .into_any_element(),
        }
    }

    fn all(&mut self, blocks: &[Block]) -> Vec<AnyElement> {
        blocks.iter().map(|b| self.block(b)).collect()
    }

    fn rich(&mut self, rich: &Rich) -> AnyElement {
        let mut looks: Looks = rich
            .styles
            .iter()
            .map(|(range, s)| {
                let look = HighlightStyle {
                    color: if s.link { Some(tokens::busy()) } else { s.code.then_some(tokens::code_text()) },
                    font_weight: s.bold.then_some(FontWeight::BOLD),
                    font_style: s.italic.then_some(FontStyle::Italic),
                    background_color: s.code.then(tokens::raised),
                    strikethrough: s.strike.then(|| StrikethroughStyle { thickness: px(1.), color: None }),
                    ..Default::default()
                };
                (range.clone(), look)
            })
            .collect();
        looks.sort_by_key(|(range, _)| range.start);
        self.text(rich.text.clone().into(), looks, &rich.links)
    }

    /// Một đoạn chữ bôi được, có thể có liên kết.
    fn text(
        &mut self,
        text: SharedString,
        mut looks: Looks,
        links: &[(std::ops::Range<usize>, String)],
    ) -> AnyElement {
        let id = self.next;
        self.next += 1;
        if let Some(range) = self.pick.on(id, text.len()) {
            looks = combine_highlights(looks, [(range, back(tokens::selection()))]).collect();
        }
        let body = StyledText::new(text.clone()).with_highlights(looks);
        let layouts = [body.layout().clone(), body.layout().clone()];
        let [press, drag] = layouts
            .map(|layout| move |at: Point<Pixels>| layout.index_for_position(at).unwrap_or_else(|near| near));
        let [on_press, on_drag, on_link] = [0; 3].map(|_| self.on_touch.clone());
        div()
            .id(("doan", id))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                let touch =
                    Touch::Press(id, press(e.position), text.clone(), e.click_count, e.modifiers.shift);
                on_press(touch, window, cx);
            })
            .on_mouse_move(move |e, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    on_drag(Touch::Drag(id, drag(e.position)), window, cx);
                }
            })
            .map(|d| {
                if links.is_empty() {
                    return d.child(body);
                }
                let (ranges, urls): (Vec<_>, Vec<_>) = links.iter().cloned().unzip();
                let open = move |i: usize, window: &mut Window, cx: &mut App| {
                    on_link(Touch::Link(urls[i].clone()), window, cx);
                };
                d.child(InteractiveText::new(("lien-ket", id), body).on_click(ranges, open))
            })
            .into_any_element()
    }

    pub fn block(&mut self, block: &Block) -> AnyElement {
        match block {
            Block::Heading(level, rich) => {
                let size = [26., 20., 17., 15.].map(text_px)[usize::from(*level).clamp(1, 4) - 1];
                div()
                    .text_size(size)
                    .line_height(relative(1.3))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(*level > 1, |d| d.pt_2())
                    .when(*level == 1, |d| d.pb_2().border_b_1().border_color(tokens::line()))
                    .child(self.rich(rich))
                    .into_any_element()
            }
            Block::Text(rich) => self.rich(rich),
            Block::Code(name, code) => {
                let looks = match self.inks.get(code) {
                    Some(inks) => inks.iter().map(|(r, ink)| (r.clone(), ink_color(*ink).into())).collect(),
                    None => highlight::of_name(name).map_or(Vec::new(), |lang| looks_of(lang, code)),
                };
                let (group, whole) = (SharedString::from(format!("ma-{}", self.next)), code.clone());
                let on_copy = self.on_touch.clone();
                let copy = icon_button(format!("chep-{}", self.next), icon::COPY, t!("Copy code"))
                    .on_click(move |_, window, cx| on_copy(Touch::Copy(whole.clone()), window, cx));
                div()
                    .group(group.clone())
                    .relative()
                    .p_3()
                    .rounded(tokens::radius())
                    .bg(tokens::side())
                    .border_1()
                    .border_color(tokens::line())
                    .font_family(tokens::mono())
                    .text_size(text_px(12.))
                    .child(self.text(code.clone().into(), looks, &[]))
                    .child(
                        div()
                            .absolute()
                            .top_1p5()
                            .right_1p5()
                            .rounded(tokens::radius())
                            .bg(tokens::side())
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(copy),
                    )
                    .into_any_element()
            }
            Block::Item(mark, _, inside) => div()
                .flex()
                .gap_2()
                .child(div().flex_none().min_w(px(18.)).text_color(tokens::dim()).child(mark.clone()))
                .child(div().flex_1().min_w_0().flex().flex_col().gap_1p5().children(self.all(inside)))
                .into_any_element(),
            Block::Quote(inside) => div()
                .pl_3()
                .border_l_2()
                .border_color(tokens::ring())
                .text_color(tokens::dim())
                .flex()
                .flex_col()
                .gap_3()
                .children(self.all(inside))
                .into_any_element(),
            Block::Table(rows) => {
                let mut table =
                    div().flex().flex_col().rounded(tokens::radius()).border_1().border_color(tokens::line());
                for (i, row) in rows.iter().enumerate() {
                    let cells: Vec<_> = row
                        .iter()
                        .map(|cell| div().flex_1().min_w_0().px_2p5().py_1p5().child(self.rich(cell)))
                        .collect();
                    table = table.child(
                        div()
                            .flex()
                            .when(i == 0, |d| d.bg(tokens::panel()).font_weight(FontWeight::SEMIBOLD))
                            .when(i > 0, |d| d.border_t_1().border_color(tokens::line()))
                            .children(cells),
                    );
                }
                table.into_any_element()
            }
            Block::Image(path, alt) if let Some(looks) = self.looks => self.shot(looks, path, alt),
            Block::Image(path, alt) => match self.images.get(path) {
                Some(image) => img(image.clone()).max_w_full().into_any_element(),
                None if self.coming.is_some_and(|c| c.contains_key(path)) => {
                    waiting(self.coming.and_then(|c| c.get(path).copied().flatten()))
                }
                None => note(t!("[image: {}]", if alt.is_empty() { path } else { alt })).into_any_element(),
            },
            Block::Rule => div().h(px(1.)).my_1().bg(tokens::line()).into_any_element(),
        }
    }
}

/// Chỗ của một ảnh còn đang tải.
fn waiting(far: Far) -> AnyElement {
    div()
        .max_w_full()
        .w(px(320.))
        .h(px(140.))
        .rounded(tokens::radius())
        .bg(tokens::panel())
        .flex()
        .items_center()
        .justify_center()
        .child(coming_line(far))
        .into_any_element()
}
