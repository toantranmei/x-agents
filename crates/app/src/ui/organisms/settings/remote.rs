//! Những thứ chỉnh một lần cho mọi lần điều khiển từ xa.

use crate::desk::choice::{self, Choices, Command, Copying, Habits};
use crate::desk::grab;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use gpui::{prelude::*, *};

impl Root {
    /// Vài lựa chọn loại trừ nhau của một thói quen.
    fn habit<T: std::marker::Copy + PartialEq + 'static>(
        &self,
        now: T,
        all: &[(&'static str, &'static str, T)],
        set: fn(&mut Habits, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let chips: Vec<_> = all
            .iter()
            .map(|&(id, name, value)| {
                chip(id, name, value == now).px_2p5().on_click(cx.listener(move |_, _, _, cx| {
                    choice::change(cx, |all| set(&mut all.habits, value));
                    cx.notify();
                }))
            })
            .collect();
        div().flex().child(segmented().children(chips))
    }

    pub(super) fn hand_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let habits = cx.global::<Choices>().habits.clone();
        let command = self.habit(
            habits.command,
            &[
                ("phim-ca-hai", "⌘ và ⌃ là Ctrl", Command::Both),
                ("phim-doi", "⌘ là Ctrl, ⌃ là Windows", Command::Swapped),
                ("phim-thang", "⌘ là Windows, ⌃ là Ctrl", Command::Straight),
            ],
            |h, v| h.command = v,
            cx,
        );
        let grabs =
            [("lay-phim", "Gửi sang", true), ("de-phim", "Để cho Mac", false)].map(|(id, name, on)| {
                chip(id, name, habits.grab == on).px_2p5().on_click(cx.listener(move |_, _, _, cx| {
                    choice::change(cx, |all| all.habits.grab = on);
                    if on {
                        grab::ask();
                    }
                    cx.notify();
                }))
            });
        let refused = habits.grab && !grab::allowed();
        let speed = |sign: &'static str, by: i32, cx: &mut Context<Self>| {
            chip(sign, sign, false).px_2p5().on_click(cx.listener(move |_, _, _, cx| {
                choice::change(cx, |all| {
                    all.habits.wheel = all.habits.wheel.saturating_add_signed(by).clamp(25, 400);
                });
                cx.notify();
            }))
        };
        let wheel = segmented()
            .child(speed("−", -25, cx))
            .child(div().px_2().py_0p5().child(format!("{}%", habits.wheel)))
            .child(speed("+", 25, cx));
        let flip = self.habit(
            habits.flip,
            &[
                ("cuon-mac", if cfg!(target_os = "macos") { "Như trên Mac" } else { "Như máy này" }, false),
                ("cuon-nguoc", "Ngược lại", true),
            ],
            |h, v| h.flip = v,
            cx,
        );
        let scroll = [
            setting_line("Tốc độ cuộn", "", div().flex().child(wheel)).into_any_element(),
            setting_line("Chiều cuộn", "", flip).into_any_element(),
        ];
        if !cfg!(target_os = "macos") {
            // Hai máy cùng kiểu bàn phím, phím nào sang phím đó.
            return scroll.into();
        }
        let mut all = vec![
            titled("Phím bổ trợ. ⌥ luôn là Alt.", command).into_any_element(),
            setting_line(
                "⌘Tab, ⌘Space và ⌃ mũi tên",
                "Chỉ khi toàn màn hình. macOS sẽ hỏi quyền Trợ năng.",
                div().flex().child(segmented().children(grabs)),
            )
            .when(refused, |d| {
                let why = "Chưa có quyền. Bật x-agents trong Cài đặt hệ thống › Quyền riêng tư › Trợ năng. \
                           Mỗi lần build bản mới, macOS có thể bắt bật lại.";
                d.child(error(why).text_xs().w_full())
            })
            .into_any_element(),
        ];
        all.extend(scroll);
        all
    }

    pub(super) fn copy_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = cx.global::<Choices>().habits.copying;
        let all = [
            ("chep-hai", "Hai chiều", Copying::Both),
            ("chep-di", "Chỉ gửi sang", Copying::There),
            ("chep-ve", "Chỉ nhận về", Copying::Here),
            ("chep-khong", "Tắt", Copying::Off),
        ];
        vec![self.habit(now, &all, |h, v| h.copying = v, cx).into_any_element()]
    }

    pub(super) fn home_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let habits = cx.global::<Choices>().habits.clone();
        let lock = self.habit(
            habits.lock,
            &[("de-mo", "Để nguyên", false), ("khoa-lai", "Khoá máy", true)],
            |h, v| h.lock = v,
            cx,
        );
        let quiet = self.habit(
            habits.quiet,
            &[("loa-keu", "Vẫn kêu", false), ("loa-tat", "Tắt", true)],
            |h, v| h.quiet = v,
            cx,
        );
        let direct = self.habit(
            habits.direct,
            &[("ve-thuong", "Thường", false), ("ve-thang", "Nhanh", true)],
            |h, v| h.direct = v,
            cx,
        );
        vec![
            setting_line("Khi thôi xem", "Rớt mạng thì chờ 30 giây rồi mới tính là thôi.", lock)
                .into_any_element(),
            setting_line("Loa ở nhà", "Tiếng vẫn tới máy này.", quiet).into_any_element(),
            setting_line(
                "Cách hiện hình (thử nghiệm)",
                "Nhanh: hình lên thẳng màn hình, không chờ giao diện vẽ. Thấy lỗi thì chọn lại Thường.",
                direct,
            )
            .into_any_element(),
        ]
    }
}
