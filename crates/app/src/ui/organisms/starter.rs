//! Vùng làm việc khi chưa mở tab nào: những việc hay làm ở chỗ này, hoặc các cách thêm dự án.

use crate::root::begin::Start;
use crate::root::chat::can_swap;
use crate::root::*;
use crate::shortcuts::hint;
use crate::ui::atoms::*;
use crate::ui::molecules::{action_row, menu_row};
use crate::ui::organisms::tab_menu::session_hint;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::sync::{Arc, LazyLock};
use x_agents_core::scope::{machine_of_path, plain};
use x_agents_lang::t;

/// Biểu tượng của app, đủ màu.
pub fn logo(side: f32) -> Img {
    static PICTURE: LazyLock<Arc<Image>> = LazyLock::new(|| {
        let png = include_bytes!("../../../bieu-tuong/x-agents.png").to_vec();
        Arc::new(Image::from_bytes(ImageFormat::Png, png))
    });
    img(PICTURE.clone()).size(px(side)).flex_none()
}

/// Tên, lời giải thích và hình của từng cách thêm dự án.
fn add_words(start: &Start) -> (&'static str, &'static str, &'static str) {
    match start {
        Start::Clone(_) => (
            icon::CLOUD,
            t!("Clone from Git"),
            t!("Paste a repository address from GitHub, GitLab or elsewhere"),
        ),
        Start::Create(_) => {
            (icon::FOLDER_NEW, t!("Create a new project"), t!("An empty folder with git ready"))
        }
        _ => {
            (icon::FOLDER, t!("Open a folder"), t!("Choose any folder on this machine, with or without git"))
        }
    }
}

impl Root {
    pub(crate) fn render_starter(&self, cx: &mut Context<Self>) -> AnyElement {
        let body =
            if self.layout.selected.is_some() { self.place_starter(cx) } else { self.first_starter(cx) };
        div()
            .id("bat-dau")
            .size_full()
            .overflow_y_scroll()
            .track_focus(&self.start)
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                for path in files.paths().iter().filter(|p| p.is_dir()) {
                    this.add_folder(path.clone(), window, cx);
                }
            }))
            .child(
                // Cao hơn cửa sổ thì cuộn từ đầu, thấp hơn thì đứng giữa.
                div().min_h_full().flex().flex_col().items_center().justify_center().p_6().child(body),
            )
            .into_any_element()
    }

    /// Các cách thêm dự án, dùng ở đây và ở bước cuối của màn chào.
    pub(crate) fn add_rows(&self, cx: &mut Context<Self>) -> Div {
        let lit = self.starter.index.filter(|_| self.layout.selected.is_none() && self.welcome.is_none());
        let rows = [Start::Folder(0), Start::Clone(0), Start::Create(0)].into_iter().enumerate();
        div().w_full().flex().flex_col().gap_2().children(rows.map(|(i, start)| {
            let (sign, name, about) = add_words(&start);
            action_row(("them", i), sign, name, about, lit == Some(i))
                .on_click(cx.listener(move |this, _, window, cx| this.start(start.clone(), window, cx)))
        }))
    }

    /// Chưa có dự án nào, hoặc chưa chọn cái nào.
    fn first_starter(&self, cx: &mut Context<Self>) -> Div {
        let empty = self.projects.is_empty();
        let title = if empty { t!("Start with a project") } else { t!("Choose a project on the left") };
        let far = self.hosts.iter().filter(|h| h.id != 0 && h.client().is_some()).map(|h| {
            let id = h.id;
            chip(("them-may", usize::from(id)), t!("Add from {}", h.name), false).on_click(
                cx.listener(move |this, e: &ClickEvent, w, cx| this.add_menu(id, e.position(), w, cx)),
            )
        });
        let far: Vec<_> = far.collect();
        div()
            .w_full()
            .max_w(px(420.))
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(logo(64.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(strong(title).text_size(px(16.)))
                    .child(note(t!("You can also drop a folder here.")).text_xs()),
            )
            .child(self.add_rows(cx))
            .when(!far.is_empty(), |d| {
                d.child(div().flex().flex_wrap().justify_center().gap_2().children(far))
            })
    }

    /// Những việc làm được ở dự án hay worktree đang chọn.
    fn place_starter(&self, cx: &mut Context<Self>) -> Div {
        let place = self.layout.selected.clone().unwrap_or_default();
        let machine = machine_of_path(&place);
        let project = self.selected_project();
        let tree = project.and_then(|p| p.worktrees.iter().find(|w| w.path == place));
        let name = project.map_or_else(|| folder_name(&place), |p| p.name.clone());
        let mut list = div().w_full().flex().flex_col();
        let mut old = div().w_full().flex().flex_col();
        for (i, start) in self.starts().into_iter().enumerate() {
            let row = self.start_row(i, &start, machine, cx);
            if matches!(start, Start::Session(_)) {
                old = old.child(row);
            } else {
                list = list.child(row);
            }
        }
        let sessions = !self.starter.sessions.is_empty();
        div()
            .w_full()
            .max_w(px(420.))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .px_2()
                    .child(
                        div().flex().items_center().gap_2().child(strong(name).text_size(px(16.))).children(
                            tree.map(|w| {
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(tokens::dim())
                                    .child(glyph(icon::BRANCH, tokens::dim()).size(px(12.)))
                                    .child(div().min_w_0().truncate().child(branch_name(w)))
                            }),
                        ),
                    )
                    .child(note(plain(&place).display().to_string()).text_xs().truncate()),
            )
            .child(list)
            .when(sessions, |d| {
                d.child(div().w_full().child(section(t!("Pick up where you left off")).pt_0()).child(old))
            })
            .children(
                hint("nhay")
                    .map(|keys| note(t!("{keys} jumps to any file, tab or worktree")).px_2().text_xs()),
            )
    }

    fn start_row(
        &self,
        i: usize,
        start: &Start,
        machine: u16,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let main = self.main_agent();
        let plain_sign = |name| glyph(name, tokens::dim()).into_any_element();
        let lacks = matches!(start, Start::Agent(k) if !self.has_agent(machine, *k));
        let (sign, text, keys): (AnyElement, String, Option<String>) = match start {
            Start::Agent(k) => (
                agent_mark(*k, 14.).into_any_element(),
                if lacks { t!("Install {}", k.label()) } else { k.label().to_owned() },
                if lacks {
                    Some(t!("not installed").into())
                } else {
                    hint("agent-moi").filter(|_| main == Some(*k))
                },
            ),
            Start::Account(a) => (agent_mark(a.kind, 14.).into_any_element(), a.name.clone(), None),
            Start::Terminal => (plain_sign(icon::TERMINAL), "Terminal".into(), hint("tab-moi")),
            Start::Web => (plain_sign(icon::GLOBE), t!("Browser").into(), hint("web")),
            Start::Changes => (plain_sign(icon::DIFF), t!("Changes and commit").into(), hint("thay-doi")),
            Start::Worktree(_) => {
                (plain_sign(icon::WORKTREE), t!("New worktree…").into(), hint("worktree-moi"))
            }
            Start::Git(_) => (plain_sign(icon::BRANCH), t!("Use git in this folder").into(), None),
            Start::Session(s) => {
                (agent_mark(s.kind, 14.).into_any_element(), s.title.clone(), Some(session_hint(s)))
            }
            Start::Folder(_) | Start::Clone(_) | Start::Create(_) => {
                let (sign, name, _) = add_words(start);
                (plain_sign(sign), name.into(), None)
            }
        };
        // Cách mở còn lại: đang mặc định terminal thì nút này mở chat, và ngược lại.
        let other = match start {
            Start::Agent(k) if !lacks => Some(*k),
            _ => None,
        };
        let swap = matches!(start, Start::Session(s) if can_swap(s.kind) && !self.layout.chat);
        let (by_chat, go) = (start.clone(), start.clone());
        let row = menu_row(("viec-dau", i), sign, text, keys, self.starter.index == Some(i));
        let row = if let Start::Session(session) = start { Root::liftable(row, session, cx) } else { row };
        row.hover(|s| s.bg(tokens::hover()))
            .when(lacks, |d| d.text_color(tokens::dim()))
            .when_some(other, |d, kind| {
                let (sign, words) = if self.layout.chat {
                    (icon::TERMINAL, t!("Open in terminal"))
                } else {
                    (icon::CHAT, t!("Open in chat"))
                };
                d.child(icon_button(format!("cach-khac-{i}"), sign, words).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_other(kind, window, cx);
                    },
                )))
            })
            .when(swap, |d| {
                d.child(icon_button(format!("cach-khac-{i}"), icon::CHAT, t!("Open in chat")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if let Start::Session(session) = &by_chat {
                            this.open_chat(Slot::Tab, chat::Opening::resume(session), window, cx);
                        }
                    }),
                ))
            })
            .on_click(cx.listener(move |this, _, window, cx| this.start(go.clone(), window, cx)))
    }
}
