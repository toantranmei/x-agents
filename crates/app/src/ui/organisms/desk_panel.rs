//! Bảng tuỳ chỉnh nằm đè lên màn hình đang xem, và câu báo nhỏ bên dưới.

use super::desk_window::{DeskWindow, Line, weight};
use crate::desk::choice::{self, Scale, View};
use crate::desk::keys;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens::{self, px};
use gpui::{prelude::*, *};
use std::path::PathBuf;
use std::time::Duration;
use x_agents_lang::t;
use x_agents_meet::{Offer, Quality};

/// Việc làm được ngay từ câu báo.
#[derive(Clone)]
pub(super) enum Act {
    Fetch(Offer),
    Reveal(PathBuf),
}

pub(super) struct Toast {
    text: SharedString,
    act: Option<Act>,
    _gone: Task<()>,
}

/// Một chữ cho người không muốn đọc số.
pub(super) fn grade(line: &Line) -> (&'static str, Hsla) {
    if !line.direct {
        return (t!("Through a relay"), tokens::calling());
    }
    let work = if line.frames == 0 { Duration::ZERO } else { line.packing + line.unpacking };
    match (line.trip + work).as_millis() {
        0..=70 => (t!("Good"), tokens::good()),
        71..=150 => (t!("Slow"), tokens::calling()),
        _ => (t!("Weak"), tokens::danger()),
    }
}

/// Đủ số, để tìm xem chậm ở chặng nào.
fn details(line: &Line) -> String {
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let way = if line.direct { t!("direct") } else { t!("through a relay") };
    // Màn hình đứng yên thì không có hình nào để đo.
    let stages = if line.frames == 0 {
        String::new()
    } else {
        t!(" · encode {:.0} · decode {:.0}", ms(line.packing), ms(line.unpacking))
    };
    let (trip, rate) = (ms(line.trip), line.bits as f64 / 1e6);
    t!("{way} · network {trip:.0}{stages} ms · {} frames/s · {rate:.1} Mbit/s", line.frames)
}

fn about(quality: Quality) -> &'static str {
    match quality {
        Quality::Auto => t!("As sharp as the network allows."),
        Quality::Smooth => t!("Lighter pictures that arrive sooner. Small text may blur a little."),
        Quality::Sharp => {
            t!("Every letter sharp, uses the most bandwidth. Best when both machines are wired.")
        }
        Quality::Saver => t!("30 frames per second, at most about 1.5 GB per hour."),
    }
}

impl DeskWindow {
    /// Đổi cách xem máy này; lưu lại và có hiệu lực ngay.
    pub(super) fn choose(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut View)) {
        let id = self.peer.id.clone();
        choice::change(cx, |all| f(all.view_mut(&id)));
    }

    pub(super) fn say(&mut self, text: impl Into<SharedString>, act: Option<Act>, cx: &mut Context<Self>) {
        let long = Duration::from_secs(if act.is_some() { 15 } else { 6 });
        let gone = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(long).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        self.toast = Some(Toast { text: text.into(), act, _gone: gone });
        cx.notify();
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        self.toast = None;
        match act {
            Act::Fetch(offer) => {
                let home = x_agents_core::os::home().unwrap_or_default();
                self.remote.iter().for_each(|r| r.fetch(offer.clone(), home.join("Downloads")));
            }
            Act::Reveal(path) => cx.reveal_path(&crate::launcher::native(&path)),
        }
        cx.notify();
    }

    pub(super) fn render_toast(&self, moving: Option<(u64, u64)>, cx: &mut Context<Self>) -> Option<Div> {
        let (text, act) = match (moving, &self.toast) {
            (Some((done, all)), _) => (t!("Transferring {} / {}", weight(done), weight(all)).into(), None),
            (None, Some(toast)) => (toast.text.clone(), toast.act.clone()),
            (None, None) => return None,
        };
        let act = act.map(|act| {
            let label = if let Act::Fetch(_) = act { t!("Download") } else { t!("Show file") };
            button("lam-ngay", label, None)
                .flex_none()
                .on_click(cx.listener(move |this, _, _, cx| this.act(act.clone(), cx)))
        });
        let card = div()
            .max_w(relative(0.9))
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .map(floating)
            .text_size(px(13.))
            .child(div().min_w_0().child(text))
            .children(act);
        Some(div().absolute().bottom(px(24.)).left_0().right_0().flex().justify_center().child(card))
    }

    pub(super) fn render_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = self.view(cx);
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(titled(t!("Resolution of the other machine"), self.sizes(&view, cx)))
            .child(titled(t!("Prefer"), self.qualities(&view, cx)))
            .child(titled(t!("Sound"), {
                let one = |id: &'static str, name: &'static str, muted: bool, cx: &mut Context<Self>| {
                    chip(id, name, view.muted == muted)
                        .px_2p5()
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(cx, |v| v.muted = muted)))
                };
                div().flex().child(segmented().child(one("nghe", t!("On"), false, cx)).child(one(
                    "im",
                    t!("Off"),
                    true,
                    cx,
                )))
            }))
            .child(titled(t!("Send keys"), self.chords(cx)))
            .children(self.line.as_ref().map(|line| {
                div().pt_3().border_t_1().border_color(tokens::line()).child(note(details(line)).text_xs())
            }));
        sheet("bang-tuy-chinh", px(372.))
            .top(tokens::bar() + px(8.))
            .right(px(10.))
            .max_h(relative(0.85))
            .overflow_y_scroll()
            .p_4()
            .text_size(px(13.))
            .child(body)
    }

    fn sizes(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let one = |id: SharedString, name: SharedString, scale: Scale, cx: &mut Context<Self>| {
            chip(id, name, view.scale == scale)
                .px_2p5()
                .on_click(cx.listener(move |this, _, _, cx| this.choose(cx, |v| v.scale = scale)))
        };
        let mine =
            if cfg!(target_os = "macos") { t!("Match the Mac's screen") } else { t!("Match this machine") };
        let here = self.displays.0.get(self.displays.1);
        let mut sizes: Vec<_> = here.map(|d| d.sizes.clone()).unwrap_or_default();
        // Vài cỡ là đủ chọn; cỡ đang dùng thì luôn có mặt.
        sizes.truncate(6);
        if let Scale::Exact(w, h) = view.scale
            && !sizes.contains(&(w, h))
        {
            sizes.push((w, h));
        }
        let sizes = sizes.into_iter().map(|(w, h)| {
            one(format!("co-{w}-{h}").into(), format!("{w} × {h}").into(), Scale::Exact(w, h), cx)
        });
        let sizes: Vec<_> = sizes.collect();
        let choices = segmented()
            .child(one("co-may-nay".into(), mine.into(), Scale::Mine, cx))
            .child(one("co-may-kia".into(), t!("Leave as is").into(), Scale::Theirs, cx))
            .children(sizes);
        let now = here.map(|d| {
            t!("Now {} × {}. It goes back to the old size when you stop watching.", d.width, d.height)
        });
        div().flex().flex_col().gap_1().child(choices).children(now.map(|text| note(text).text_xs()))
    }

    fn qualities(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let all = [
            (t!("Automatic"), Quality::Auto),
            (t!("Smooth"), Quality::Smooth),
            (t!("Sharp"), Quality::Sharp),
            (t!("Save 4G data"), Quality::Saver),
        ];
        let chips = all.map(|(name, quality)| {
            chip(name, name, view.quality == quality)
                .px_2p5()
                .on_click(cx.listener(move |this, _, _, cx| this.choose(cx, |v| v.quality = quality)))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().child(segmented().children(chips)))
            .child(note(about(view.quality)).text_xs())
    }

    fn chords(&self, cx: &mut Context<Self>) -> Div {
        use keys::{ALT, SHIFT, TAB, WINDOWS};
        let all: [(&str, &'static [u16]); 6] = [
            ("Windows", &[WINDOWS]),
            ("Alt+Tab", &[ALT, TAB]),
            ("Win+Tab", &[WINDOWS, TAB]),
            ("Win+D", &[WINDOWS, 0x44]),
            ("Win+E", &[WINDOWS, 0x45]),
            ("Win+Shift+S", &[WINDOWS, SHIFT, 0x53]),
        ];
        let small = |name: &'static str| button(name, name, None).h(px(26.)).px_2().text_xs();
        let chords = all.map(|(name, codes)| {
            small(name).on_click(cx.listener(move |this, _, _, cx| {
                this.chord(codes);
                this.panel = false;
                cx.notify();
            }))
        });
        let secure = small("Ctrl+Alt+Del").on_click(cx.listener(|this, _, _, cx| {
            this.remote.iter().for_each(|r| r.secure());
            this.panel = false;
            cx.notify();
        }));
        div().flex().flex_wrap().gap_1p5().children(chords).child(secure)
    }
}
