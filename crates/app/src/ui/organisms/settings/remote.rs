//! Những thứ chỉnh một lần cho mọi lần điều khiển từ xa.

use crate::desk::choice::{self, Choices, Command, Copying, Habits};
use crate::desk::grab;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use gpui::{prelude::*, *};
use x_agents_lang::t;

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
                ("phim-ca-hai", t!("⌘ and ⌃ are Ctrl"), Command::Both),
                ("phim-doi", t!("⌘ is Ctrl, ⌃ is Windows"), Command::Swapped),
                ("phim-thang", t!("⌘ is Windows, ⌃ is Ctrl"), Command::Straight),
            ],
            |h, v| h.command = v,
            cx,
        );
        let grabs = [("lay-phim", t!("Send over"), true), ("de-phim", t!("Leave to the Mac"), false)].map(
            |(id, name, on)| {
                chip(id, name, habits.grab == on).px_2p5().on_click(cx.listener(move |_, _, _, cx| {
                    choice::change(cx, |all| all.habits.grab = on);
                    if on {
                        grab::ask();
                    }
                    cx.notify();
                }))
            },
        );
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
                (
                    "cuon-mac",
                    if cfg!(target_os = "macos") {
                        t!("Same as the Mac")
                    } else {
                        t!("Same as this machine")
                    },
                    false,
                ),
                ("cuon-nguoc", t!("Reversed"), true),
            ],
            |h, v| h.flip = v,
            cx,
        );
        let scroll = [
            setting_line(t!("Scroll speed"), "", div().flex().child(wheel)).into_any_element(),
            setting_line(t!("Scroll direction"), "", flip).into_any_element(),
        ];
        if !cfg!(target_os = "macos") {
            // Hai máy cùng kiểu bàn phím, phím nào sang phím đó.
            return scroll.into();
        }
        let mut all = vec![
            titled(t!("Modifier keys. ⌥ is always Alt."), command).into_any_element(),
            setting_line(
                t!("⌘Tab, ⌘Space and ⌃ arrows"),
                t!("Only in full screen. macOS will ask for Accessibility permission."),
                div().flex().child(segmented().children(grabs)),
            )
            .when(refused, |d| {
                let why = t!("Not allowed yet. Turn on x-agents in System Settings › Privacy & \
                 Security › Accessibility. After an update, macOS may need it turned on again.");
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
            ("chep-hai", t!("Both ways"), Copying::Both),
            ("chep-di", t!("Only send"), Copying::There),
            ("chep-ve", t!("Only receive"), Copying::Here),
            ("chep-khong", t!("Off"), Copying::Off),
        ];
        vec![self.habit(now, &all, |h, v| h.copying = v, cx).into_any_element()]
    }

    pub(super) fn home_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let habits = cx.global::<Choices>().habits.clone();
        let lock = self.habit(
            habits.lock,
            &[("de-mo", t!("Leave as it is"), false), ("khoa-lai", t!("Lock the machine"), true)],
            |h, v| h.lock = v,
            cx,
        );
        let quiet = self.habit(
            habits.quiet,
            &[("loa-keu", t!("Keep playing"), false), ("loa-tat", t!("Off"), true)],
            |h, v| h.quiet = v,
            cx,
        );
        let direct = self.habit(
            habits.direct,
            &[("ve-thuong", t!("Normal"), false), ("ve-thang", t!("Fast"), true)],
            |h, v| h.direct = v,
            cx,
        );
        vec![
            setting_line(
                t!("When you stop watching"),
                t!("After a network drop, it waits 30 seconds before counting as stopped."),
                lock,
            )
            .into_any_element(),
            setting_line(t!("Speakers over there"), t!("Sound still reaches this machine."), quiet)
                .into_any_element(),
            setting_line(
                t!("How the picture is drawn (experimental)"),
                t!("Fast: pictures go straight to the screen without waiting for the \
                 interface. If something looks wrong, choose Normal again."),
                direct,
            )
            .into_any_element(),
        ]
    }
}
