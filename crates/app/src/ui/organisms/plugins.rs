//! Trang Plugins: cài gì thì app mới nặng thêm cái đó.

use crate::plugins::{self, BROWSER, Doing, OFFICE, Offer, Plugins};
use crate::root::clean::bytes;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::usage_bar;
use crate::ui::organisms::window_frame::{own_frame, window_buttons};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_lang::t;

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) struct PluginsPage {
    pub focus: FocusHandle,
    /// Đã bấm Gỡ một lần, chờ chọn giữ hay xoá dữ liệu.
    removing: Option<String>,
}

fn sign(id: &str) -> &'static str {
    match id {
        BROWSER => icon::GLOBE,
        OFFICE => icon::DOC,
        _ => icon::PLUG,
    }
}

/// Đang cài thì cho thấy tới đâu.
pub fn plugin_progress(id: &str, cx: &App) -> Option<AnyElement> {
    let Some(Doing::Loading(got, whole)) = cx.global::<Plugins>().doing.get(id) else { return None };
    if *whole == 0 {
        return Some(note(t!("Installing…")).text_xs().into_any_element());
    }
    let about = t!("Installing, {} of {}", bytes(*got), bytes(*whole));
    let bar = usage_bar(*got as f32 / *whole as f32, tokens::accent(), 4.);
    let line = div().flex().items_center().gap_2().child(div().w(px(120.)).child(bar));
    Some(line.child(note(about).text_xs()).into_any_element())
}

impl Root {
    pub(crate) fn open_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_machines(window, cx);
        (self.settings, self.clean) = (None, None);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.plugins = Some(PluginsPage { focus, removing: None });
        plugins::look(cx);
        cx.notify();
    }

    pub(crate) fn close_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plugins = None;
        self.changed(window, cx);
    }

    pub(crate) fn render_plugins(&self, page: &PluginsPage, window: &Window, cx: &mut Context<Self>) -> Div {
        let own = cx.global::<Plugins>();
        let offers = own.offers.clone();
        let cards: Vec<_> = offers.iter().map(|o| self.plugin_card(o, page, cx)).collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Settings")
            .track_focus(&page.focus)
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.close_plugins(window, cx)))
            .child(
                self.top_bar(window, cx)
                    .child(strong("Plugins").pl_2())
                    .child(self.grip("nam-plugin", cx))
                    .child(
                        chip("dong-plugin", t!("Done"), true)
                            .px_2p5()
                            .on_click(cx.listener(|this, _, window, cx| this.close_plugins(window, cx))),
                    )
                    .when(own_frame(window), |d| d.child(window_buttons())),
            )
            .child(
                div()
                    .id("trang-plugin")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .justify_center()
                    .items_start()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(760.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(note(t!("Install only what you need, so the app stays light. \
                             Plugins update themselves from GitHub Releases.")))
                            .children(cards),
                    ),
            )
    }

    fn plugin_card(&self, offer: &Offer, page: &PluginsPage, cx: &mut Context<Self>) -> Div {
        let own = cx.global::<Plugins>();
        let (now, doing) = (own.now.get(&offer.id).cloned(), own.doing.get(&offer.id).cloned());
        let renewed = own.renewed.as_ref() == Some(&offer.id);
        let id = offer.id.clone();
        let key = |what: &str| SharedString::from(format!("{what}-{id}"));
        let busy = matches!(doing, Some(Doing::Loading(..)));
        let about = match &now {
            Some(now) => t!("Version {} · {} on disk", now.version, bytes(now.disk)),
            None => t!("Version {} · {} to download", offer.version, bytes(own.to_fetch(offer))),
        };
        let buttons = div().flex_none().flex().items_center().gap_2();
        let bring =
            |this: String| move |_: &ClickEvent, _: &mut Window, cx: &mut App| plugins::bring(&this, cx);
        let asking = page.removing.as_deref() == Some(&*id);
        let buttons = match &now {
            _ if busy => buttons,
            None => buttons
                .child(button(key("cai"), t!("Install"), Some(tokens::accent())).on_click(bring(id.clone()))),
            Some(now) => buttons
                .when(offer.is_fresher_than(now), |d| {
                    d.child(
                        button(key("len"), t!("Update to {}", offer.version), Some(tokens::accent()))
                            .on_click(bring(id.clone())),
                    )
                })
                .when(renewed, |d| {
                    d.child(
                        button(key("dung"), t!("Reopen to use the new version"), Some(tokens::accent()))
                            .on_click(|_, _, cx| plugins::renew(cx)),
                    )
                })
                .when(id == BROWSER && !asking, |d| {
                    d.child(button(key("mo"), t!("Open"), None).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.close_plugins(window, cx);
                            this.show_web(window, cx);
                        },
                    )))
                })
                .when(!asking, |d| {
                    let id = id.clone();
                    d.child(button(key("go"), t!("Uninstall"), None).on_click(cx.listener(
                        move |this, _, _, cx| {
                            // Plugin khác không giữ gì của người dùng nên không có gì để hỏi.
                            if id != BROWSER {
                                plugins::drop_it(&id, true, cx);
                            } else if let Some(page) = &mut this.plugins {
                                page.removing = Some(id.clone());
                            }
                            cx.notify();
                        },
                    )))
                }),
        };
        let remove = asking.then(|| {
            div()
                .pt_3()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    note(t!("Keep your sign-ins and history for the next install?")).flex_1().min_w(px(200.)),
                )
                .child(button(key("go-giu"), t!("Remove, keep data"), None).on_click(Self::on_remove(
                    &id,
                    Some(false),
                    cx,
                )))
                .child(
                    button(key("go-het"), t!("Remove everything"), None)
                        .text_color(tokens::danger())
                        .on_click(Self::on_remove(&id, Some(true), cx)),
                )
                .child(button(key("thoi"), t!("Never mind"), None).on_click(Self::on_remove(&id, None, cx)))
        });
        let progress = doing.map(|doing| match doing {
            Doing::Loading(got, whole) => {
                let part = if whole == 0 { 0. } else { got as f32 / whole as f32 };
                let words = match whole {
                    0 => t!("Preparing…").into(),
                    _ if got >= whole => t!("Unpacking…").into(),
                    _ => t!("Downloading {} / {}", bytes(got), bytes(whole)),
                };
                div()
                    .pt_3()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(usage_bar(part, tokens::accent(), 5.))
                    .child(note(words).text_xs())
            }
            Doing::Failed(why) => div().pt_2().child(error(why).text_xs()),
        });
        card()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .size(px(36.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(tokens::radius())
                            .bg(tokens::chosen())
                            .child(glyph(sign(&offer.id), tokens::accent()).size(px(20.))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(strong(plugins::name(offer)))
                            .child(note(plugins::summary(offer)))
                            .child(note(about).pt_1().text_xs()),
                    )
                    .child(buttons),
            )
            .children(progress)
            .children(remove)
    }

    /// `data` rỗng là thôi, không gỡ nữa.
    fn on_remove(id: &str, data: Option<bool>, cx: &mut Context<Self>) -> Click {
        let id = id.to_owned();
        Box::new(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            if let Some(data) = data {
                plugins::drop_it(&id, data, cx);
            }
            if let Some(page) = &mut this.plugins {
                page.removing = None;
            }
            cx.notify();
        }))
    }

    /// Mục Plugins ở đầu cột trái.
    pub(crate) fn plugin_row(&self, cx: &mut Context<Self>) -> Div {
        let open = self.plugins.is_some();
        let news = cx.global::<Plugins>().renewed.is_some();
        div()
            .flex_none()
            .px_2()
            .pb_1()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                crate::ui::molecules::nav_row("Plugins", icon::PLUG, open, false)
                    .h(px(28.))
                    .child(div().flex_1())
                    .when(news, |d| d.child(dot(tokens::accent())))
                    .on_click(cx.listener(|this, _, window, cx| match this.plugins.is_some() {
                        true => this.close_plugins(window, cx),
                        false => this.open_plugins(window, cx),
                    })),
            )
            .child(
                crate::ui::molecules::nav_row(t!("Remote machines"), icon::SCREEN, false, false)
                    .h(px(28.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_at(crate::ui::organisms::settings::Section::Remote, window, cx)
                    })),
            )
    }
}
