use crate::ui::atoms::{TextInput, floating, glyph, icon, note};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Thanh tìm nổi ở góc phải trên của một ô; các nút thêm vào sau.
pub fn find_bar(input: Entity<TextInput>, count: impl Into<SharedString>) -> Div {
    div()
        .absolute()
        .top_2()
        .right_3()
        .w(px(300.))
        .h(tokens::field_height())
        .px_2()
        .flex()
        .items_center()
        .gap_1p5()
        .map(floating)
        .child(glyph(icon::SEARCH, tokens::dim()))
        .child(div().flex_1().min_w_0().child(input))
        .child(note(count).flex_none().text_xs())
}
