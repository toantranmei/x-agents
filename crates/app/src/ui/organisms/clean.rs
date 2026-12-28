//! Mục Worktree của trang Ổ đĩa.

use crate::launcher::ago;
use crate::root::clean::{Candidate, CleanPage, OLD, bytes};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::status::now;
use x_agents_lang::t;

impl Root {
    pub(super) fn trees_body(&self, page: &CleanPage, cx: &mut Context<Self>) -> Div {
        let mut list = card();
        for (i, c) in page.all.iter().enumerate() {
            list = list.child(self.clean_row(i, c, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(note(t!("Branches are always kept, only the folder is deleted. Worktrees with \
                 unsaved work cannot be selected here; choose View to see what is inside.")))
            .map(|d| {
                if page.all.is_empty() {
                    d.child(t!("There are no worktrees besides the main folder."))
                } else {
                    d.child(list)
                }
            })
    }

    pub(super) fn trees_foot(&self, page: &CleanPage, cx: &mut Context<Self>) -> Div {
        let picked: Vec<&Candidate> = page.all.iter().filter(|c| c.picked).collect();
        let size: u64 = picked.iter().filter_map(|c| c.weight.as_ref()).map(|w| w.frees).sum();
        let action = match (page.deleting, page.sure) {
            (0, false) if picked.is_empty() => t!("Delete worktree").into(),
            (0, false) => t!("Delete {} worktrees", picked.len()),
            (0, true) => t!("Press again to delete {} for good", picked.len()),
            (left, _) => t!("Deleting, {left} left…"),
        };
        let old = |c: &Candidate| c.weight.as_ref().is_some_and(|w| w.touched + OLD < now());
        let any_safe = page.all.iter().any(Candidate::safe);
        let any_old = page.all.iter().any(|c| c.safe() && old(c));
        let ready = !picked.is_empty() && page.deleting == 0;
        foot()
            .child(
                button_if(any_old, "chon-cu", t!("Select idle for more than 14 days"), None)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_clean(old, cx))),
            )
            .child(
                button_if(any_safe, "chon-het", t!("Select everything safe"), None)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_clean(|_| true, cx))),
            )
            .child(div().flex_1())
            .when(size > 0, |d| d.child(note(t!("Frees up to {}", bytes(size)))))
            .child(
                button_if(ready, "xoa-chon", action, Some(tokens::danger()))
                    .on_click(cx.listener(|this, _, window, cx| this.delete_picked(window, cx))),
            )
    }

    fn clean_row(&self, i: usize, c: &Candidate, cx: &mut Context<Self>) -> Div {
        let path = c.path.clone();
        let safe = c.safe();
        let sign = if safe {
            check_box(("chon-don", i), c.picked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(page) = &mut this.clean {
                        page.sure = false;
                        page.all[i].picked = !page.all[i].picked;
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            div().flex_none().size(px(15.)).into_any_element()
        };
        let state = match &c.check {
            None => note(t!("checking…")),
            Some(Err(why)) => error(why.clone()),
            Some(Ok(check)) if check.is_safe() => {
                let merged = c.weight.as_ref().is_some_and(|w| w.merged);
                note(match (merged, check.unpushed) {
                    (true, _) => t!("the main branch already has these commits").into(),
                    (false, 0) => t!("everything is pushed").into(),
                    (false, n) => t!("{n} commits not pushed, the branch is kept"),
                })
            }
            Some(Ok(check)) => {
                let mut why = Vec::new();
                if !check.terminals.is_empty() {
                    why.push(t!("{} open terminals", check.terminals.len()));
                }
                if !check.changed.is_empty() {
                    why.push(t!("{} uncommitted files", check.changed.len()));
                }
                if !check.local_files.is_empty() {
                    why.push(t!("{} files only here", check.local_files.len()));
                }
                if check.orphaned > 0 {
                    why.push(t!("{} commits on no branch", check.orphaned));
                }
                if check.locked {
                    why.push(t!("locked").into());
                }
                div().text_color(tokens::calling()).child(why.join(", "))
            }
        };
        let side = |text: String| note(text).flex_none().w(px(60.)).text_xs().flex().justify_end();
        div()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .when(i > 0, |d| d.border_t_1().border_color(tokens::soft_line()))
            .child(sign)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_none().max_w_full().truncate().child(c.name.clone()))
                            .child(note(c.project_name.clone()).min_w_0().truncate()),
                    )
                    .child(state.text_xs()),
            )
            .when(!safe && matches!(c.check, Some(Ok(_))), |d| {
                d.child(chip(("xem-don", i), t!("View"), true).text_xs().on_click(cx.listener(
                    move |this, _, window, cx| {
                        let found = this.projects.iter().find_map(|p| {
                            Some((p.id.clone(), p.worktrees.iter().find(|w| w.path == path)?.clone()))
                        });
                        if let Some((project, tree)) = found {
                            this.remove_worktree(&project, &tree, window, cx);
                        }
                    },
                )))
            })
            .child(side(
                c.weight.as_ref().filter(|w| w.touched > 0).map_or(String::new(), |w| ago(w.touched)),
            ))
            .child(side(c.weight.as_ref().map_or("…".into(), |w| bytes(w.bytes))))
    }
}

/// Hàng nút dưới cùng, luôn nằm trong tầm mắt.
pub(super) fn foot() -> Div {
    div()
        .flex_none()
        .px_4()
        .py_2p5()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .border_t_1()
        .border_color(tokens::line())
}
