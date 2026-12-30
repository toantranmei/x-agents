//! Các mảnh của cuộc chat. Chỉ biết vẽ dữ liệu đã sẵn sàng.

use crate::code::Code;
use crate::diff::Kind;
use crate::talk::word;
use crate::ui::atoms::*;
use crate::ui::molecules::state_mark;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use x_agents_core::chat::{Does, Progress, Ran, Step, Tone, Tool};
use x_agents_core::status::State;
use x_agents_lang::t;

/// Cột chữ ở giữa ô, không rộng quá để mắt khỏi phải quét xa.
pub fn talk_column() -> Div {
    div().w_full().max_w(px(780.)).px_5()
}

pub fn user_bubble() -> Div {
    div()
        .max_w(relative(0.86))
        .px_3p5()
        .py_2()
        .rounded(tokens::radius_large())
        .bg(tokens::chosen())
        .flex()
        .flex_col()
        .gap_2()
}

pub fn does_icon(kind: Does) -> &'static str {
    match kind {
        Does::Run => icon::TERMINAL,
        Does::Read => icon::EYE,
        Does::Edit => icon::PENCIL,
        Does::Find => icon::SEARCH,
        Does::Web => icon::GLOBE,
        Does::Agent => icon::BRANCH,
        Does::Other => icon::BOLT,
    }
}

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Tên file bấm được: gạch chân khi chuột ở trên, và không làm dòng chứa nó đóng mở theo.
pub fn file_name(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    whole: String,
    click: OnClick,
) -> Stateful<Div> {
    let whole: SharedString = t!("Open {whole}").into();
    div()
        .id(id)
        .min_w_0()
        .truncate()
        .font_family(tokens::mono())
        .text_size(text_px(12.))
        .cursor_pointer()
        .hover(|s| s.underline())
        .child(name.into())
        .tooltip(move |_, cx| cx.new(|_| Hint(whole.clone())).into())
        .on_click(move |e, window, cx| {
            cx.stop_propagation();
            click(e, window, cx);
        })
}

/// Dòng của một công cụ: làm gì, với cái gì, ra sao. `file`: bấm vào tên thì mở file.
pub fn tool_line(
    id: impl Into<ElementId>,
    tool: &Tool,
    open: Option<bool>,
    file: Option<OnClick>,
) -> Stateful<Div> {
    let title = tool.title.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_owned();
    let more = tool.title.trim().lines().count().saturating_sub(1);
    let plain = matches!(tool.kind, Does::Agent | Does::Web | Does::Other);
    let end = match tool.state {
        Ran::Running => state_mark(State::Running, false).into_any_element(),
        Ran::Failed => word_of(t!("failed"), tokens::danger()).into_any_element(),
        Ran::Denied => word_of(t!("denied"), tokens::calling()).into_any_element(),
        Ran::Stopped => word_of(t!("stopped"), tokens::dim()).into_any_element(),
        Ran::Done if tool.secs >= 1. => {
            word_of(crate::talk::length(tool.secs as u64), tokens::dim()).into_any_element()
        }
        Ran::Done => div().into_any_element(),
    };
    fold_line(id, open)
        .child(glyph(does_icon(tool.kind), tokens::dim()).size(px(13.)))
        .child(note(word(tool)).flex_none())
        .child(match file {
            Some(click) => file_name("ten-file", title.clone(), title, click).into_any_element(),
            None => div()
                .min_w_0()
                .truncate()
                .when(!plain, |d| d.font_family(tokens::mono()).text_size(text_px(12.)))
                .child(title)
                .into_any_element(),
        })
        .when(more > 0, |d| d.child(note(t!("+{more} lines")).flex_none().text_xs()))
        .when(!tool.about.is_empty() && tool.kind != Does::Other, |d| {
            d.child(note(tool.about.clone()).min_w_0().flex_shrink(4.).truncate().text_xs())
        })
        .child(div().flex_1())
        .child(end)
}

fn word_of(text: impl Into<SharedString>, tint: Hsla) -> Div {
    div().flex_none().text_xs().text_color(tint).child(text.into())
}

/// Dòng bấm vào thì mở ra. `None`: không có gì để mở.
pub fn fold_line(id: impl Into<ElementId>, open: Option<bool>) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(28.))
        .px_2()
        .mx(px(-8.))
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .when_some(open, |d, open| {
            d.cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .child(glyph(if open { icon::DOWN } else { icon::CHEVRON }, tokens::ring()).size(px(11.)))
        })
        .when(open.is_none(), |d| d.child(div().flex_none().w(px(11.))))
}

/// Phần bên trong một dòng đang mở.
pub fn opened() -> Div {
    div().ml(px(4.)).pl_4().pb_1().border_l_1().border_color(tokens::line()).flex().flex_col().gap_2()
}

/// Các dòng thay đổi của một file. Chỉ vẽ `most` dòng đầu.
pub fn diff_box(code: &Code, most: usize) -> Div {
    let digits =
        code.lines.iter().filter_map(|l| l.new.max(l.old)).max().unwrap_or(0).to_string().len() as f32;
    let rows = code.lines.iter().enumerate().take(most).map(|(row, line)| {
        let text: SharedString = line.text.chars().take(600).collect::<String>().into();
        let inks = code.inks(row, &text).into_iter().filter(|(r, _)| text.get(r.clone()).is_some());
        let looks: Looks = inks.map(|(r, ink)| (r, HighlightStyle::from(ink_color(ink)))).collect();
        let (sign, tint) = match line.kind {
            Kind::Added => ("+", Some(tokens::good())),
            Kind::Removed => ("−", Some(tokens::danger())),
            _ => ("", None),
        };
        div()
            .flex()
            .when_some(tint, |d, tint| d.bg(tint.opacity(0.13)))
            .when(matches!(line.kind, Kind::Hunk | Kind::Note), |d| {
                d.bg(tokens::panel()).text_color(tokens::dim())
            })
            .child(
                div()
                    .flex_none()
                    .w(text_px(16. + 8. * digits))
                    .pr_2()
                    .flex()
                    .justify_end()
                    .text_color(tokens::ring())
                    .child(line.new.or(line.old).map(|n| n.to_string()).unwrap_or_default()),
            )
            .child(div().flex_none().w(px(14.)).children(tint.map(|t| div().text_color(t).child(sign))))
            // Dòng dài thì gập lại, khỏi phải cuộn ngang trong một ô nhỏ.
            .child(div().flex_1().min_w_0().pr_3().child(StyledText::new(text).with_highlights(looks)))
    });
    div()
        .py_1()
        .overflow_hidden()
        .rounded(tokens::radius())
        .border_1()
        .border_color(tokens::line())
        .bg(tokens::side())
        .font_family(tokens::mono())
        .text_size(text_px(12.))
        .line_height(text_px(19.))
        .children(rows)
}

/// "+3 −1".
pub fn diff_count(code: &Code) -> Div {
    let count = |kind: Kind| code.lines.iter().filter(|l| l.kind == kind).count();
    let (added, removed) = (count(Kind::Added), count(Kind::Removed));
    div()
        .flex_none()
        .flex()
        .gap_1p5()
        .text_xs()
        .when(added > 0, |d| d.child(div().text_color(tokens::good()).child(format!("+{added}"))))
        .when(removed > 0, |d| d.child(div().text_color(tokens::danger()).child(format!("−{removed}"))))
}

/// Tin của x-agents hoặc của agent về chính cuộc chat: lỗi, hết hạn mức, đã tóm tắt…
pub fn talk_note(tone: Tone, text: impl Into<SharedString>) -> Div {
    let (sign, tint) = match tone {
        Tone::Info => (icon::CHECK, tokens::dim()),
        Tone::Warn => (icon::FAILED, tokens::calling()),
        Tone::Bad => (icon::FAILED, tokens::danger()),
    };
    div()
        .flex()
        .items_start()
        .gap_2()
        .when(tone != Tone::Info, |d| {
            d.px_3()
                .py_2()
                .rounded(tokens::radius())
                .border_1()
                .border_color(tint.opacity(0.45))
                .bg(tint.opacity(0.07))
        })
        .when(tone == Tone::Info, |d| d.text_color(tokens::dim()).text_xs())
        .child(glyph(sign, tint).mt(px(2.)))
        .child(div().flex_1().min_w_0().child(text.into()))
}

pub fn step_line(step: &Step) -> Div {
    let (sign, tint) = match step.state {
        Progress::Todo => (icon::IDLE, tokens::dim()),
        Progress::Doing => (icon::RING, tokens::busy()),
        Progress::Done => (icon::DONE, tokens::good()),
    };
    div().flex().items_start().gap_2().child(glyph(sign, tint).size(px(13.)).mt(px(3.))).child(
        div()
            .flex_1()
            .min_w_0()
            .when(step.state == Progress::Done, |d| d.text_color(tokens::dim()).line_through())
            .child(step.text.clone()),
    )
}

/// Vòng tròn cho biết ngữ cảnh đã đầy tới đâu.
pub fn context_ring(part: f32) -> impl IntoElement {
    let tint = match part {
        p if p > 0.9 => tokens::danger(),
        p if p > 0.7 => tokens::calling(),
        _ => tokens::dim(),
    };
    let draw = move |area: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (middle, far) = (area.center(), area.size.width / 2. - px(1.5));
        let mut arc = |part: f32, tint: Hsla| {
            // Vẽ bằng nhiều đoạn thẳng ngắn: ở cỡ này mắt thấy là cung tròn.
            let count = (part * 40.).ceil().max(1.) as usize;
            let at = |i: usize| {
                let turn = (part * i as f32 / count as f32 - 0.25) * std::f32::consts::TAU;
                point(middle.x + far * turn.cos(), middle.y + far * turn.sin())
            };
            let mut line = PathBuilder::stroke(px(2.));
            line.move_to(at(0));
            (1..=count).for_each(|i| line.line_to(at(i)));
            if let Ok(line) = line.build() {
                window.paint_path(line, tint);
            }
        };
        arc(1., tokens::field_line());
        arc(part.clamp(0.02, 1.), tint);
    };
    canvas(|_, _, _| (), draw).size(px(15.))
}

/// Khung quanh ô gõ.
pub fn composer_frame(focused: bool) -> Div {
    div()
        .rounded(tokens::radius_large())
        .border_1()
        .border_color(if focused { tokens::ring() } else { tokens::field_line() })
        .bg(tokens::field())
        .flex()
        .flex_col()
}

/// Lựa chọn trả lời một câu hỏi của agent.
pub fn option_row(id: impl Into<ElementId>, many: bool, on: bool, name: &str, about: &str) -> Stateful<Div> {
    let sign = if many {
        check_box("o", on).into_any_element()
    } else {
        div()
            .flex_none()
            .size(px(15.))
            .rounded_full()
            .border_1()
            .border_color(tokens::ring())
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| d.child(dot(tokens::accent())))
            .into_any_element()
    };
    div()
        .id(id)
        .px_2()
        .py_1p5()
        .flex()
        .items_start()
        .gap_2p5()
        .rounded(tokens::radius())
        .cursor_pointer()
        .map(selectable(on))
        .child(div().mt(px(2.)).child(sign))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(name.to_owned())
                .when(!about.is_empty(), |d| d.child(note(about.to_owned()).text_xs())),
        )
}
