//! Xem những gì đã đổi so với commit gần nhất, chọn file và commit; kéo về, đẩy lên, bỏ thay đổi.

use crate::ask::{ask, read_file, rest};
use crate::code::Code;
use crate::diff;
use crate::launcher::ago;
use crate::root::{Cancel, Confirm, MenuDown, MenuUp, ToggleItem, turn};
use crate::ui::atoms::*;
use crate::ui::molecules::{change_mark, status_item};
use crate::ui::organisms::code_view::{CodeMenu, CodeView};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::proto::{Change, ChangeKind, Remote, Reply, Request, Working};
use x_agents_lang::t;

pub enum ChangesEvent {
    Open(PathBuf),
    /// Bấm chuột phải vào một file.
    Menu {
        path: String,
        exists: bool,
        at: Point<Pixels>,
    },
    /// Bấm chuột phải vào diff của file này.
    Code(PathBuf, CodeMenu),
    /// Xin hỏi lại trước khi bỏ thay đổi của những file này.
    Discard(Vec<String>),
    Abort(Working),
}

const MOST_COLORED: u64 = 2 * 1024 * 1024;

/// Kết quả của việc vừa làm.
struct Said {
    /// Việc gì hỏng, khi hỏng.
    title: Option<&'static str>,
    text: String,
    bad: bool,
    /// Trang tạo pull request.
    page: Option<String>,
    /// Số để lấy lại thứ vừa bỏ.
    kept: Option<String>,
}

pub struct ChangesPane {
    pub focus: FocusHandle,
    place: PathBuf,
    client: Arc<Client>,
    changes: Vec<Change>,
    /// File bị bỏ dấu; mặc định chọn hết, kể cả file mới xuất hiện sau.
    skipped: HashSet<String>,
    /// Lựa chọn trước khi trộn, để trả lại khi trộn xong.
    before_merge: Option<HashSet<String>>,
    /// File trông như chứa khoá, đã bỏ chọn giúp một lần. Bạn chọn lại thì thôi.
    guarded: HashSet<String>,
    chosen: Option<String>,
    code: Entity<CodeView>,
    /// Chữ diff đang hiện, để không dựng lại khi không có gì mới.
    shown: String,
    message: Entity<TextInput>,
    /// Việc đang chạy, viết để đọc.
    busy: Option<&'static str>,
    loaded: bool,
    error: Option<String>,
    remote: Remote,
    said: Option<Said>,
    pub visible: bool,
    rows: ScrollHandle,
    _watch: Task<()>,
    _menu: Subscription,
}

impl EventEmitter<ChangesEvent> for ChangesPane {}

impl ChangesPane {
    pub fn new(place: PathBuf, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let Ok(visible) = this.update(cx, |this, _| this.visible) else { return };
                let start = std::time::Instant::now();
                if visible {
                    refresh(&this, cx).await;
                }
                // Kho lớn thì mỗi lượt lâu hơn: nghỉ dài theo, để việc này không quá một phần mười thời gian.
                rest(Duration::from_secs(2).max(start.elapsed() * 9), cx).await;
            }
        });
        let code = cx.new(|cx| CodeView::new(true, cx));
        let menu = cx.subscribe(&code, |this, _, menu: &CodeMenu, cx| {
            if let Some(path) = &this.chosen {
                let path = PathBuf::from(path);
                cx.emit(ChangesEvent::Code(path, menu.clone()));
            }
        });
        Self {
            focus: cx.focus_handle(),
            place,
            client,
            changes: Vec::new(),
            skipped: HashSet::new(),
            before_merge: None,
            guarded: HashSet::new(),
            rows: ScrollHandle::new(),
            chosen: None,
            code,
            shown: String::new(),
            message: cx.new(|cx| TextInput::new(t!("Describe the changes"), cx)),
            busy: None,
            loaded: false,
            error: None,
            remote: Remote::default(),
            said: None,
            visible: true,
            _watch: watch,
            _menu: menu,
        }
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.code.update(cx, |code, cx| code.open_find(window, cx));
    }

    fn choose(&mut self, path: String, cx: &mut Context<Self>) {
        self.chosen = Some(path);
        self.code.update(cx, |code, _| code.to_top());
        cx.spawn(async move |this, cx| refresh(&this, cx).await).detach();
        cx.notify();
    }

    fn picked(&self) -> Vec<String> {
        let wanted = self.changes.iter().filter(|c| !self.skipped.contains(&c.path));
        // Đổi tên gồm hai việc: bỏ tên cũ, thêm tên mới.
        wanted.flat_map(|c| [Some(c.path.clone()), c.old.clone()]).flatten().collect()
    }

    /// Chạy một việc của git rồi báo kết quả. Mỗi lúc chỉ một việc.
    fn run(
        &mut self,
        doing: &'static str,
        failed: &'static str,
        request: Request,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Reply, &mut Context<Self>) -> Option<Said> + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        let pulling = matches!(request, Request::Pull { .. });
        self.busy = Some(doing);
        self.said = None;
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                this.said = match result {
                    Ok(reply) => done(this, reply, cx),
                    Err(text) => Some(Said { title: Some(failed), text, bad: true, page: None, kept: None }),
                };
                cx.notify();
            });
            // Danh sách mới về rồi mới cho bấm tiếp, kẻo bấm theo số cũ.
            refresh(&this, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                // Kéo về mà vướng thì dòng "đang trộn dở" đã nói đủ.
                if pulling && this.remote.working.is_some() {
                    this.said = None;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let (place, message) = (self.place.clone(), self.message.read(cx).text().to_owned());
        let request = Request::Commit { place, paths: self.picked(), message };
        self.run(t!("Committing…"), t!("Could not commit"), request, cx, |this, reply, cx| {
            this.message.update(cx, |m, cx| m.set("", cx));
            tell(reply).map(|s| Said { title: None, text: t!("Committed {}", s.text), ..s })
        });
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        self.run(
            t!("Checking the remote…"),
            t!("Could not check the remote"),
            Request::Fetch { place },
            cx,
            |_, _, _| None,
        );
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        self.run(t!("Pulling…"), t!("Could not pull"), Request::Pull { place }, cx, |_, reply, _| {
            tell(reply)
        });
    }

    fn push(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        self.run(t!("Pushing…"), t!("Could not push"), Request::Push { place }, cx, |_, reply, _| {
            tell(reply)
        });
    }

    pub fn abort(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        self.run(t!("Going back…"), t!("Could not go back"), Request::Abort { place }, cx, |_, _, _| {
            Some(Said {
                title: None,
                text: t!("Back to how it was before the pull.").into(),
                bad: false,
                page: None,
                kept: None,
            })
        });
    }

    pub fn discard(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        // File đổi tên thì tên cũ cũng phải về chỗ.
        let olds = self.changes.iter().filter(|c| paths.contains(&c.path)).filter_map(|c| c.old.clone());
        let all: Vec<_> = paths.iter().cloned().chain(olds).collect();
        let text = match &paths[..] {
            [only] => t!("Discarded the changes in {only}."),
            many => t!("Discarded the changes in {} files.", many.len()),
        };
        let request = Request::Discard { place: self.place.clone(), paths: all };
        self.run(t!("Discarding…"), t!("Could not discard"), request, cx, move |_, reply, _| {
            let Reply::Kept { kept } = reply else { return None };
            Some(Said { title: None, text, bad: false, page: None, kept })
        });
    }

    fn undiscard(&mut self, kept: String, cx: &mut Context<Self>) {
        let request = Request::Undiscard { place: self.place.clone(), kept };
        self.run(t!("Restoring…"), t!("Could not restore"), request, cx, |_, _, _| {
            Some(Said { title: None, text: t!("Restored.").into(), bad: false, page: None, kept: None })
        });
    }

    pub fn can_discard(&self, path: &str) -> bool {
        let change = self.changes.iter().find(|c| c.path == path);
        self.busy.is_none() && change.is_some_and(|c| c.kind != ChangeKind::Conflict)
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let now = self.changes.iter().position(|c| Some(&c.path) == self.chosen.as_ref()).unwrap_or(0);
        let next = turn(now, self.changes.len(), by);
        if let Some(change) = self.changes.get(next) {
            self.rows.scroll_to_item(next);
            self.choose(change.path.clone(), cx);
        }
    }

    fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.skipped.remove(path) {
            self.skipped.insert(path.to_owned());
        }
        cx.notify();
    }

    /// Nhánh đang ở đâu so với remote, và ba nút của nó.
    /// `calm` là lúc commit đang là việc chính, nên ở đây không tô nút nào.
    fn remote_bar(&self, calm: bool, cx: &mut Context<Self>) -> Div {
        let r = &self.remote;
        let free = self.busy.is_none() && r.working.is_none() && r.target.is_some();
        let branch = r.branch.clone().unwrap_or_else(|| t!("detached commit").into());
        let action = |id: &'static str, label: String, on: bool, main: bool| {
            button_if(on, id, label, (main && !calm).then(tokens::accent))
                .h(px(24.))
                .px_2()
                .text_xs()
                .flex_none()
        };
        // Cùng tên thì chỉ cần nói remote nào, khỏi lặp lại cả tên nhánh.
        let to = r.target.as_ref().map(|t| match t.strip_suffix(&branch).and_then(|t| t.strip_suffix('/')) {
            Some(remote) => format!("→ {remote}"),
            None => format!("→ {t}"),
        });
        let count = |what: &str, n: u32| if n > 0 { format!("{what} {n}") } else { what.to_owned() };
        // Nhánh mới thì đẩy được cả khi chưa có commit riêng nào.
        let (can_pull, can_push) =
            (free && r.published, free && r.behind == 0 && (r.ahead > 0 || !r.published));
        let state = match (&self.busy, &r.target) {
            (Some(doing), _) => (*doing).to_owned(),
            (None, None) if r.branch.is_none() => t!("not on a branch").into(),
            (None, None) => t!("no remote").into(),
            (None, Some(_)) if !r.published => t!("not on the remote yet").into(),
            (None, Some(_)) => match r.fetched {
                Some(at) if ago(at) == t!("just now") => t!("remote just checked").into(),
                Some(at) => t!("remote checked {} ago", ago(at)),
                None => String::new(),
            },
        };
        div()
            .flex_none()
            .min_h(px(36.))
            .px_3()
            .py(px(5.))
            .flex()
            // Hẹp quá thì các nút xuống dòng, không bao giờ trôi ra ngoài.
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .gap_y_1()
            .border_b_1()
            .border_color(tokens::line())
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(status_item(icon::BRANCH, branch).text_xs())
                    .children(to.map(|t| note(t).flex_shrink_0().max_w(relative(0.3)).truncate().text_xs()))
                    .child(note(state).flex_none().text_xs()),
            )
            .when(r.target.is_some(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            icon_button(
                                "xem-mang",
                                icon::RELOAD,
                                t!("See what is new on the remote without touching any files"),
                            )
                            .when(!free, |b| b.opacity(0.45))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if free {
                                    this.fetch(cx);
                                }
                            })),
                        )
                        .child(action("keo", count(t!("Pull"), r.behind), can_pull, r.behind > 0).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if can_pull {
                                    this.pull(cx);
                                }
                            }),
                        ))
                        .child(action("day", count(t!("Push"), r.ahead), can_push, true).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if can_push {
                                    this.push(cx);
                                }
                            }),
                        )),
                )
            })
    }

    /// Đang trộn dở thì nói rõ phải làm gì tiếp.
    fn working_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let working = self.remote.working?;
        let left = self.changes.iter().filter(|c| c.kind == ChangeKind::Conflict).count();
        let text = match (working, left) {
            (Working::Merge, 0) => t!("Merge in progress, no conflicts left. Commit to finish.").into(),
            (Working::Merge, n) => t!("Merge in progress, {n} files with conflicts. Fix them, then commit."),
            (Working::Rebase, 0) => t!("Rebase in progress. Run git rebase --continue in a terminal.").into(),
            (Working::Rebase, n) => {
                t!("Rebase in progress, {n} files with conflicts. Fix them, then run git \
                 rebase --continue.")
            }
        };
        let free = self.busy.is_none();
        Some(strip(tokens::calling()).child(div().flex_1().min_w_0().child(text)).child(
            chip("bo-do", t!("Abort…"), false).text_color(tokens::danger()).on_click(cx.listener(
                move |_, _, _, cx| {
                    if free {
                        cx.emit(ChangesEvent::Abort(working));
                    }
                },
            )),
        ))
    }

    fn said_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let said = self.said.as_ref()?;
        let tint = if said.bad { tokens::danger() } else { tokens::good() };
        Some(
            strip(tint)
                .child(
                    div()
                        .id("ket-qua")
                        .flex_1()
                        .min_w_0()
                        .max_h(px(110.))
                        .overflow_y_scroll()
                        .children(said.title.map(|t| strong(t).text_color(tint)))
                        .child(said.text.clone()),
                )
                .children(said.page.clone().map(|url| {
                    let hint = url.clone();
                    chip("tao-pr", t!("Create pull request"), false)
                        .flex_none()
                        .text_color(tokens::accent())
                        .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into())).into())
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }))
                .children(said.kept.clone().map(|id| {
                    chip("lay-lai", t!("Restore"), false)
                        .flex_none()
                        .text_color(tokens::accent())
                        .on_click(cx.listener(move |this, _, _, cx| this.undiscard(id.clone(), cx)))
                }))
                .child(quiet_icon_button("dong-tin", icon::CLOSE).on_click(cx.listener(|this, _, _, cx| {
                    this.said = None;
                    cx.notify();
                }))),
        )
    }

    fn row(&self, i: usize, change: &Change, cx: &mut Context<Self>) -> Stateful<Div> {
        let (path, toggled) = (change.path.clone(), change.path.clone());
        let (about, exists) = (change.path.clone(), change.kind != ChangeKind::Deleted);
        let on = !self.skipped.contains(&change.path);
        let here = self.chosen.as_ref() == Some(&change.path);
        let (letter, tint) = change_mark(change.kind);
        let (dir, name) = change.path.rsplit_once('/').unwrap_or(("", &change.path));
        // Tên ngắn đã hiện đủ thì khỏi chú thích, kẻo che dòng dưới.
        let more = !dir.is_empty() || name.chars().count() > 26 || self.guarded.contains(&change.path);
        let hint = if self.guarded.contains(&change.path) {
            t!("{}\nMay contain keys or passwords, so it is not preselected.", change.path)
        } else {
            change.path.clone()
        };
        div()
            .id(("doi", i))
            .h(px(28.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(tokens::radius())
            .cursor_pointer()
            .map(selectable(here))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.choose(path.clone(), cx);
            }))
            .when(more, |d| d.tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into())).into()))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(ChangesEvent::Menu { path: about.clone(), exists, at: e.position });
                }),
            )
            .child(check_box(("chon", i), on).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle(&toggled, cx);
            })))
            .child(div().flex_none().w(px(10.)).text_xs().text_color(tint).child(letter))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap_1p5()
                    .child(div().flex_none().max_w_full().truncate().child(name.to_owned()))
                    .child(note(dir.to_owned()).min_w_0().truncate().text_xs().pt(px(2.))),
            )
            .when(change.added > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(tokens::good())
                        .child(format!("+{}", change.added)),
                )
            })
            .when(change.removed > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(tokens::danger())
                        .child(format!("−{}", change.removed)),
                )
            })
    }
}

/// File mới mà commit nhầm là lộ khoá.
fn may_hold_keys(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let sample = [".example", ".sample", ".template", ".dist"].iter().any(|end| name.ends_with(end));
    let env = name == ".env" || name.starts_with(".env.");
    let key = [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"].iter().any(|end| name.ends_with(end));
    let known = ["id_rsa", "id_ed25519", "id_ecdsa", ".npmrc", ".netrc", "credentials.json"];
    !sample && (env || key || known.contains(&name.as_str()))
}

/// Dòng báo dưới thanh nhánh, vạch màu bên trái nói tốt hay xấu.
fn strip(tint: Hsla) -> Div {
    div()
        .flex_none()
        .relative()
        .px_3()
        .py_1p5()
        .flex()
        .items_start()
        .gap_2()
        .text_xs()
        .bg(tokens::panel())
        .border_b_1()
        .border_color(tokens::line())
        .child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(tint))
}

/// Lời daemon trả về: dòng đầu là câu báo, dòng sau là trang tạo pull request nếu có.
fn tell(reply: Reply) -> Option<Said> {
    let Reply::Text { text } = reply else { return None };
    let (text, page) = match text.split_once('\n') {
        Some((text, page)) => (text.to_owned(), Some(page.to_owned())),
        None => (text, None),
    };
    Some(Said { title: None, text, bad: false, page, kept: None })
}

/// Lấy lại danh sách và phần khác của file đang xem.
async fn refresh(this: &WeakEntity<ChangesPane>, cx: &mut AsyncApp) {
    let Ok((client, place)) = this.update(cx, |this, _| (this.client.clone(), this.place.clone())) else {
        return;
    };
    let changes = match ask(&client, Request::Changes { place: place.clone() }).await {
        Ok(Reply::Changes { changes }) => changes,
        Ok(_) => return,
        Err(e) => {
            let _ = this.update(cx, |this, cx| {
                (this.error, this.loaded) = (Some(e), true);
                cx.notify();
            });
            return;
        }
    };
    let remote = match ask(&client, Request::RemoteLook { place: place.clone() }).await {
        Ok(Reply::Remote { remote }) => remote,
        _ => Remote::default(),
    };
    let Ok(chosen) = this.update(cx, |this, cx| {
        if this.remote != remote || this.error.is_some() {
            (this.remote, this.error) = (remote, None);
            cx.notify();
        }
        if this.changes != changes || !this.loaded {
            this.changes = changes;
            this.loaded = true;
            cx.notify();
        }
        let secrets = this.changes.iter().filter(|c| c.kind == ChangeKind::Added && may_hold_keys(&c.path));
        for path in secrets.map(|c| c.path.clone()).collect::<Vec<_>>() {
            if this.guarded.insert(path.clone()) {
                this.skipped.insert(path);
            }
        }
        // Đang trộn thì chỉ chọn sẵn file thuộc lần trộn, kẻo commit luôn cả thứ đang làm dở.
        match (this.remote.working, this.before_merge.is_some()) {
            (Some(Working::Merge), false) => {
                let loose = this.changes.iter().filter(|c| c.loose).map(|c| c.path.clone()).collect();
                this.before_merge = Some(std::mem::replace(&mut this.skipped, loose));
            }
            (None, true) => this.skipped = this.before_merge.take().unwrap_or_default(),
            _ => {}
        }
        let still = |p: &String| this.changes.iter().any(|c| c.path == *p);
        if !this.chosen.as_ref().is_some_and(still) {
            this.chosen = this.changes.first().map(|c| c.path.clone());
        }
        this.changes.iter().find(|c| Some(&c.path) == this.chosen.as_ref()).cloned()
    }) else {
        return;
    };
    let (root, gone) = (place.clone(), chosen.as_ref().is_some_and(|c| c.kind == ChangeKind::Deleted));
    let text = match &chosen {
        None => String::new(),
        Some(c) => {
            let request = Request::Diff { place, path: c.path.clone(), old: c.old.clone() };
            match ask(&client, request).await {
                Ok(Reply::Text { text }) => text,
                _ => return,
            }
        }
    };
    if this.read_with(cx, |this, _| this.shown == text).unwrap_or(true) {
        return;
    }
    let path = chosen.map(|c| c.path);
    let file = PathBuf::from(path.as_deref().unwrap_or_default());
    // Có trọn file thì mới tô đúng được những dòng nằm giữa chuỗi hay chú thích dài.
    let after = match read_file(&client, &root.join(&file), None, MOST_COLORED, |_, _| {}).await {
        Ok(Some(whole)) => String::from_utf8(whole.bytes).ok(),
        // File đã xoá: bản mới là không có gì.
        _ => gone.then(String::new),
    };
    let of = text.clone();
    let code =
        cx.background_spawn(async move { Code::diff(diff::parse(&of), after.as_deref(), &file) }).await;
    let _ = this.update(cx, |this, cx| {
        // Trong lúc chờ, người dùng có thể đã bấm sang file khác.
        if this.chosen == path {
            this.code.update(cx, |view, cx| view.show(code, cx));
            this.shown = text;
            cx.notify();
        }
    });
}

impl Render for ChangesPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.changes.iter().filter(|c| !self.skipped.contains(&c.path)).count();
        // File có thể chứa khoá không tính vào "chọn hết": muốn commit thì phải tự tay chọn nó.
        let all =
            self.changes.iter().all(|c| !self.skipped.contains(&c.path) || self.guarded.contains(&c.path));
        let merging = self.remote.working == Some(Working::Merge);
        let ready =
            self.busy.is_none() && (merging || count > 0 && !self.message.read(cx).text().trim().is_empty());
        let going: Vec<_> = self
            .changes
            .iter()
            .filter(|c| !self.skipped.contains(&c.path) && c.kind != ChangeKind::Conflict)
            .map(|c| c.path.clone())
            .collect();
        let can_drop = self.busy.is_none() && !going.is_empty();
        let bars = [self.working_bar(cx), self.said_bar(cx)];
        let head_bar = self.loaded.then(|| self.remote_bar(ready, cx));
        let rows: Vec<_> = self.changes.iter().enumerate().map(|(i, c)| self.row(i, c, cx)).collect();
        let chosen = self.chosen.clone();
        let open = chosen.clone().map(|p| self.place.join(p));
        let side = div()
            .w(relative(0.4))
            .min_w(px(200.))
            .max_w(px(300.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(tokens::line())
            .child(
                div()
                    .flex_none()
                    .h(px(34.))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(check_box("chon-het", all && count > 0).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.skipped = if all {
                                this.changes.iter().map(|c| c.path.clone()).collect()
                            } else {
                                this.guarded.clone()
                            };
                            cx.notify();
                        },
                    )))
                    .child(note(t!("{count}/{} files", self.changes.len())).flex_1().text_xs())
                    .child(
                        icon_button("bo-chon", icon::UNDO, t!("Discard changes in the selected files…"))
                            .when(!can_drop, |b| b.opacity(0.45))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                if can_drop {
                                    cx.emit(ChangesEvent::Discard(going.clone()));
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .id("ds-doi")
                    .key_context("Changes")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step(-1, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step(1, cx)))
                    .on_action(cx.listener(|this, _: &ToggleItem, _, cx| {
                        if let Some(path) = this.chosen.clone() {
                            this.toggle(&path, cx);
                        }
                    }))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.rows)
                    .px_2()
                    .children(rows),
            )
            .child(
                div()
                    .key_context("Commit")
                    .on_action(cx.listener(|this, _: &Confirm, _, cx| this.commit(cx)))
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| window.focus(&this.focus, cx)))
                    .flex_none()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_t_1()
                    .border_color(tokens::line())
                    .child(self.message.clone())
                    .child(
                        button_if(
                            ready,
                            "commit",
                            if merging {
                                t!("Commit merge, {count} files")
                            } else {
                                t!("Commit {count} files")
                            },
                            Some(tokens::accent()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if ready {
                                this.commit(cx);
                            }
                        })),
                    ),
            );
        let head = chosen.map(|path| {
            let (undoable, this_file) = (self.can_discard(&path), path.clone());
            div()
                .flex_none()
                .h(px(34.))
                .px_3()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(tokens::line())
                .child(note(path).flex_1().min_w_0().truncate().text_xs())
                .child(
                    icon_button("bo-file", icon::UNDO, t!("Discard changes in this file…"))
                        .when(!undoable, |b| b.opacity(0.45))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if undoable {
                                cx.emit(ChangesEvent::Discard(vec![this_file.clone()]));
                            }
                        })),
                )
                .child(icon_button("xem-file", icon::NOTE, t!("View whole file")).on_click(cx.listener(
                    move |_, _, _, cx| {
                        if let Some(path) = open.clone() {
                            cx.emit(ChangesEvent::Open(path));
                        }
                    },
                )))
        });
        let empty = self.changes.is_empty() && !merging;
        let body = div().flex_1().min_h_0().flex().map(|d| {
            if empty {
                let text = match (&self.error, self.loaded) {
                    (Some(e), _) => e.clone(),
                    (None, false) => t!("Loading…").into(),
                    (None, true) => t!("No changes since the last commit.").into(),
                };
                return d.items_center().justify_center().child(note(text));
            }
            d.child(side).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .children(head)
                    .child(div().flex_1().min_h_0().child(self.code.clone())),
            )
        });
        div()
            .size_full()
            .when(empty, |d| d.track_focus(&self.focus))
            .flex()
            .flex_col()
            .children(head_bar)
            .children(bars.into_iter().flatten())
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::may_hold_keys;

    #[test]
    fn keeps_keys_out_of_commits_by_default() {
        for path in [".env", "web/.env.local", "certs/server.PEM", "id_ed25519", ".npmrc"] {
            assert!(may_hold_keys(path), "{path}");
        }
        for path in [".env.example", "src/env.rs", ".envrc.md", "khoa.txt", "id_rsa.pub", "keys/mod.rs"] {
            assert!(!may_hold_keys(path), "{path}");
        }
    }
}
