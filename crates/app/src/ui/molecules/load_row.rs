use crate::layout::Tint;
use crate::ui::atoms::{chip, glyph, icon, note};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

const CPU: f32 = 48.;
const MEMORY: f32 = 62.;

/// Màu của từng phần trên thanh bộ nhớ: x-agents, trình duyệt, agent, chương trình của bạn.
pub fn owner_tints() -> [Hsla; 4] {
    [tokens::tint(Tint::Blue), tokens::tint(Tint::Purple), tokens::tint(Tint::Teal), tokens::ring()]
}

/// Một dòng của bảng, thụt vào theo `level`. Thả tên vào trước rồi `load_cells` vào sau.
pub fn load_row(id: impl Into<ElementId>, level: usize) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.))
        .pl(px(12. + 18. * level as f32))
        .pr_3()
        .flex()
        .items_center()
        .gap_1p5()
        .hover(|s| s.bg(tokens::hover()))
}

/// Mũi tên gập mở ở đầu dòng.
pub fn fold_mark(folded: bool) -> Svg {
    glyph(icon::CHEVRON, tokens::dim())
        .size(px(12.))
        .when(!folded, |s| s.with_transformation(Transformation::rotate(percentage(0.25))))
}

/// Hai cột số đứng thẳng hàng ở mọi dòng. `action` thế chỗ số CPU khi rê chuột tới nhóm `row`.
pub fn load_cells(cpu: String, memory: String, hot: bool, action: Option<(SharedString, AnyElement)>) -> Div {
    let cell = |width: f32| div().flex_none().w(px(width)).flex().justify_end().items_center();
    let cpu = div().when(hot, |d| d.text_color(tokens::calling())).child(cpu);
    let first = match action {
        None => cell(CPU).child(cpu),
        Some((row, action)) => {
            cell(CPU).relative().child(cpu.group_hover(row.clone(), |s| s.invisible())).child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(-4.))
                    .flex()
                    .items_center()
                    .invisible()
                    .group_hover(row, |s| s.visible())
                    .child(action),
            )
        }
    };
    div()
        .flex_none()
        .flex()
        .text_xs()
        .text_color(tokens::dim())
        .child(first)
        .child(cell(MEMORY).child(memory))
}

/// Đầu cột, bấm để xếp theo cột đó.
pub fn load_head(id: &'static str, label: &'static str, chosen: bool, column: usize) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_0p5()
        .cursor_pointer()
        .when(chosen, |d| d.text_color(tokens::text()))
        .hover(|s| s.text_color(tokens::text()))
        .map(|d| match column {
            0 => d.flex_1().min_w_0(),
            1 => d.w(px(CPU)).justify_end(),
            _ => d.w(px(MEMORY)).justify_end(),
        })
        .child(label)
        .when(chosen, |d| d.child(glyph(icon::DOWN, tokens::text()).size(px(10.))))
}

/// Bộ nhớ của mọi thứ x-agents trông coi, chia theo ai dùng.
pub fn memory_bar(total: String, room: String, parts: [(&'static str, String, f32); 4]) -> Div {
    let tints = owner_tints();
    let shown: Vec<_> = parts
        .into_iter()
        .zip(tints)
        .enumerate()
        .filter(|(i, ((_, _, part), _))| *i != 1 || *part > 0.)
        .collect();
    let legend = shown.iter().map(|(_, ((name, size, _), tint))| {
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(tokens::dim())
                    .child(div().size(px(8.)).rounded(px(2.)).bg(*tint))
                    .child(*name),
            )
            .child(size.clone())
    });
    let legend = div().flex().justify_between().gap_3().children(legend.collect::<Vec<_>>());
    let bar = shown.iter().map(|(_, ((_, _, part), tint))| div().h_full().w(relative(*part)).bg(*tint));
    div()
        .flex_none()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .border_b_1()
        .border_color(tokens::line())
        .text_xs()
        .child(
            div()
                .flex()
                .items_baseline()
                .child(div().flex_1().child(t!("Memory")))
                .child(total)
                .child(note(format!(" / {room}")).pl_1()),
        )
        .child(legend)
        .child(
            div()
                .h(px(4.))
                .w_full()
                .flex()
                .rounded(px(2.))
                .overflow_hidden()
                .bg(tokens::hover())
                .children(bar.collect::<Vec<_>>()),
        )
}

pub fn port_chip(id: impl Into<ElementId>, port: u16) -> Stateful<Div> {
    chip(id, format!(":{port}"), true).flex_none().text_xs().text_color(tokens::accent())
}

/// Trang của bảng: gạch chân ở trang đang mở, số đếm mờ phía sau.
pub fn page_tab(
    id: &'static str,
    sign: Option<&'static str>,
    name: &'static str,
    count: usize,
    chosen: bool,
) -> Stateful<Div> {
    let tint = if chosen { tokens::text() } else { tokens::dim() };
    div()
        .id(id)
        .flex_none()
        .h_full()
        .px_1()
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .text_xs()
        .text_color(tint)
        .border_b_2()
        .border_color(if chosen { tokens::text() } else { transparent_black() })
        .children(sign.map(|s| glyph(s, tint).size(px(13.))))
        .child(name)
        .when(count > 0, |d| d.child(note(count.to_string())))
}

/// Thẻ một việc dọn dẹp: tên, giải thích, rồi nút.
pub fn clean_card(title: String, about: String, warn: bool) -> Div {
    let tint = tokens::calling();
    div()
        .flex_none()
        .px_2p5()
        .py_1p5()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .border_1()
        .border_color(if warn { tint.opacity(0.4) } else { tokens::line() })
        .when(warn, |d| d.bg(tint.opacity(0.08)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .child(div().truncate().when(warn, |d| d.text_color(tint)).child(title))
                .when(!about.is_empty(), |d| d.child(note(about).truncate())),
        )
}
