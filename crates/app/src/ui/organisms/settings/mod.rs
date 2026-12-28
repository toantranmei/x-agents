//! Trang cài đặt: cột trái chọn mục hoặc tìm, bên phải là các nhóm của mục đó.

mod about;
mod groups;
#[cfg(windows)]
mod home;
mod remote;

use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::organisms::window_frame::{lights, own_frame, window_buttons};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::fold::fold;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Look,
    Terminal,
    Agent,
    Notify,
    Keys,
    /// Chỉ máy Windows cho máy khác nối vào được.
    #[cfg(windows)]
    Home,
    Remote,
    Machines,
    About,
}

impl Section {
    const ALL: &[Section] = &[
        Self::Look,
        Self::Terminal,
        Self::Agent,
        Self::Notify,
        Self::Keys,
        #[cfg(windows)]
        Self::Home,
        Self::Remote,
        Self::Machines,
        Self::About,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Look => "Giao diện",
            Self::Terminal => "Terminal",
            Self::Agent => "Agent",
            Self::Notify => "Thông báo",
            Self::Keys => "Phím tắt",
            #[cfg(windows)]
            Self::Home => "Máy này",
            Self::Remote => "Điều khiển từ xa",
            Self::Machines => "Máy qua SSH",
            Self::About => "Phiên bản",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Look => icon::PALETTE,
            Self::Terminal => icon::TERMINAL,
            Self::Agent => icon::BOLT,
            Self::Notify => icon::BELL,
            Self::Keys => icon::KEYBOARD,
            #[cfg(windows)]
            Self::Home => icon::HOME,
            Self::Remote => icon::SCREEN,
            Self::Machines => icon::LINK,
            Self::About => icon::RELOAD,
        }
    }
}

struct Group {
    section: Section,
    title: &'static str,
    about: &'static str,
    /// Chữ người ta hay dùng để tìm nhóm này; "*" là luôn hiện nếu còn dòng nào.
    words: &'static str,
    rows: Vec<AnyElement>,
}

pub struct SettingsPage {
    pub focus: FocusHandle,
    pub section: Section,
    pub search: Entity<TextInput>,
    pub agents: [Entity<TextInput>; 3],
    pub shell: Entity<TextInput>,
    /// Đang chọn "shell khác" thay vì shell của máy.
    pub custom: bool,
    pub system_shell: String,
    pub quick: Vec<PairRow>,
    pub machines: Vec<PairRow>,
    /// Mã ghép với máy ở nhà.
    pub code: Entity<TextInput>,
    #[cfg(windows)]
    pub home: crate::root::home::Home,
    pub error: Option<String>,
    /// `None` khi chưa biết.
    pub awake: Option<bool>,
    /// Đang chờ phím mới cho việc nào; giữ luôn chỗ bắt phím.
    pub recording: Option<(&'static str, Subscription)>,
    pub key_error: Option<(&'static str, String)>,
    pub _changes: Vec<Subscription>,
}

/// Danh sách mỗi dòng hai ô.
#[derive(Clone, Copy, PartialEq)]
pub enum List {
    Quick,
    Machines,
}

pub struct PairRow {
    /// Số của máy; 0 là dòng mới hoặc không cần.
    pub id: u16,
    pub fast: bool,
    pub inputs: [Entity<TextInput>; 2],
    pub _changes: [Subscription; 2],
}

impl SettingsPage {
    pub fn list(&mut self, list: List) -> &mut Vec<PairRow> {
        match list {
            List::Quick => &mut self.quick,
            List::Machines => &mut self.machines,
        }
    }
}

impl Root {
    /// Chữ đang tìm trong trang cài đặt, bỏ dấu.
    fn setting_search(page: &SettingsPage, cx: &App) -> String {
        fold(page.search.read(cx).text().trim())
    }

    /// Thay cho cột dự án khi đang ở trang cài đặt.
    pub(crate) fn render_settings_nav(
        &self,
        page: &SettingsPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let searching = !Self::setting_search(page, cx).is_empty();
        let focused = page.search.read(cx).focus.is_focused(window);
        // Hẹp quá thì cột mục chỉ còn hình.
        let slim = self.room(window) < 560.;
        let rows: Vec<_> = Section::ALL
            .iter()
            .map(|&section| {
                nav_row(section.name(), section.icon(), !searching && page.section == section, slim)
                    .on_click(cx.listener(move |this, _, window, cx| this.show_section(section, window, cx)))
            })
            .collect();
        div()
            .map(|d| if slim { d.w(px(56.)) } else { d.w(relative(0.36)).max_w(px(280.)) })
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .key_context("Settings")
            .on_action(cx.listener(Self::leave_settings))
            .on_action(cx.listener(Self::next_setting))
            .child(
                div()
                    .flex_none()
                    .h(tokens::bar())
                    .pl(lights(window))
                    .pr_2()
                    .flex()
                    .items_center()
                    .child(self.grip("nam-muc", cx)),
            )
            .child(
                div().px_2().child(
                    nav_row("Quay lại", icon::BACK, false, slim)
                        .text_color(tokens::dim())
                        .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
                ),
            )
            .when(!slim, |d| d.child(div().px_2().py_2().child(search_box(page.search.clone(), focused))))
            .child(div().px_2().flex().flex_col().gap(px(2.)).children(rows))
    }

    pub(crate) fn render_settings(
        &self,
        page: &SettingsPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let wanted = Self::setting_search(page, cx);
        let searching = !wanted.is_empty();
        let shown = |g: &Group| {
            if !searching {
                return g.section == page.section;
            }
            let text = fold(&format!("{} {} {} {}", g.section.name(), g.title, g.about, g.words));
            !g.rows.is_empty() && (g.words == "*" || text.contains(&wanted))
        };
        let groups: Vec<Group> = self.setting_groups(page, &wanted, cx).into_iter().filter(shown).collect();
        let empty = groups.is_empty();
        let title = if searching { "Kết quả tìm" } else { page.section.name() };
        let body = div()
            .w_full()
            .max_w(px(640.))
            .flex()
            .flex_col()
            .gap_6()
            .child(div().px_1().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .when(empty, |d| d.child(note("Không có cài đặt nào khớp.").px_1()))
            .children(groups.into_iter().map(|g| {
                // Trùng tên mục thì khỏi nhắc lại ngay bên dưới.
                setting_group(Some(g.title).filter(|t| *t != title), g.about, g.rows)
            }));
        // Mỗi mục nhớ chỗ cuộn riêng.
        let place = if searching { "tim-cai-dat".into() } else { format!("muc-{:?}", page.section) };
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Settings")
            .track_focus(&page.focus)
            .on_action(cx.listener(Self::leave_settings))
            .on_action(cx.listener(Self::next_setting))
            .child(
                div()
                    .flex_none()
                    .h(tokens::bar())
                    .px_2()
                    .flex()
                    .items_center()
                    .child(self.grip("nam-cai-dat", cx))
                    .when(own_frame(window), |d| d.child(window_buttons())),
            )
            .child(
                div()
                    .id(SharedString::from(place))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_6()
                    .pt_2()
                    .pb_8()
                    .flex()
                    .justify_center()
                    .items_start()
                    .child(body),
            )
    }
}
