//! Phiên bản đang dùng và việc tự cập nhật.

use super::{Group, Section};
use crate::fresh::{self, State, Updates};
use crate::launcher::ago;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use gpui::{prelude::*, *};
use std::time::SystemTime;
use x_agents_lang::t;

impl Root {
    pub(super) fn about_groups(&self, cx: &mut Context<Self>) -> Vec<Group> {
        let own = cx.global::<Updates>();
        let (released, auto, state, notes) =
            (own.is_released(), own.auto, own.state.clone(), own.notes.clone());
        let group = |title, about, rows| Group {
            section: Section::About,
            title,
            about,
            words: "phiên bản version cập nhật update mới nhất phát hành",
            rows,
        };
        let line = |text: String, end: Option<Stateful<Div>>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w(tokens::px(180.)).child(text))
                .children(end)
                .into_any_element()
        };
        let again = |label| button("tim-ban-moi", label, None).on_click(|_, _, cx| fresh::look(cx));
        let now = match &state {
            _ if !released => line(t!("Your own build, it does not update itself.").into(), None),
            State::Current(None) => line(t!("Never checked.").into(), Some(again(t!("Check for updates")))),
            State::Current(Some(at)) => {
                let at = at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let when = t!("{} ago", ago(at)).replace(t!("just now"), t!("just now"));
                line(t!("You have the latest version. Checked {when}."), Some(again(t!("Check for updates"))))
            }
            State::Looking => line(t!("Checking for updates…").into(), None),
            State::Loading(version, done, whole) => {
                let mb = |n: &u64| *n as f64 / 1e6;
                line(t!("Downloading version {version}: {:.1} / {:.1} MB", mb(done), mb(whole)), None)
            }
            State::Ready(version) => line(
                t!("Version {version} is installed. Reopen the app to use it; running \
                 terminals are kept."),
                Some(
                    button("mo-lai", t!("Reopen the app"), Some(tokens::accent()))
                        .on_click(|_, _, cx| fresh::restart(cx)),
                ),
            ),
            State::Failed(why) => line(why.clone(), Some(again(t!("Try again")))),
        };
        let mut rows = vec![now];
        if !notes.is_empty() {
            let lines = notes.lines().filter(|l| !l.trim().is_empty()).map(|l| note(l.to_owned()).text_xs());
            rows.push(div().flex().flex_col().gap_1().children(lines).into_any_element());
        }
        if released {
            let pick = |id: &'static str, name: &'static str, on: bool| {
                chip(id, name, auto == on).px_2p5().on_click(move |_, _, cx| fresh::set_auto(on, cx))
            };
            let both =
                segmented().child(pick("tu-dong", t!("On"), true)).child(pick("tu-tay", t!("Off"), false));
            rows.push(
                setting_line(
                    t!("Update automatically"),
                    t!("Downloads only what changed, and only accepts correctly signed versions."),
                    both,
                )
                .into_any_element(),
            );
        }
        let again = button("xem-chao", t!("Show again"), None)
            .on_click(cx.listener(|this, _, window, cx| this.open_welcome(window, cx)));
        rows.push(
            setting_line(
                t!("Welcome screen"),
                t!("Choose the agent, colors and notifications again, as on first launch."),
                again,
            )
            .into_any_element(),
        );
        vec![group(
            VERSION,
            t!("x-agents looks for a new version every 6 hours and installs it in the background."),
            rows,
        )]
    }
}

const VERSION: &str = concat!("x-agents ", env!("CARGO_PKG_VERSION"));
