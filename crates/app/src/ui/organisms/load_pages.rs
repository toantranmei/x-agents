//! Các trang Terminal, Cổng và Dọn dẹp của bảng tài nguyên.

use super::load_panel::hint;
use crate::root::clean::bytes;
use crate::root::disk::Tab;
use crate::root::loads::{Arm, LoadPanel, lone, percent};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use x_agents_core::load::Load;
use x_agents_core::proto::TermId;
use x_agents_core::scope::plain;
use x_agents_lang::t;

fn heading(text: String) -> Div {
    note(text).flex_none().px_3().pt_2p5().pb_1().text_size(px(11.)).truncate()
}

/// Nút nhỏ chỉ hiện khi rê chuột tới dòng.
fn on_hover(button: Stateful<Div>, row: &SharedString) -> Stateful<Div> {
    button.text_xs().invisible().group_hover(row.clone(), |s| s.visible())
}

impl Root {
    /// "dự án · nhánh" của một chỗ làm việc.
    fn place_label(&self, path: &Path) -> String {
        for p in &self.projects {
            if let Some(w) = p.worktrees.iter().find(|w| w.path == path) {
                return format!("{} · {}", p.name, branch_name(w));
            }
        }
        folder_name(path)
    }

    pub(super) fn term_rows(&self, panel: &LoadPanel, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut places: BTreeMap<PathBuf, Vec<TermId>> = BTreeMap::new();
        for id in self.terms_on(panel.machine) {
            places.entry(self.place_for(&self.terms[&id])).or_default().push(id);
        }
        if places.is_empty() {
            return vec![note(t!("No terminals opened yet.")).text_xs().p_3().into_any_element()];
        }
        let mut rows = Vec::new();
        for (path, terms) in places {
            rows.push(heading(self.place_label(&path)).into_any_element());
            for id in terms {
                rows.push(self.term_row(id, panel, cx));
                if panel.opened == Some(id) {
                    rows.push(self.term_details(id, &path, panel.machine).into_any_element());
                }
            }
        }
        rows
    }

    fn term_row(&self, id: TermId, panel: &LoadPanel, cx: &mut Context<Self>) -> AnyElement {
        let row = SharedString::from(format!("bt-{id}"));
        let sign = match self.agent_in(id) {
            Some(kind) => agent_mark(kind, 13.).into_any_element(),
            None => glyph(icon::TERMINAL, tokens::dim()).size(px(13.)).into_any_element(),
        };
        let open = icon_button(format!("bt-mo-{id}"), icon::EXTERNAL, t!("Open")).on_click(cx.listener(
            move |this, _, w, cx| {
                cx.stop_propagation();
                this.visit(id, w, cx);
            },
        ));
        let close = chip(SharedString::from(format!("bt-dong-{id}")), t!("Close"), true).on_click(
            cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.close(id, w, cx);
            }),
        );
        load_row(row.clone(), 0)
            .group(row.clone())
            .cursor_pointer()
            .when(panel.opened == Some(id), |d| d.bg(tokens::hover()))
            .child(sign)
            .child(div().flex_1().min_w_0().truncate().child(self.jump_name(id, cx)))
            .child(on_hover(open, &row))
            .child(on_hover(close, &row))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(panel) = &mut this.load_panel {
                    panel.opened = (panel.opened != Some(id)).then_some(id);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn term_details(&self, id: TermId, path: &Path, machine: u16) -> Div {
        let mut facts = vec![
            (t!("Place"), self.place_label(path)),
            (
                t!("Folder"),
                self.terms.get(&id).map_or_else(String::new, |t| plain(&t.cwd).display().to_string()),
            ),
        ];
        let programs = self.loads.get(&machine).into_iter().flat_map(|l| &l.places).flat_map(|p| &p.programs);
        let own: Vec<_> = programs.filter(|p| p.term == Some(id)).collect();
        if let Some(lead) = own.iter().find(|p| p.root) {
            facts.push((t!("Program"), t!("{} (number {})", lead.name, lead.pid)));
        }
        for p in own.iter().filter(|p| !p.root).take(6) {
            facts.push(("", format!("{} · CPU {} · RAM {}", p.name, percent(p.cpu), bytes(p.memory))));
        }
        div()
            .flex_none()
            .pl(px(32.))
            .pr_3()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_0p5()
            .text_xs()
            .bg(tokens::hover())
            .children(facts.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .gap_2()
                    .child(note(name).flex_none().w(px(84.)))
                    .child(div().flex_1().min_w_0().truncate().child(value))
            }))
    }

    pub(super) fn port_rows(
        &self,
        load: &Load,
        panel: &LoadPanel,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let machine = panel.machine;
        let mut rows = Vec::new();
        for place in &load.places {
            let own = place.programs.iter().filter(|p| !p.is_agent() && !p.ports.is_empty());
            let all: Vec<_> = own.flat_map(|p| p.ports.iter().map(move |port| (*port, p))).collect();
            if all.is_empty() {
                continue;
            }
            rows.push(heading(self.place_label(&place.path)).into_any_element());
            for (port, p) in all {
                let (pid, key) = (p.pid, (p.pid, p.started));
                let row = SharedString::from(format!("bc-{pid}-{port}"));
                let sure = panel.arming == Some(Arm::Program(pid));
                let stop = chip(
                    SharedString::from(format!("bc-dung-{pid}-{port}")),
                    if sure { t!("Sure?") } else { t!("Stop") },
                    true,
                )
                .when(sure, |d| d.text_color(tokens::danger()))
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.stop_programs(Arm::Program(pid), vec![key], w, cx);
                }));
                let from = match p.term {
                    Some(id) => self.jump_name(id, cx),
                    None if p.lone => t!("no one is watching it").into(),
                    None => t!("opened by another app").into(),
                };
                rows.push(
                    load_row(row.clone(), 0)
                        .group(row.clone())
                        .cursor_pointer()
                        .tooltip(hint(t!("Open localhost:{port}\n{}", p.line)))
                        .child(glyph(icon::GLOBE, tokens::dim()).size(px(13.)))
                        .child(
                            div()
                                .flex_none()
                                .w(px(52.))
                                .text_color(tokens::accent())
                                .child(format!(":{port}")),
                        )
                        .child(div().flex_none().max_w(px(110.)).truncate().child(p.name.clone()))
                        .child(note(from).flex_1().min_w_0().truncate().text_xs())
                        .child(on_hover(stop, &row))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.close_loads(w, cx);
                            this.open_port(machine, port, w, cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        if rows.is_empty() {
            rows.push(note(t!("No project has an open port.")).text_xs().p_3().into_any_element());
        }
        rows
    }

    pub(super) fn stop_lone(&self, load: &Load, panel: &LoadPanel, cx: &mut Context<Self>) -> Stateful<Div> {
        let all: Vec<_> = lone(load).iter().map(|p| (p.pid, p.started)).collect();
        let sure = panel.arming == Some(Arm::Lone);
        chip("dung-het", if sure { t!("Are you sure?") } else { t!("Stop all") }, true)
            .flex_none()
            .text_xs()
            .text_color(tokens::danger())
            .on_click(cx.listener(move |this, _, w, cx| this.stop_programs(Arm::Lone, all.clone(), w, cx)))
    }

    pub(super) fn clean_page(&self, load: &Load, panel: &LoadPanel, cx: &mut Context<Self>) -> Div {
        let left = lone(load);
        let first = if left.is_empty() {
            clean_card(t!("Orphaned programs").into(), t!("Nothing here").into(), false)
        } else {
            let mut names: Vec<&str> = left.iter().map(|p| p.name.as_str()).collect();
            names.dedup();
            let title = t!("{} orphaned programs", left.len());
            let about = t!("What opened them has closed: {}", names.join(", "));
            clean_card(title, about, true).child(self.stop_lone(load, panel, cx))
        };
        let go = |id, tab: Tab| {
            chip(id, t!("Open ›"), true).flex_none().text_xs().on_click(cx.listener(move |this, _, w, cx| {
                this.close_loads(w, cx);
                this.open_clean(tab, w, cx);
            }))
        };
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(first)
            .child(
                clean_card(
                    t!("Worktrees").into(),
                    t!("Remove the ones already merged or long untouched").into(),
                    false,
                )
                .child(go("don-tree", Tab::Trees)),
            )
            .child(
                clean_card(t!("Disk").into(), t!("See what takes up space and clean it").into(), false)
                    .child(go("don-dia", Tab::Overview)),
            )
    }
}
