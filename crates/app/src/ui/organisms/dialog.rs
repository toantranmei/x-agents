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
use x_agents_core::proto::{RemovalCheck, TermId, Working};
use x_agents_core::scope::plain;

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
}

impl Dialog {
    pub fn render(&self, cx: &mut Context<Root>) -> impl IntoElement + use<> {
        let (title, body, action, tint) = match &self.kind {
            Kind::NewWorktree { project_name, branch, base, setup, branches, .. } => {
                let typed = branch.read(cx).text().trim().to_owned();
                let exists = branches.contains(&typed);
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Nhánh", branch.clone()))
                    .when(!typed.is_empty() && !exists, |d| {
                        d.child(suggestions(&typed, branches, branch, cx))
                    })
                    .map(|d| {
                        if exists {
                            d.child(note("Nhánh này đã có, worktree sẽ mở đúng nhánh đó."))
                        } else {
                            d.child(field("Tách ra từ", base.clone()))
                        }
                    })
                    .child(field("Lệnh cài đặt, chạy ngay khi tạo xong (nhớ cho dự án này)", setup.clone()));
                (format!("Worktree mới · {project_name}"), body, "Tạo", tokens::accent())
            }
            Kind::RemoveWorktree { name, check, path, .. } => {
                let body = div().flex().flex_col().gap_2().child(note(plain(path).display().to_string()));
                let (body, action) = match check {
                    None => (body.child("Đang kiểm tra xem có gì chưa lưu…"), "Xoá"),
                    Some(check) if check.is_safe() => {
                        (body.child("Không có gì chưa lưu.").child(kept(check)), "Xoá")
                    }
                    Some(check) => (body.child(losses(check)).child(kept(check)), "Vẫn xoá"),
                };
                (format!("Xoá worktree {name}?"), body, action, tokens::danger())
            }
            Kind::ForgetProject { name, path, .. } => (
                format!("Bỏ {name} khỏi danh sách?"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(note(plain(path).display().to_string()))
                    .child("Không xoá file nào. Thêm lại lúc nào cũng được."),
                "Bỏ khỏi danh sách",
                tokens::accent(),
            ),
            Kind::AddRemote { name, path, .. } => (
                format!("Thêm dự án trên {name}"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field("Thư mục trên máy đó", path.clone()))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx))),
                "Thêm",
                tokens::accent(),
            ),
            Kind::CloneProject { machine, url, into, said, .. } => {
                let name = begin::name_of(url.read(cx).text());
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Địa chỉ kho", url.clone()))
                    .child(folder_field(*machine, into, cx))
                    .children(self.browse.as_ref().map(|b| folder_list(b, cx)))
                    .child(match (self.busy, said) {
                        (true, Some(said)) => note(said.clone()),
                        (true, None) => note("Đang nối tới kho…"),
                        (false, _) => landing(name.as_deref(), into, cx),
                    });
                ("Tải dự án về từ Git".into(), body, "Tải về", tokens::accent())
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
                    .child(field("Tên dự án", title.clone()))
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
                            .child("Dùng git, để tách worktree và xem thay đổi")
                            .on_click(toggle),
                    )
                    .child(landing(Some(&name).filter(|n| !n.is_empty()).map(|n| n.as_str()), into, cx));
                ("Tạo dự án mới".into(), body, "Tạo", tokens::accent())
            }
            Kind::Restart { terms, .. } => (
                "Khởi động lại phần chạy nền?".into(),
                div().child(format!(
                    "{terms} terminal đang chạy sẽ dừng rồi mở lại: agent tiếp đúng cuộc trò chuyện, còn lệnh đang chạy \
                     dở thì không."
                )),
                "Khởi động lại",
                tokens::danger(),
            ),
            Kind::Discard { paths, .. } => (
                match &paths[..] {
                    [_] => "Bỏ thay đổi của file này?".into(),
                    many => format!("Bỏ thay đổi của {} file?", many.len()),
                },
                file_list(paths).child(
                    "File về như ở commit gần nhất, file mới thì bị xoá. Bản đang có được cất 30 ngày, \
                     bấm Lấy lại nếu đổi ý.",
                ),
                "Bỏ thay đổi",
                tokens::danger(),
            ),
            Kind::Switch { branch, agents, .. } => (
                format!("Đổi sang {branch}?"),
                div().child(format!(
                    "{agents} agent đang làm dở ở đây. File sẽ đổi ngay trong lúc nó làm, nên nó có thể sửa nhầm \
                     nhánh. An toàn hơn là mở nhánh này ở một worktree riêng.",
                )),
                "Vẫn đổi",
                tokens::danger(),
            ),
            Kind::Abort { working, .. } => (
                match working {
                    Working::Merge => "Bỏ dở lần trộn này?".into(),
                    Working::Rebase => "Bỏ dở lần rebase này?".into(),
                },
                div().child(
                    "Nhánh quay về như trước khi kéo. Những chỗ xung đột bạn đã sửa sẽ mất, còn commit của bạn thì giữ nguyên.",
                ),
                "Bỏ dở",
                tokens::danger(),
            ),
            Kind::CloseTerminal { program, .. } => (
                "Đóng khi còn đang chạy?".into(),
                div().child(format!("{program} đang chạy và sẽ bị dừng.")),
                "Đóng",
                tokens::danger(),
            ),
        };
        let waiting = self.busy || matches!(self.kind, Kind::RemoveWorktree { check: None, .. });
        let action = if self.busy { "Đang làm…" } else { action };
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(110.))
            .bg(tokens::veil())
            .occlude()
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
                            .child(
                                button("huy", "Huỷ", None).on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_dialog(&Cancel, w, cx)),
                                ),
                            )
                            .child(
                                button("lam", action, Some(tint))
                                    .when(waiting, |b| b.opacity(0.5))
                                    .on_click(cx.listener(|this, _, w, cx| this.run_dialog(w, cx))),
                            ),
                    ),
            )
    }
}

/// Ô chọn thư mục cha. Hộp chọn của hệ điều hành chỉ thấy máy này, nên máy khác thì xem ngay trong hộp thoại.
fn folder_field(machine: u16, into: &Entity<TextInput>, cx: &mut Context<Root>) -> Div {
    let input = into.clone();
    let pick =
        button("chon-thu-muc", "Chọn…", None).flex_none().on_click(cx.listener(move |this, _, w, cx| {
            if machine == 0 {
                this.pick_folder(input.clone(), w, cx);
            } else {
                this.toggle_browse(machine, input.clone(), w, cx);
            }
        }));
    let row = div().flex().items_center().gap_2();
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(note("Đặt trong"))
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
        menu_row("len-tren", sign(icon::UP), "Lên một cấp", None, false)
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
                folder.git.then(|| "có git".into()),
                false,
            )
            .hover(|s| s.bg(tokens::hover()))
            .on_click(cx.listener(go(folder.path.clone())))
        })
        .collect();
    let empty = rows.is_empty().then(|| note("Không có thư mục con nào.").text_xs().px_2().py_1());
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
        Some(name) => note(format!("Sẽ nằm ở {into}/{name}")).text_xs(),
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
        .when(more > 0, |d| d.child(note(format!("và {more} nữa"))))
}

fn losses(check: &RemovalCheck) -> Div {
    let mut list = div().flex().flex_col().gap_2();
    let loses = !check.changed.is_empty() || !check.local_files.is_empty() || check.orphaned > 0;
    if loses {
        list = list.child("Xoá là mất:");
    }
    let files = |title: String, files: &[String]| div().child(title).child(file_list(files).pl_3());
    if !check.changed.is_empty() {
        list = list.child(files(format!("{} file chưa commit", check.changed.len()), &check.changed));
    }
    if !check.local_files.is_empty() {
        list = list.child(files("File chỉ có ở đây, git không giữ".into(), &check.local_files));
    }
    if check.orphaned > 0 {
        list = list.child(format!("{} commit không thuộc nhánh nào", check.orphaned));
    }
    if !check.terminals.is_empty() {
        list = list.child(format!("{} terminal đang mở sẽ bị dừng", check.terminals.len()));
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
        let title = format!("{} chương trình còn đứng trong đó, sẽ bị dừng", names.len());
        list = list.child(files(title, &names));
    }
    if let Some(why) = &check.broken {
        list = list.child(
            div()
                .child("Git không còn đọc được worktree này, nên không biết trong đó còn gì chưa commit. Xoá là mất cả thư mục.")
                .child(note(why.clone())),
        );
    }
    if check.locked {
        list = list.child("Worktree này đang bị khoá (git worktree lock)");
    }
    list
}

fn kept(check: &RemovalCheck) -> Div {
    if check.unpushed > 0 {
        note(format!("Nhánh vẫn được giữ, kể cả {} commit chưa đẩy lên.", check.unpushed))
    } else {
        note("Nhánh vẫn được giữ.")
    }
}
