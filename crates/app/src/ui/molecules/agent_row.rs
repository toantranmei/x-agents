use crate::ui::atoms::{Hint, agent_mark, glyph, icon, selectable};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::time::Duration;
use x_agents_core::agents::Kind;
use x_agents_core::status::State;
use x_agents_lang::t;

pub struct AgentLine {
    pub state: State,
    /// Xong mà bạn chưa xem.
    pub unseen: bool,
    /// `None` với agent con: vạch dọc nối nó với agent chính đã nói nó thuộc về ai.
    pub kind: Option<Kind>,
    pub task: String,
    pub doing: String,
    pub age: String,
    /// Con trỏ đang ở đúng ô của nó.
    pub focused: bool,
    /// Không hiện chú thích, kẻo nó đè lên menu đang mở.
    pub quiet: bool,
}

/// Lời của dấu trạng thái.
pub fn state_word(state: State) -> &'static str {
    match state {
        State::Ready => t!("ready"),
        State::Running => t!("working"),
        State::Waiting => t!("waiting for you"),
        State::Monitoring => t!("watching background work"),
        State::Failed => t!("stopped by an error"),
        State::Interrupted => t!("you stopped it"),
        State::Done => t!("is done"),
    }
}

/// Dấu trạng thái: quay là đang làm, nhịp tim là canh việc nền, dấu hỏi là cần bạn, chấm than đỏ là lỗi,
/// ô vuông là bị dừng, dấu tích là xong, vòng đứt là đang rảnh.
pub fn state_mark(state: State, unseen: bool) -> Svg {
    let size = px(12.);
    match state {
        // Quay bằng card đồ hoạ, không phải vẽ lại cả cửa sổ mỗi khung hình.
        State::Running => glyph(icon::RING, tokens::busy()).size(size).with_timed_transformation(
            TimedTransformation::rotation(Duration::from_millis(1100), Transformation::default())
                .with_max_fps(10.),
        ),
        State::Waiting => glyph(icon::ASK, tokens::calling()).size(size),
        State::Monitoring => glyph(icon::PULSE, tokens::busy()).size(size),
        State::Failed => glyph(icon::FAILED, tokens::danger()).size(size),
        State::Interrupted => glyph(icon::STOPPED, tokens::dim()).size(size),
        State::Done if unseen => glyph(icon::DONE, tokens::good()).size(size),
        State::Done => glyph(icon::CHECK, tokens::dim()).size(size),
        State::Ready => glyph(icon::IDLE, tokens::dim()).size(size),
    }
}

/// Khối các agent con, nối với agent chính bằng một vạch dọc thẳng dưới dấu trạng thái của nó.
pub fn agent_children() -> Div {
    div().ml(px(12.)).pl(px(5.)).border_l_1().border_color(tokens::line()).flex().flex_col()
}

/// Dòng gộp khi có quá nhiều agent con, bấm để hiện hoặc giấu bớt.
pub fn more_children(id: impl Into<ElementId>, hidden: usize) -> Stateful<Div> {
    let text = if hidden > 0 { t!("{hidden} more subagents") } else { t!("collapse").into() };
    div()
        .id(id)
        .px_1p5()
        .py(px(3.))
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .text_size(px(11.))
        .line_height(px(15.))
        .text_color(tokens::dim())
        .hover(|s| s.bg(tokens::hover()))
        .child(text)
}

/// Một agent trong cột dự án: trạng thái, loại, việc được giao, đang làm gì, bao lâu.
pub fn agent_row(id: impl Into<ElementId>, line: AgentLine) -> Stateful<Div> {
    let AgentLine { state, unseen, kind, task, doing, age, focused, quiet } = line;
    let loud = unseen || state == State::Waiting;
    let word = state_word(state);
    let hint = [task.as_str(), &doing, if doing.ends_with(word) { "" } else { word }];
    let hint = SharedString::from(hint.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"));
    let child = kind.is_none();
    let bold = move |d: Div| d.when(loud, |d| d.font_weight(FontWeight::SEMIBOLD));
    let age = div().flex_none().text_color(tokens::dim()).child(age);
    let dim = div().min_w_0().truncate().text_color(tokens::dim());
    // Agent con một dòng cho gọn; agent chính hai dòng để đọc được cả việc lẫn điều nó đang làm.
    let text = if child {
        let name = bold(div().flex_none().max_w(relative(0.6)).truncate()).child(task);
        div().flex().gap_1p5().child(name).child(dim.flex_1().child(doing)).child(age)
    } else {
        let name = bold(div().flex_1().min_w_0().truncate()).child(task);
        div().child(div().flex().gap_1p5().child(name).child(age)).child(dim.child(doing))
    };
    div()
        .id(id)
        .px_1p5()
        .py(px(3.))
        .flex()
        .items_start()
        .gap_1p5()
        .rounded(tokens::radius_small())
        .cursor_pointer()
        .text_size(px(11.))
        .line_height(px(15.))
        .map(selectable(focused))
        .when(!quiet, |d| d.tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()))
        .child(state_mark(state, unseen).mt(px(1.5)))
        .children(kind.map(|k| agent_mark(k, 13.).mt(px(1.))))
        .child(text.flex_1().min_w_0())
}
