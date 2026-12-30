//! Cột trái: ô tìm, danh sách dự án và worktree.

use crate::root::disk::Tab;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::{
    AgentLine, Ghost, Look, agent_children, agent_row, machine_header, more_children, nav_row, place_card,
    project_header, search_box, signal_card, signal_mark, state_mark, state_word,
};
use crate::ui::organisms::dialog::Kind;
use crate::ui::organisms::tab_strip::extra_icon;
use crate::ui::organisms::window_frame::lights;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::path::PathBuf;
use x_agents_core::proto::{Project, TermId, Worktree};
use x_agents_core::scope::{machine_of_path, machine_of_project, machine_of_term};
use x_agents_core::status::State;
use x_agents_lang::t;

struct DragProject(String);

/// Nhiều agent con hơn số này thì gộp phần còn lại, kẻo một agent chiếm hết cột.
const FEW: usize = 4;

/// Tên của vùng một máy trong danh sách những thứ đang gập.
fn machine_key(id: u16) -> String {
    format!("may:{id}")
}

impl Root {
    pub(crate) fn sidebar_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        icon_button("an-cot", icon::SIDEBAR, t!("Show or hide the project sidebar")).on_click(cx.listener(
            |this, _, window, cx| {
                this.toggle_sidebar(window, cx);
            },
        ))
    }

    pub(crate) fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let search = self.search.read(cx);
        let wanted = x_agents_core::fold::fold(search.text().trim());
        let searching = search.focus.is_focused(window);
        let mut list =
            div().id("du-an").flex_1().min_h_0().overflow_y_scroll().px_2().pb_3().flex().flex_col();
        let many = self.hosts.len() > 1;
        for host in &self.hosts {
            let all: Vec<_> = self
                .projects
                .iter()
                .filter(|p| machine_of_project(&p.id) == host.id)
                .filter_map(|p| Some((p, shown_trees(p, &wanted)?)))
                .collect();
            if !many {
                list = list.children(all.iter().map(|(p, trees)| self.render_project(p, trees, cx)));
                list = list.children(self.render_rest(host.id, &wanted, cx));
                continue;
            }
            // Đang tìm thì chỉ hiện máy có thứ cần tìm, và luôn mở ra.
            if !wanted.is_empty() && all.is_empty() {
                continue;
            }
            let folded = wanted.is_empty() && self.layout.collapsed.contains(&machine_key(host.id));
            list = list.child(self.render_machine(host, folded, cx));
            if folded {
                continue;
            }
            let empty = all.is_empty() && matches!(host.link, Link::Ready(_));
            let rows = all.iter().map(|(p, trees)| self.render_project(p, trees, cx)).collect::<Vec<_>>();
            list = list.child(
                div()
                    .pt_1()
                    .pb_2()
                    .flex()
                    .flex_col()
                    // Mất nối thì vẫn thấy nó có gì, chỉ là chưa dùng được.
                    .when(host.id != 0 && host.client().is_none(), |d| d.opacity(0.5))
                    .children(rows)
                    .children(self.render_rest(host.id, &wanted, cx))
                    .when(empty, |d| {
                        d.child(note(t!("No projects yet. Press + to add one.")).px_2().py_1().text_xs())
                    }),
            );
        }
        let peers = &self.meet.peers;
        let peers: Vec<_> = peers
            .iter()
            .filter(|p| p.desk && x_agents_core::fold::fold(&p.name).contains(&wanted))
            .cloned()
            .collect();
        // Đứng yên dưới đáy cột: nhiều dự án tới đâu cũng thấy.
        let remote = (!peers.is_empty()).then(|| {
            let rows = peers.into_iter().map(|peer| {
                let row = nav_row(peer.name.clone(), icon::SCREEN, false, false);
                row.flex_none().on_click(cx.listener(move |this, _, _, cx| this.meet_look(peer.clone(), cx)))
            });
            let rows: Vec<_> = rows.collect();
            div()
                .flex_none()
                .px_2()
                .pb_2()
                .border_t_1()
                .border_color(tokens::line())
                .child(section(t!("Remote control")))
                .children(rows)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(tokens::bar())
                    .pl(lights(window))
                    .pr_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(logo(px(18.)))
                    .child(strong("X Agents"))
                    .child(self.sidebar_button(cx))
                    .child(self.grip("nam-trai", cx)),
            )
            .child(
                div()
                    .key_context("Search")
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                        this.search.update(cx, |s, cx| s.set("", cx));
                        this.focus_terminal(window, cx);
                    }))
                    .on_action(cx.listener(Self::pick_first))
                    .px_2()
                    .py_1()
                    .child(search_box(self.search.clone(), searching)),
            )
            .child(self.plugin_row(cx))
            .child(self.render_bots(&wanted, cx))
            .child(
                section(t!("Projects"))
                    .px_4()
                    .child(icon_button("don", icon::DISK, t!("Disk: view and clean")).on_click(
                        cx.listener(|this, _, window, cx| this.open_clean(Tab::Overview, window, cx)),
                    ))
                    // Nhiều máy thì mỗi máy có nút riêng, khỏi thêm nhầm chỗ.
                    .when(!many, |d| {
                        d.child(quiet_icon_button("them-du-an", icon::PLUS).on_click(
                            cx.listener(|this, e: &ClickEvent, w, cx| this.add_menu(0, e.position(), w, cx)),
                        ))
                    }),
            )
            .child(list)
            .children(remote)
    }

    /// Thư mục có terminal mà không thuộc dự án nào.
    fn render_rest(&self, machine: u16, wanted: &str, cx: &mut Context<Self>) -> Option<Div> {
        let rest: Vec<_> = self
            .elsewhere()
            .into_iter()
            .filter(|p| machine_of_path(p) == machine && !self.is_bots_place(p))
            .collect();
        (!rest.is_empty() && wanted.is_empty()).then(|| {
            let rows: Vec<_> =
                rest.into_iter().map(|p| self.render_place(p.clone(), folder_name(&p), None, cx)).collect();
            div()
                .flex()
                .flex_col()
                .child(section(t!("Elsewhere")).id(("ngoai-du-an", usize::from(machine))).tooltip(|_, cx| {
                    cx.new(|_| Hint(t!("Folders with open tabs that are not in your projects.").into()))
                        .into()
                }))
                .children(rows)
        })
    }

    /// Đầu vùng của một máy: tên, đang nối thế nào, nút thêm dự án ở đúng máy đó. Bấm để gập lại.
    fn render_machine(&self, host: &Host, folded: bool, cx: &mut Context<Self>) -> Div {
        let id = host.id;
        let ready = matches!(host.link, Link::Ready(_));
        let about = match &host.link {
            Link::Ready(_) if id == 0 => div().into_any_element(),
            Link::Ready(_) => signal_mark(Some(&host.signal))
                .id(("song", usize::from(id)))
                .tooltip(signal_card(&host.name, &host.signal))
                .into_any_element(),
            Link::Connecting => note(t!("connecting…")).truncate().into_any_element(),
            Link::Lost(_) => {
                let said = host.down.as_ref().map_or_else(|| t!("connection lost").into(), |d| d.doing());
                note(said).truncate().into_any_element()
            }
        };
        let sign = if id == 0 { icon::LAPTOP } else { icon::SCREEN };
        // Gập lại thì vẫn phải biết bên trong có gì cần mình.
        let news = self.terms.keys().filter(|t| folded && machine_of_term(**t) == id);
        let news = news.filter_map(|&t| self.attention(t)).max();
        let button = if ready {
            quiet_icon_button(format!("them-o-{id}"), icon::PLUS).on_click(cx.listener(
                move |this, e: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.add_menu(id, e.position(), window, cx);
                },
            ))
        } else {
            icon_button(format!("noi-lai-{id}"), icon::RELOAD, t!("Reconnect now")).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.retry(id, window, cx);
                },
            ))
        };
        let line = machine_header(("may", usize::from(id)), sign, &host.name, about, ready, folded)
            .children(news.map(|n| dot(news_tint(n))))
            .child(button)
            .on_click(cx.listener(move |this, _, window, cx| {
                let key = machine_key(id);
                if !this.layout.collapsed.remove(&key) {
                    this.layout.collapsed.insert(key);
                }
                this.changed(window, cx);
            }));
        let why = if let Link::Lost(why) = &host.link { Some(note(why.clone())) } else { None };
        div()
            .flex()
            .flex_col()
            .child(line)
            .children(why.filter(|_| !folded).map(|w| w.px_2().pt_1().text_xs()))
    }

    fn render_project(&self, p: &Project, trees: &[&Worktree], cx: &mut Context<Self>) -> Div {
        let group = SharedString::from(format!("du-an-{}", p.id));
        let (id, name, path) = (p.id.clone(), p.name.clone(), p.path.clone());
        let (make, about) = (p.id.clone(), p.id.clone());
        let (fold, pin, onto) = (p.id.clone(), p.id.clone(), p.id.clone());
        let ghost = SharedString::from(p.name.clone());
        let pinned = self.layout.pinned.contains(&p.id);
        // Đang tìm thì luôn mở, không thì kết quả bị giấu mất.
        let folded = self.layout.collapsed.contains(&p.id) && self.search.read(cx).text().trim().is_empty();
        let inside = if folded { self.folded_state(trees) } else { None };
        let header = project_header(SharedString::from(format!("ten-{}", p.id)), &p.name)
            .group(group.clone())
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.layout.collapsed.remove(&fold) {
                    this.layout.collapsed.insert(fold.clone());
                }
                this.changed(window, cx);
            }))
            .on_drag(DragProject(p.id.clone()), move |_, _, _, cx| cx.new(|_| Ghost(ghost.clone())))
            .drag_over::<DragProject>(|s, _, _, _| s.bg(tokens::target()))
            .on_drop(cx.listener(move |this, from: &DragProject, window, cx| {
                let all = this.projects.iter().map(|p| p.id.clone()).collect();
                this.layout.move_project(&from.0, &onto, all);
                this.sort_projects();
                this.changed(window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.project_menu(&about, e.position, window, cx);
                }),
            )
            .children(inside)
            .child(
                icon_button(
                    format!("ghim-{}", p.id),
                    icon::PIN,
                    if pinned { t!("Unpin") } else { t!("Pin to top") },
                )
                .when(!pinned, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if !this.layout.pinned.remove(&pin) {
                        this.layout.pinned.insert(pin.clone());
                    }
                    this.sort_projects();
                    this.changed(window, cx);
                })),
            )
            .child(
                icon_button(format!("quen-{}", p.id), icon::CLOSE, t!("Remove from the list"))
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let (project, name, path) = (id.clone(), name.clone(), path.clone());
                        this.show_dialog(Kind::ForgetProject { project, name, path }, window, cx);
                    })),
            )
            .when(p.git, |d| {
                d.child(
                    icon_button(format!("wt-{}", p.id), icon::PLUS, t!("New worktree"))
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.new_worktree(&make, window, cx);
                        })),
                )
            });
        let out = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pb_2()
            .child(header)
            .children(p.problem.clone().map(|text| error(text).px_2().pb_1()));
        if folded {
            return out;
        }
        if !p.git {
            return out.child(self.render_place(p.path.clone(), t!("folder").into(), None, cx));
        }
        out.children(trees.iter().map(|w| {
            let remove = (!w.main).then(|| (p.id.clone(), (*w).clone()));
            self.render_place(w.path.clone(), branch_name(w), remove, cx)
        }))
    }

    fn render_place(
        &self,
        path: PathBuf,
        name: String,
        remove: Option<(String, Worktree)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = path.display().to_string();
        let stray = self.is_stray(&path);
        let missing = remove.as_ref().is_some_and(|(_, w)| w.missing);
        let mut terms: Vec<TermId> = self.layout.terms_at(&path).collect();
        // Agent có dòng riêng, theo thứ tự mở; phần còn lại gom vào một dòng.
        let mut agents: Vec<TermId> = terms.iter().copied().filter(|&t| self.agent_in(t).is_some()).collect();
        agents.sort_unstable();
        terms.retain(|t| !agents.contains(t));
        let news = terms.iter().filter_map(|&t| self.attention(t)).max();
        let rows: Vec<AnyElement> = agents.iter().flat_map(|&t| self.agent_rows(t, cx)).collect();
        let inside: Vec<String> =
            terms.iter().map(|&t| self.extra_name(t, cx).unwrap_or_else(|| self.term_name(t))).collect();
        // Dòng nhỏ mang dấu của ô đầu tiên trong đó.
        let first = terms.first().and_then(|t| self.layout.extras.get(t));
        let sign = first.map_or(icon::TERMINAL, |(_, extra)| extra_icon(extra));
        // Agent đang lái một trang ở đây: con trỏ của nó, như trên tab.
        let driven = terms.iter().any(|&t| self.page_tab(t).is_some_and(|p| p.drive.is_some()));
        let sign = if driven { icon::ARROW } else { sign };
        let group = SharedString::from(format!("cho-{key}"));
        let trailing = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .when_some(remove, |d, (project, tree)| {
                d.child(
                    icon_button(format!("xoa-{key}"), icon::CLOSE, t!("Delete worktree"))
                        .invisible()
                        .group_hover(group.clone(), |s| s.visible())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.remove_worktree(&project, &tree, window, cx);
                        })),
                )
            })
            .when(windows::showing(&path, self.id).is_some(), |d| {
                // Đang hiện ở cửa sổ khác; bấm vào là cửa sổ đó nổi lên.
                d.child(glyph(icon::EXTERNAL, tokens::dim()))
            })
            .children(news.map(|n| dot(news_tint(n))));
        let trailing = trailing.when(stray, |d| {
            let (add, close) = (path.clone(), path.clone());
            d.child(
                icon_button(format!("them-{key}"), icon::PLUS, t!("Add to projects"))
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.add_folder(add.clone(), window, cx);
                    })),
            )
            .child(
                icon_button(format!("dong-{key}"), icon::CLOSE, t!("Close everything here"))
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_place(&close, window, cx);
                    })),
            )
        });
        let look = match self.layout.selected.as_ref() == Some(&path) {
            false => Look::Plain,
            true if self.layout.focused().is_some_and(|f| agents.contains(&f)) => Look::Around,
            true => Look::Chosen,
        };
        let about = path.clone();
        place_card(SharedString::from(key), name, look, missing, trailing, sign, &inside)
            .group(group)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.place_menu(&about, e.position, window, cx);
                }),
            )
            .when(!missing, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select(path.clone(), window, cx);
                }))
            })
            .when(!rows.is_empty(), |d| {
                d.child(div().ml(px(-6.)).mt_1().flex().flex_col().gap(px(1.)).children(rows))
            })
    }

    /// Dòng của một agent, rồi các agent con nó đang chạy.
    fn agent_rows(&self, id: TermId, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let go = |row: Stateful<Div>, cx: &mut Context<Self>| {
            row.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.agent_menu(id, e.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                // Không để thẻ bên ngoài nhận cú bấm này rồi chọn lại ô khác.
                cx.stop_propagation();
                this.go_to(id, window, cx);
            }))
            .into_any_element()
        };
        let (Some(kind), Some(info)) = (self.agent_in(id), self.terms.get(&id)) else { return Vec::new() };
        let focused = self.layout.focused() == Some(id);
        let unseen = self.calling.contains(&id);
        let agent = info.agent.as_ref();
        let state = agent.map_or(State::Ready, |a| a.state);
        let task = agent.map(|a| a.task.clone()).filter(|t| !t.is_empty());
        let task = task.or_else(|| self.own_title(id)).unwrap_or_else(|| kind.label().into());
        let note = agent.map(|a| a.note.clone()).filter(|n| !n.is_empty());
        let children = agent.map(|a| a.children.as_slice()).unwrap_or_default();
        let doing = match note {
            // Từng agent con đã có dòng riêng ngay bên dưới, kể lại tên chúng chỉ thêm rối.
            Some(_) if state == State::Monitoring && !children.is_empty() => {
                t!("waiting for {} subagents", children.len())
            }
            Some(note) => note,
            None if info.resting => t!("resumes when you open it").into(),
            // Chưa có tin nào từ hook: nó còn đang mở, hoặc đang hỏi điều gì trước khi bắt đầu.
            None if state == State::Ready
                && kind == x_agents_core::agents::Kind::Claude
                && info.chat.is_none()
                && !agent.is_some_and(|a| a.hooked) =>
            {
                t!("open").into()
            }
            None => state_word(state).into(),
        };
        // Nhiều tài khoản thì phải biết cái nào đang chạy ở đâu.
        let doing = self.account_of(info).map_or(doing.clone(), |account| format!("{account} · {doing}"));
        // Còn nhớ từ trước, hoặc máy đó đang mất nối: không biết đã bao lâu.
        let age = agent.filter(|a| a.since > 0 && !info.resting);
        let age = age.map_or(String::new(), |a| crate::launcher::age(a.since));
        let quiet = self.context.is_some();
        let line = AgentLine { state, unseen, kind: Some(kind), task, doing, age, focused, quiet };
        let mut rows = vec![go(agent_row(("agent", id), line), cx)];
        if children.is_empty() {
            return rows;
        }
        let open = self.unfolded.contains(&id);
        let shown = if open || children.len() <= FEW + 1 { children.len() } else { FEW };
        let mut block = agent_children();
        for child in &children[..shown] {
            let line = AgentLine {
                state: State::Running,
                unseen: false,
                kind: None,
                task: child.name.clone(),
                doing: child.note.clone(),
                age: crate::launcher::age(child.since),
                focused: false,
                quiet,
            };
            let key = SharedString::from(format!("con-{id}-{}", child.id));
            block = block.child(go(agent_row(key, line), cx));
        }
        if open || shown < children.len() {
            let more = more_children(("them-con", id as usize), children.len() - shown);
            block = block.child(more.on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if !this.unfolded.remove(&id) {
                    this.unfolded.insert(id);
                }
                cx.notify();
            })));
        }
        rows.push(block.into_any_element());
        rows
    }

    /// Dự án đang thu gọn thì vẫn phải biết bên trong có gì gấp không.
    fn folded_state(&self, trees: &[&Worktree]) -> Option<Svg> {
        let ids = trees.iter().flat_map(|w| self.layout.terms_at(&w.path));
        let news = ids.filter_map(|t| self.attention(t)).max()?;
        Some(match news {
            News::Monitoring => state_mark(State::Monitoring, false),
            News::Running => state_mark(State::Running, false),
            News::Done => state_mark(State::Done, true),
            News::Failed => state_mark(State::Failed, true),
            News::Waiting => state_mark(State::Waiting, true),
        })
    }
}
