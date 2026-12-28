use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};

/// Khung ô nhập. Đang gõ thì viền sáng lên và có quầng mờ bao quanh.
pub fn field_frame(focused: bool) -> Div {
    div()
        .h(tokens::field_height())
        .px_2p5()
        .flex()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .border_1()
        .bg(tokens::field())
        .border_color(if focused { tokens::ring() } else { tokens::field_line() })
        .when(focused, |d| {
            // Quầng vẽ bằng một viền bao ngoài: bóng đổ sẽ lấp cả bên trong vì nền ô trong suốt.
            let out = px(-4.);
            d.relative().child(
                div()
                    .absolute()
                    .top(out)
                    .bottom(out)
                    .left(out)
                    .right(out)
                    .rounded(tokens::radius() + px(3.))
                    .border_3()
                    .border_color(tokens::halo()),
            )
        })
}

/// Mặt của mọi thứ nổi lên trên: tấm chọn, thẻ báo, hộp tìm. Chuột không lọt xuống thứ nằm dưới.
pub fn floating<D: Styled + InteractiveElement>(d: D) -> D {
    d.rounded(tokens::radius_large())
        .bg(tokens::panel())
        .border_1()
        .border_color(tokens::line())
        .shadow_lg()
        .occlude()
}

/// Nền của một dòng chọn được: đậm khi đang chọn, thoáng khi chuột ở trên.
pub fn selectable<D: Styled + InteractiveElement>(chosen: bool) -> impl FnOnce(D) -> D {
    move |d| if chosen { d.bg(tokens::chosen()) } else { d.hover(|s| s.bg(tokens::hover())) }
}

/// Tấm nổi. Chặn bấm chuột để không bị coi là bấm ra ngoài.
pub fn sheet(id: &'static str, width: Pixels) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .w(width)
        .map(floating)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Khối gom các mục cài đặt.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(tokens::radius_large())
        .border_1()
        .border_color(tokens::soft_line())
        .bg(tokens::hover())
}
