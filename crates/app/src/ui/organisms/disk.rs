//! Trang Ổ đĩa: tổng quan, dọn rác, dự án, worktree, file lớn.

use super::clean::foot;
use crate::launcher::native;
use crate::root::clean::{CleanPage, bytes};
use crate::root::disk::{By, Disk, Item, Tab, is_windows};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::organisms::window_frame::{own_frame, window_buttons};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::path::{Path, PathBuf};
use x_agents_core::disk::known::Kind;
use x_agents_core::disk::owner::{Fate, Sort, sort};
use x_agents_core::disk::{How, Look, Part, Place, Tidy, Where};
use x_agents_core::scope::plain;
use x_agents_core::status::now;
use x_agents_lang::t;

const DAY: u64 = 86400;

impl Root {
    pub(crate) fn render_clean(&self, page: &CleanPage, window: &Window, cx: &mut Context<Self>) -> Div {
        let disk = &page.disk;
        let tab = |id: &'static str, name: &'static str, tab: Tab, cx: &mut Context<Self>| {
            chip(id, name, disk.tab == tab)
                .px_2p5()
                .on_click(cx.listener(move |this, _, _, cx| this.show_disk_tab(tab, cx)))
        };
        let tabs = segmented()
            .child(tab("od-tong", t!("Overview"), Tab::Overview, cx))
            .child(tab("od-nhe", t!("Clean up junk"), Tab::Junk, cx))
            .child(tab("od-app", t!("Apps"), Tab::Apps, cx))
            .child(tab("od-du-an", t!("Projects"), Tab::Projects, cx))
            .child(tab("od-cay", t!("Worktrees"), Tab::Trees, cx))
            .child(tab("od-lon", t!("Large files"), Tab::Big, cx));
        let hosts: Vec<_> = self.hosts.iter().filter(|h| h.client().is_some()).collect();
        // Worktree liệt kê mọi máy cùng lúc, các mục khác xem từng máy.
        let machines = (hosts.len() > 1 && disk.tab != Tab::Trees).then(|| {
            segmented().children(hosts.iter().map(|h| {
                let id = h.id;
                chip(("od-may", usize::from(id)), h.name.clone(), disk.machine == id)
                    .px_2p5()
                    .on_click(cx.listener(move |this, _, _, cx| this.show_disk_of(id, cx)))
            }))
        });
        let (body, end) = match disk.tab {
            Tab::Trees => (self.trees_body(page, cx), Some(self.trees_foot(page, cx))),
            tab => self.disk_body(disk, tab, cx),
        };
        let place = format!("trang-don-{:?}-{:?}", disk.tab, disk.look.as_ref().map(|l| &l.here));
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Settings")
            .track_focus(&page.focus)
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.close_clean(window, cx)))
            .child(
                self.top_bar(window, cx)
                    .child(strong(t!("Disk")).pl_2())
                    .child(self.grip("nam-don", cx))
                    .child(
                        chip("dong-don", t!("Done"), true)
                            .px_2p5()
                            .on_click(cx.listener(|this, _, window, cx| this.close_clean(window, cx))),
                    )
                    .when(own_frame(window), |d| d.child(window_buttons())),
            )
            .child(
                div()
                    .id(SharedString::from(place))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .justify_center()
                    .items_start()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(760.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(div().flex().flex_wrap().gap_3().child(tabs).children(machines))
                            .child(body),
                    ),
            )
            .children(end)
    }

    fn disk_body(&self, disk: &Disk, tab: Tab, cx: &mut Context<Self>) -> (Div, Option<Div>) {
        let page = div().flex().flex_col().gap_4();
        if let Some(why) = &disk.error {
            return (page.child(error(why.clone())), None);
        }
        let result = disk
            .result
            .clone()
            .map(|said| div().children(said.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>()));
        // Hai mục này tự tính lấy, không cần quét cả ổ trước.
        if tab == Tab::Apps {
            let page = page.children(result).child(self.app_list(disk, cx));
            return (page, disk.apps.is_some().then(|| self.app_foot(disk, cx)));
        }
        if tab == Tab::Projects {
            let page = page.children(result).child(self.project_list(disk, cx));
            return (page, disk.projects.is_some().then(|| self.file_foot(disk, cx)));
        }
        let Some(look) = &disk.look else { return (page.child(note(t!("Loading…"))), None) };
        let tidy = disk.tidy.as_ref().filter(|_| tab == Tab::Junk);
        let page =
            page.child(self.volume_card(disk, look, cx)).children(tidy.map(|tidy| self.tidy_row(tidy, cx)));
        if !disk.is_scanned() {
            return (page, None);
        }
        let page = page.children(result);
        match tab {
            Tab::Junk => (page.child(self.junk_list(disk, cx)), Some(self.junk_foot(disk, cx))),
            Tab::Big => (page.child(self.big_list(disk, cx)), Some(self.file_foot(disk, cx))),
            _ => (
                page.children(ready_card(disk, cx)).child(self.folder_list(disk, look, cx)),
                Some(self.file_foot(disk, cx)),
            ),
        }
    }

    /// Ổ còn bao nhiêu, và nút quét.
    fn volume_card(&self, disk: &Disk, look: &Look, cx: &mut Context<Self>) -> Div {
        let v = look.volume;
        let used = v.total.saturating_sub(v.free);
        let tint = if v.is_low() { tokens::danger() } else { tokens::accent() };
        let far = disk.machine != 0;
        let state = if look.busy {
            t!("Scanning… {} files, {}", grouped(look.files), bytes(look.bytes))
        } else if let Some(root) = &look.root {
            let place = plain(root).display().to_string();
            // Gốc của ổ: "/" hoặc "C:/".
            let place =
                if place.trim_end_matches('/').len() <= 2 { t!("the whole machine").into() } else { place };
            let said = t!("Scanned {place}: {} files, {}", grouped(look.files), bytes(look.bytes));
            match look.at {
                _ if look.checking => format!("{said} · {}", t!("checking what changed since…")),
                Some(at) => format!("{said} · {}", past(at)),
                None => said,
            }
        } else {
            t!("Not scanned yet. Scanning only reads file sizes and changes nothing.").into()
        };
        let label = if look.root.is_some() { t!("Scan again") } else { t!("Scan the whole machine") };
        let again = look.root.clone();
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                button_if(!look.busy, "od-quet", label, look.root.is_none().then(tokens::accent))
                    .on_click(cx.listener(move |this, _, w, cx| this.scan_disk(again.clone(), w, cx))),
            )
            .when(!far, |d| {
                d.child(
                    button_if(!look.busy, "od-khac", t!("Scan somewhere else…"), None)
                        .on_click(cx.listener(|this, _, w, cx| this.scan_elsewhere(w, cx))),
                )
            });
        let refused = (look.refused > 0 && !look.busy).then(|| {
            let open = (cfg!(target_os = "macos") && !far).then(full_access);
            let text =
                t!("{} system folders could not be read and are not counted.", grouped(look.refused as u64));
            div().flex().flex_wrap().items_center().gap_2().child(note(text).text_xs()).children(open)
        });
        #[cfg(target_os = "macos")]
        let barred = !far && crate::permits::reads_everything() != crate::permits::State::On;
        #[cfg(not(target_os = "macos"))]
        let barred = false;
        let asks = (barred && look.root.is_none()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    note(t!("Turn on X Agents in Full Disk Access first, so macOS does not ask \
                     for each folder and nothing is missed."))
                    .text_xs(),
                )
                .child(full_access())
        });
        card()
            .p_4()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .child(strong(t!("{} free", bytes(v.free))).text_size(px(18.)))
                            .child(note(t!("{} of {} used", bytes(used), bytes(v.total))).text_xs()),
                    )
                    .child(buttons),
            )
            .child(usage_bar(used as f32 / v.total.max(1) as f32, tint, 10.))
            .child(note(state).text_xs())
            .children(asks)
            .children(refused)
    }

    fn folder_list(&self, disk: &Disk, look: &Look, cx: &mut Context<Self>) -> Div {
        let root = look.root.clone().unwrap_or_default();
        // Đường đi từ gốc tới chỗ đang xem, bấm vào đâu thì về đó.
        let mut line: Vec<PathBuf> =
            look.here.ancestors().take_while(|p| p.starts_with(&root)).map(Path::to_owned).collect();
        line.reverse();
        let last = line.len().saturating_sub(1);
        let mut trail = div().flex().flex_wrap().items_center().gap_1();
        for (i, path) in line.into_iter().enumerate() {
            let name = if i == 0 { plain(&path).display().to_string() } else { folder_name(&path) };
            trail =
                trail
                    .when(i > 0, |d| d.child(glyph(icon::CHEVRON, tokens::dim())))
                    .child(chip(("od-dg", i), name, i == last).on_click(
                        cx.listener(move |this, _, _, cx| this.open_disk_folder(path.clone(), cx)),
                    ));
        }
        let most = look.parts.first().map_or(1, |p| p.bytes.max(1));
        let rows = look.parts.iter().enumerate().map(|(i, p)| self.part_row(disk, i, p, Some(most), cx));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(trail.child(div().flex_1()).child(note(bytes(look.here_bytes)).text_xs()))
            .child(card().children(rows))
    }

    /// Một thư mục hoặc file. `most` là mục nặng nhất, để vẽ thanh so sánh.
    fn part_row(
        &self,
        disk: &Disk,
        i: usize,
        p: &Part,
        most: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (pick, open, show) = (p.path.clone(), p.path.clone(), p.path.clone());
        // Gộp các file lẻ thì không có tên riêng.
        let crumbs = p.locked.as_deref() == Some(t!("many small files"));
        let leaving = disk.is_leaving(&p.path);
        let sign = if p.locked.is_none() {
            check_box(("od-chon", i), leaving || disk.picked.contains(&p.path))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.pick_disk(&pick, cx);
                }))
                .into_any_element()
        } else {
            div().flex_none().size(px(15.)).into_any_element()
        };
        let mut about = Vec::new();
        if most.is_none() {
            about.push(plain(p.path.parent().unwrap_or(&p.path)).display().to_string());
        }
        if p.touched > 0 {
            about.push(changed(p.touched));
        }
        about.extend(p.kind.map(|k| word(k).to_owned()));
        if !crumbs && p.fate.is_none() {
            about.extend(p.locked.clone());
        }
        let name = if crumbs { t!("Small files").into() } else { folder_name(&p.path) };
        let share = most.map(|m| p.bytes as f32 / m as f32);
        let near = disk.machine == 0 && !crumbs;
        let sign = div()
            .flex()
            .items_center()
            .gap_2()
            .child(sign)
            .child(glyph(if p.dir { icon::FOLDER } else { icon::NOTE }, tokens::dim()));
        size_row(
            ("od-muc", i),
            sign,
            name,
            div()
                .text_xs()
                .child(note(about.join(" · ")).truncate())
                .children(p.fate.map(|f| verdict(f, &p.advice))),
            share,
            bytes(p.bytes),
        )
        .group("od-muc")
        .when(leaving, |d| d.opacity(WAITING))
        .when(i > 0, |d| d.border_t_1().border_color(tokens::soft_line()))
        .when(p.dir, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .on_click(cx.listener(move |this, _, _, cx| this.open_disk_folder(open.clone(), cx)))
        })
        .when(!p.dir && p.locked.is_none(), |d| {
            let path = p.path.clone();
            d.cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_disk(&path, cx)))
        })
        .when(near, |d| d.child(reveal(format!("od-hien-{i}"), "od-muc", show)))
    }

    /// Rác theo từng nhóm. Nhóm gập lại, bấm vào thì xem được từng thứ bên trong.
    fn junk_list(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let heaps = disk.heaps();
        let page = div().flex().flex_col().gap_3().child(
            note(t!("What is preselected is safe to clean. Open a group to see what is inside.")).text_xs(),
        );
        if heaps.is_empty() {
            return page.child(t!("This machine is clean, nothing worth removing."));
        }
        let mut list = card();
        for (g, heap) in heaps.iter().enumerate() {
            let all: Vec<PathBuf> = heap.items.iter().flat_map(|i| i.paths.to_vec()).collect();
            let can = heap.items.iter().filter(|i| !i.paths.is_empty());
            let (total, on) = can.fold((0, 0), |(n, on), i| (n + 1, on + usize::from(disk.has(i.paths))));
            let whole = total > 0 && on == total;
            let sign = if total > 0 {
                check_box(("od-nhom", g), whole)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick_paths(all.clone(), !whole, cx);
                    }))
                    .into_any_element()
            } else {
                gap().into_any_element()
            };
            let opened = disk.open.contains(heap.key);
            let some = if on > 0 && !whole { t!("{on} of {total} selected · ") } else { String::new() };
            let key = heap.key;
            let about = note(format!("{some}{}", heap.about)).text_xs().truncate();
            list = list.child(
                size_row(
                    ("od-nhom-hang", g),
                    fold(sign, opened),
                    heap.name,
                    about,
                    None,
                    bytes(heap.bytes()),
                )
                .when(g > 0, |d| d.border_t_1().border_color(tokens::line()))
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_disk(key, cx))),
            );
            if opened {
                let rows = heap.items.iter().take(300).enumerate();
                list = list.children(rows.map(|(i, item)| self.item_row(disk, (g, i), item, cx)));
            }
        }
        page.child(list)
    }

    /// Lịch tự dọn: tắt hay mấy ngày một lần, sẽ đụng tới gì, và lần trước ra sao.
    fn tidy_row(&self, tidy: &Tidy, cx: &mut Context<Self>) -> Div {
        let choices = [(t!("Off"), 0), (t!("Every week"), 7), (t!("Every month"), 30)];
        let pick = segmented().children(choices.into_iter().enumerate().map(|(i, (name, days))| {
            chip(("od-tu-don", i), name, tidy.days == days)
                .on_click(cx.listener(move |this, _, _, cx| this.tidy(Some(days), cx)))
        }));
        let mut said = Vec::new();
        if let Some((at, size, count)) = tidy.last {
            said.push(match count {
                0 => t!("Last time {}: nothing to clean.", past(at)),
                _ => t!("Last time {}: freed {} from {count} items.", past(at), bytes(size)),
            });
        }
        if let Some(next) = tidy.next() {
            let left = next.saturating_sub(now()).div_ceil(DAY);
            said.push(if left == 0 { t!("About to clean.").into() } else { t!("Next time in {left} days.") });
        }
        let about = t!("Caches, logs, and dependencies of projects idle for more than 7 days. It \
         closes no apps and never touches the Trash or anything with a note. Developer tool \
         downloads are only cleaned when the disk is nearly full. Runs while X Agents is open \
         and no agent is working.");
        card().child(
            div()
                .px_3()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(t!("Clean automatically")))
                        .child(pick),
                )
                .child(note(about).text_xs())
                .when(!said.is_empty(), |d| d.child(note(said.join(" ")).text_xs())),
        )
    }

    /// Một thứ xoá được nằm trong nhóm hoặc dự án đang mở.
    fn item_row(
        &self,
        disk: &Disk,
        (g, i): (usize, usize),
        item: &Item,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = disk.has(item.paths);
        let can = !item.paths.is_empty();
        let id = g * 10_000 + i;
        let sign =
            if can { check_box(("od-thu", id), on).into_any_element() } else { gap().into_any_element() };
        let leaving = item.paths.first().is_some_and(|p| disk.is_leaving(p));
        let mut about = Vec::new();
        if !item.about.is_empty() {
            about.push(item.about.clone());
        }
        // Việc giao cho Docker hay Xcode thì không có đường dẫn nào để xem.
        let real =
            !item.path.starts_with("/x-agents:") && !item.path.to_string_lossy().contains("/x-agents:");
        if real {
            about.push(short(item.path));
        }
        if item.touched > 0 {
            about.push(changed(item.touched));
        }
        let (paths, show) = (item.paths.to_vec(), item.path.to_owned());
        let about = div()
            .flex()
            .flex_col()
            .text_xs()
            .when(!about.is_empty(), |d| d.child(note(about.join(" · ")).truncate()))
            .children(item.open.then(|| {
                div()
                    .text_color(tokens::calling())
                    .child(t!("open: the app will close and reopen afterwards"))
            }))
            .children(item.note.map(|n| div().text_color(tokens::calling()).child(n.to_owned())));
        size_row(("od-thu-hang", id), sign, item.name.clone(), about, None, bytes(item.bytes))
            .pl(px(38.))
            .when(leaving, |d| d.opacity(WAITING))
            .group("od-thu")
            .border_t_1()
            .border_color(tokens::soft_line())
            .when(can, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(tokens::hover()))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_paths(paths.clone(), !on, cx)))
            })
            .when(disk.machine == 0 && real, |d| d.child(reveal(format!("od-thu-hien-{id}"), "od-thu", show)))
    }

    fn junk_foot(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let (count, size) = (disk.picked.len(), disk.picked_bytes());
        let action = match (disk.removing, disk.sure) {
            (true, _) => t!("Cleaning…").into(),
            (_, true) => t!("Press again to {}clean {}", closing(disk), bytes(size)),
            _ => t!("Clean").to_owned(),
        };
        foot()
            .child(
                button_if(disk.ready_bytes() > 0, "od-nghi", t!("Select what should go"), None)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_ready(cx))),
            )
            .child(div().flex_1())
            .when(size > 0, |d| d.child(note(t!("Frees up to {}", bytes(size)))))
            .child(
                button_if(count > 0 && !disk.removing, "od-don", action, Some(tokens::danger()))
                    .on_click(cx.listener(|this, _, w, cx| this.remove_disk(How::Clean, w, cx))),
            )
    }

    /// Từng dự án: tổng cộng, rồi mở ra là từng chỗ nó để dữ liệu.
    fn project_list(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let page = div().flex().flex_col().gap_3();
        let Some(projects) = &disk.projects else {
            return page.child(note(t!("Adding up each project…")));
        };
        let sum = |all: &mut dyn Iterator<Item = &Place>| all.map(|p| p.bytes).sum::<u64>();
        let total = sum(&mut projects.iter().flat_map(|p| &p.places));
        let talks = |p: &&Place| p.kind == Where::Agent;
        let talk = sum(&mut projects.iter().flat_map(|p| &p.places).filter(talks));
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .child(strong(t!("Total {}", bytes(total))).text_size(px(18.)))
                    .child(note(t!("{} of it was written by AI agents", bytes(talk))).text_xs()),
            )
            .child(
                button_if(
                    !disk.measuring.contains(&Tab::Projects),
                    "od-tinh",
                    if disk.measuring.contains(&Tab::Projects) {
                        t!("Calculating…")
                    } else {
                        t!("Recalculate")
                    },
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| this.measure_tab(Tab::Projects, true, cx))),
            )
            .child(
                button_if(
                    projects.iter().flat_map(|p| &p.places).any(|p| p.old),
                    "od-cu",
                    t!("Select AI sessions older than 30 days"),
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| this.pick_old_talks(cx))),
            );
        let most = projects.first().map_or(1, |p| p.bytes.max(1));
        let mut list = card();
        for (g, one) in projects.iter().enumerate() {
            let key = one.project.clone().unwrap_or_else(|| {
                one.path.as_ref().map_or_else(|| one.name.clone(), |p| p.display().to_string())
            });
            let opened = disk.open.contains(&key);
            let mut about: Vec<String> = Vec::new();
            for (kinds, word) in [
                (&[Where::Agent][..], "AI"),
                (&[Where::Library, Where::Build], t!("dependencies and builds")),
                (&[Where::Tree], "worktree"),
                (&[Where::Git], "git"),
                (&[Where::Code], t!("code and files")),
            ] {
                let size = sum(&mut one.places.iter().filter(|p| kinds.contains(&p.kind)));
                if size >= 1_000_000 {
                    about.push(format!("{word} {}", bytes(size)));
                }
            }
            let about =
                if about.is_empty() { t!("nothing worth mentioning").into() } else { about.join(" · ") };
            let name = match (&one.project, &one.path) {
                (None, Some(_)) => t!("{} (not added to X Agents)", one.name),
                _ => one.name.clone(),
            };
            let share = Some(one.bytes as f32 / most as f32);
            list = list.child(
                size_row(
                    ("od-da", g),
                    fold(gap(), opened),
                    name,
                    note(about).text_xs().truncate(),
                    share,
                    bytes(one.bytes),
                )
                .when(g > 0, |d| d.border_t_1().border_color(tokens::line()))
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_disk(&key, cx))),
            );
            if opened {
                for (i, p) in one.places.iter().take(200).enumerate() {
                    let item = Item {
                        name: p.name.clone(),
                        about: if p.count > 0 {
                            t!("{} sessions", grouped(p.count.into()))
                        } else {
                            String::new()
                        },
                        path: &p.path,
                        paths: &p.paths,
                        bytes: p.bytes,
                        touched: p.touched,
                        note: p.note.as_deref(),
                        open: false,
                        ready: false,
                    };
                    let row = self.item_row(disk, (g, i), &item, cx).when(p.kind == Where::Tree, |d| {
                        d.child(chip(("od-toi-cay", g * 10_000 + i), t!("View"), true).text_xs().on_click(
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.show_disk_tab(Tab::Trees, cx);
                            }),
                        ))
                    });
                    list = list.child(row);
                }
            }
        }
        page.child(head).child(list).child(
            note(t!("A deleted AI session cannot be resumed. Open sessions and what Claude \
                 remembers about the project are always kept. To delete source code, use your \
                 file manager."))
            .text_xs(),
        )
    }

    /// Các app đang cài; mở ra là từng chỗ nó để file.
    fn app_list(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let page = div().flex().flex_col().gap_3();
        let Some(apps) = &disk.apps else { return page.child(note(t!("Looking at each app…"))) };
        if apps.is_empty() {
            return page
                .child(t!("No apps can be uninstalled from here. On Linux, use your package manager."));
        }
        let gone = apps.iter().any(|a| a.path.is_none());
        let filters = [
            (t!("All"), 0, true),
            (t!("Not opened for 3 months"), 90 * DAY, apps.iter().any(|a| a.used > 0)),
            (t!("Not opened for a year"), 365 * DAY, apps.iter().any(|a| a.used > 0)),
            (t!("Leftovers of removed apps"), u64::MAX, gone),
        ];
        let filter = segmented().children(filters.into_iter().enumerate().filter(|(_, f)| f.2).map(
            |(i, (name, value, _))| {
                chip(("od-loc-app", i), name, disk.unused == value)
                    .on_click(cx.listener(move |this, _, _, cx| this.filter_apps(value, cx)))
            },
        ));
        let shown: Vec<_> = disk.shown_apps().take(400).collect();
        let most = shown.first().map_or(1, |a| a.total().max(1));
        let mut list = card();
        for (g, app) in shown.iter().enumerate() {
            let all: Vec<PathBuf> =
                app.path.iter().cloned().chain(app.pieces.iter().map(|p| p.path.clone())).collect();
            let on = !all.is_empty() && all.iter().all(|p| disk.picked.contains(p) || disk.is_leaving(p));
            let key = app.id.clone();
            let opened = disk.open.contains(&key);
            let sign = check_box(("od-app", g), on).on_click(cx.listener({
                let all = all.clone();
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.pick_paths(all.clone(), !on, cx);
                }
            }));
            let mut about = Vec::new();
            if app.path.is_none() {
                about.push(t!("the app is no longer on this machine").to_owned());
            }
            if app.asks {
                about.push(t!("its uninstaller asks on that machine's screen").into());
            }
            about.extend(app.note.clone());
            if app.open {
                about.push(t!("open").into());
            } else if app.used > 0 {
                about.push(t!("last opened {}", past(app.used)));
            }
            if !app.version.is_empty() {
                about.push(t!("version {}", app.version));
            }
            let extra: u64 = app.pieces.iter().map(|p| p.bytes).sum();
            if app.path.is_some() && extra >= 1_000_000 {
                about.push(t!("{} of data", bytes(extra)));
            }
            let sign = div().flex().items_center().gap_2().child(fold(sign, opened)).child(
                match app.path.as_ref().and_then(|p| disk.faces.get(p)) {
                    Some(face) => div().flex_none().child(img(face.clone()).size(px(20.))),
                    None => badge(&app.name),
                },
            );
            let share = Some(app.total() as f32 / most as f32);
            let leaving = all.iter().any(|p| disk.is_leaving(p));
            let windows = app.path.as_ref().is_some_and(|p| is_windows(p));
            let about = match leaving {
                // Không có gì để nói thì đừng để dòng trống đẩy tên lên khỏi giữa hàng.
                false => note(about.join(" · ")).text_xs().truncate().when(about.is_empty(), |d| d.hidden()),
                true if !disk.leaving.now.contains(&app.id) => note(t!("waiting for its turn")).text_xs(),
                true if windows && app.asks => div()
                    .text_xs()
                    .text_color(tokens::calling())
                    .child(t!("uninstalling: its own uninstaller is open and may be asking you something")),
                true if windows && app.admin => {
                    note(t!("Uninstalling… Windows may ask for permission on that machine")).text_xs()
                }
                true => note(t!("Uninstalling…")).text_xs(),
            };
            list = list.child(
                size_row(("od-app-hang", g), sign, app.name.clone(), about, share, bytes(app.total()))
                    .when(leaving, |d| d.opacity(WAITING))
                    .when(g > 0, |d| d.border_t_1().border_color(tokens::line()))
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens::hover()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_disk(&key, cx))),
            );
            if opened {
                let own = app.path.iter().map(|p| (p, app.bytes, false));
                let rows = own.chain(app.pieces.iter().map(|p| (&p.path, p.bytes, p.admin)));
                for (i, (path, size, admin)) in rows.enumerate() {
                    let item = Item {
                        name: match path {
                            _ if Some(path) == app.path.as_ref() => "App".into(),
                            _ if path.iter().any(|p| p == "Caskroom") => t!("Homebrew record").into(),
                            _ => folder_name(path),
                        },
                        about: String::new(),
                        path,
                        paths: std::slice::from_ref(path),
                        bytes: size,
                        touched: 0,
                        note: admin.then_some(t!("the system will ask for your password")),
                        open: false,
                        ready: false,
                    };
                    list = list.child(self.item_row(disk, (g, i), &item, cx));
                }
            }
        }
        let named = disk.named.clone().map(|name| {
            chip("od-ten-app", t!("Only {name}  ×"), true)
                .on_click(cx.listener(|this, _, _, cx| this.show_all_apps(cx)))
        });
        page.child(div().flex().flex_wrap().items_center().gap_2().child(filter).children(named))
            .child(if shown.is_empty() { div().child(t!("No matching apps.")) } else { list })
            .child(
                note(t!("Select a whole row to uninstall the app with all its data. Open \
                     it and clear \"App\" to delete only the data, as if freshly installed. \
                     Folders shared by one vendor's apps are not listed here."))
                .text_xs(),
            )
    }

    fn app_foot(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let size = disk.picked_bytes();
        let ready = !disk.picked.is_empty() && !disk.removing;
        let action = match (disk.removing, disk.sure) {
            (true, _) => t!("Uninstalling…").into(),
            (_, true) => t!("Press again to {}uninstall {}", closing(disk), bytes(size)),
            _ => t!("Uninstall").to_owned(),
        };
        let busy = disk.measuring.contains(&Tab::Apps);
        let going = disk.leaving.paths.iter();
        let left = disk.apps.iter().flatten().filter(|a| a.path.as_ref().is_some_and(|p| disk.is_leaving(p)));
        let (left, windows) = (left.count(), going.into_iter().any(|p| is_windows(p)));
        // Trình gỡ hỏi trên màn hình máy đó, nên cho mở thẳng màn hình ấy.
        let now = disk.apps.iter().flatten().filter(|a| disk.leaving.now.contains(&a.id));
        let waits = now.into_iter().any(|a| a.asks || a.admin);
        let screen = (windows && waits && disk.machine != 0).then(|| self.desk_of(disk.machine)).flatten();
        let screen = screen.map(|peer| {
            button("od-man-hinh", t!("Open the screen of {}", peer.name), Some(tokens::accent()))
                .on_click(cx.listener(move |this, _, _, cx| this.meet_look(peer.clone(), cx)))
        });
        foot()
            .child(
                button_if(
                    !busy,
                    "od-app-lai",
                    if busy { t!("Checking again…") } else { t!("Check again") },
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| this.measure_tab(Tab::Apps, true, cx))),
            )
            .child(div().flex_1())
            .child(note(if disk.removing {
                t!("{left} left")
            } else if disk.picked.is_empty() {
                t!("Select apps to uninstall").into()
            } else {
                bytes(size)
            }))
            .children(screen)
            .child(
                button_if(ready, "od-go", action, Some(tokens::danger()))
                    .on_click(cx.listener(|this, _, w, cx| this.remove_apps(w, cx))),
            )
    }

    fn big_list(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let sizes = [
            (t!("from 50 MB"), 0),
            (t!("from 500 MB"), 500_000_000),
            (t!("from 1 GB"), 1_000_000_000),
            (t!("from 5 GB"), 5_000_000_000),
        ];
        let ages = [
            (t!("any age"), 0),
            (t!("older than 1 month"), 30 * DAY),
            (t!("older than 6 months"), 180 * DAY),
            (t!("older than 1 year"), 365 * DAY),
        ];
        let (least, idle) = (disk.least, disk.idle);
        let by_size = segmented().children(sizes.into_iter().enumerate().map(|(i, (name, size))| {
            chip(("od-co", i), name, least == size)
                .px_2()
                .text_xs()
                .on_click(cx.listener(move |this, _, _, cx| this.filter_big(size, idle, cx)))
        }));
        let by_age = segmented().children(ages.into_iter().enumerate().map(|(i, (name, age))| {
            chip(("od-tuoi", i), name, idle == age)
                .px_2()
                .text_xs()
                .on_click(cx.listener(move |this, _, _, cx| this.filter_big(least, age, cx)))
        }));
        let known = disk.knows_owners();
        let by = if known { disk.by } else { By::Nothing };
        let ways = known.then(|| {
            let all = [(t!("By app"), By::App), (t!("By type"), By::Sort), (t!("By size"), By::Nothing)];
            segmented().children(all.into_iter().enumerate().map(|(i, (name, way))| {
                chip(("od-gop", i), name, by == way)
                    .px_2()
                    .text_xs()
                    .on_click(cx.listener(move |this, _, _, cx| this.sort_big(way, cx)))
            }))
        });
        let shown: Vec<&Part> = disk.big().collect();
        let total: u64 = shown.iter().map(|p| p.bytes).sum();
        let mut count = t!("{} files, {}", shown.len(), bytes(total));
        let hidden = disk.big_all().filter(|b| b.locked.is_some());
        let (more, weight) = hidden.fold((0, 0), |(n, w), b| (n + 1, w + b.bytes));
        if by == By::App {
            count = t!("{} files, {} can be deleted here", shown.len(), bytes(total));
        } else if more > 0 {
            count += &t!(" · not counting {more} files ({}) of the system and programs", bytes(weight));
        }
        let list = match by {
            By::Nothing => {
                let rows =
                    shown.iter().take(400).enumerate().map(|(i, p)| self.part_row(disk, i, p, None, cx));
                card().children(rows)
            }
            By::App => self.big_groups(disk, disk.big_all().map(|p| (owner_of(p), p)), cx),
            By::Sort => self.big_groups(disk, shown.iter().map(|p| (sort_name(p).to_owned(), *p)), cx),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().flex_wrap().items_center().gap_2().children(ways).child(by_size).child(by_age),
            )
            .child(note(count).text_xs())
            .map(|d| {
                if shown.is_empty() && (by != By::App || more == 0) {
                    d.child(t!("No matching files."))
                } else {
                    d.child(list)
                }
            })
    }

    /// File lớn gộp theo app hay theo loại, nhóm nặng nhất đứng đầu.
    fn big_groups<'a>(
        &self,
        disk: &Disk,
        all: impl Iterator<Item = (String, &'a Part)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut groups: Vec<(String, Vec<&Part>)> = Vec::new();
        for (name, part) in all {
            match groups.iter_mut().find(|(n, _)| *n == name) {
                Some((_, parts)) => parts.push(part),
                None => groups.push((name, vec![part])),
            }
        }
        let size = |parts: &[&Part]| parts.iter().map(|p| p.bytes).sum::<u64>();
        // Nhóm có thứ xoá được đứng trước, của app rồi tới của hệ thống ở sau cùng.
        let rank = |parts: &[&Part]| match parts.iter().any(|p| p.locked.is_none()) {
            true => 0,
            false => 1 + u8::from(parts.iter().all(|p| p.fate == Some(Fate::System))),
        };
        groups.sort_by_key(|(_, parts)| (rank(parts), std::cmp::Reverse(size(parts))));
        let most = groups.iter().map(|(_, p)| size(p)).max().unwrap_or(1).max(1);
        let mut list = card();
        let mut row = 0;
        for (g, (name, parts)) in groups.iter().enumerate() {
            let key = format!("lon-{name}");
            let opened = disk.open.contains(&key);
            let free: Vec<PathBuf> =
                parts.iter().filter(|p| p.locked.is_none()).map(|p| p.path.clone()).collect();
            let on = !free.is_empty() && free.iter().all(|p| disk.has(std::slice::from_ref(p)));
            let sign = if free.is_empty() {
                gap().into_any_element()
            } else {
                check_box(("od-nhom-lon", g), on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick_paths(free.clone(), !on, cx);
                    }))
                    .into_any_element()
            };
            // Cả nhóm cùng một số phận thì nói luôn ở đây, khỏi phải mở ra.
            let first = (parts[0].fate, &parts[0].advice);
            let same = parts.iter().all(|p| (p.fate, &p.advice) == first);
            let said = match first.0 {
                Some(fate) if same => verdict(fate, first.1),
                _ => mixed(parts),
            };
            let count = if parts.len() == 1 { t!("1 file").into() } else { t!("{} files", parts.len()) };
            let about = div().text_xs().child(note(count)).child(said);
            let app = parts.iter().all(|p| p.fate == Some(Fate::App) && !p.path.iter().any(|n| n == ".git"))
                && parts[0].owner.is_some();
            let go = name.clone();
            let share = Some(size(parts) as f32 / most as f32);
            list = list.child(
                size_row(
                    ("od-hang-lon", g),
                    fold(sign, opened),
                    name.clone(),
                    about,
                    share,
                    bytes(size(parts)),
                )
                .when(g > 0, |d| d.border_t_1().border_color(tokens::line()))
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .when(app, |d| {
                    d.child(chip(("od-toi-app", g), t!("View app"), true).text_xs().on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.show_app(go.clone(), cx);
                        },
                    )))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_disk(&key, cx))),
            );
            if opened {
                for part in parts.iter().take(200) {
                    row += 1;
                    let line = self.part_row(disk, row, part, None, cx).pl(px(38.));
                    list = list.child(line.border_t_1().border_color(tokens::soft_line()));
                }
            }
        }
        list
    }

    /// Hai cách xoá đồ của bạn: lấy lại được, và không.
    fn file_foot(&self, disk: &Disk, cx: &mut Context<Self>) -> Div {
        let ready = !disk.picked.is_empty() && !disk.removing;
        let size = disk.picked_bytes();
        let forever =
            if disk.sure { t!("Press again, this cannot be undone") } else { t!("Delete for good") };
        let said = match (disk.removing, disk.picked.len()) {
            (true, _) => t!("Deleting…").into(),
            (_, 0) => t!("Select what to delete").into(),
            (_, n) => t!("{n} items selected, {}", bytes(size)),
        };
        foot()
            .child(note(said))
            .child(div().flex_1())
            .child(
                button_if(ready, "od-han", forever, disk.sure.then(tokens::danger))
                    .on_click(cx.listener(|this, _, w, cx| this.remove_disk(How::Forever, w, cx))),
            )
            .child(
                button_if(ready, "od-rac", t!("Move to Trash"), Some(tokens::accent()))
                    .on_click(cx.listener(|this, _, w, cx| this.remove_disk(How::Trash, w, cx))),
            )
    }
}

/// Dòng đang chờ gỡ hoặc xoá: vẫn đọc được, nhưng thấy rõ là không bấm được.
const WAITING: f32 = 0.55;

/// Xoá thì sao, nói bằng một từ có màu, rồi tới lời khuyên.
fn verdict(fate: Fate, advice: &str) -> Div {
    let (word, tint) = match fate {
        Fate::Again => (t!("Safe to delete"), tokens::good()),
        Fate::Yours => (t!("Check first"), tokens::calling()),
        Fate::App => (t!("Not from here"), tokens::danger()),
        Fate::System => (t!("Do not delete"), tokens::danger()),
    };
    div()
        .flex()
        .gap_1p5()
        .child(div().flex_none().text_color(tint).child(word))
        .child(note(advice.to_owned()).min_w_0().flex_1())
}

/// "3 an toàn · 2 cần xem lại" cho một nhóm nhiều thứ khác nhau.
fn mixed(parts: &[&Part]) -> Div {
    let count = |fate| parts.iter().filter(|p| p.fate == Some(fate)).count();
    let words = [
        (count(Fate::Again), t!("safe to delete"), tokens::good()),
        (count(Fate::Yours), t!("to check first"), tokens::calling()),
        (count(Fate::App) + count(Fate::System), t!("not from here"), tokens::danger()),
    ];
    let words = words.into_iter().filter(|(n, ..)| *n > 0);
    div()
        .flex()
        .gap_2()
        .children(words.map(|(n, word, tint)| div().text_color(tint).child(format!("{n} {word}"))))
}

fn owner_of(part: &Part) -> String {
    part.owner.clone().unwrap_or_else(|| t!("Your own files").into())
}

fn sort_name(part: &Part) -> &'static str {
    match sort(&part.path) {
        Sort::Video => t!("Videos"),
        Sort::Picture => t!("Pictures"),
        Sort::Sound => t!("Audio"),
        Sort::Archive => t!("Archives"),
        Sort::Installer => t!("Installers and disk images"),
        Sort::Disk => t!("Virtual machine disks"),
        Sort::Model => t!("AI models"),
        Sort::Data => t!("Data and databases"),
        Sort::Other => t!("Other files"),
    }
}

/// "đóng Slack, Chrome rồi " nếu phải đóng app nào.
fn closing(disk: &Disk) -> String {
    let names = disk.to_close();
    match names.len() {
        0 => String::new(),
        1..=2 => t!("close {} and ", names.join(", ")),
        n => t!("close {n} apps and "),
    }
}

/// Dọn được ngay bao nhiêu, ở trang đầu.
fn ready_card(disk: &Disk, cx: &mut Context<Root>) -> Option<Div> {
    let ready = disk.ready_bytes();
    let here = disk.look.as_ref().is_some_and(|l| Some(&l.here) == l.root.as_ref());
    (ready > 0 && here).then(|| {
        card().p_4().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.))
                        .child(strong(t!("{} can be cleaned now", bytes(ready))))
                        .child(
                            note(t!("Caches, logs and dependencies of idle projects. Your own \
                         files are not touched."))
                            .text_xs(),
                        ),
                )
                .child(
                    button("od-xem-rac", t!("View and clean"), Some(tokens::accent()))
                        .on_click(cx.listener(|this, _, _, cx| this.show_disk_tab(Tab::Junk, cx))),
                ),
        )
    })
}

fn full_access() -> Stateful<Div> {
    chip("od-quyen", t!("Open permission settings"), true).text_xs().on_click(|_, _, cx| {
        cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
    })
}

/// Chỗ trống bằng một ô chọn, để các hàng thẳng cột.
fn gap() -> Div {
    div().flex_none().size(px(15.))
}

/// Mũi tên gập mở đứng trước dấu của hàng.
fn fold(sign: impl IntoElement, opened: bool) -> Div {
    let arrow = if opened { icon::DOWN } else { icon::CHEVRON };
    div().flex().items_center().gap_2().child(sign).child(glyph(arrow, tokens::dim()))
}

/// Nút mở trình quản lý file, chỉ hiện khi rê chuột vào hàng.
fn reveal(id: String, group: &'static str, path: PathBuf) -> impl IntoElement {
    icon_button(id, icon::EXTERNAL, t!("Show in file manager"))
        .invisible()
        .group_hover(group, |s| s.visible())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.reveal_path(&native(&path));
        })
}

/// "3 ngày trước", "vừa xong".
fn past(at: u64) -> String {
    crate::launcher::since(at)
}

fn changed(at: u64) -> String {
    t!("changed {}", past(at))
}

/// Đường dẫn viết gọn, thư mục nhà thành `~`.
fn short(path: &Path) -> String {
    let text = plain(path).display().to_string();
    match x_agents_core::os::home().map(|h| h.display().to_string()) {
        Some(home) if text.starts_with(&home) => format!("~{}", &text[home.len()..]),
        _ => text,
    }
}

fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Library => t!("dependencies"),
        Kind::Build => t!("build output"),
        Kind::Cache => "cache",
    }
}

/// 1234567 → "1.234.567".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}
