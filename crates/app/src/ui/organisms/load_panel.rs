//! Bảng tài nguyên mở từ thanh dưới: dự án, worktree, terminal nào đang tốn bao nhiêu. Các trang còn lại ở `load_pages`.

use crate::root::clean::bytes;
use crate::root::loads::{Arm, By, LoadPanel, Page, Session, Spot, groups, lone, owners, percent};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::organisms::context_menu::ContextMenu;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::load::{Cost, Load};
use x_agents_core::proto::{Project, TermId};
use x_agents_core::scope::machine_of_term;
use x_agents_lang::t;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(super) fn cells(cost: Cost, action: Option<(SharedString, AnyElement)>) -> Div {
    load_cells(percent(cost.cpu), bytes(cost.memory), cost.cpu >= 90., action)
}

pub(super) fn hint(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}

impl Root {
    pub(super) fn terms_on(&self, machine: u16) -> Vec<TermId> {
        let mine = self.terms.values().filter(|t| t.alive && machine_of_term(t.id) == machine);
        let mut all: Vec<TermId> = mine.map(|t| t.id).collect();
        all.sort_unstable();
        all
    }

    /// Nút ở thanh dưới: số terminal của máy, và số chương trình không ai trông.
    pub(crate) fn load_button(&self, machine: u16, cx: &mut Context<Self>) -> Stateful<Div> {
        let load = self.loads.get(&machine);
        let left = load.map_or(0, |l| lone(l).len());
        let terms = self.terms_on(machine).len();
        let mut about = vec![t!("Resources · {terms} terminals")];
        if let Some(load) = load {
            let here = self.layout.selected.as_ref();
            let project = self.selected_project();
            let mine = load.places.iter().filter(|p| {
                Some(&p.path) == here
                    || project.is_some_and(|own| own.worktrees.iter().any(|w| w.path == p.path))
            });
            let (cpu, memory) = mine.fold((0., 0), |sum, p| (sum.0 + p.cpu, sum.1 + p.memory));
            about.push(t!("This project: CPU {}, RAM {}", percent(cpu), bytes(memory)));
            about.push(t!("Everything: RAM {} / {}", bytes(owners(load).iter().sum()), bytes(load.memory)));
        }
        if left > 0 {
            about.push(t!("{left} orphaned programs"));
        }
        let open = self.load_panel.is_some();
        chip("tai", "", open)
            .flex()
            .items_center()
            .gap_1()
            .child(glyph(icon::PULSE, tokens::dim()).size(px(13.)))
            .child(terms.to_string())
            .when(left > 0, |d| d.child(div().text_color(tokens::calling()).child(format!("({left})"))))
            // Bảng đang mở thì chú thích chỉ che mất nó.
            .when(!open, |d| d.tooltip(hint(about.join("\n"))))
            .on_click(cx.listener(|this, _, w, cx| this.open_loads(Page::Load, w, cx)))
    }

    /// Số cổng web các dự án đang mở. Không có cổng nào thì không hiện.
    pub(crate) fn port_button(&self, machine: u16, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let load = self.loads.get(&machine)?;
        let ports: Vec<u16> = load.places.iter().flat_map(|p| p.ports()).collect();
        let list: Vec<String> = ports.iter().take(6).map(|p| format!(":{p}")).collect();
        (!ports.is_empty()).then(|| {
            chip("cong", "", false)
                .flex()
                .items_center()
                .gap_1()
                .child(glyph(icon::PLUG, tokens::dim()).size(px(13.)))
                .child(ports.len().to_string())
                .tooltip(hint(t!("Open ports: {}", list.join(" "))))
                .on_click(cx.listener(|this, _, w, cx| this.open_loads(Page::Ports, w, cx)))
        })
    }

    pub(crate) fn render_loads(&self, panel: &LoadPanel, window: &Window, cx: &mut Context<Self>) -> Div {
        let room = window.viewport_size();
        let load = self.loads.get(&panel.machine);
        let away = |this: &mut Root, _: &MouseDownEvent, w: &mut Window, cx: &mut Context<Root>| {
            this.close_loads(w, cx)
        };
        let list = div()
            .id("tai-danh-sach")
            .track_scroll(&panel.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col();
        let body = match (load, panel.page) {
            (_, Page::Terms) => list.children(self.term_rows(panel, cx)).into_any_element(),
            (None, _) => list.child(note(t!("Measuring…")).text_xs().p_3()).into_any_element(),
            (Some(load), Page::Load) => self.load_page(load, panel, list, cx).into_any_element(),
            (Some(load), Page::Ports) => list.children(self.port_rows(load, panel, cx)).into_any_element(),
            (Some(load), Page::Clean) => list.child(self.clean_page(load, panel, cx)).into_any_element(),
        };
        let high = px(640.).min(room.height - tokens::status() - px(24.));
        div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(away)).child(
            sheet("bang-tai", px(430.).min(room.width - px(16.)))
                .right(px(8.))
                .bottom(tokens::status() + px(6.))
                // Cao cố định: đổi trang mà bảng co lại thì hàng nút phía trên nhảy khỏi con trỏ.
                .h(high)
                .overflow_hidden()
                .flex()
                .flex_col()
                .key_context("ContextMenu")
                .track_focus(&panel.focus)
                .on_action(cx.listener(|this, _: &Cancel, w, cx| this.close_loads(w, cx)))
                .child(self.load_header(load, panel, cx))
                .children(self.machine_chips(panel, cx))
                .child(body),
        )
    }

    fn load_header(&self, load: Option<&Load>, panel: &LoadPanel, cx: &mut Context<Self>) -> Div {
        let machine = panel.machine;
        let left = load.map_or(0, |l| lone(l).len());
        let ports = load.map_or(0, |l| l.places.iter().map(|p| p.ports().len()).sum());
        let tabs = [
            ("tai-nguyen", Some(icon::PULSE), t!("Resources"), 0, Page::Load),
            ("tai-terminal", None, "Terminal", self.terms_on(machine).len(), Page::Terms),
            ("tai-cong", None, t!("Ports"), ports, Page::Ports),
            ("tai-don", None, t!("Clean up"), left, Page::Clean),
        ];
        let tabs = tabs.map(|(id, sign, name, count, page)| {
            page_tab(id, sign, name, count, panel.page == page).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(panel) = &mut this.load_panel {
                        (panel.page, panel.arming) = (page, None);
                        panel.scroll.set_offset(Point::default());
                    }
                    cx.notify();
                },
            ))
        });
        div()
            .flex_none()
            .h(px(40.))
            .pl_2()
            .pr_1p5()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(tokens::line())
            .children(tabs)
            .child(div().flex_1())
            .child(
                icon_button("tai-lai", icon::RELOAD, t!("Measure again"))
                    .on_click(cx.listener(|this, _, w, cx| this.watch_loads(w, cx))),
            )
            .child(quiet_icon_button("tai-them", icon::MORE).on_click(cx.listener(
                move |this, e: &ClickEvent, w, cx| {
                    let menu = ContextMenu::new(e.position(), cx)
                        .item(icon::RELOAD, t!("Restart the background process"), move |this, w, cx| {
                            this.close_loads(w, cx);
                            this.restart_daemon(machine, w, cx);
                        })
                        .item(icon::CLOSE, t!("Close all idle terminals"), move |this, w, cx| {
                            let all = this.terms_on(machine);
                            this.close_idle(all, w, cx);
                        })
                        .danger();
                    this.show_context(menu, w, cx);
                },
            )))
    }

    fn machine_chips(&self, panel: &LoadPanel, cx: &mut Context<Self>) -> Option<Div> {
        let all: Vec<_> = self.hosts.iter().filter(|h| h.client().is_some()).collect();
        (all.len() > 1).then(|| {
            let chips = all.into_iter().map(|h| {
                let id = h.id;
                chip(("tai-may", usize::from(id)), h.name.clone(), id == panel.machine).text_xs().on_click(
                    cx.listener(move |this, _, w, cx| {
                        if let Some(panel) = &mut this.load_panel {
                            (panel.machine, panel.arming, panel.opened) = (id, None, None);
                        }
                        this.watch_loads(w, cx);
                        cx.notify();
                    }),
                )
            });
            let chips: Vec<_> = chips.collect();
            let row = div().flex_none().px_2().py_1().flex().gap_1();
            row.border_b_1().border_color(tokens::line()).children(chips)
        })
    }

    fn load_page(&self, load: &Load, panel: &LoadPanel, list: Stateful<Div>, cx: &mut Context<Self>) -> Div {
        let parts = owners(load);
        let total: u64 = parts.iter().sum();
        // Phần dùng chung giữa các chương trình được đếm nhiều lần, nên tổng có thể vượt RAM thật.
        let whole = load.memory.max(total).max(1) as f32;
        let mut names = ["X Agents", t!("Browser"), "Agent", t!("Your programs")].into_iter().zip(parts);
        let parts = std::array::from_fn(|_| {
            let (name, size) = names.next().expect("all four parts");
            (name, bytes(size), size as f32 / whole)
        });
        let head = |id, label, by, column| {
            load_head(id, label, panel.by == by, column).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(panel) = &mut this.load_panel {
                    panel.by = by;
                }
                cx.notify();
            }))
        };
        let heads = [
            head("xep-ten", t!("Name"), By::Name, 0),
            head("xep-cpu", "CPU", By::Cpu, 1),
            head("xep-ram", "RAM", By::Memory, 2),
        ];
        let left = lone(load);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(memory_bar(bytes(total), bytes(load.memory), parts))
            .when(!left.is_empty(), |d| {
                let card = clean_card(t!("{} orphaned programs", left.len()), String::new(), true)
                    .child(self.stop_lone(load, panel, cx))
                    .child(chip("sang-don", t!("Clean up ›"), false).text_xs().on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(panel) = &mut this.load_panel {
                                (panel.page, panel.arming) = (Page::Clean, None);
                            }
                            cx.notify();
                        },
                    )));
                d.child(div().flex_none().px_3().pt_2().child(card))
            })
            .child(
                div()
                    .flex_none()
                    .h(px(26.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(tokens::dim())
                    .border_b_1()
                    .border_color(tokens::soft_line())
                    .children(heads),
            )
            .child(list.pb_1().children(self.load_tree(load, panel, cx)))
    }

    fn folds(&self, key: String, cx: &mut Context<Self>) -> OnClick {
        Box::new(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            if let Some(panel) = &mut this.load_panel
                && !panel.folded.remove(&key)
            {
                panel.folded.insert(key.clone());
            }
            cx.notify();
        }))
    }

    fn load_tree(&self, load: &Load, panel: &LoadPanel, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let all = groups(load, &self.projects, panel.by, &|id| self.jump_name(id, cx));
        let mut rows = Vec::new();
        if all.is_empty() {
            rows.push(note(t!("No project is running anything.")).text_xs().p_3().into_any_element());
        }
        // Một dự án duy nhất thì khỏi thêm một bậc chỉ để ghi tên nó.
        let headed = all.len() > 1;
        for group in &all {
            let key = group.project.map_or_else(|| "khac".to_owned(), |p| p.id.clone());
            let folded = headed && panel.folded.contains(&key);
            if headed {
                rows.push(
                    load_row(SharedString::from(format!("tai-da-{key}")), 0)
                        .cursor_pointer()
                        .child(fold_mark(folded))
                        .child(strong(group.name.clone()).flex_1().min_w_0().truncate())
                        .child(cells(group.cost, None))
                        .on_click(self.folds(key, cx))
                        .into_any_element(),
                );
            }
            if !folded {
                for spot in &group.spots {
                    let level = usize::from(headed);
                    rows.extend(self.spot_rows(spot, group.project, level, panel, cx));
                }
            }
        }
        rows.extend(self.own_rows(load, panel, cx));
        rows
    }

    fn spot_rows(
        &self,
        spot: &Spot,
        project: Option<&Project>,
        level: usize,
        panel: &LoadPanel,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let path = spot.place.path.clone();
        let key = path.display().to_string();
        let folded = panel.folded.contains(&key);
        let row = SharedString::from(format!("tai-cho-{key}"));
        let here = self.layout.selected.as_ref() == Some(&path);
        // Chỗ chính và chỗ đang đứng thì không xoá từ đây.
        let tree = project.and_then(|p| Some((p.id.clone(), p.worktrees.iter().find(|w| w.path == path)?)));
        let gone = tree.filter(|(_, w)| !w.main && !here).map(|(project, tree)| {
            let tree = tree.clone();
            let button = icon_button(format!("tai-xoa-{key}"), icon::TRASH, t!("Delete worktree"));
            let button = button.on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.close_loads(w, cx);
                this.remove_worktree(&project, &tree, w, cx);
            }));
            (row.clone(), button.into_any_element())
        });
        let mut rows = vec![
            load_row(row.clone(), level)
                .group(row)
                .child(
                    div()
                        .id(SharedString::from(format!("tai-gap-{key}")))
                        .cursor_pointer()
                        .child(fold_mark(folded))
                        .on_click(self.folds(key, cx)),
                )
                .child(
                    div().flex_1().min_w_0().truncate().when(here, |d| d.text_color(tokens::accent())).child(
                        match project.filter(|p| level == 0 && p.git) {
                            Some(p) => format!("{} · {}", p.name, spot.name),
                            None => spot.name.clone(),
                        },
                    ),
                )
                .child(cells(spot.cost, gone))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.close_loads(w, cx);
                    this.select(path.clone(), w, cx);
                }))
                .into_any_element(),
        ];
        if !folded {
            rows.extend(spot.sessions.iter().map(|s| self.session_row(s, level + 1, panel, cx)));
        }
        rows
    }

    fn session_row(
        &self,
        s: &Session,
        level: usize,
        panel: &LoadPanel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (machine, pid, key) = (panel.machine, s.lead.pid, (s.lead.pid, s.lead.started));
        let row = SharedString::from(format!("tai-ct-{pid}"));
        let sure = panel.arming == Some(Arm::Program(pid));
        let term = s.term;
        let label = match term {
            Some(_) => t!("Close"),
            None if sure => t!("Press again to stop"),
            None => t!("Stop"),
        };
        let stop =
            icon_button(format!("tai-dung-{pid}"), if sure { icon::CHECK } else { icon::CLOSE }, label)
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    match term {
                        Some(id) => this.close(id, w, cx),
                        None => this.stop_programs(Arm::Program(pid), vec![key], w, cx),
                    }
                }));
        let ports = s.ports.iter().take(3).map(|&port| {
            port_chip(SharedString::from(format!("cong-{pid}-{port}")), port)
                .tooltip(hint(t!("Open localhost:{port}")))
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.close_loads(w, cx);
                    this.open_port(machine, port, w, cx);
                }))
        });
        let ports: Vec<_> = ports.collect();
        // Xanh là có terminal để mở ra xem; rỗng là chạy bên ngoài; vàng là không ai trông.
        let mark = match term {
            Some(_) => dot(tokens::good()),
            None if s.lead.lone => dot(tokens::calling()),
            None => dot(transparent_black()).border_1().border_color(tokens::dim()),
        };
        let name = match s.inner {
            Some(inner) => format!("{} · {inner}", s.name),
            None => s.name.clone(),
        };
        let line = if s.lead.line.is_empty() { &s.lead.name } else { &s.lead.line };
        load_row(row.clone(), level)
            .group(row.clone())
            .tooltip(hint(t!("{line}\nnumber {pid}")))
            .child(div().w(px(12.)).flex().justify_center().child(mark.size(px(6.))))
            .child(note(name).flex_1().min_w_0().truncate())
            .children(ports)
            .child(cells(s.cost, Some((row, stop.into_any_element()))))
            .when_some(term, |d, id| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| this.visit(id, w, cx)))
            })
            .into_any_element()
    }

    /// Phần của chính x-agents, luôn nằm cuối.
    fn own_rows(&self, load: &Load, panel: &LoadPanel, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = load.own;
        let mut whole = own.app;
        whole.add(own.daemon.cpu, own.daemon.memory);
        whole.add(own.web.cpu, own.web.memory);
        // Máy kia chạy bản cũ thì chưa biết gửi phần này.
        if whole.memory == 0 {
            return Vec::new();
        }
        let folded = panel.folded.contains("x-agents");
        let head = load_row("tai-x-agents", 0)
            .mt_1()
            .border_t_1()
            .border_color(tokens::line())
            .cursor_pointer()
            .child(fold_mark(folded))
            .child(strong("X Agents").flex_1())
            .child(cells(whole, None))
            .on_click(self.folds("x-agents".into(), cx));
        let mut rows = vec![head.into_any_element()];
        let parts =
            [(t!("Window"), own.app), (t!("Background process"), own.daemon), (t!("Browser"), own.web)];
        for (name, cost) in parts.into_iter().filter(|(_, c)| !folded && c.memory > 0) {
            let row = load_row(SharedString::from(format!("tai-{name}")), 1);
            rows.push(row.child(note(name).flex_1().pl_4()).child(cells(cost, None)).into_any_element());
        }
        rows
    }
}
