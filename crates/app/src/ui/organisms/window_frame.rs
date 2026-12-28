//! Phần thay cho thanh tiêu đề của hệ thống: vùng nắm kéo, ba nút, mép đổi cỡ.

use crate::root::Root;
use crate::ui::atoms::{icon, icon_button};
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

/// Chừa chỗ cho ba nút đỏ vàng xanh của macOS; toàn màn hình thì chúng tự ẩn.
pub fn lights(window: &Window) -> Pixels {
    if cfg!(target_os = "macos") && !window.is_fullscreen() { gpui::px(80.) } else { px(16.) }
}

/// App tự vẽ khung cửa sổ, nên phải tự vẽ cả nút và mép kéo. macOS vẫn giữ ba nút của nó.
pub fn own_frame(window: &Window) -> bool {
    cfg!(windows)
        || !cfg!(target_os = "macos") && matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Windows tự lo việc kéo đổi cỡ, nên không cần vẽ mép kéo.
pub fn own_edges(window: &Window) -> bool {
    !cfg!(windows) && own_frame(window) && !window.is_maximized() && !window.is_fullscreen()
}

/// Báo cho Windows biết ba nút nằm đâu để rê lên nút phóng to là hiện bảng chia màn hình. Bấm thì app tự làm, và chặn
/// lại để Windows không làm thêm lần nữa.
fn control(
    button: Stateful<Div>,
    area: WindowControlArea,
    act: impl Fn(&mut Window) + 'static,
) -> Stateful<Div> {
    button.when(cfg!(windows), |d| d.window_control_area(area)).on_click(move |_, window, cx| {
        act(window);
        cx.stop_propagation();
    })
}

/// Thu nhỏ, phóng to, đóng: nằm cuối hàng tab.
pub fn window_buttons() -> impl IntoElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .pl_2()
        .child(control(icon_button("thu-nho", icon::MINIMIZE, t!("Minimize")), WindowControlArea::Min, |w| {
            w.minimize_window();
        }))
        .child(control(
            icon_button("phong-to", icon::MAXIMIZE, t!("Maximize")),
            WindowControlArea::Max,
            |w| {
                // Đang toàn màn hình thì nút này đưa cửa sổ về cỡ thường.
                if w.is_fullscreen() { w.toggle_fullscreen() } else { w.zoom_window() }
            },
        ))
        .child(control(
            icon_button("dong-app", icon::CLOSE, t!("Close window")),
            WindowControlArea::Close,
            |w| {
                w.remove_window();
            },
        ))
}

/// Tám mép vô hình để kéo đổi cỡ cửa sổ.
pub fn resize_edges() -> impl Iterator<Item = Div> {
    use ResizeEdge::*;
    let (thin, corner) = (gpui::px(5.), gpui::px(12.));
    [Top, Bottom, Left, Right, TopLeft, TopRight, BottomLeft, BottomRight].into_iter().map(move |edge| {
        let d = div().absolute().occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.start_window_resize(edge);
            cx.stop_propagation();
        });
        match edge {
            Top => d.top_0().left_0().right_0().h(thin).cursor_ns_resize(),
            Bottom => d.bottom_0().left_0().right_0().h(thin).cursor_ns_resize(),
            Left => d.left_0().top_0().bottom_0().w(thin).cursor_ew_resize(),
            Right => d.right_0().top_0().bottom_0().w(thin).cursor_ew_resize(),
            TopLeft => d.top_0().left_0().size(corner).cursor_nwse_resize(),
            BottomRight => d.bottom_0().right_0().size(corner).cursor_nwse_resize(),
            TopRight => d.top_0().right_0().size(corner).cursor_nesw_resize(),
            BottomLeft => d.bottom_0().left_0().size(corner).cursor_nesw_resize(),
        }
    })
}

impl Root {
    /// Vùng nắm để kéo cửa sổ, bấm đúp để phóng to, như thanh tiêu đề thật.
    pub(crate) fn grip(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let place = div().id(id).flex_1().min_w(px(24.)).h_full();
        if cfg!(windows) {
            return place.window_control_area(WindowControlArea::Drag);
        }
        place
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.grabbing = true))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.grabbing = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.grabbing = false))
            .on_mouse_move(cx.listener(|this, _, window, _| {
                if std::mem::take(&mut this.grabbing) {
                    window.start_window_move();
                }
            }))
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
    }
}
