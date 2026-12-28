use crate::ui::atoms::{TextInput, field_frame, glyph, icon, note};
use crate::ui::tokens;
use gpui::{prelude::*, *};

/// Nhãn nằm trên ô nhập.
pub fn field(label: impl Into<SharedString>, input: Entity<TextInput>) -> Div {
    div().flex().flex_col().gap_1p5().child(note(label)).child(input)
}

/// Ô tìm kiếm có kính lúp. `input` phải là loại không khung.
pub fn search_box(input: Entity<TextInput>, focused: bool) -> Div {
    let near = input.clone();
    field_frame(focused)
        .cursor_text()
        // Bấm vào kính lúp hay mép khung cũng là bấm vào ô gõ.
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let focus = near.read(cx).focus.clone();
            window.focus(&focus, cx);
            // Không thì khung lớn bên ngoài nhận tiếp cú bấm và giành lại con trỏ.
            window.prevent_default();
        })
        .child(glyph(icon::SEARCH, tokens::dim()))
        .child(div().flex_1().min_w_0().child(input))
}
