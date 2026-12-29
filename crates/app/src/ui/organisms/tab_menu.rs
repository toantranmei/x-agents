//! Menu của nút "+": ô gõ, hàng biểu tượng, danh sách agent và bảng tuỳ chọn của agent.

use crate::launcher::Item;
use crate::layout::Extra;
use crate::root::chat::can_swap;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::organisms::settings::Section;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::path::PathBuf;
use x_agents_core::accounts::Account;
use x_agents_core::agents::{self, Model};
use x_agents_core::ports::Port;
use x_agents_core::sessions::Session;
use x_agents_lang::t;

fn width() -> Pixels {
    px(280.)
}
fn side_width() -> Pixels {
    px(330.)
}

pub struct TabMenu {
    pub at: Point<Pixels>,
    pub search: Entity<TextInput>,
    pub prompt: Entity<TextInput>,
    /// Dòng đang sáng.
    pub index: usize,
    pub side: Option<Side>,
    pub sessions: Vec<Session>,
    pub ports: Vec<Port>,
    pub files: Vec<PathBuf>,
    pub _changes: [Subscription; 2],
}

/// Bảng tuỳ chọn mở ra bên cạnh một agent.
pub struct Side {
    pub kind: agents::Kind,
    /// Tài khoản riêng; trống là lệnh đặt trong Cài đặt.
    pub account: Option<Account>,
    pub models: Vec<Model>,
    pub model: Option<usize>,
    pub effort: Option<String>,
}

impl Side {
    fn is_for(&self, item: &Item) -> bool {
        match item {
            Item::Agent(kind) => self.account.is_none() && self.kind == *kind,
            Item::Account(account) => self.account.as_ref() == Some(account),
            _ => false,
        }
    }
}

impl TabMenu {
    pub fn render(
        &self,
        items: &[Item],
        window: &Window,
        cx: &mut Context<Root>,
    ) -> impl IntoElement + use<> {
        let room = window.viewport_size();
        let left = self.at.x.min(room.width - width() - px(8.)).max(px(8.));
        let top = self.at.y;
        // Bên phải hết chỗ thì mở bảng sang trái, trái cũng hết thì đè lên menu.
        let side_left = if left + width() + side_width() + px(12.) <= room.width {
            left + width() + px(4.)
        } else if left > side_width() + px(12.) {
            left - side_width() - px(4.)
        } else {
            (room.width - side_width() - px(8.)).max(px(8.))
        };
        let row = items.iter().position(|i| self.side.as_ref().is_some_and(|s| s.is_for(i))).unwrap_or(0);
        let side_top = top + px(88. + 32. * row as f32);

        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, w, cx| this.close_tab_menu(w, cx)))
            .child(
                div()
                    .key_context("TabMenu")
                    .on_action(cx.listener(Root::tab_menu_cancel))
                    .on_action(cx.listener(Root::tab_menu_confirm))
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.tab_menu_move(-1, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.tab_menu_move(1, cx)))
                    .on_action(cx.listener(Root::tab_menu_next))
                    .child(self.render_main(items, cx).left(left).top(top))
                    .children(self.side.as_ref().map(|s| {
                        self.render_side(s, cx)
                            .left(side_left)
                            .top(side_top.min(room.height - px(390.)).max(px(8.)))
                    })),
            )
    }

    fn render_main(&self, items: &[Item], cx: &mut Context<Root>) -> Stateful<Div> {
        let tool = |id: &'static str, name, hint: &'static str| icon_button(id, name, hint).size(px(26.));
        let mut list = div().flex().flex_col().p_1();
        let typing = !self.search.read(cx).text().trim().is_empty();
        let mut before = None;
        for (i, item) in items.iter().enumerate() {
            // Mỗi loại một tên, để không ai lẫn trang đang chạy với phiên cũ hay với agent.
            let head = match item {
                _ if typing => None,
                Item::Quick(_) => Some(t!("Quick commands")),
                Item::Port(_) => Some(t!("Websites running in this project")),
                Item::Session(_) => Some(t!("Recent sessions")),
                _ => None,
            };
            if head != before {
                list = match head {
                    Some(name) => list.child(note(name).text_xs().px_2().pt_2().pb_1()),
                    None => list.child(div().h(px(1.)).mx_2().my_1().bg(tokens::soft_line())),
                };
                before = head;
            }
            list = list.child(self.render_item(i, item, cx));
        }
        sheet("menu-tab", width())
            .child(div().px_3().py_2().child(self.search.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .border_y_1()
                    .border_color(tokens::line())
                    .child(
                        tool("mo-terminal", icon::TERMINAL, t!("New terminal"))
                            .on_click(cx.listener(|this, _, w, cx| this.tab_menu_run(None, w, cx))),
                    )
                    .child(
                        tool("mo-web", icon::GLOBE, t!("Browser in this pane"))
                            .on_click(cx.listener(|this, _, w, cx| this.show_web(w, cx))),
                    )
                    .child(
                        tool("mo-khac", icon::DIFF, t!("Changes and commit"))
                            .on_click(cx.listener(|this, _, w, cx| this.show_extra(Extra::Changes, w, cx))),
                    )
                    .child(
                        tool("ghi-chu", icon::NOTE, t!("New Markdown file"))
                            .on_click(cx.listener(|this, _, w, cx| this.add_note(w, cx))),
                    )
                    .when(cfg!(target_os = "macos"), |d| {
                        d.child(
                            tool("may-ao", icon::PHONE, t!("Open iOS Simulator"))
                                .on_click(cx.listener(|this, _, w, cx| this.open_phone(w, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(tool("cai-dat-tab", icon::GEAR, t!("Install agents")).on_click(cx.listener(
                        |this, _, w, cx| {
                            this.open_settings_at(Section::Agent, w, cx);
                        },
                    ))),
            )
            .child(list)
    }

    fn render_item(&self, i: usize, item: &Item, cx: &mut Context<Root>) -> impl IntoElement + use<> {
        let here = self.side.is_none() && i == self.index;
        let open = self.side.as_ref().is_some_and(|s| s.is_for(item));
        let (sign, text, hint): (AnyElement, String, Option<String>) = match item {
            Item::Agent(k) => (
                agent_mark(*k, 14.).into_any_element(),
                k.label().into(),
                (i == 0).then(|| crate::shortcuts::hint("agent-moi")).flatten(),
            ),
            Item::Account(account) => {
                (agent_mark(account.kind, 14.).ml_4().into_any_element(), account.name.clone(), None)
            }
            Item::Tab(_, name, place) => {
                (glyph(icon::TERMINAL, tokens::dim()).into_any_element(), name.clone(), Some(place.clone()))
            }
            Item::Quick(quick) => {
                (glyph(icon::BOLT, tokens::dim()).into_any_element(), quick.label().to_owned(), None)
            }
            Item::Session(s) => {
                (agent_mark(s.kind, 14.).into_any_element(), s.title.clone(), Some(session_hint(s)))
            }
            Item::Port(p) => {
                let at = format!("localhost:{}", p.port);
                let (name, about) = match p.title.is_empty() {
                    true => (at, p.program.clone()),
                    false => (p.title.clone(), format!(":{}", p.port)),
                };
                (glyph(icon::GLOBE, tokens::dim()).into_any_element(), name, Some(about))
            }
            Item::File(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dir = path
                    .parent()
                    .map(|d| x_agents_core::scope::plain(d).display().to_string())
                    .filter(|d| !d.is_empty());
                (glyph(icon::NOTE, tokens::dim()).into_any_element(), name, dir)
            }
            Item::Url(url) => (
                glyph(icon::GLOBE, tokens::dim()).into_any_element(),
                t!("Open {url}"),
                Some("Chrome".into()),
            ),
            Item::Run(line) => (
                glyph(icon::TERMINAL, tokens::dim()).into_any_element(),
                t!("Run {line}"),
                Some(t!("new tab").into()),
            ),
            Item::Settings => {
                (glyph(icon::GEAR, tokens::dim()).into_any_element(), t!("Install agents…").into(), None)
            }
        };
        let go = item.clone();
        let agent = match item {
            Item::Agent(k) => Some((*k, None)),
            Item::Account(a) => Some((a.kind, Some(a.clone()))),
            _ => None,
        };
        let chat = match item {
            Item::Agent(_) | Item::Account(_) => true,
            Item::Session(session) => can_swap(session.kind),
            _ => false,
        };
        let by_chat = item.clone();
        let row = menu_row(("muc", i), sign, text, hint, here || open);
        let row = if let Item::Session(session) = item { Root::liftable(row, session, cx) } else { row };
        row.on_mouse_move(cx.listener(move |this, _, _, cx| this.tab_menu_hover(i, cx)))
            .when(chat, |d| {
                d.child(icon_button(format!("chat-{i}"), icon::CHAT, t!("Open in chat")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.tab_menu_chat(&by_chat, window, cx);
                    }),
                ))
            })
            .when_some(agent, |d, (kind, account)| {
                d.child(quiet_icon_button(format!("them-{i}"), icon::CHEVRON).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_side(kind, account.clone(), window, cx);
                    },
                )))
            })
            .on_click(cx.listener(move |this, _, window, cx| this.tab_menu_pick(go.clone(), window, cx)))
    }

    fn render_side(&self, side: &Side, cx: &mut Context<Root>) -> Stateful<Div> {
        let mut models = div().id("model").flex().flex_col().p_1().max_h(px(220.)).overflow_y_scroll();
        let names =
            std::iter::once(t!("Default").to_owned()).chain(side.models.iter().map(|m| m.label.clone()));
        for (i, name) in names.enumerate() {
            let here = side.model == i.checked_sub(1);
            models = models.child(
                choice_row(("model", i), name, here)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_model(i.checked_sub(1), cx))),
            );
        }
        let efforts = side.kind.efforts_for(side.model.and_then(|i| side.models.get(i)));
        let mut levels = div().flex().flex_wrap().gap(px(2.)).px_2().py_1p5();
        if !efforts.is_empty() {
            for (i, level) in std::iter::once(None).chain(efforts.into_iter().map(Some)).enumerate() {
                let here = side.effort == level;
                let name = level.as_deref().map_or(t!("Default").to_owned(), effort_name);
                levels = levels.child(
                    chip(("muc-nghi", i), name, here)
                        .text_xs()
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_effort(level.clone(), cx))),
                );
            }
        }
        sheet("tuy-chon", side_width())
            .when(!side.models.is_empty(), |d| {
                d.child(models).child(div().border_t_1().border_color(tokens::line()).child(levels))
            })
            .child(
                div().p_2().flex().flex_col().gap_2().child(self.prompt.clone()).child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            button("chay-agent", t!("Open terminal"), Some(tokens::accent()))
                                .flex_1()
                                .on_click(cx.listener(|this, _, window, cx| this.launch_side(window, cx))),
                        )
                        .child(
                            button("chat-agent", t!("Open chat"), None)
                                .flex_1()
                                .on_click(cx.listener(|this, _, window, cx| this.chat_side(window, cx))),
                        ),
                ),
            )
    }
}

/// Lần cuối dùng phiên này, và tài khoản của nó khi không phải mặc định.
pub(super) fn session_hint(session: &Session) -> String {
    let age = crate::launcher::ago(session.at);
    session.account.as_ref().map_or(age.clone(), |account| format!("{account} · {age}"))
}

fn effort_name(level: &str) -> String {
    match level {
        "minimal" => t!("Very low").into(),
        "low" => t!("Low").into(),
        "medium" => t!("Medium").into(),
        "high" => t!("High").into(),
        "xhigh" => t!("Very high").into(),
        "max" => t!("Maximum").into(),
        other => other.into(),
    }
}
