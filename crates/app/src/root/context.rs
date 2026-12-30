//! Menu chuột phải của từng chỗ có những việc gì.

use super::extras::Source;
use super::*;
use crate::layout::Side;
use crate::links::Target;
use crate::shortcuts::{hint, show};
use crate::ui::atoms::icon;
use crate::ui::organisms::code_view::CodeMenu;
use crate::ui::organisms::tree_pane::TreePane;
use crate::ui::organisms::web_pane::{Menu, WebPane};
use x_agents_core::history::Entry;
use x_agents_core::scope::plain;
use x_agents_core::web::Action;
use x_agents_lang::t;

/// Phím cố định, khác nhau giữa Mac và nơi khác.
fn fixed(mac: &str, other: &str) -> Option<String> {
    Some(show(if cfg!(target_os = "macos") { mac } else { other }))
}

pub(super) fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        t!("Show in Finder")
    } else if cfg!(windows) {
        t!("Show in Explorer")
    } else {
        t!("Show in file manager")
    }
}

pub(super) fn copy(text: String) -> impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static {
    move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
}

impl Root {
    /// Chuột phải trong trang web.
    pub(crate) fn web_menu(
        &mut self,
        from: TermId,
        pane: &Entity<WebPane>,
        m: Menu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = pane.clone();
        let act = |action: Action| {
            let pane = pane.clone();
            move |_: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
                pane.update(cx, |p, cx| p.run(action.clone(), cx));
            }
        };
        let edit = |what: &str| act(Action::Edit { what: what.into() });
        let fresh = |url: String, show: bool| {
            move |this: &mut Root, w: &mut Window, cx: &mut Context<Root>| {
                this.open_page(Some(url.clone()), Some(from), show, w, cx);
            }
        };
        let outside = |url: String| {
            let pane = pane.clone();
            move |_: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
                pane.update(cx, |p, cx| p.open_outside(url.clone(), cx));
            }
        };
        let (link, image, text) = (m.link.clone(), m.image.clone(), m.text.trim().to_owned());
        let menu = ContextMenu::new(m.at, cx)
            .when(!link.is_empty(), |d| {
                d.item(icon::PLUS, t!("Open in new tab"), fresh(link.clone(), false))
                    .item(icon::EXTERNAL, t!("Open in Chrome"), outside(link.clone()))
                    .item(icon::LINK, t!("Copy link"), copy(link.clone()))
                    .item(icon::DISK, t!("Download"), act(Action::Save { url: link.clone() }))
                    .line()
            })
            .when(!image.is_empty(), |d| {
                d.item(icon::COPY, t!("Copy image"), act(Action::CopyImage { x: m.spot.0, y: m.spot.1 }))
                    .item(icon::DISK, t!("Save image"), act(Action::Save { url: image.clone() }))
                    .item(icon::LINK, t!("Copy image address"), copy(image.clone()))
                    .line()
            })
            .when(!text.is_empty(), |d| {
                let brief: String = text.chars().take(24).collect();
                let search = crate::launcher::address(&format!("? {text}"));
                d.item(icon::COPY, t!("Copy"), edit("copy")).hint(fixed("cmd-c", "ctrl-c")).item(
                    icon::SEARCH,
                    t!("Search for “{brief}”"),
                    fresh(search, true),
                )
            })
            .when(m.edit, |d| {
                d.item(icon::CLIPBOARD, t!("Paste"), edit("paste"))
                    .hint(fixed("cmd-v", "ctrl-v"))
                    .item(icon::NOTE, t!("Paste as plain text"), edit("pasteAndMatchStyle"))
                    .item(icon::SELECT, t!("Select all"), edit("selectAll"))
                    .hint(fixed("cmd-a", "ctrl-a"))
                    .item(icon::UNDO, t!("Undo"), edit("undo"))
                    .hint(fixed("cmd-z", "ctrl-z"))
            })
            .line()
            .when(link.is_empty() && image.is_empty() && !m.edit, |d| {
                d.item(icon::BACK, t!("Back"), act(Action::Back))
                    .item(icon::CHEVRON, t!("Forward"), act(Action::Forward))
                    .item(icon::RELOAD, t!("Reload"), act(Action::Reload))
                    .hint(fixed("cmd-r", "ctrl-r"))
                    .line()
            })
            .item(icon::DIFF, t!("Inspect element"), act(Action::Inspect { at: Some(m.spot) }));
        self.show_context(menu, window, cx);
    }

    /// Nút ba chấm trên thanh địa chỉ.
    pub(crate) fn web_more(
        &mut self,
        pane: &Entity<WebPane>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = pane.clone();
        let act = |action: Action| {
            let pane = pane.clone();
            move |_: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
                pane.update(cx, |p, cx| p.quietly(action.clone(), cx));
            }
        };
        let (own, phone, url, tabs, hidden) = {
            let p = pane.read(cx);
            (p.is_own(), p.phone, p.shareable(), p.others(), p.is_hidden())
        };
        let (ads, blocked) = pane.read(cx).ads();
        let (finding, outside) = (pane.clone(), pane.clone());
        let sized = |size: Option<(u32, u32)>| {
            let pane = pane.clone();
            move |_: &mut Root, _: &mut Window, cx: &mut Context<Root>| {
                pane.update(cx, |p, cx| p.resize(size, cx));
            }
        };
        let menu = ContextMenu::new(at, cx)
            .when(own, |d| {
                d.item(icon::SEARCH, t!("Find in page"), move |_, w, cx| {
                    finding.update(cx, |p, cx| p.open_find(w, cx));
                })
                .hint(fixed("cmd-f", "ctrl-f"))
                .item(icon::PLUS, t!("Zoom in"), act(Action::Zoom { by: 1 }))
                .hint(fixed("cmd-=", "ctrl-="))
                .item(icon::MINIMIZE, t!("Zoom out"), act(Action::Zoom { by: -1 }))
                .hint(fixed("cmd--", "ctrl--"))
            })
            .when(phone.is_none(), |d| {
                d.item(icon::PHONE, t!("View at phone size"), sized(Some((390, 844)))).item(
                    icon::PHONE,
                    t!("View at tablet size"),
                    sized(Some((820, 1180))),
                )
            })
            .when(phone.is_some(), |d| d.item(icon::PHONE, t!("Fit to the pane"), sized(None)))
            .line()
            .when(own, |d| {
                d.item(icon::RELOAD, t!("Reload without cache"), act(Action::HardReload))
                    .item(icon::DIFF, t!("Developer tools"), act(Action::Inspect { at: None }))
                    .hint(fixed("cmd-alt-i", "f12"))
            })
            .when(ads == "on", |d| {
                let d = d.item(icon::BLOCK, t!("Show ads on this page"), act(Action::Ads { all: false }));
                let d = d.hint((blocked > 0).then(|| t!("{blocked} blocked")));
                d.item(icon::BLOCK, t!("Turn off ad blocking everywhere"), act(Action::Ads { all: true }))
            })
            .when(ads == "site", |d| {
                d.item(icon::BLOCK, t!("Block ads on this page again"), act(Action::Ads { all: false }))
            })
            .when(ads == "off", |d| {
                d.item(icon::BLOCK, t!("Turn on ad blocking"), act(Action::Ads { all: true }))
            })
            .when(url.is_some(), |d| {
                d.item(icon::EXTERNAL, t!("Open in your everyday Chrome"), move |_, _, cx| {
                    let Some(url) = url.clone() else { return };
                    outside.update(cx, |p, cx| p.open_outside(url, cx));
                })
            })
            // Chrome của máy: nhiều trang cùng nằm trong một khung.
            .when(!own, |d| {
                let show = if hidden { t!("Show this Chrome window") } else { t!("Hide this Chrome window") };
                let d = d.item(icon::EXPAND, show, act(Action::Window { show: hidden })).line();
                let d = tabs
                    .into_iter()
                    .fold(d, |d, (index, name)| d.item(icon::GLOBE, name, act(Action::Tab { index })));
                d.item(icon::CLOSE, t!("Close this page"), act(Action::CloseTab))
            })
            .line()
            .when(own, |d| {
                // Đăng xuất hết thì nằm ở mục Plugins: ở đây bấm nhầm là mất mọi đăng nhập.
                d.item(
                    icon::CLOCK,
                    t!("Clear browsing history"),
                    act(Action::Forget { history: true, cookies: false }),
                )
            });
        self.show_context(menu, window, cx);
    }

    pub(crate) fn terminal_menu(
        &mut self,
        id: TermId,
        at: Point<Pixels>,
        link: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.views.get(&id).is_some_and(|(v, _)| v.read(cx).has_selection());
        let agent = self.terms.get(&id).and_then(|t| t.agent.as_ref());
        let session = agent.and_then(|a| a.session.clone());
        let is_agent = agent.is_some();
        let forks = agent.is_some_and(|a| a.kind == agents::Kind::Claude.name());
        let tab = self.layout.current().and_then(|p| p.tab());
        let many = tab.is_some_and(|t| t.pane.terms().len() > 1);
        let zoomed = tab.is_some_and(|t| t.zoomed);

        let mut menu = ContextMenu::new(at, cx);
        if let Some(target) = link {
            let (what, text) = match &target {
                Target::File(_) | Target::Picture(_) => {
                    (t!("Copy this path"), super::links::shown(&target).0)
                }
                Target::Web(url) | Target::App(url) => (t!("Copy link"), url.clone()),
            };
            for way in self.ways(id, &target).into_iter().take(3) {
                menu = menu.item(way.sign, way.text, move |this, w, cx| (way.run)(this, w, cx));
            }
            menu = menu.item(icon::COPY, what, copy(text)).line();
        }
        menu = menu
            .item(icon::COPY, t!("Copy"), move |this, _, cx| this.with_view(id, cx, |v, cx| v.copy(cx)))
            .hint(fixed("cmd-c", "ctrl-c"))
            .enabled(selected)
            .item(icon::CLIPBOARD, t!("Paste"), move |this, _, cx| this.with_view(id, cx, TermView::paste))
            .hint(fixed("cmd-v", "ctrl-v"))
            .item(icon::SELECT, t!("Select all"), move |this, _, cx| {
                this.with_view(id, cx, TermView::select_all)
            })
            .hint(fixed("cmd-a", "ctrl-alt-shift-a"))
            .item(icon::SEARCH, t!("Find…"), |this, w, cx| this.open_find(w, cx))
            .hint(hint("tim"))
            .line();
        // Agent đang mở thì lệnh sẽ bị coi là lời nhắc, nên không hiện.
        if !is_agent {
            for quick in self.quick.iter().filter(|q| !q.line.trim().is_empty()).take(5) {
                let line = format!("{}\r", quick.line.trim());
                menu = menu.item(icon::BOLT, quick.label().to_owned(), move |this, _, _| {
                    if let Some(client) = this.client_on(machine_of_term(id)) {
                        let _ = client.input(id, line.clone().into_bytes());
                    }
                });
            }
            menu = menu.line();
        }
        if let Some(session) = session {
            let fork = session.clone();
            menu = menu
                .when(forks, |m| {
                    m.item(icon::BRANCH, t!("Fork the conversation"), move |this, w, cx| {
                        this.fork_session(id, fork.clone(), w, cx);
                    })
                })
                .item(icon::CHAT, t!("Switch to chat"), move |this, w, cx| this.move_to_chat(id, w, cx))
                .item(icon::COPY, t!("Copy session ID"), copy(session))
                .line();
        }
        menu = menu
            .item(icon::SPLIT_RIGHT, t!("Split right"), move |this, w, cx| {
                this.open(Slot::Split(id, Axis::Row), None, w, cx);
            })
            .hint(hint("chia-phai"))
            .item(icon::SPLIT_DOWN, t!("Split down"), move |this, w, cx| {
                this.open(Slot::Split(id, Axis::Column), None, w, cx);
            })
            .hint(hint("chia-duoi"))
            .when(many, |m| {
                m.item(icon::EVEN, t!("Make panes equal"), |this, w, cx| {
                    this.layout.even_panes();
                    this.changed(w, cx);
                })
                .item(
                    icon::EXPAND,
                    if zoomed { t!("Unzoom pane") } else { t!("Zoom this pane") },
                    |this, w, cx| this.toggle_zoom(w, cx),
                )
                .hint(hint("phong-o"))
            })
            .line()
            .item(icon::PENCIL, t!("Rename tab…"), move |this, w, cx| this.start_rename(id, w, cx))
            .hint(hint("doi-ten"))
            .item(
                icon::ERASER,
                if is_agent { t!("Clear scrollback") } else { t!("Clear screen") },
                move |this, _, _| this.send(Request::TermClear { term: id }),
            )
            .hint(hint("xoa-man"))
            .item(icon::RELOAD, t!("Fix a garbled terminal"), move |this, _, _| {
                this.send(Request::TermRepair { term: id });
            })
            .line()
            .item(
                icon::CLOSE,
                if many { t!("Close this pane") } else { t!("Close tab") },
                move |this, w, cx| {
                    this.close(id, w, cx);
                },
            )
            .hint(hint("dong"))
            .danger();
        self.show_context(menu, window, cx);
    }

    /// Mở một bản riêng của cuộc trò chuyện ở tab mới; bản đang chạy không đổi gì.
    fn fork_session(&mut self, id: TermId, session: String, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.terms.get(&id).map(|t| self.place_for(t));
        if place.is_some() && place != self.layout.selected {
            self.go_to(id, window, cx);
        }
        self.ask_sessions(window, cx, move |this, all, window, cx| {
            match all.into_iter().find(|s| s.id == session) {
                Some(s) => this.open(Slot::Tab, Some(format!("{} --fork-session", s.resume)), window, cx),
                None => this.say(t!("This session has no messages to fork yet."), cx),
            }
        });
    }

    pub(crate) fn tab_context(
        &mut self,
        group: u64,
        index: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.layout.current() else { return };
        let Some(home) = place.group_at(group) else { return };
        let Some(tab) = home.tabs.get(index) else { return };
        let crowded = home.tabs.len() > 1;
        let (tint, own) = (tab.tint, self.layout.own);
        let home_has_more = place.tabs().count() > 1;
        let (focus, inside) = (tab.focus, tab.pane.terms());
        let (is_term, pinned) = (self.terms.contains_key(&focus), tab.pinned);
        let info = self.terms.get(&focus);
        let chats = info.is_some_and(|t| t.chat.is_some());
        let swap = info.and_then(|t| t.chat).is_some_and(chat::can_swap);
        let agent = self.agent_in(focus).is_some_and(chat::can_swap);
        let rest = |keep: &dyn Fn(usize) -> bool| -> Vec<TermId> {
            home.tabs
                .iter()
                .enumerate()
                // Tab ghim không bị đóng theo loạt.
                .filter(|(i, t)| keep(*i) && !t.pinned)
                .flat_map(|(_, t)| t.pane.terms())
                .collect()
        };
        let (others, after) = (rest(&|i| i != index), rest(&|i| i > index));
        let (has_others, has_after) = (!others.is_empty(), !after.is_empty());
        // Các cửa sổ riêng khác của chỗ này, gọi tên theo tab đang mở trong đó.
        let here = self.layout.selected.iter().flat_map(|p| self.layout.apart_of(p));
        let rooms: Vec<(u64, String)> = here
            .filter(|(id, _)| Some(*id) != own)
            .filter_map(|(id, _)| {
                let tab = self.layout.apart[&id].place.tab()?;
                Some((id, self.jump_name(tab.focus, cx)))
            })
            .collect();
        let menu = ContextMenu::new(at, cx)
            .item(icon::PENCIL, t!("Rename…"), move |this, w, cx| this.start_rename(focus, w, cx))
            .hint(hint("doi-ten"))
            .item(icon::PIN, if pinned { t!("Unpin") } else { t!("Pin") }, move |this, w, cx| {
                this.layout.pin_tab(group, index);
                this.changed(w, cx);
            })
            .hint(hint("ghim-tab"))
            .when(chats && swap, |m| {
                m.item(icon::TERMINAL, t!("Continue in terminal"), move |this, w, cx| {
                    this.move_to_terminal(focus, w, cx)
                })
            })
            .when(agent && !chats, |m| {
                m.item(icon::CHAT, t!("Switch to chat"), move |this, w, cx| this.move_to_chat(focus, w, cx))
            })
            .when(is_term, |m| {
                m.item(icon::SPLIT_RIGHT, t!("Add terminal on the right"), move |this, w, cx| {
                    this.layout.reveal(focus);
                    this.open(Slot::Split(focus, Axis::Row), None, w, cx);
                })
                .item(icon::SPLIT_DOWN, t!("Add terminal below"), move |this, w, cx| {
                    this.layout.reveal(focus);
                    this.open(Slot::Split(focus, Axis::Column), None, w, cx);
                })
            })
            .when(crowded, |m| {
                m.line()
                    .item(icon::SPLIT_RIGHT, t!("Move tab to a pane on the right"), move |this, w, cx| {
                        this.tab_to_side(focus, Side::Right, w, cx);
                    })
                    .item(icon::SPLIT_DOWN, t!("Move tab to a pane below"), move |this, w, cx| {
                        this.tab_to_side(focus, Side::Down, w, cx);
                    })
            })
            .when(home_has_more, |m| {
                m.item(icon::EXTERNAL, t!("Move to a new window"), move |this, w, cx| {
                    this.pop_out(Carried::Tab(focus), None, w, cx);
                })
            })
            .when(own.is_some(), |m| {
                m.item(icon::BACK, t!("Move back to the main window"), move |this, w, cx| {
                    this.send_to(Carried::Tab(focus), None, w, cx);
                })
            })
            .each(rooms, |m, (id, name)| {
                m.item(icon::SCREEN, t!("Move to the window with {name}"), move |this, w, cx| {
                    this.send_to(Carried::Tab(focus), Some(id), w, cx);
                })
            })
            .line()
            .tints(tint, move |this, tint, w, cx| {
                for tab in this.layout.all_tabs_mut().filter(|t| t.focus == focus) {
                    tab.tint = tint;
                }
                this.changed(w, cx);
            })
            .line()
            .item(icon::CLOSE, t!("Close"), move |this, w, cx| match inside[..] {
                [only] => this.close(only, w, cx),
                _ => this.close_idle(inside.clone(), w, cx),
            })
            .item(icon::CLOSE, t!("Close other tabs"), move |this, w, cx| {
                this.close_idle(others.clone(), w, cx);
            })
            .enabled(has_others)
            .item(icon::CLOSE, t!("Close tabs to the right"), move |this, w, cx| {
                this.close_idle(after.clone(), w, cx);
            })
            .enabled(has_after)
            .line()
            .item(icon::RELOAD, t!("Reopen closed tab"), |this, w, cx| this.reopen_tab(w, cx))
            .hint(hint("mo-lai"))
            .enabled(!self.closed.is_empty());
        self.show_context(menu, window, cx);
    }

    /// Menu của một khung, khi chỗ này đang chia thành nhiều khung.
    pub(crate) fn group_menu(
        &mut self,
        group: u64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(home) = self.layout.current().and_then(|p| p.group_at(group)) else { return };
        let Some(tab) = home.tab() else { return };
        let (focus, zoomed, many) = (tab.focus, tab.zoomed, tab.pane.terms().len() > 1);
        let all: Vec<TermId> = home.tabs.iter().flat_map(|t| t.pane.terms()).collect();
        let split = |axis| {
            move |this: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
                this.layout.reveal(focus);
                this.open(Slot::Split(focus, axis), None, w, cx);
            }
        };
        let menu = ContextMenu::new(at, cx)
            .item(icon::SPLIT_RIGHT, t!("Add terminal on the right"), split(Axis::Row))
            .item(icon::SPLIT_DOWN, t!("Add terminal below"), split(Axis::Column))
            .when(many, |m| {
                m.item(
                    icon::EXPAND,
                    if zoomed { t!("Unzoom pane") } else { t!("Zoom pane") },
                    move |this, w, cx| {
                        this.layout.reveal(focus);
                        this.toggle_zoom(w, cx);
                    },
                )
            })
            .item(icon::EVEN, t!("Make split panes equal"), |this, w, cx| {
                this.layout.even_panes();
                this.changed(w, cx);
            })
            .line()
            .item(icon::CLOSE, t!("Close all tabs in this pane"), move |this, w, cx| {
                this.close_idle(all.clone(), w, cx);
            })
            .danger();
        self.show_context(menu, window, cx);
    }

    /// Đóng nhiều terminal một lúc: cái nào đang chạy việc thì giữ lại, không hỏi từng cái.
    pub(crate) fn close_idle(&mut self, ids: Vec<TermId>, window: &mut Window, cx: &mut Context<Self>) {
        let mut kept = 0;
        for id in ids {
            if extras::is_extra(id) {
                self.close(id, window, cx);
                continue;
            }
            // Agent đang rảnh vẫn là một cuộc trò chuyện đang mở.
            if self.agent_in(id).is_some() {
                kept += 1;
                continue;
            }
            self.ask(Request::TermBusy { term: id }, window, cx, move |this, result, _, cx| {
                if matches!(result, Ok(Reply::Busy { program: None })) {
                    this.send(Request::TermClose { term: id });
                } else {
                    this.say(t!("Tabs with something running were kept."), cx);
                }
            });
        }
        if kept > 0 {
            self.say(
                t!("Kept {kept} terminals that have an agent. Close them one by one if you want to."),
                cx,
            );
        }
    }

    pub(crate) fn place_menu(
        &mut self,
        path: &Path,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tree = self.projects.iter().find_map(|p| {
            let tree = p.worktrees.iter().find(|w| w.path == *path)?;
            Some((p.id.clone(), tree.clone()))
        });
        let git = tree.is_some();
        let missing = tree.as_ref().is_some_and(|(_, w)| w.missing);
        let branch = tree.as_ref().and_then(|(_, w)| w.branch.clone());
        let go = |then: fn(&mut Root, &mut Window, &mut Context<Root>)| {
            let path = path.to_owned();
            move |this: &mut Root, w: &mut Window, cx: &mut Context<Root>| {
                this.select(path.clone(), w, cx);
                then(this, w, cx);
            }
        };
        let mut menu = ContextMenu::new(at, cx)
            .item(icon::TERMINAL, t!("New terminal"), go(|this, w, cx| this.open(Slot::Tab, None, w, cx)))
            .hint(hint("tab-moi"))
            .enabled(!missing);
        for kind in self.commands.shown() {
            let (place, command) = (path.to_owned(), self.commands.get(kind).to_owned());
            menu = menu
                .item(icon::BOLT, t!("Open {}", kind.label()), move |this, w, cx| {
                    this.select(place.clone(), w, cx);
                    this.open(Slot::Tab, Some(command.clone()), w, cx);
                })
                .enabled(!missing);
        }
        menu = menu
            .line()
            .when(git, |m| {
                m.item(
                    icon::DIFF,
                    t!("Changes and commit"),
                    go(|this, w, cx| this.show_extra(Extra::Changes, w, cx)),
                )
                .hint(hint("thay-doi"))
                .enabled(!missing)
                .item(
                    icon::CLOCK,
                    t!("Commit history"),
                    go(|this, w, cx| this.show_extra(Extra::History { file: None }, w, cx)),
                )
                .hint(hint("lich-su"))
                .enabled(!missing)
                .item(icon::BRANCH, t!("Switch branch…"), go(|this, w, cx| this.open_branches(w, cx)))
                .hint(hint("doi-nhanh"))
                .enabled(!missing)
            })
            .item(icon::SEARCH, t!("Search all files"), go(|this, w, cx| this.find_in_files(w, cx)))
            .hint(hint("tim-ca-du-an"))
            .enabled(!missing)
            .item(
                icon::TREE,
                t!("File tree"),
                go(|this, w, cx| {
                    (this.layout.tree, this.layout.past) = (true, false);
                    this.changed(w, cx);
                }),
            )
            .hint(hint("cay"))
            .enabled(!missing)
            .item(icon::EXTERNAL, t!("Move to new window"), {
                let place = path.to_owned();
                move |this, w, cx| this.move_to_window(place.clone(), w, cx)
            })
            .hint(hint("cua-so-moi"))
            .enabled(!missing)
            .line();
        menu = self.outside_items(menu, path, !missing);
        if let Some(branch) = branch {
            menu = menu.item(icon::COPY, t!("Copy branch name"), copy(branch));
        }
        if self.is_stray(path) {
            let (add, close) = (path.to_owned(), path.to_owned());
            menu = menu
                .line()
                .item(icon::PLUS, t!("Add to projects"), move |this, w, cx| {
                    this.add_folder(add.clone(), w, cx);
                })
                .item(icon::CLOSE, t!("Close everything here"), move |this, w, cx| {
                    this.close_place(&close, w, cx);
                })
                .danger();
        }
        if let Some((project, tree)) = tree.filter(|(_, w)| !w.main) {
            menu = menu
                .line()
                .item(icon::CLOSE, t!("Delete worktree…"), move |this, w, cx| {
                    this.remove_worktree(&project, &tree, w, cx);
                })
                .danger();
        }
        self.show_context(menu, window, cx);
    }

    /// Mở ở ứng dụng khác và chép đường dẫn. Thư mục ở máy khác thì chỉ chép được.
    fn outside_items(&self, mut menu: ContextMenu, path: &Path, exists: bool) -> ContextMenu {
        if machine_of_path(path) == 0 {
            for app in launcher::editors() {
                let place = path.to_owned();
                menu = menu
                    .item(icon::EXTERNAL, t!("Open in {app}"), move |this, _, cx| {
                        if let Err(e) = launcher::open_in(app, &place) {
                            this.say(e, cx);
                        }
                    })
                    .enabled(exists);
            }
            let place = path.to_owned();
            menu = menu
                .item(icon::FOLDER, reveal_label(), move |_, _, cx| cx.reveal_path(&launcher::native(&place)))
                .enabled(exists);
        }
        menu.item(icon::COPY, t!("Copy path"), copy(plain(path).display().to_string()))
    }

    pub(crate) fn project_menu(
        &mut self,
        id: &str,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.projects.iter().find(|p| p.id == id) else { return };
        let (make, pin, weigh) = (p.id.clone(), p.id.clone(), p.id.clone());
        let (project, name, path) = (p.id.clone(), p.name.clone(), p.path.clone());
        let link = p.id.clone();
        let pinned = self.layout.pinned.contains(&p.id);
        let menu = ContextMenu::new(at, cx)
            .when(p.git, |m| {
                m.item(icon::PLUS, t!("New worktree…"), move |this, w, cx| this.new_worktree(&make, w, cx))
                    .hint(hint("worktree-moi"))
                    .item(icon::DISK, t!("Clean up worktrees…"), |this, w, cx| {
                        this.open_clean(disk::Tab::Trees, w, cx)
                    })
            })
            .item(icon::LINK, t!("Folders outside the project…"), move |this, w, cx| {
                this.link_folders(Some(&link), w, cx)
            })
            .item(icon::FOLDER, t!("Project disk usage…"), move |this, w, cx| {
                this.open_project_use(&weigh, w, cx)
            })
            .item(icon::PIN, if pinned { t!("Unpin") } else { t!("Pin to top") }, move |this, w, cx| {
                if !this.layout.pinned.remove(&pin) {
                    this.layout.pinned.insert(pin.clone());
                }
                this.sort_projects();
                this.changed(w, cx);
            })
            .line();
        let menu = self
            .outside_items(menu, &path, true)
            .line()
            .item(icon::CLOSE, t!("Remove from the list…"), {
                let path = path.clone();
                move |this, w, cx| {
                    let (project, name, path) = (project.clone(), name.clone(), path.clone());
                    this.show_dialog(Kind::ForgetProject { project, name, path }, w, cx);
                }
            })
            .danger();
        self.show_context(menu, window, cx);
    }

    pub(crate) fn agent_menu(
        &mut self,
        id: TermId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self.terms.get(&id).and_then(|t| t.agent.as_ref());
        let session = agent.and_then(|a| a.session.clone());
        let forks = agent.is_some_and(|a| a.kind == agents::Kind::Claude.name());
        let unseen = self.calling.contains(&id);
        let mut menu = ContextMenu::new(at, cx)
            .item(icon::TERMINAL, t!("Go to this terminal"), move |this, w, cx| this.go_to(id, w, cx))
            .item(
                icon::EYE,
                if unseen { t!("Mark as read") } else { t!("Mark as unread") },
                move |this, _, cx| {
                    if !this.calling.remove(&id) {
                        this.calling.insert(id);
                    }
                    cx.notify();
                },
            )
            .item(icon::PENCIL, t!("Rename tab…"), move |this, w, cx| {
                this.go_to(id, w, cx);
                this.start_rename(id, w, cx);
            })
            .line();
        if let Some(session) = session {
            let fork = session.clone();
            menu = menu
                .when(forks, |m| {
                    m.item(icon::BRANCH, t!("Fork the conversation"), move |this, w, cx| {
                        this.fork_session(id, fork.clone(), w, cx);
                    })
                })
                .item(icon::COPY, t!("Copy session ID"), copy(session))
                .line();
        }
        let menu =
            menu.item(icon::CLOSE, t!("Stop and close…"), move |this, w, cx| this.close(id, w, cx)).danger();
        self.show_context(menu, window, cx);
    }

    /// Bấm chuột phải vào mã hoặc diff. Việc chính: chỉ cho agent đúng những dòng này.
    pub(crate) fn code_menu(
        &mut self,
        path: &Path,
        code: &CodeMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.layout.selected.clone().unwrap_or_default();
        let name = plain(path.strip_prefix(&place).unwrap_or(path)).display().to_string();
        let spot =
            code.lines.map(|(a, b)| if a == b { format!("{name}:{a}") } else { format!("{name}:{a}-{b}") });
        let mut menu = ContextMenu::new(code.at, cx);
        let text = code.text.clone();
        menu = menu
            .item(icon::COPY, t!("Copy"), copy(text.clone().unwrap_or_default()))
            .hint(Some(if cfg!(target_os = "macos") { "⌘C" } else { "Ctrl+C" }.into()))
            .enabled(text.is_some());
        if let Some(spot) = spot {
            let insert = spot.clone();
            menu = menu
                .item(icon::PENCIL, t!("Send this to an agent"), move |this, w, cx| {
                    this.insert_text(w, cx, |_| format!("{insert} "));
                })
                .item(icon::COPY, t!("Copy {}", spot.rsplit('/').next().unwrap_or(&spot)), copy(spot));
        }
        menu = menu
            .line()
            .item(icon::SEARCH, t!("Find…"), |this, w, cx| this.open_find(w, cx))
            .hint(hint("tim"));
        if !self.layout.focused().and_then(|id| self.extras.get(&id)).is_some_and(|(v, _)| v.is_file()) {
            let view = path.to_owned();
            menu = menu.item(icon::NOTE, t!("View whole file"), move |this, w, cx| {
                this.show_extra(Extra::File { path: view.clone() }, w, cx);
            });
        }
        self.show_context(menu, window, cx);
    }

    pub(crate) fn commit_menu(
        &mut self,
        entry: &Entry,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (hash, insert) = (entry.hash.clone(), entry.hash.get(..10).unwrap_or(&entry.hash).to_owned());
        let menu = ContextMenu::new(at, cx)
            .item(icon::COPY, t!("Copy commit hash"), copy(hash))
            .item(icon::COPY, t!("Copy commit message"), copy(entry.subject.clone()))
            .item(icon::PENCIL, t!("Send this hash to an agent"), move |this, w, cx| {
                this.insert_text(w, cx, |_| format!("{insert} "));
            });
        self.show_context(menu, window, cx);
    }

    /// Menu của một thư mục ngoài dự án: chỉ bỏ nó khỏi cây được, không xoá và không đổi tên.
    pub(crate) fn linked_menu(
        &mut self,
        place: PathBuf,
        folder: PathBuf,
        tree: WeakEntity<TreePane>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = |p: &&Project| p.path == place || p.worktrees.iter().any(|w| w.path == place);
        let Some(project) = self.projects.iter().find(here).map(|p| p.id.clone()) else { return };
        let (key, gone) = (folder.display().to_string(), folder.clone());
        let insert = key.clone();
        let new = |dir: bool| {
            let (tree, key) = (tree.clone(), key.clone());
            move |_: &mut Root, w: &mut Window, cx: &mut Context<Root>| {
                let _ = tree.update(cx, |t, cx| t.start_new(key.clone(), dir, w, cx));
            }
        };
        let menu = ContextMenu::new(at, cx)
            .item(icon::PENCIL, t!("Type the path into the terminal"), move |this, w, cx| {
                this.insert_path(&insert, w, cx);
            })
            .line();
        let menu = self
            .outside_items(menu, &folder, true)
            .line()
            .item(icon::NOTE, t!("New file…"), new(false))
            .item(icon::FOLDER_NEW, t!("New folder…"), new(true))
            .line()
            .item(icon::CLOSE, t!("Unlink from this project"), move |this, _, _| {
                this.send(Request::ProjectUnlink { project: project.clone(), path: gone.clone() });
            });
        self.show_context(menu, window, cx);
    }

    /// Một mục trong cây thư mục hoặc danh sách thay đổi. `path` tính từ `place`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn file_menu(
        &mut self,
        place: PathBuf,
        path: String,
        dir: bool,
        exists: bool,
        from: Source,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let full = place.join(&path);
        let (view, insert) = (full.clone(), path.clone());
        let here = full.clone();
        let menu = ContextMenu::new(at, cx)
            .when(!dir, |m| {
                m.item(icon::NOTE, t!("View file"), move |this, w, cx| {
                    this.show_extra(Extra::File { path: view.clone() }, w, cx);
                })
                .enabled(exists)
            })
            .when(!dir && exists && is_page(&full), |m| {
                let page = full.clone();
                m.item(icon::GLOBE, t!("Preview the page"), move |this, w, cx| this.preview(&page, w, cx))
            })
            .when(dir, |m| {
                m.item(icon::TERMINAL, t!("Open a terminal here"), move |this, w, cx| {
                    let quoted = plain(&here).display().to_string().replace('\'', r"'\''");
                    // Dùng shell đang chờ sẵn rồi `cd`, nhanh hơn nhiều so với mở shell mới ở đó.
                    let name = folder_name(&here);
                    this.open_named(Slot::Tab, Some(format!("cd '{quoted}'")), Some(name), w, cx);
                })
            })
            .item(icon::PENCIL, t!("Type the path into the terminal"), move |this, w, cx| {
                this.insert_path(&insert, w, cx);
            })
            .line();
        let menu = menu.when(exists && !dir && machine_of_path(&full) != 0, |m| {
            let far = full.clone();
            m.item(icon::DISK, t!("Download"), move |this, _, cx| this.download(far.clone(), false, cx))
        });
        // Nằm ở thư mục ngoài thì không có đường dẫn tính từ dự án, cũng không có trong lịch sử git của dự án.
        let inside = full.starts_with(&place);
        let mut menu = self
            .outside_items(menu, &full, exists)
            .when(inside, |m| m.item(icon::COPY, t!("Copy relative path"), copy(path.clone())));
        let git = inside && self.projects.iter().any(|p| p.worktrees.iter().any(|w| w.path == place));
        if git {
            let file = path.clone();
            menu = menu.line().item(icon::CLOCK, t!("File history"), move |this, w, cx| {
                this.show_extra(Extra::History { file: Some(file.clone()) }, w, cx);
            });
        }
        if let Source::Tree(tree) = &from {
            let near =
                if dir { path.clone() } else { path.rsplit_once('/').map_or("", |(d, _)| d).to_owned() };
            let new = |folder: bool| {
                let (tree, near) = (tree.clone(), near.clone());
                move |_: &mut Root, w: &mut Window, cx: &mut Context<Root>| {
                    let _ = tree.update(cx, |t, cx| t.start_new(near.clone(), folder, w, cx));
                }
            };
            let (rename, gone) = ((tree.clone(), path.clone()), (tree.clone(), path.clone()));
            menu = menu
                .line()
                .item(icon::NOTE, t!("New file…"), new(false))
                .item(icon::FOLDER_NEW, t!("New folder…"), new(true))
                .item(icon::PENCIL, t!("Rename…"), move |_, w, cx| {
                    let _ = rename.0.update(cx, |t, cx| t.start_rename(rename.1.clone(), w, cx));
                })
                .item(icon::TRASH, t!("Delete"), move |_, _, cx| {
                    let _ = gone.0.update(cx, |t, cx| t.trash(gone.1.clone(), cx));
                })
                .danger();
        }
        if let Source::Changes(Some(pane)) = from {
            menu = menu
                .line()
                .item(icon::UNDO, t!("Discard changes…"), move |this, w, cx| {
                    let kind = Kind::Discard { pane: pane.clone(), paths: vec![path.clone()] };
                    this.show_dialog(kind, w, cx);
                })
                .danger();
        }
        self.show_context(menu, window, cx);
    }
}
