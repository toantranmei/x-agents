//! Cây thư mục của chỗ đang xem. Chỉ đọc những thư mục đang mở.

use crate::ask::{ask, rest};
use crate::root::{Cancel, Confirm};
use crate::ui::atoms::*;
use crate::ui::molecules::{change_mark, tree_input, tree_row};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::files::{Dir, Entry};
use x_agents_core::proto::{Change, Reply, Request};

pub enum TreeEvent {
    /// Đường dẫn tính từ chỗ làm việc.
    Open(String),
    /// Gõ đường dẫn này vào terminal đang dùng.
    Insert(String),
    /// Bấm chuột phải vào một mục.
    Menu {
        path: String,
        dir: bool,
        at: Point<Pixels>,
    },
    Opened(BTreeSet<String>),
    /// Vừa đổi tên hoặc dời.
    Moved(String, String),
    /// Vừa xoá.
    Gone(String),
    Close,
}

/// Đang gõ tên cho cái gì.
#[derive(Clone, PartialEq)]
enum Naming {
    New { dir: String, folder: bool },
    Old { path: String },
}

struct Edit {
    naming: Naming,
    input: Entity<TextInput>,
    error: Option<String>,
    busy: bool,
    _blur: Subscription,
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_owned() } else { format!("{dir}/{name}") }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub struct TreePane {
    place: PathBuf,
    client: Arc<Client>,
    open: BTreeSet<String>,
    dirs: HashMap<String, Vec<Entry>>,
    stamp: Option<u64>,
    /// File đã đổi so với commit gần nhất.
    changes: Vec<Change>,
    error: Option<String>,
    edit: Option<Edit>,
    /// Thứ vừa xoá, và số để lấy lại.
    gone: Option<(String, String)>,
    scroll: UniformListScrollHandle,
    _watch: Task<()>,
}

impl EventEmitter<TreeEvent> for TreePane {}

#[derive(Clone)]
struct Line {
    path: String,
    entry: Entry,
    depth: usize,
    open: bool,
    mark: Option<(&'static str, Hsla)>,
    /// Dòng này đang là ô gõ tên.
    typing: bool,
}

impl TreePane {
    pub fn new(place: PathBuf, open: BTreeSet<String>, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            for turn in 0u64.. {
                let Ok(request) = this.read_with(cx, |this, _| this.request(false)) else { return };
                if refresh(&this, request, cx).await.is_err() {
                    return;
                }
                // Trạng thái git tốn hơn đọc thư mục, nên hỏi thưa hơn.
                if turn.is_multiple_of(2) {
                    let Ok(client) = this.read_with(cx, |this, _| this.client.clone()) else { return };
                    let Ok(place) = this.read_with(cx, |this, _| this.place.clone()) else { return };
                    // Không phải kho git thì thôi, không có gì để đánh dấu.
                    let found = match ask(&client, Request::Changes { place }).await {
                        Ok(Reply::Changes { changes }) => changes,
                        _ => Vec::new(),
                    };
                    let _ = this.update(cx, |this, cx| {
                        if this.changes != found {
                            this.changes = found;
                            cx.notify();
                        }
                    });
                }
                rest(Duration::from_secs(2), cx).await;
            }
        });
        Self {
            place,
            client,
            open,
            dirs: HashMap::new(),
            stamp: None,
            changes: Vec::new(),
            error: None,
            edit: None,
            gone: None,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    fn request(&self, fresh: bool) -> (Arc<Client>, Request) {
        let dirs = std::iter::once(String::new()).chain(self.open.iter().cloned()).collect();
        let unless = if fresh { None } else { self.stamp };
        (self.client.clone(), Request::DirList { place: self.place.clone(), dirs, unless })
    }

    fn toggle(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.open.remove(&path) {
            self.open.insert(path);
            let request = self.request(true);
            cx.spawn(async move |this, cx| {
                let _ = refresh(&this, request, cx).await;
            })
            .detach();
        }
        cx.emit(TreeEvent::Opened(self.open.clone()));
        cx.notify();
    }

    /// Đang gõ tên: đừng giành con trỏ đi chỗ khác.
    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let request = self.request(true);
        cx.spawn(async move |this, cx| {
            let _ = refresh(&this, request, cx).await;
        })
        .detach();
    }

    /// Mở thư mục này và mọi thư mục cha của nó.
    fn open_to(&mut self, dir: String, cx: &mut Context<Self>) {
        let (mut up, before) = (dir.as_str(), self.open.len());
        while !up.is_empty() {
            self.open.insert(up.to_owned());
            up = parent(up);
        }
        if self.open.len() != before {
            self.reload(cx);
            cx.emit(TreeEvent::Opened(self.open.clone()));
        }
    }

    /// Gõ tên cho một file hoặc thư mục mới trong `dir`.
    pub fn start_new(&mut self, dir: String, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_to(dir.clone(), cx);
        self.start(Naming::New { dir, folder }, "", window, cx);
    }

    pub fn start_rename(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        self.start(Naming::Old { path }, &name, window, cx);
    }

    fn start(&mut self, naming: Naming, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match &naming {
            Naming::New { folder: true, .. } => "tên thư mục",
            _ => "tên file",
        };
        let input = cx.new(|cx| TextInput::new(hint, cx).bare());
        input.update(cx, |i, cx| {
            i.set(name, cx);
            i.select_all(cx);
        });
        let handle = input.read(cx).focus.clone();
        window.focus(&handle, cx);
        // Bấm ra ngoài là đồng ý; nhưng đã báo lỗi rồi thì bấm ra ngoài là thôi.
        let blur = cx.on_blur(&handle, window, |this, _, cx| {
            let keep = this.edit.as_ref().is_some_and(|e| e.error.is_none());
            this.finish(keep, cx);
        });
        self.edit = Some(Edit { naming, input, error: None, busy: false, _blur: blur });
        if let Some(at) = self.lines().iter().position(|l| l.typing) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn finish(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        if edit.busy {
            return;
        }
        cx.notify();
        let name = edit.input.read(cx).text().trim().trim_end_matches('/').to_owned();
        let (place, naming) = (self.place.clone(), edit.naming.clone());
        let (path, request) = match &naming {
            Naming::New { dir, folder } => {
                let path = join(dir, &name);
                (path.clone(), Request::FileMake { place, path, dir: *folder })
            }
            Naming::Old { path } => {
                let to = join(parent(path), &name);
                (to.clone(), Request::FileRename { place, path: path.clone(), to })
            }
        };
        if !keep || name.is_empty() || matches!(&naming, Naming::Old { path: old } if *old == path) {
            self.edit = None;
            return;
        }
        edit.busy = true;
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                cx.notify();
                if let Err(e) = result {
                    if let Some(edit) = &mut this.edit {
                        (edit.error, edit.busy) = (Some(e), false);
                    }
                    return;
                }
                this.edit = None;
                match naming {
                    Naming::New { folder: false, .. } => {
                        this.open_to(parent(&path).to_owned(), cx);
                        cx.emit(TreeEvent::Open(path));
                    }
                    Naming::New { .. } => {
                        this.open_to(path, cx);
                    }
                    Naming::Old { path: old } => {
                        // Thư mục đang mở vẫn mở dưới tên mới.
                        let moved = |p: &String| match p.strip_prefix(&old) {
                            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{path}{rest}"),
                            _ => p.clone(),
                        };
                        this.open = this.open.iter().map(moved).collect();
                        cx.emit(TreeEvent::Opened(this.open.clone()));
                        cx.emit(TreeEvent::Moved(old, path));
                    }
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    /// Xoá ngay, không hỏi: bản đã xoá được cất và lấy lại được bằng một nút bấm.
    pub fn trash(&mut self, path: String, cx: &mut Context<Self>) {
        let request = Request::FileTrash { place: self.place.clone(), path: path.clone() };
        self.run(request, cx, move |this, reply, cx| {
            if let Reply::Kept { kept: Some(kept) } = reply {
                this.gone = Some((path.clone(), kept));
                cx.emit(TreeEvent::Gone(path));
            }
        });
    }

    fn bring_back(&mut self, cx: &mut Context<Self>) {
        let Some((_, kept)) = self.gone.take() else { return };
        let request = Request::FileUntrash { place: self.place.clone(), kept };
        self.run(request, cx, |_, _, _| {});
    }

    fn run(
        &mut self,
        request: Request,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Reply, &mut Context<Self>) + 'static,
    ) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(reply) => {
                        this.error = None;
                        then(this, reply, cx);
                        this.reload(cx);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn mark(&self, path: &str, dir: bool) -> Option<(&'static str, Hsla)> {
        if dir {
            let inside = |c: &Change| c.path.strip_prefix(path).is_some_and(|r| r.starts_with('/'));
            return self.changes.iter().any(inside).then(|| ("", tokens::calling()));
        }
        let change = self.changes.iter().find(|c| c.path == path)?;
        Some(change_mark(change.kind))
    }

    fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        self.collect("", 0, &mut out);
        out
    }

    fn collect(&self, dir: &str, depth: usize, out: &mut Vec<Line>) {
        let naming = self.edit.as_ref().map(|e| &e.naming);
        if let Some(Naming::New { dir: at, folder }) = naming
            && at == dir
        {
            let entry = Entry { name: String::new(), dir: *folder, ignored: false };
            out.push(Line { path: String::new(), entry, depth, open: false, mark: None, typing: true });
        }
        for entry in self.dirs.get(dir).into_iter().flatten() {
            let path = join(dir, &entry.name);
            let typing = matches!(naming, Some(Naming::Old { path: at }) if *at == path);
            let open = entry.dir && self.open.contains(&path);
            let mark = self.mark(&path, entry.dir);
            out.push(Line { path: path.clone(), entry: entry.clone(), depth, open, mark, typing });
            // Liên kết vòng tròn thì cũng chỉ sâu tới mức người dùng tự bấm mở.
            if open {
                self.collect(&path, depth + 1, out);
            }
        }
    }
}

async fn refresh(
    this: &WeakEntity<TreePane>,
    (client, request): (Arc<Client>, Request),
    cx: &mut AsyncApp,
) -> Result<(), ()> {
    let result = ask(&client, request).await;
    this.update(cx, |this, cx| {
        match result {
            Ok(Reply::Dirs { dirs: Some(dirs), stamp }) => {
                this.dirs = dirs.into_iter().map(|Dir { path, entries }| (path, entries)).collect();
                this.stamp = Some(stamp);
                this.error = None;
            }
            Err(e) if this.error.as_ref() != Some(&e) => this.error = Some(e),
            _ => return,
        }
        cx.notify();
    })
    .map_err(drop)
}

impl Render for TreePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = Arc::new(self.lines());
        let this = cx.weak_entity();
        let input = self.edit.as_ref().map(|e| e.input.clone());
        let wrong = self.edit.as_ref().and_then(|e| e.error.clone()).or(self.error.clone());
        let list = uniform_list("cay", lines.len(), move |range, _, _| {
            range
                .map(|i| {
                    let line = &lines[i];
                    if let Some(input) = input.clone().filter(|_| line.typing) {
                        let (yes, no) = (this.clone(), this.clone());
                        return tree_input(input, line.depth, line.entry.dir)
                            .key_context("Rename")
                            .on_action(move |_: &Confirm, _, cx| {
                                drop(yes.update(cx, |t, cx| t.finish(true, cx)))
                            })
                            .on_action(move |_: &Cancel, _, cx| {
                                drop(no.update(cx, |t, cx| t.finish(false, cx)))
                            })
                            .into_any_element();
                    }
                    let (go, put, menu) = (this.clone(), this.clone(), this.clone());
                    let (path, dir) = (line.path.clone(), line.entry.dir);
                    let (insert, about) = (line.path.clone(), line.path.clone());
                    let group = SharedString::from(format!("dong-{i}"));
                    let folder = dir.then_some(line.open);
                    tree_row(
                        ("muc-cay", i),
                        line.entry.name.clone(),
                        line.depth,
                        folder,
                        line.entry.ignored,
                        line.mark,
                    )
                    .group(group.clone())
                    .child(
                        icon_button(format!("chen-{i}"), icon::TERMINAL, "Gõ đường dẫn này vào terminal")
                            .size(px(18.))
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = put.update(cx, |_, cx| cx.emit(TreeEvent::Insert(insert.clone())));
                            }),
                    )
                    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                        cx.stop_propagation();
                        let event = TreeEvent::Menu { path: about.clone(), dir, at: e.position };
                        let _ = menu.update(cx, |_, cx| cx.emit(event));
                    })
                    .on_click(move |_, _, cx| {
                        let path = path.clone();
                        let _ = go.update(cx, |this, cx| {
                            if dir { this.toggle(path, cx) } else { cx.emit(TreeEvent::Open(path)) }
                        });
                    })
                    .into_any_element()
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .size_full()
        .px_1();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(34.))
                    .pl_3()
                    .pr_2()
                    .flex()
                    .items_center()
                    .child(note("Thư mục").flex_1().text_xs())
                    .child(
                        icon_button("file-moi", icon::NOTE, "File mới").on_click(
                            cx.listener(|this, _, w, cx| this.start_new(String::new(), false, w, cx)),
                        ),
                    )
                    .child(
                        icon_button("thu-muc-moi", icon::FOLDER_NEW, "Thư mục mới").on_click(
                            cx.listener(|this, _, w, cx| this.start_new(String::new(), true, w, cx)),
                        ),
                    )
                    .when(!self.open.is_empty(), |d| {
                        d.child(icon_button("gap-het", icon::UP, "Gập hết").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.open.clear();
                                cx.emit(TreeEvent::Opened(BTreeSet::new()));
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        icon_button("dong-cay", icon::CLOSE, "Đóng cây thư mục")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TreeEvent::Close))),
                    ),
            )
            .children(wrong.map(|e| error(e).px_3().pb_1().text_xs()))
            .child(div().flex_1().min_h_0().child(list))
            .children(self.gone.clone().map(|(path, _)| {
                let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                div()
                    .flex_none()
                    .px_3()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .border_t_1()
                    .border_color(tokens::line())
                    .child(div().flex_1().min_w_0().truncate().child(format!("Đã xoá {name}")))
                    .child(
                        chip("lay-lai", "Lấy lại", false)
                            .flex_none()
                            .text_color(tokens::accent())
                            .on_click(cx.listener(|this, _, _, cx| this.bring_back(cx))),
                    )
                    .child(quiet_icon_button("dong-tin", icon::CLOSE).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.gone = None;
                            cx.notify();
                        },
                    )))
            }))
    }
}
