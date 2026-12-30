//! Các hộp thoại: worktree mới, xoá worktree, bỏ dự án, đóng terminal đang bận.

use crate::root::far::Browse;
use crate::root::{Cancel, Root};
use crate::ui::atoms::*;
use crate::ui::molecules::{field, menu_row};
use crate::ui::organisms::changes_pane::ChangesPane;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::path::PathBuf;
use x_agents_core::begin;
use x_agents_core::proto::{RemovalCheck, Request, TermId, Working};
use x_agents_core::scope::plain;
use x_agents_lang::t;

pub enum Kind {
    NewWorktree {
        project: String,
        project_name: String,
        branch: Entity<TextInput>,
        base: Entity<TextInput>,
        setup: Entity<TextInput>,
        branches: Vec<String>,
        _changes: [Subscription; 2],
    },
    RemoveWorktree {
        project: String,
        path: PathBuf,
        name: String,
        /// `None` khi còn đang kiểm tra.
        check: Option<RemovalCheck>,
    },
    /// Thêm dự án nằm ở máy khác.
    AddRemote {
        machine: u16,
        name: String,
        path: Entity<TextInput>,
    },
    /// Thư mục ngoài dự án mà agent cũng được xem.
    LinkFolders {
        machine: u16,
        project: String,
        name: String,
        folders: Vec<PathBuf>,
        path: Entity<TextInput>,
    },
    CloneProject {
        machine: u16,
        url: Entity<TextInput>,
        into: Entity<TextInput>,
        /// Tải tới đâu rồi.
        said: Option<String>,
        _changes: [Subscription; 2],
    },
    CreateProject {
        machine: u16,
        title: Entity<TextInput>,
        into: Entity<TextInput>,
        git: bool,
        _changes: [Subscription; 2],
    },
    ForgetProject {
        project: String,
        name: String,
        path: PathBuf,
    },
    /// Thay daemon cũ bằng bản mới, khi còn terminal đang chạy.
    Restart {
        machine: u16,
        terms: usize,
    },
    CloseTerminal {
        term: TermId,
        program: String,
    },
    /// Đóng mọi tab của một thư mục ngoài dự án; `busy` là số cái đang làm dở.
    ClosePlace {
        name: String,
        terms: Vec<TermId>,
        busy: usize,
    },
    /// Đưa các file về commit gần nhất.
    Discard {
        pane: WeakEntity<ChangesPane>,
        paths: Vec<String>,
    },
    /// Đổi nhánh trong lúc agent đang làm.
    Switch {
        place: PathBuf,
        branch: String,
        agents: usize,
    },
    /// Bỏ dở lần trộn hay rebase.
    Abort {
        pane: WeakEntity<ChangesPane>,
        working: Working,
    },
}

pub struct Dialog {
    pub kind: Kind,
    pub focus: FocusHandle,
    pub busy: bool,
    pub error: Option<String>,
    /// Đang chọn thư mục trên máy khác.
    pub browse: Option<Browse>,
    /// Chuyện của riêng một ô thì hộp nằm giữa ô đó; không thì giữa cửa sổ.
    pub over: Option<Bounds<Pixels>>,
}

/// Vùng để đặt hộp vào giữa: ô hẹp hơn hộp thì nới ra, nhưng không tràn khỏi cửa sổ.
fn region(over: Bounds<Pixels>, need: Size<Pixels>, room: Size<Pixels>) -> Bounds<Pixels> {
    let along = |from: Pixels, long: Pixels, need: Pixels, room: Pixels| {
        let grown = long.max(need).min(room);
        let start = (from + long / 2. - grown / 2.).min(room - grown).max(Pixels::ZERO);
        (start, grown)
    };
    let (x, w) = along(over.origin.x, over.size.width, need.width, room.width);
    let (y, h) = along(over.origin.y, over.size.height, need.height, room.height);
    Bounds::new(point(x, y), size(w, h))
}

impl Dialog {
    pub fn render(&self, window: &Window, cx: &mut Context<Root>) -> impl IntoElement + use<> {
        let (title, body, action, tint) = match &self.kind {
            Kind::NewWorktree { project_name, branch, base, setup, branches, .. } => {
                let typed = branch.read(cx).text().trim().to_owned();
                let exists = branches.contains(&typed);
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field(t!("Branch"), branch.clone()))
                    .when(!typed.is_empty() && !exists, |d| {
                        d.child(suggestions(&typed, branches, branch, cx))
                    })
                    .map(|d| {
                        if exists {
                            d.child(note(t!("This branch exists; the worktree will open it.")))
                        } else {
                            d.child(field(t!("Based on"), base.clone()))
                        }
                    })
                    .child(field(
                        t!("Setup command, runs right after creation (remembered for this project)"),
                        setup.clone(),
                    ));
                (t!("New worktree · {project_name}"), body, t!("Create"), tokens::accent())
            }
            Kind::RemoveWorktree { name, check, path, .. } => {
                let body = div().flex().flex_col().gap_2().child(note(plain(path).display().to_string()));
                let (body, action) = match check {
                    None => (body.child(t!("Checking for unsaved work…")), t!("Delete")),
                    Some(check) if check.is_safe() => {
                        (body.child(t!("Nothing unsaved.")).child(kept(check)), t!("Delete"))
                    }
                    Some(check) => (body.child(losses(check)).child(kept(check)), t!("Delete anyway")),
                };
                (t!("Delete worktree {name}?"), body, action, tokens::danger())
            }
            Kind::ForgetProject { name, path, .. } => (
                t!("Remove {name} from the list?"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(note(plain(path).display().to_string()))
                    .child(t!("No files are deleted. You can add it again at any time.")),
                t!("Remove from the list"),
                tokens::accent(),
            ),
            Kind::AddRemote { name, path, .. } => (
                t!("Add a project on {name}"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field(t!("Folder on that machine"), path.clone()))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx))),
                t!("Add"),
                tokens::accent(),
            ),
            Kind::LinkFolders { machine, project, name, folders, path } => {
                let row = |folder: &PathBuf| {
                    let (project, gone) = (project.clone(), folder.clone());
                    let drop =
                        move |this: &mut Root, _: &ClickEvent, _: &mut Window, cx: &mut Context<Root>| {
                            let (project, path) = (project.clone(), gone.clone());
                            if let Some(Dialog { kind: Kind::LinkFolders { folders, .. }, .. }) =
                                &mut this.dialog
                            {
                                folders.retain(|f| *f != path);
                            }
                            this.send(Request::ProjectUnlink { project, path });
                            cx.notify();
                        };
                    let whole = plain(folder).display().to_string();
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(glyph(icon::LINK, tokens::dim()))
                        .child(div().flex_1().min_w_0().truncate().child(whole.clone()))
                        .child(
                            icon_button(format!("bo-{whole}"), icon::CLOSE, t!("Unlink from this project"))
                                .on_click(cx.listener(drop)),
                        )
                };
                let rows: Vec<_> = folders.iter().map(row).collect();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(note(t!(
                        "Agents opened in this project can read and edit these folders too. They \
                         also show up in the file tree and in search. Nothing is copied or moved."
                    )))
                    .when(!rows.is_empty(), |d| d.child(div().flex().flex_col().gap_1().children(rows)))
                    .child(folder_field(*machine, path, cx))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx)));
                (t!("Folders outside {name}"), body, t!("Link folder"), tokens::accent())
            }
            Kind::CloneProject { machine, url, into, said, .. } => {
                let name = begin::name_of(url.read(cx).text());
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field(t!("Repository address"), url.clone()))
                    .child(folder_field(*machine, into, cx))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx)))
                    .child(match (self.busy, said) {
                        (true, Some(said)) => note(said.clone()),
                        (true, None) => note(t!("Contacting the repository…")),
                        (false, _) => landing(name.as_deref(), into, cx),
                    });
                (t!("Clone a project from Git").into(), body, t!("Download"), tokens::accent())
            }
            Kind::CreateProject { machine, title, into, git, .. } => {
                let on = *git;
                let name = title.read(cx).text().trim().to_owned();
                let toggle = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(Dialog { kind: Kind::CreateProject { git, .. }, .. }) = &mut this.dialog {
                        *git = !on;
                        cx.notify();
                    }
                });
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field(t!("Project name"), title.clone()))
                    .child(folder_field(*machine, into, cx))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx)))
                    .child(
                        div()
                            .id("dung-git")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .child(check_box("co-git", on))
                            .child(t!("Use git, for worktrees and diffs"))
                            .on_click(toggle),
                    )
                    .child(landing(Some(&name).filter(|n| !n.is_empty()).map(|n| n.as_str()), into, cx));
                (t!("Create a new project").into(), body, t!("Create"), tokens::accent())
            }
            Kind::Restart { terms, .. } => (
                t!("Restart the background process?").into(),
                div().child(t!("{terms} running terminals will stop and reopen: agents resume the \
                     same conversation, but commands in progress do not.")),
                t!("Restart"),
                tokens::danger(),
            ),
            Kind::Discard { paths, .. } => (
                match &paths[..] {
                    [_] => t!("Discard the changes in this file?").into(),
                    many => t!("Discard the changes in {} files?", many.len()),
                },
                file_list(paths)
                    .child(t!("Files go back to the last commit and new files are deleted. The \
                     current version is kept for 30 days; choose Restore if you change your mind.")),
                t!("Discard changes"),
                tokens::danger(),
            ),
            Kind::Switch { branch, agents, .. } => (
                t!("Switch to {branch}?"),
                div().child(t!("{agents} agents are working here. Files will change under them, \
                     so they may edit the wrong branch. It is safer to open this branch in its \
                     own worktree.",)),
                t!("Switch anyway"),
                tokens::danger(),
            ),
            Kind::Abort { working, .. } => (
                match working {
                    Working::Merge => t!("Abort this merge?").into(),
                    Working::Rebase => t!("Abort this rebase?").into(),
                },
                div().child(t!("The branch goes back to how it was before the pull. Conflicts you \
                     already fixed are lost; your commits are kept.")),
                t!("Abort"),
                tokens::danger(),
            ),
            Kind::CloseTerminal { program, .. } => (
                t!("Close while something is running?").into(),
                div().child(t!("{program} is running and will be stopped.")),
                t!("Close"),
                tokens::danger(),
            ),
            Kind::ClosePlace { name, terms, busy } => (
                t!("Close everything in {name}?"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(t!(
                        "{} tabs will close, and anything running in them will stop. The folder and its files stay, and old agent sessions can be reopened later.",
                        terms.len()
                    ))
                    .when(*busy > 0, |d| {
                        d.child(
                            div()
                                .text_color(tokens::danger())
                                .child(t!("{busy} of them are still working and will be stopped.")),
                        )
                    }),
                t!("Close all"),
                tokens::danger(),
            ),
        };
        let waiting = self.busy || matches!(self.kind, Kind::RemoveWorktree { check: None, .. });
        let action = if self.busy { t!("In progress…") } else { action };
        let room = window.viewport_size();
        let whole = Bounds::new(Point::default(), room);
        let at = self.over.map_or(whole, |over| region(over, size(px(492.), px(240.)), room));
        div().absolute().inset_0().bg(tokens::veil()).occlude().child(
            div()
                .absolute()
                .left(at.origin.x)
                .top(at.origin.y)
                .w(at.size.width)
                .h(at.size.height)
                .flex()
                .justify_center()
                .items_center()
                .p_4()
                .child(
                    div()
                        .key_context("Dialog")
                        .track_focus(&self.focus)
                        .on_action(cx.listener(Root::cancel_dialog))
                        .on_action(cx.listener(Root::confirm_dialog))
                        .on_action(cx.listener(Root::next_field))
                        .w(px(460.))
                        .max_w_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .map(floating)
                        .child(strong(title).text_base())
                        .child(body)
                        .children(self.error.clone().map(error))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(button("huy", t!("Cancel"), None).on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_dialog(&Cancel, w, cx)),
                                ))
                                .child(
                                    button("lam", action, Some(tint))
                                        .when(waiting, |b| b.opacity(0.5))
                                        .on_click(cx.listener(|this, _, w, cx| this.run_dialog(w, cx))),
                                ),
                        ),
                ),
        )
    }
}

/// Ô chọn thư mục cha. Hộp chọn của hệ điều hành chỉ thấy máy này, nên máy khác thì xem ngay trong hộp thoại.
fn folder_field(machine: u16, into: &Entity<TextInput>, cx: &mut Context<Root>) -> Div {
    let input = into.clone();
    let pick = button("chon-thu-muc", t!("Choose…"), None).flex_none().on_click(cx.listener(
        move |this, _, w, cx| {
            if machine == 0 {
                this.pick_folder(input.clone(), w, cx);
            } else {
                this.toggle_browse(machine, input.clone(), w, cx);
            }
        },
    ));
    let row = div().flex().items_center().gap_2();
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(note(t!("Location")))
        .child(row.child(div().flex_1().min_w_0().child(into.clone())).child(pick))
}

/// Thư mục trên máy khác. Bấm là đi vào, và ô đường dẫn theo tới đó.
fn folder_list(browse: &Browse, cx: &mut Context<Root>) -> Div {
    let go = |path: PathBuf| {
        let (machine, input) = (browse.machine, browse.input.clone());
        Box::new(move |this: &mut Root, _: &ClickEvent, w: &mut Window, cx: &mut Context<Root>| {
            this.browse(machine, input.clone(), Some(path.clone()), w, cx);
        })
    };
    let sign = |name| glyph(name, tokens::dim());
    let up = browse.up.clone().map(|up| {
        menu_row("len-tren", sign(icon::UP), t!("Up one level"), None, false)
            .hover(|s| s.bg(tokens::hover()))
            .on_click(cx.listener(go(up)))
    });
    let rows: Vec<_> = browse
        .all
        .iter()
        .enumerate()
        .map(|(i, folder)| {
            menu_row(
                ("thu-muc", i),
                sign(if folder.git { icon::BRANCH } else { icon::FOLDER }),
                folder.name.clone(),
                folder.git.then(|| t!("uses git").into()),
                false,
            )
            .hover(|s| s.bg(tokens::hover()))
            .on_click(cx.listener(go(folder.path.clone())))
        })
        .collect();
    let empty = rows.is_empty().then(|| note(t!("No subfolders.")).text_xs().px_2().py_1());
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(note(plain(&browse.here).display().to_string()).text_xs().truncate())
        .child(
            div()
                .id("cac-thu-muc")
                .max_h(px(220.))
                .overflow_y_scroll()
                .rounded(tokens::radius())
                .border_1()
                .border_color(tokens::line())
                .p_1()
                .flex()
                .flex_col()
                .children(up)
                .children(rows)
                .children(empty),
        )
        .children(browse.said.clone().map(error))
}

/// Cho biết trước thư mục sẽ nằm ở đâu.
fn landing(name: Option<&str>, into: &Entity<TextInput>, cx: &App) -> Div {
    let into = into.read(cx).text().trim().trim_end_matches('/').to_owned();
    match name.filter(|_| !into.is_empty()) {
        Some(name) => note(t!("Will be at {into}/{name}")).text_xs(),
        None => note(" ").text_xs(),
    }
}

fn suggestions(
    typed: &str,
    branches: &[String],
    input: &Entity<TextInput>,
    cx: &mut Context<Root>,
) -> impl IntoElement + use<> {
    let typed = typed.to_lowercase();
    let found: Vec<_> = branches
        .iter()
        .filter(|b| b.to_lowercase().contains(&typed))
        .take(5)
        .map(|name| {
            let (name, input) = (name.clone(), input.clone());
            div()
                .id(SharedString::from(format!("nhanh-{name}")))
                .px_2()
                .py_1()
                .rounded(tokens::radius_small())
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .child(name.clone())
                .on_click(cx.listener(move |_, _, _, cx| input.update(cx, |i, cx| i.set(&name, cx))))
        })
        .collect();
    div().flex().flex_col().children(found)
}

fn file_list(files: &[String]) -> Div {
    let more = files.len().saturating_sub(6);
    div()
        .flex()
        .flex_col()
        .children(files.iter().take(6).map(|f| note(f.clone()).truncate()))
        .when(more > 0, |d| d.child(note(t!("and {more} more"))))
}

fn losses(check: &RemovalCheck) -> Div {
    let mut list = div().flex().flex_col().gap_2();
    let loses = !check.changed.is_empty() || !check.local_files.is_empty() || check.orphaned > 0;
    if loses {
        list = list.child(t!("Deleting this loses:"));
    }
    let files = |title: String, files: &[String]| div().child(title).child(file_list(files).pl_3());
    if !check.changed.is_empty() {
        list = list.child(files(t!("{} uncommitted files", check.changed.len()), &check.changed));
    }
    if !check.local_files.is_empty() {
        list = list.child(files(t!("Files that exist only here, not in git").into(), &check.local_files));
    }
    if check.orphaned > 0 {
        list = list.child(t!("{} commits on no branch", check.orphaned));
    }
    if !check.terminals.is_empty() {
        list = list.child(t!("{} open terminals will be stopped", check.terminals.len()));
    }
    if !check.programs.is_empty() {
        let names: Vec<String> = check
            .programs
            .iter()
            .map(|p| {
                let ports: String = p.ports.iter().map(|port| format!(" :{port}")).collect();
                format!("{}{ports}", p.name)
            })
            .collect();
        let title = t!("{} programs still using it will be stopped", names.len());
        list = list.child(files(title, &names));
    }
    if let Some(why) = &check.broken {
        list = list.child(
            div()
                .child(t!("Git can no longer read this worktree, so uncommitted work cannot be \
                 checked. Deleting removes the whole folder."))
                .child(note(why.clone())),
        );
    }
    if check.locked {
        list = list.child(t!("This worktree is locked (git worktree lock)"));
    }
    list
}

fn kept(check: &RemovalCheck) -> Div {
    if check.unpushed > 0 {
        note(t!("The branch is kept, including {} commits not pushed yet.", check.unpushed))
    } else {
        note(t!("The branch is kept."))
    }
}

#[cfg(test)]
mod tests {
    use super::region;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn a_box_sits_in_the_middle_of_its_pane_and_inside_the_window() {
        let (need, room) = (size(px(400.), px(200.)), size(px(1000.), px(800.)));
        let at = |x: f32, y: f32, w: f32, h: f32| {
            region(Bounds::new(point(px(x), px(y)), size(px(w), px(h))), need, room)
        };
        assert_eq!(at(300., 40., 700., 700.).center(), point(px(650.), px(390.)));
        // Ô hẹp sát mép phải: hộp lùi vào, không tràn ra ngoài.
        let narrow = at(900., 40., 100., 700.);
        assert_eq!((narrow.right(), narrow.size.width), (px(1000.), px(400.)));
    }
}
