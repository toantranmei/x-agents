//! Xem trước một file: Markdown, ảnh, chữ thường; video thì mở bằng trình phát của máy.

use crate::ask::{Whole, ask, read_file, rest};
use crate::code::{Code, file_colors};
use crate::launcher;
use crate::markdown::{self, Block};
use crate::root::{Copy, SelectAll};
use crate::syntax;
use crate::ui::atoms::*;
use crate::ui::molecules::{CodeInks, Prose, Touch, part, unpart};
use crate::ui::organisms::code_view::{CodeMenu, CodeView};
use crate::ui::pick::Pick;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::scope::{machine_of_path, plain};
use x_agents_lang::t;

pub enum FileEvent {
    /// Bấm liên kết tới file khác.
    Open(PathBuf),
    /// Tải về rồi mà vẫn không mở được, hoặc lỗi khác cần báo.
    Say(String),
    /// Bấm chuột phải vào mã.
    Menu(CodeMenu),
}

enum Content {
    Note(String),
    Markdown(Arc<Vec<Block>>),
    Text,
    Picture(Arc<Image>),
    Video(Option<Arc<Image>>),
    Other,
    Failed(String),
}

pub struct FilePane {
    pub focus: FocusHandle,
    pub path: PathBuf,
    client: Arc<Client>,
    content: Content,
    stamp: Option<u64>,
    images: HashMap<String, Arc<Image>>,
    inks: CodeInks,
    /// Xem mã nguồn Markdown thay vì bản đã dựng.
    source: bool,
    pub visible: bool,
    /// Mã nguồn; với Markdown là bản chưa dựng.
    code: Entity<CodeView>,
    /// Dòng cần tới ngay khi file mở xong.
    wanted: Option<u32>,
    list: ListState,
    pick: Pick,
    _watch: Task<()>,
    _menu: Subscription,
}

impl EventEmitter<FileEvent> for FilePane {}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Markdown,
    Picture(ImageFormat),
    Video,
    Unknown,
}

fn sort(path: &Path) -> Sort {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    match end.as_str() {
        "md" | "markdown" | "mdx" => Sort::Markdown,
        "png" => Sort::Picture(ImageFormat::Png),
        "jpg" | "jpeg" => Sort::Picture(ImageFormat::Jpeg),
        "webp" => Sort::Picture(ImageFormat::Webp),
        "gif" => Sort::Picture(ImageFormat::Gif),
        "svg" => Sort::Picture(ImageFormat::Svg),
        "bmp" => Sort::Picture(ImageFormat::Bmp),
        "ico" => Sort::Picture(ImageFormat::Ico),
        "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi" | "mp3" | "wav" | "m4a" => Sort::Video,
        _ => Sort::Unknown,
    }
}

/// Nội dung đã xử lý xong, chỉ còn việc đưa lên màn hình.
enum Ready {
    Picture(Arc<Image>),
    Markdown { blocks: Vec<Block>, inks: CodeInks, code: Code },
    Text(Code),
    Empty,
    Other,
}

/// Phần nặng: tách khối, tô màu. Chạy ở luồng nền.
fn digest(bytes: Vec<u8>, sort: Sort, path: &Path) -> (Ready, Option<String>) {
    if let Sort::Picture(format) = sort {
        return (Ready::Picture(Arc::new(Image::from_bytes(format, bytes))), None);
    }
    let Ok(text) = String::from_utf8(bytes) else { return (Ready::Other, None) };
    if text.trim().is_empty() {
        return (Ready::Empty, None);
    }
    if text.contains('\0') {
        return (Ready::Other, None);
    }
    let code = Code::file(&text, path);
    if sort != Sort::Markdown {
        // Chưa tô kỹ thì trả lại chữ để làm tiếp sau khi đã hiện.
        let rest = (code.is_rough() && syntax::of_path(path).is_some()).then_some(text);
        return (Ready::Text(code), rest);
    }
    let blocks = markdown::parse(&text);
    let mut inks = CodeInks::new();
    for (name, code) in blocks.iter().flat_map(Block::codes) {
        if let Some(found) = syntax::of_name(name).and_then(|grammar| syntax::flat(grammar, code)) {
            inks.insert(code.to_owned(), found);
        }
    }
    (Ready::Markdown { blocks, inks, code }, None)
}

async fn show(
    this: &WeakEntity<FilePane>,
    whole: Whole,
    sort: Sort,
    path: PathBuf,
    cx: &mut AsyncApp,
) -> Result<()> {
    let (Whole { bytes, stamp }, of) = (whole, path.clone());
    let (ready, rest) = cx.background_spawn(async move { digest(bytes, sort, &of) }).await;
    this.update(cx, |this, cx| this.loaded(stamp, ready, cx))?;
    let Some(text) = rest else { return Ok(()) };
    if let Some(colors) = cx.background_spawn(async move { file_colors(&text, &path) }).await {
        this.update(cx, |this, cx| this.code.update(cx, |code, cx| code.refine(colors, cx)))?;
    }
    Ok(())
}

const MOST_TEXT: u64 = 4 * 1024 * 1024;
const MOST_PICTURE: u64 = 64 * 1024 * 1024;
const MOST_DOWNLOAD: u64 = 1024 * 1024 * 1024;

impl FilePane {
    pub fn new(path: PathBuf, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let Ok(work) = this.update(cx, |this, _| this.visible.then(|| this.next_read())) else {
                    return;
                };
                if let Some((client, path, stamp, sort)) = work {
                    let most = if matches!(sort, Sort::Picture(_)) { MOST_PICTURE } else { MOST_TEXT };
                    if sort == Sort::Video {
                        let _ = this.update(cx, |this, cx| this.show_video(cx));
                    } else {
                        let read = read_file(&client, &path, stamp, most, |_, _| {}).await;
                        let shown = match read {
                            Ok(None) => Ok(()),
                            Err(why) => this.update(cx, |this, cx| this.failed(why, cx)),
                            Ok(Some(whole)) => show(&this, whole, sort, path, cx).await,
                        };
                        if shown.is_err() {
                            return;
                        }
                    }
                }
                // File đang được agent sửa thì bản xem trước tự theo kịp.
                rest(Duration::from_millis(1200), cx).await;
            }
        });
        let code = cx.new(|cx| CodeView::new(false, cx));
        let menu = cx.subscribe(&code, |_, _, menu: &CodeMenu, cx| cx.emit(FileEvent::Menu(menu.clone())));
        Self {
            focus: cx.focus_handle(),
            path,
            client,
            content: Content::Note(t!("Opening…").into()),
            stamp: None,
            images: HashMap::new(),
            inks: CodeInks::new(),
            source: false,
            visible: true,
            code,
            wanted: None,
            // Chỉ dựng các khối gần chỗ đang xem, nên tài liệu dài vẫn cuộn mượt.
            list: ListState::new(0, ListAlignment::Top, gpui::px(600.)),
            pick: Pick::default(),
            _watch: watch,
            _menu: menu,
        }
    }

    fn next_read(&self) -> (Arc<Client>, PathBuf, Option<u64>, Sort) {
        (self.client.clone(), self.path.clone(), self.stamp, sort(&self.path))
    }

    fn loaded(&mut self, stamp: u64, ready: Ready, cx: &mut Context<Self>) {
        self.stamp = Some(stamp);
        self.content = match ready {
            Ready::Picture(image) => Content::Picture(image),
            Ready::Empty => Content::Note(t!("Empty file.").into()),
            Ready::Other => Content::Other,
            Ready::Text(code) => {
                self.show_code(code, cx);
                Content::Text
            }
            Ready::Markdown { blocks, inks, code } => {
                self.load_images(&blocks, cx);
                // File vừa đổi thì vẫn đứng ở chỗ đang đọc.
                let top = self.list.logical_scroll_top();
                self.list.reset(blocks.len());
                self.list.scroll_to(top);
                self.pick.clear();
                self.inks = inks;
                self.show_code(code, cx);
                Content::Markdown(Arc::new(blocks))
            }
        };
        cx.notify();
    }

    fn failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.stamp = None;
        self.content = Content::Failed(why);
        cx.notify();
    }

    fn load_images(&mut self, blocks: &[Block], cx: &mut Context<Self>) {
        fn collect(blocks: &[Block], out: &mut Vec<String>) {
            for block in blocks {
                match block {
                    Block::Image(path, _) => out.push(path.clone()),
                    Block::Item(_, _, inside) | Block::Quote(inside) => collect(inside, out),
                    _ => {}
                }
            }
        }
        let mut wanted = Vec::new();
        collect(blocks, &mut wanted);
        for name in wanted {
            // Ảnh trên mạng thì không tự tải: mở một ghi chú không nên gọi ra ngoài.
            let (Sort::Picture(format), false) = (sort(Path::new(&name)), name.contains("://")) else {
                continue;
            };
            let (client, path) = (self.client.clone(), self.near(&name));
            cx.spawn(async move |this, cx| {
                if let Ok(Some(whole)) = read_file(&client, &path, None, MOST_PICTURE, |_, _| {}).await {
                    let image = Arc::new(Image::from_bytes(format, whole.bytes));
                    let _ = this.update(cx, |this, cx| {
                        this.images.insert(name, image);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// Đường dẫn viết trong file này, tính từ thư mục của nó.
    fn near(&self, name: &str) -> PathBuf {
        let name = name.split(['#', '?']).next().unwrap_or(name).replace("%20", " ");
        self.path.parent().unwrap_or(Path::new("/")).join(name)
    }

    fn follow(&mut self, url: &str, cx: &mut Context<Self>) {
        if url.contains("://") || url.starts_with("mailto:") {
            cx.open_url(url);
        } else if let Some(name) = url.strip_prefix('#') {
            let Content::Markdown(blocks) = &self.content else { return };
            if let Some(at) = blocks.iter().position(|b| b.anchor().as_deref() == Some(name)) {
                self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: gpui::px(0.) });
                cx.notify();
            }
        } else {
            cx.emit(FileEvent::Open(self.near(url)));
        }
    }

    fn show_code(&mut self, ready: Code, cx: &mut Context<Self>) {
        let wanted = self.wanted.take();
        self.source |= wanted.is_some();
        self.code.update(cx, |code, cx| {
            code.show(ready, cx);
            if let Some(line) = wanted {
                code.go_to(line, cx);
            }
        });
    }

    /// Tới dòng này; file chưa mở xong thì nhớ lại để làm sau.
    pub fn go_to(&mut self, line: u32, cx: &mut Context<Self>) {
        if self.stamp.is_none() {
            self.wanted = Some(line);
            return;
        }
        self.source = true;
        self.code.update(cx, |code, cx| code.go_to(line, cx));
        cx.notify();
    }

    /// Tìm chữ làm việc trên mã nguồn, nên đang xem bản dựng thì chuyển sang.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.content, Content::Text | Content::Markdown(_)) {
            self.source = true;
            self.code.update(cx, |code, cx| code.open_find(window, cx));
            cx.notify();
        }
    }

    fn touched(&mut self, touch: Touch, window: &mut Window, cx: &mut Context<Self>) {
        match touch {
            Touch::Press(id, at, text, clicks, extend) => {
                window.focus(&self.focus, cx);
                self.pick.press(id, at, &text, clicks, extend);
            }
            Touch::Drag(id, at) => {
                if !self.pick.drag(id, at) {
                    return;
                }
            }
            Touch::Link(url) => return self.follow(&url, cx),
            Touch::Copy(code) => return cx.write_to_clipboard(ClipboardItem::new_string(code)),
        }
        cx.notify();
    }

    /// Chữ đang bôi trong bản dựng, mỗi đoạn một dòng.
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let Content::Markdown(blocks) = &self.content else { return };
        let ((first, _), (last, _)) = self.pick.ends();
        let mut parts = Vec::new();
        for (i, block) in blocks.iter().enumerate().take(unpart(last).0 + 1).skip(unpart(first).0) {
            let mut texts = Vec::new();
            block.texts(&mut texts);
            for (n, text) in texts.into_iter().enumerate() {
                parts.extend(self.pick.on(part(i, n), text.len()).map(|range| &text[range]));
            }
        }
        if !parts.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(parts.join("\n")));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let Content::Markdown(blocks) = &self.content else { return };
        self.pick.set((0, 0), (part(blocks.len(), 0), 0));
        cx.notify();
    }

    fn show_video(&mut self, cx: &mut Context<Self>) {
        if matches!(self.content, Content::Video(_)) {
            return;
        }
        self.content = Content::Video(None);
        cx.notify();
        // Hình đại diện chỉ làm được khi file nằm ở máy này.
        if machine_of_path(&self.path) != 0 {
            return;
        }
        let path = self.path.clone();
        let making = cx.background_spawn(async move { launcher::thumbnail(&path) });
        cx.spawn(async move |this, cx| {
            if let Some(bytes) = making.await {
                let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
                let _ = this.update(cx, |this, cx| {
                    this.content = Content::Video(Some(image));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Mở bằng app mặc định của máy này; file ở máy khác thì tải về trước.
    fn open_outside(&mut self, cx: &mut Context<Self>) {
        if machine_of_path(&self.path) == 0 {
            return cx.open_with_system(&crate::launcher::native(&self.path));
        }
        let (client, path) = (self.client.clone(), self.path.clone());
        cx.spawn(async move |this, cx| {
            let say = |text: String, cx: &mut AsyncApp| {
                let _ = this.update(cx, |_, cx| cx.emit(FileEvent::Say(text)));
            };
            let name = path.file_name().unwrap_or_default().to_owned();
            say(t!("Downloading {} to this machine…", name.to_string_lossy()), cx);
            let read = read_file(&client, &path, None, MOST_DOWNLOAD, |_, _| {}).await;
            let saved = match read {
                Ok(Some(whole)) => {
                    let dir = std::env::temp_dir().join("x-agents");
                    let to = dir.join(name);
                    let write = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&to, whole.bytes));
                    write.map(|()| to).map_err(|e| e.to_string())
                }
                Ok(None) => return,
                Err(e) => Err(e),
            };
            match saved {
                Ok(to) => {
                    say(t!("Downloaded {}", to.display()), cx);
                    let _ = this.update(cx, |_, cx| cx.open_with_system(&crate::launcher::native(&to)));
                }
                Err(e) => say(e, cx),
            }
        })
        .detach();
    }
}

impl Render for FilePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let middle = || div().size_full().flex().flex_col().items_center().justify_center().gap_4();
        let mark = matches!(self.content, Content::Markdown(_));
        let body = match &self.content {
            Content::Note(text) => middle().child(note(text.clone())).into_any_element(),
            Content::Failed(why) => middle().child(error(why.clone())).into_any_element(),
            Content::Other => middle()
                .child(note(t!("This type of file cannot be previewed.")))
                .child(
                    button("mo-ngoai", t!("Open in the default app"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                )
                .into_any_element(),
            Content::Text => self.code.clone().into_any_element(),
            Content::Markdown(_) if self.source => self.code.clone().into_any_element(),
            Content::Markdown(blocks) => {
                let (blocks, count) = (blocks.clone(), blocks.len());
                let render = cx.processor(move |this: &mut Self, i: usize, _, cx| {
                    let owner = cx.weak_entity();
                    let on_touch = Rc::new(move |touch: Touch, window: &mut Window, cx: &mut App| {
                        let _ = owner.update(cx, |this, cx| this.touched(touch, window, cx));
                    });
                    let body =
                        Prose::new(i, &this.images, &this.inks, &this.pick, on_touch).block(&blocks[i]);
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .when(i == 0, |d| d.pt_5())
                        .when(i + 1 == count, |d| d.pb_5())
                        .child(div().w_full().max_w(px(760.)).px_6().pb_3().child(body))
                        .into_any_element()
                });
                div()
                    .size_full()
                    .text_size(text_px(14.))
                    .line_height(relative(1.6))
                    .child(list(self.list.clone(), render).size_full())
                    .into_any_element()
            }
            Content::Picture(image) => middle()
                .p_4()
                .child(img(image.clone()).max_w_full().max_h_full().object_fit(ObjectFit::ScaleDown))
                .into_any_element(),
            Content::Video(thumb) => middle()
                .p_4()
                .children(
                    thumb
                        .clone()
                        .map(|t| img(t).max_w(px(720.)).max_h(px(420.)).object_fit(ObjectFit::Contain)),
                )
                .child(
                    button("phat", t!("Play in the system player"), Some(tokens::accent()))
                        .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                )
                .into_any_element(),
        };
        let _ = window;
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // Mã nguồn tự lo phần bôi chép của nó.
            .when(mark && !self.source, |d| {
                d.key_context("Code")
                    .on_action(cx.listener(Self::copy))
                    .on_action(cx.listener(Self::select_all))
            })
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.pick.release()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.pick.release()))
            .child(
                div()
                    .flex_none()
                    .h(px(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tokens::line())
                    .child(
                        note(plain(&self.path).display().to_string()).flex_1().min_w_0().truncate().text_xs(),
                    )
                    .when(mark, |d| {
                        d.child(
                            chip(
                                "ma-nguon",
                                if self.source { t!("View formatted") } else { t!("View source") },
                                false,
                            )
                            .text_xs()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.source = !this.source;
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        icon_button("mo-app", icon::EXTERNAL, t!("Open in the default app"))
                            .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// File có thật ở máy đó không; dùng khi bấm vào một đường dẫn trong terminal.
pub async fn exists(client: &Arc<Client>, path: &Path) -> bool {
    let request =
        x_agents_core::proto::Request::FileRead { path: path.to_owned(), from: 1 << 40, unless: None };
    ask(client, request).await.is_ok()
}
