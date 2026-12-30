//! Máy này cho máy khác nối vào: công tắc, mã ghép, những máy được vào.

use super::{Group, Section, SettingsPage};
use crate::root::home::{Deed, State, control};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::time::Instant;
use x_agents_lang::t;

impl Root {
    pub(super) fn home_groups(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<Group> {
        let group = |title, about, words, rows| Group { section: Section::Remote, title, about, words, rows };
        let state = page.home.state.clone().unwrap_or_default();
        let about = if cfg!(windows) {
            t!("Paired machines can use this machine's screen, projects and terminals, \
             even when it is locked or has just restarted. Windows asks for permission once and \
             opens the firewall for X Agents only.")
        } else {
            t!("Paired machines can use this machine's projects, terminals, git and web \
             ports, even while the app is closed. Watching and controlling the screen works only \
             on Windows machines for now. A sleeping machine cannot be reached.")
        };
        let mut all = vec![group(
            t!("Let other machines connect to this one"),
            about,
            "remote từ xa windows dịch vụ service host mã ghép máy này this machine code",
            vec![self.home_switch(page, &state, cx)],
        )];
        if state.on {
            all.push(group(
                t!("This machine's code"),
                t!("On the other machine: X Agents › Settings › Remote machines, enter \
                 this code. Each code works once."),
                "mã ghép pair code",
                vec![self.home_code(page, &state, cx)],
            ));
            all.push(group(
                t!("Machines allowed to connect here"),
                t!("A removed machine loses access at once, even while connected."),
                t!("máy ghép peers"),
                self.home_guests(&state, cx),
            ));
            if !cfg!(windows) {
                return all;
            }
            let deed = if state.spare { Deed::DropSpare } else { Deed::AddSpare };
            let about = if state.spare {
                t!("Installed. Turns on only when someone is in control and the real \
                 screen is off.")
            } else {
                t!("Keeps a picture when the screen is off or unplugged. Windows will ask \
                 whether you trust the publisher.")
            };
            let act = button_if(
                !page.home.asking,
                "man-ao",
                if state.spare { t!("Uninstall") } else { t!("Install") },
                None,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.home_do(deed, cx)));
            #[cfg(windows)]
            {
                let silent = state.silent;
                let pick = |id, name, on: bool, cx: &mut Context<Self>| {
                    chip(id, name, silent == on).px_2p5().on_click(cx.listener(move |this, _, _, cx| {
                        if silent != on {
                            this.home_do(Deed::Silent(on), cx);
                        }
                    }))
                };
                let act = segmented().child(pick("go-co", t!("On"), true, cx)).child(pick(
                    "go-khong",
                    t!("Off"),
                    false,
                    cx,
                ));
                let about =
                    t!("Uninstalling from the Disk page then needs nobody at this screen. While it is \
                     on, any program running as you could ask X Agents to uninstall an app without Windows \
                     asking first.");
                all.push(group(
                    t!("Uninstall apps from far away"),
                    "",
                    "gỡ app uninstall uac quyền quản trị administrator",
                    vec![setting_line(t!("Do not ask for permission"), about, act).into_any_element()],
                ));
            }
            all.push(group(
                t!("When the screen is off"),
                "",
                "màn hình ảo virtual display headless",
                vec![setting_line(t!("Virtual display"), about, act).into_any_element()],
            ));
        }
        all
    }

    fn home_switch(&self, page: &SettingsPage, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let home = &page.home;
        let (tint, now) = match (state.on, state.view.online, &state.view.guest) {
            _ if home.asking => (
                tokens::calling(),
                if cfg!(windows) {
                    t!("Waiting for you to answer the Windows permission prompt…")
                } else {
                    t!("In progress…")
                }
                .into(),
            ),
            _ if home.state.is_none() => (tokens::dim(), t!("Loading…").into()),
            (false, ..) => (tokens::dim(), t!("Turned off.").into()),
            (true, _, Some(name)) if state.view.driven => {
                (tokens::accent(), t!("{name} is controlling this machine."))
            }
            (true, _, Some(name)) => (tokens::accent(), t!("{name} is connected.")),
            (true, true, _) => (tokens::good(), t!("Ready for connections.").into()),
            (true, false, _) => (tokens::calling(), t!("Going online…").into()),
        };
        let switch = |id, name, on: bool, deed| {
            chip(id, name, state.on == on).px_2p5().on_click(cx.listener(move |this, _, _, cx| {
                let already =
                    this.settings.as_ref().and_then(|p| p.home.state.as_ref()).is_none_or(|s| s.on == on);
                if !already {
                    this.home_do(deed, cx);
                }
            }))
        };
        let buttons = segmented().child(switch("nha-bat", t!("On"), true, Deed::TurnOn)).child(switch(
            "nha-tat",
            t!("Off"),
            false,
            Deed::TurnOff,
        ));
        let trouble = home.error.clone().or_else(|| state.view.error.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(dot(tint))
                    .child(div().flex_1().min_w(px(160.)).child(now))
                    .when(state.old && !home.asking, |d| {
                        d.child(
                            button("nha-moi", t!("Update"), Some(tokens::accent()))
                                .on_click(cx.listener(|this, _, _, cx| this.home_do(Deed::TurnOn, cx))),
                        )
                    })
                    .child(buttons),
            )
            .when(state.old, |d| {
                d.child(note(t!("This part runs a different version from the app.")).text_xs())
            })
            .when(home.state.is_some() && !state.able, |d| {
                d.child(
                    error(t!("may-nha.exe is missing next to the app. Please reinstall X Agents.")).text_xs(),
                )
            })
            .children(trouble.map(|why| error(why).text_xs()))
            .into_any_element()
    }

    fn home_code(&self, page: &SettingsPage, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let renew = button("ma-moi", t!("New code"), None)
            .on_click(cx.listener(|this, _, _, cx| this.home_ask(control::renew, cx)));
        let row = div().flex().flex_wrap().items_center().gap_2();
        let Some((code, until)) = state.view.code.clone() else {
            return row
                .child(div().flex_1().child(note(t!("Creating a code…"))))
                .child(renew)
                .into_any_element();
        };
        let left = until.saturating_duration_since(Instant::now()).as_secs();
        let label = if page.home.copied { t!("Copied") } else { t!("Copy this code") };
        let text = code.clone();
        row.child(
            div()
                .flex_1()
                .min_w(px(180.))
                .child(div().font_family(tokens::mono()).text_size(px(24.)).child(code))
                .child(note(t!("{}:{:02} left", left / 60, left % 60)).text_xs()),
        )
        .child(
            button("chep-ma", label, Some(tokens::accent()))
                .on_click(cx.listener(move |this, _, _, cx| this.home_copy(text.clone(), cx))),
        )
        .child(renew)
        .into_any_element()
    }

    fn home_guests(&self, state: &State, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if state.view.peers.is_empty() {
            return vec![note(t!("No machines yet.")).into_any_element()];
        }
        let row = |(i, peer): (usize, &x_agents_meet::Peer)| {
            let here = state.view.guest.as_ref() == Some(&peer.name);
            let id = peer.id.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(glyph(icon::SCREEN, tokens::dim()))
                .child(div().flex_1().min_w_0().truncate().child(peer.name.clone()))
                .when(here, |d| d.child(note(t!("connected")).text_xs()))
                .child(icon_button(format!("bo-khach-{i}"), icon::CLOSE, t!("Remove this machine")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.home_ask(move || control::forget(&id), cx);
                    }),
                ))
                .into_any_element()
        };
        state.view.peers.iter().enumerate().map(row).collect()
    }
}
