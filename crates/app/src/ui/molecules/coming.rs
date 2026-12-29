use crate::ui::atoms::{floating, note};
use crate::ui::molecules::usage_bar;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

/// "41% · 340 of 820 KB". Cùng một đơn vị cho cả hai số để nhìn là so được.
pub fn so_far(got: u64, whole: u64) -> String {
    let (unit, name, digits) = match whole {
        0..1_000_000 => (1e3, "KB", 0),
        1_000_000..1_000_000_000 => (1e6, "MB", 1),
        _ => (1e9, "GB", 2),
    };
    let text = |n: u64| format!("{:.digits$}", n as f64 / unit).replace('.', t!("."));
    let part = got.min(whole) * 100 / whole.max(1);
    t!("{part}% · {} of {} {name}", text(got.min(whole)), text(whole))
}

/// Thanh chạy và số đã tải. Chưa biết cỡ thì chỉ có thanh trống.
pub fn coming_line(far: Option<(u64, u64)>) -> Div {
    let part = far.map_or(0., |(got, whole)| got as f32 / whole.max(1) as f32);
    let text =
        far.map_or_else(|| t!("Waiting for the first bytes…").into(), |(got, whole)| so_far(got, whole));
    div()
        .w(px(220.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(usage_bar(part, tokens::accent(), 4.))
        .child(note(text).text_xs().text_center())
}

/// Bản nhỏ đã hiện, bản đủ còn đang tới: thẻ nổi ở dưới, không che hình.
pub fn coming_card(far: Option<(u64, u64)>) -> Div {
    let card = div().id("dang-toi").px_3().py_2().child(coming_line(far)).map(floating);
    div().absolute().bottom_4().left_0().right_0().flex().justify_center().child(card)
}

#[cfg(test)]
mod tests {
    use super::so_far;

    #[test]
    fn says_how_much_has_come() {
        assert_eq!(so_far(340_000, 820_000), "41% · 340 of 820 KB");
        assert_eq!(so_far(1_250_000, 4_600_000), "27% · 1.2 of 4.6 MB");
        assert_eq!(so_far(9, 0), "0% · 0 of 0 KB");
    }
}
