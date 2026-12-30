//! Trang Quyền, chỉ có trên macOS.

use super::{Group, Section, SettingsPage};
use crate::permits::{self, Permit, State};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

fn about(kind: Permit) -> (&'static str, &'static str) {
    match kind {
        Permit::Disk => (
            t!("Full Disk Access"),
            t!(
                "Agents and terminals can open projects anywhere, including Desktop, Documents, iCloud Drive \
             and external drives, without a question for each folder. The Disk page counts everything."
            ),
        ),
        Permit::Notices => (t!("Notifications"), t!("Tells you when an agent is done or needs you.")),
        Permit::Network => (
            t!("Local Network"),
            t!("Reaches your other machines directly at home instead of going around through a relay, and \
             lets agents open servers and devices on your network."),
        ),
        Permit::Hands => (
            t!("Accessibility"),
            t!("Sends every key, such as ⌘Tab, to the machine you control. Also for agents that click and \
             type in other apps."),
        ),
        Permit::Screen => {
            (t!("Screen & System Audio Recording"), t!("For agents and commands that take screenshots."))
        }
        Permit::Mic => {
            (t!("Microphone"), t!("For voice input in Claude Code and commands that record sound."))
        }
        Permit::Camera => (t!("Camera"), t!("For web pages and apps you test that use the camera.")),
        Permit::Apps => {
            (t!("App Management"), t!("Lets the Disk page uninstall apps that another developer signed."))
        }
        Permit::Robot => {
            (t!("Automation"), t!("For commands that drive other apps with AppleScript. macOS asks per app."))
        }
        Permit::Tools => (
            t!("Developer Tools"),
            t!(
                "Programs you build start without macOS checking each one first, so builds and tests run faster."
            ),
        ),
    }
}

impl Root {
    pub(super) fn permit_groups(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<Group> {
        let stale = page.behind == Some(false) && permits::reads_everything() == State::On;
        let group = |title, about, kinds: &[Permit], cx: &mut Context<Self>| Group {
            section: Section::Permits,
            title,
            about,
            words: "quyền permission privacy security riêng tư bảo mật micro camera ổ đĩa màn hình macos",
            rows: kinds.iter().map(|k| self.permit_row(*k, cx)).collect(),
        };
        let mut all = vec![
            group(
                t!("Worth allowing"),
                t!("macOS counts everything that runs inside X Agents, agents and terminals included, as X \
                     Agents. When something is not allowed, the command only says \"Operation not permitted\"."),
                &permits::ALL[..3],
                cx,
            ),
            group(
                t!("Only when you need it"),
                t!("Leave these off until a command asks for one."),
                &permits::ALL[3..],
                cx,
            ),
        ];
        if stale {
            let renew = button("quyen-nen", t!("Apply now"), Some(tokens::accent()))
                .on_click(cx.listener(|this, _, w, cx| this.renew_behind(w, cx)));
            let text = t!("Full Disk Access is on, but the background process started before that. \
                 Terminals stay open.");
            all[0].rows.insert(0, setting_line(t!("One more step"), text, renew).into_any_element());
        }
        all
    }

    fn permit_row(&self, kind: Permit, cx: &mut Context<Self>) -> AnyElement {
        let (name, about) = about(kind);
        let state = permits::state(kind);
        let (word, tint) = match state {
            State::On => (t!("Allowed"), tokens::good()),
            State::Off => (t!("Not allowed"), tokens::calling()),
            State::Fresh => (t!("Not asked yet"), tokens::dim()),
            State::Hidden => (t!("macOS does not say"), tokens::dim()),
        };
        let label = if state == State::Fresh { t!("Allow…") } else { t!("Open settings") };
        let act = button(SharedString::from(format!("quyen-{kind:?}")), label, None).on_click(cx.listener(
            move |_, _, _, cx| {
                permits::ask(kind);
                cx.notify();
            },
        ));
        let restart =
            (kind == Permit::Disk && state == State::Off).then(|| t!("Turn it on, then reopen X Agents."));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(dot(tint))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .child(
                        div().flex().gap_2().child(name).child(div().text_xs().text_color(tint).child(word)),
                    )
                    .child(note(about).text_xs())
                    .children(restart.map(|r| note(r).text_xs())),
            )
            .when(state != State::On || kind == Permit::Disk, |d| d.child(act))
            .into_any_element()
    }
}
