//! Xem trước một file: Markdown, ảnh, chữ thường; video thì mở bằng trình phát của máy.

use crate::ask::{Whole, ask, bring, paced, read_file, rest};
use crate::clean::bytes;
use crate::code::{Code, file_colors};
use crate::launcher;
use crate::markdown::{self, Block};
use crate::office;
use crate::plugins::{self, OFFICE, Plugins};
use crate::root::{Confirm, Copy, SelectAll};
use crate::syntax;
use crate::ui::atoms::*;
use crate::ui::molecules::{CodeInks, Prose, Touch, coming_card, coming_line, part, unpart};
use crate::ui::organisms::book_view::BookView;
use crate::ui::organisms::code_view::{CodeMenu, CodeView};
use crate::ui::organisms::table_view::{Sheet, TableView};
use crate::ui::pick::Pick;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::scope::{machine_of_path, plain};
use x_agents_lang::t;
use x_agents_view::notebook;
use x_agents_view::pdf::{Book, Trouble};

pub enum FileEvent {
    /// Bấm liên kết tới file khác.
    Open(PathBuf),
    /// Tải về rồi mà vẫn không mở được, hoặc lỗi khác cần báo.
    Say(String),
    /// Tải tới đâu rồi, cho tin đang hiện chữ này.
    Far(String, (u64, u64)),
    /// Xem trang này trong trình duyệt.
    Preview(PathBuf),
    /// Bấm chuột phải vào mã.
    Menu(CodeMenu),
}

enum Content {
    /// Tab đã mở, nội dung còn đang tới.
    Coming,
    Note(String),
    Markdown(Arc<Vec<Block>>),
    Text,
    Picture(Arc<Image>),
    /// Hình vẽ từ chữ, nên xem được cả chữ gốc: SVG, Mermaid.
    Drawing(Arc<Image>),
    Table(Entity<TableView>),
    /// Các trang tính của một file Excel, và đang xem trang nào.
    Workbook(Vec<Leaf>, usize),
    /// Phải cài plugin Office mới xem được.
    NeedsOffice,
    /// Không xem được ở đây, và vì sao; vẫn mở được bằng app khác.
    Stuck(String),
    Book(Entity<BookView>),
    Video(Option<Arc<Image>>),
    /// PDF có mật khẩu: file đã đọc, ô để gõ, và lần vừa rồi có sai không.
    Locked {
        bytes: Vec<u8>,
        input: Entity<TextInput>,
        wrong: bool,
    },
    Other,
    Failed(String),
}

impl Content {
    /// Có bản đã dựng và có cả mã nguồn để đổi qua lại.
    fn has_source(&self) -> bool {
        matches!(self, Self::Markdown(_) | Self::Drawing(_) | Self::Table(_))
    }
}

#[derive(Clone)]
struct Leaf {
    name: SharedString,
    view: Entity<TableView>,
    /// Trang quá lớn nên chỉ có phần đầu.
    cut: bool,
}

pub struct FilePane {
    pub focus: FocusHandle,
    pub path: PathBuf,
    client: Arc<Client>,
    content: Content,
    stamp: Option<u64>,
    images: HashMap<String, Arc<Image>>,
    /// Ảnh trong tài liệu còn đang tải.
    awaited: HashMap<String, Option<(u64, u64)>>,
    inks: CodeInks,
    /// Xem mã nguồn thay vì bản đã dựng.
    source: bool,
    /// Vì sao không dựng được, nên đang hiện mã nguồn.
    trouble: Option<String>,
    /// Mật khẩu vừa gõ cho PDF này. Chỉ nhớ khi tab còn mở, không ghi ra đâu cả.
    password: String,
    /// Bảng quá dài nên không có mã nguồn để xem.
    bare: bool,
    /// Phóng to ảnh; 1 là vừa khung.
    zoom: f32,
    pub visible: bool,
    /// Mã nguồn; với Markdown là bản chưa dựng.
    code: Entity<CodeView>,
    /// Dòng cần tới ngay khi file mở xong.
    wanted: Option<u32>,
    list: ListState,
    pick: Pick,
    /// Đã về bao nhiêu trên cả thảy bao nhiêu byte, của lần mở đầu tiên.
    far: Option<(u64, u64)>,
    /// File ở máy này mở xong tức thì: đừng nháy thanh tải lên rồi tắt ngay.
    slow: bool,
    _watch: Task<()>,
    _menu: Subscription,
}

impl EventEmitter<FileEvent> for FilePane {}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Markdown,
    Notebook,
    Diagram,
    /// Cột cách nhau bằng tab, không phải dấu phẩy.
    Table(bool),
    Office(office::Kind),
    Book,
    Picture(ImageFormat),
    Avif,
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
        "avif" => Sort::Avif,
        "svg" => Sort::Picture(ImageFormat::Svg),
        "bmp" => Sort::Picture(ImageFormat::Bmp),
        "ico" => Sort::Picture(ImageFormat::Ico),
        "ipynb" => Sort::Notebook,
        "mmd" | "mermaid" => Sort::Diagram,
        "csv" => Sort::Table(false),
        "tsv" | "tab" => Sort::Table(true),
        "pdf" => Sort::Book,
        "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi" | "mp3" | "wav" | "m4a" | "aac" | "ogg" | "oga"
        | "opus" | "flac" => Sort::Video,
        end => office::kind(end).map_or(Sort::Unknown, Sort::Office),
    }
}

/// Loại mà trình duyệt phát được ngay trong app; còn lại phải nhờ trình phát của máy.
fn plays_here(path: &Path) -> bool {
    let kind = crate::serve::kind(path);
    kind.starts_with("video/") || kind.starts_with("audio/")
}

type Pictures = Vec<(String, Arc<Image>)>;

/// Nội dung đã xử lý xong, chỉ còn việc đưa lên màn hình.
enum Ready {
    Picture(Arc<Image>),
    Drawing {
        image: Arc<Image>,
        code: Code,
    },
    Table {
        sheet: Sheet,
        code: Option<Code>,
    },
    Book(Book),
    Workbook(Vec<office::Page>),
    Stuck(String),
    Markdown {
        blocks: Vec<Block>,
        pictures: Pictures,
        inks: CodeInks,
        code: Code,
    },
    /// Chữ, và lý do phải hiện chữ thay vì bản dựng.
    Text(Code, Option<String>),
    /// Cần mật khẩu mới mở được.
    Locked(Vec<u8>),
    Empty,
    Other,
}

/// Phần nặng: tách khối, tô màu. Chạy ở luồng nền.
fn digest(
    bytes: Vec<u8>,
    sort: Sort,
    path: &Path,
    password: &str,
    office: Option<Command>,
) -> (Ready, Option<String>) {
    match sort {
        Sort::Office(kind) => {
            let Some(tool) = office else { return (Ready::Other, None) };
            let made = office::turn(tool, path, bytes).and_then(|made| match kind {
                office::Kind::Tables => office::tables(&made).map(Ready::Workbook),
                office::Kind::Pages => {
                    Book::open(made, "").map(Ready::Book).map_err(|_| office::Trouble::Broken(String::new()))
                }
            });
            let ready = made.unwrap_or_else(|why| {
                Ready::Stuck(match why {
                    office::Trouble::Locked => t!("This file is locked with a password.").into(),
                    office::Trouble::Broken(why) if why.is_empty() => {
                        t!("This file could not be read.").into()
                    }
                    office::Trouble::Broken(why) => t!("This file could not be read: {why}"),
                })
            });
            return (ready, None);
        }
        Sort::Picture(format) if format != ImageFormat::Svg => {
            return (Ready::Picture(Arc::new(Image::from_bytes(format, bytes))), None);
        }
        Sort::Avif => {
            return match picture(sort, bytes) {
                Some(image) => (Ready::Picture(image), None),
                None => (Ready::Other, None),
            };
        }
        Sort::Book => {
            let kept = bytes.clone();
            return match Book::open(bytes, password) {
                Ok(book) => (Ready::Book(book), None),
                Err(Trouble::Locked) => (Ready::Locked(kept), None),
                Err(Trouble::Broken) => (Ready::Other, None),
            };
        }
        _ => {}
    }
    let Ok(text) = String::from_utf8(bytes) else { return (Ready::Other, None) };
    if text.trim().is_empty() {
        return (Ready::Empty, None);
    }
    if text.contains('\0') {
        return (Ready::Other, None);
    }
    if let Sort::Table(tabs) = sort {
        // Bảng quá dài thì chỉ có bảng: tô cả mấy chục MB chữ thì chậm mà không ai đọc.
        let code = (text.len() as u64 <= MOST_TEXT).then(|| Code::file(&text, path));
        if let Some(sheet) = Sheet::read(&text, tabs) {
            return (Ready::Table { sheet, code }, None);
        }
    }
    let code = Code::file(&text, path);
    let mut trouble = None;
    let mut pictures = Pictures::new();
    let mut prose = (sort == Sort::Markdown).then(|| text.clone());
    match sort {
        Sort::Picture(_) => {
            let image = Arc::new(Image::from_bytes(ImageFormat::Svg, text.into_bytes()));
            return (Ready::Drawing { image, code }, None);
        }
        Sort::Diagram => match diagram(&text) {
            Ok(image) => return (Ready::Drawing { image, code }, None),
            Err(why) => trouble = Some(t!("The diagram could not be drawn: {why}")),
        },
        Sort::Notebook => match notebook::read(&text) {
            Ok((found, drawn)) => {
                prose = Some(found);
                pictures.extend(drawn.into_iter().map(|p| {
                    let format = match p.kind {
                        notebook::Kind::Png => ImageFormat::Png,
                        notebook::Kind::Jpeg => ImageFormat::Jpeg,
                        notebook::Kind::Svg => ImageFormat::Svg,
                    };
                    (p.name, Arc::new(Image::from_bytes(format, p.bytes)))
                }));
            }
            Err(why) => trouble = Some(t!("The notebook could not be read: {why}")),
        },
        _ => {}
    }
    let Some(prose) = prose else {
        // Chưa tô kỹ thì trả lại chữ để làm tiếp sau khi đã hiện.
        let rest = (code.is_rough() && syntax::of_path(path).is_some()).then_some(text);
        return (Ready::Text(code, trouble), rest);
    };
    let mut blocks = markdown::parse(&prose);
    draw_diagrams(&mut blocks, &mut pictures);
    let mut inks = CodeInks::new();
    for (name, code) in blocks.iter().flat_map(Block::codes) {
        if let Some(found) = syntax::of_name(name).and_then(|grammar| syntax::flat(grammar, code)) {
            inks.insert(code.to_owned(), found);
        }
    }
    (Ready::Markdown { blocks, pictures, inks, code }, None)
}

fn diagram(text: &str) -> Result<Arc<Image>, String> {
    x_agents_view::diagram(text).map(|svg| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())))
}

/// Ảnh ở dạng app vẽ được.
fn picture(sort: Sort, bytes: Vec<u8>) -> Option<Arc<Image>> {
    let (format, bytes) = match sort {
        Sort::Picture(format) => (format, bytes),
        Sort::Avif => (ImageFormat::Png, x_agents_view::avif(&bytes).ok()?),
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// Khối ```mermaid trong tài liệu thành hình. Vẽ không được thì để nguyên chữ.
fn draw_diagrams(blocks: &mut [Block], pictures: &mut Pictures) {
    for block in blocks {
        match block {
            Block::Code(name, code) if name.eq_ignore_ascii_case("mermaid") => {
                if let Ok(image) = diagram(code) {
                    let name = format!("mermaid:{}", pictures.len());
                    pictures.push((name.clone(), image));
                    *block = Block::Image(name, String::new());
                }
            }
            Block::Item(_, _, inside) | Block::Quote(inside) => draw_diagrams(inside, pictures),
            _ => {}
        }
    }
}

async fn show(
    this: &WeakEntity<FilePane>,
    whole: Whole,
    sort: Sort,
    path: PathBuf,
    cx: &mut AsyncApp,
) -> Result<()> {
    let (Whole { bytes, stamp }, of) = (whole, path.clone());
    let (password, office) = this.read_with(cx, |this, cx| {
        let office = matches!(sort, Sort::Office(_)).then(|| plugins::command(OFFICE, cx)).flatten();
        (this.password.clone(), office)
    })?;
    let (ready, rest) = cx.background_spawn(async move { digest(bytes, sort, &of, &password, office) }).await;
    this.update(cx, |this, cx| this.loaded(stamp, ready, cx))?;
    let Some(text) = rest else { return Ok(()) };
    if let Some(colors) = cx.background_spawn(async move { file_colors(&text, &path) }).await {
        this.update(cx, |this, cx| this.code.update(cx, |code, cx| code.refine(colors, cx)))?;
    }
    Ok(())
}

const MOST_TEXT: u64 = 4 * 1024 * 1024;
const MOST_PICTURE: u64 = 64 * 1024 * 1024;

fn most(sort: Sort) -> u64 {
    match sort {
        Sort::Picture(_) | Sort::Avif | Sort::Book | Sort::Office(_) => MOST_PICTURE,
        Sort::Table(_) | Sort::Notebook => 32 * 1024 * 1024,
        _ => MOST_TEXT,
    }
}

impl FilePane {
    pub fn new(path: PathBuf, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let Ok(work) = this.update(cx, |this, _| this.visible.then(|| this.next_read())) else {
                    return;
                };
                if let Some((client, path, stamp, sort)) = work {
                    let most = most(sort);
                    let ready = this.update(cx, |this, cx| this.has_office(sort, cx));
                    if sort == Sort::Video {
                        let _ = this.update(cx, |this, cx| this.show_video(cx));
                    } else if ready.unwrap_or(false) {
                        let tell = paced(|got, whole| {
                            let _ = this.update(cx, |this, cx| this.coming(got, whole, cx));
                        });
                        let read = read_file(&client, &path, stamp, most, tell).await;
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
        let far_away = machine_of_path(&path) != 0;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.slow = true;
                cx.notify();
            });
        })
        .detach();
        let code = cx.new(|cx| CodeView::new(false, cx));
        let menu = cx.subscribe(&code, |_, _, menu: &CodeMenu, cx| cx.emit(FileEvent::Menu(menu.clone())));
        Self {
            focus: cx.focus_handle(),
            path,
            client,
            content: Content::Coming,
            stamp: None,
            images: HashMap::new(),
            awaited: HashMap::new(),
            inks: CodeInks::new(),
            source: false,
            trouble: None,
            password: String::new(),
            bare: false,
            zoom: 1.,
            visible: true,
            code,
            wanted: None,
            // Chỉ dựng các khối gần chỗ đang xem, nên tài liệu dài vẫn cuộn mượt.
            list: ListState::new(0, ListAlignment::Top, gpui::px(600.)),
            pick: Pick::default(),
            far: None,
            slow: far_away,
            _watch: watch,
            _menu: menu,
        }
    }

    fn next_read(&self) -> (Arc<Client>, PathBuf, Option<u64>, Sort) {
        (self.client.clone(), self.path.clone(), self.stamp, sort(&self.path))
    }

    /// File Office cần plugin: chưa cài thì mời cài, khỏi tải file về làm gì.
    fn has_office(&mut self, sort: Sort, cx: &mut Context<Self>) -> bool {
        if !matches!(sort, Sort::Office(_)) || plugins::has(OFFICE, cx) {
            return true;
        }
        if matches!(self.content, Content::Coming) {
            self.content = Content::NeedsOffice;
            cx.notify();
        }
        false
    }

    /// Đang hiện bản cũ thì cứ để yên, chỉ lần mở đầu mới cần cho thấy.
    fn coming(&mut self, got: u64, whole: u64, cx: &mut Context<Self>) {
        if matches!(self.content, Content::Coming) {
            self.far = Some((got, whole));
            cx.notify();
        }
    }

    fn loaded(&mut self, stamp: u64, ready: Ready, cx: &mut Context<Self>) {
        self.stamp = Some(stamp);
        self.trouble = None;
        self.content = match ready {
            Ready::Locked(bytes) => self.locked(bytes, cx),
            Ready::Drawing { image, code } => {
                self.show_code(code, cx);
                Content::Drawing(image)
            }
            Ready::Table { sheet, code } => {
                self.source &= code.is_some();
                self.bare = code.is_none();
                code.into_iter().for_each(|code| self.show_code(code, cx));
                match &self.content {
                    Content::Table(view) => {
                        view.update(cx, |v, cx| v.show(sheet, cx));
                        Content::Table(view.clone())
                    }
                    _ => Content::Table(cx.new(|cx| TableView::new(sheet, cx))),
                }
            }
            Ready::Book(book) => match &self.content {
                Content::Book(view) => {
                    view.update(cx, |v, cx| v.show(book, cx));
                    Content::Book(view.clone())
                }
                _ => {
                    let view = cx.new(|cx| BookView::new(book, cx));
                    cx.subscribe(&view, |_, _, menu: &CodeMenu, cx| cx.emit(FileEvent::Menu(menu.clone())))
                        .detach();
                    Content::Book(view)
                }
            },
            Ready::Workbook(pages) => {
                let (old, at) = match &self.content {
                    Content::Workbook(leaves, at) => (leaves.clone(), *at),
                    _ => (Vec::new(), 0),
                };
                let leaves: Vec<_> = pages
                    .into_iter()
                    .map(|(name, sheet, cut)| {
                        let name = SharedString::from(name);
                        // Trang cũ thì giữ khung cũ, để vẫn đứng ở chỗ đang xem.
                        let view = match old.iter().find(|l| l.name == name) {
                            Some(leaf) => {
                                leaf.view.update(cx, |v, cx| v.show(sheet, cx));
                                leaf.view.clone()
                            }
                            None => cx.new(|cx| TableView::new(sheet, cx)),
                        };
                        Leaf { name, view, cut }
                    })
                    .collect();
                let at = at.min(leaves.len().saturating_sub(1));
                Content::Workbook(leaves, at)
            }
            Ready::Stuck(why) => Content::Stuck(why),
            Ready::Picture(image) => Content::Picture(image),
            Ready::Empty => Content::Note(t!("Empty file.").into()),
            Ready::Other => Content::Other,
            Ready::Text(code, trouble) => {
                self.trouble = trouble;
                self.show_code(code, cx);
                Content::Text
            }
            Ready::Markdown { blocks, pictures, inks, code } => {
                self.images.extend(pictures);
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

    /// Hỏi mật khẩu. Vừa thử mà vẫn khoá thì giữ ô đang gõ và báo sai.
    fn locked(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) -> Content {
        let tried = !std::mem::take(&mut self.password).is_empty();
        let input = match &self.content {
            Content::Locked { input, .. } => input.clone(),
            _ => cx.new(|cx| TextInput::new(t!("Password"), cx).hidden()),
        };
        if tried {
            input.update(cx, |i, cx| i.select_all(cx));
        }
        Content::Locked { bytes, input, wrong: tried }
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let Content::Locked { bytes, input, .. } = &self.content else { return };
        self.password = input.read(cx).text().to_owned();
        if self.password.is_empty() {
            return;
        }
        let (whole, path) =
            (Whole { bytes: bytes.clone(), stamp: self.stamp.unwrap_or_default() }, self.path.clone());
        cx.spawn(async move |this, cx| show(&this, whole, Sort::Book, path, cx).await).detach();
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
            let sort = sort(Path::new(&name));
            if !matches!(sort, Sort::Picture(_) | Sort::Avif) || name.contains("://") {
                continue;
            }
            let (client, path) = (self.client.clone(), self.near(&name));
            if machine_of_path(&path) != 0 && !self.images.contains_key(&name) {
                self.awaited.insert(name.clone(), None);
            }
            cx.spawn(async move |this, cx| {
                let tell = paced(|got, whole| {
                    let _ = this.update(cx, |this: &mut Self, cx| {
                        if let Some(far) = this.awaited.get_mut(&name) {
                            *far = Some((got, whole));
                            cx.notify();
                        }
                    });
                });
                let image = match read_file(&client, &path, None, MOST_PICTURE, tell).await {
                    Ok(Some(whole)) => cx.background_spawn(async move { picture(sort, whole.bytes) }).await,
                    _ => None,
                };
                let _ = this.update(cx, |this, cx| {
                    this.awaited.remove(&name);
                    this.images.extend(image.map(|image| (name, image)));
                    cx.notify();
                });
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

    /// Phóng ảnh hoặc PDF đang xem; loại khác thì trả về `false` để chữ to lên.
    pub fn zoom_by(&mut self, by: i8, cx: &mut Context<Self>) -> bool {
        match &self.content {
            Content::Book(view) => view.update(cx, |v, cx| v.zoom_by(by, cx)),
            Content::Picture(_) | Content::Drawing(_) if !self.source => {
                self.zoom = if by == 0 { 1. } else { (self.zoom * 1.25f32.powi(by.into())).clamp(1., 8.) };
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    /// Tìm chữ làm việc trên mã nguồn, nên đang xem bản dựng thì chuyển sang.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Content::Book(view) = &self.content {
            return view.update(cx, |v, cx| v.open_find(window, cx));
        }
        if let Content::Workbook(leaves, at) = &self.content {
            return leaves[*at].view.update(cx, |v, cx| v.open_find(window, cx));
        }
        if let Content::Table(view) = &self.content
            && (self.bare || !self.source)
        {
            return view.update(cx, |v, cx| v.open_find(window, cx));
        }
        if matches!(self.content, Content::Text) || self.content.has_source() && !self.bare {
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
            let emit = |event: FileEvent, cx: &mut AsyncApp| {
                let _ = this.update(cx, |_, cx| cx.emit(event));
            };
            let say = |text: String, cx: &mut AsyncApp| {
                emit(FileEvent::Say(text), cx);
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let text = t!("Downloading {name} to this machine…");
            say(text.clone(), cx);
            let to = std::env::temp_dir().join("x-agents");
            let tell = |got, whole| emit(FileEvent::Far(text.clone(), (got, whole)), cx);
            let saved = bring(&client, &path, &to, true, tell).await;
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

impl FilePane {
    /// Mời cài plugin Office ngay tại chỗ.
    fn invitation(&self, cx: &mut Context<Self>) -> Div {
        let own = cx.global::<Plugins>();
        let offer = own.offers.iter().find(|o| o.id == OFFICE);
        let size = offer.map(|o| own.to_fetch(o));
        let doing = own.doing.get(OFFICE).cloned();
        let act = match (size, super::plugins::plugin_progress(OFFICE, cx)) {
            (_, Some(progress)) => progress,
            (Some(size), None) => {
                button("cai-office", t!("Install ({})", bytes(size)), Some(tokens::accent()))
                    .on_click(|_, _, cx| plugins::bring(OFFICE, cx))
                    .into_any_element()
            }
            // Chưa lấy được danh sách plugin.
            (None, None) => button("hoi-lai", t!("Look for the plugin again"), None)
                .on_click(|_, _, cx| plugins::look(cx))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .px_4()
            .child(strong(t!("Word, Excel and PowerPoint files open with the Office plugin")))
            .child(note(t!("It runs on this machine and only while opening a file. You do not need Office.")))
            .when(size.is_none(), |d| {
                d.child(
                    note(t!("The plugin list could not be loaded. Check the internet connection.")).text_xs(),
                )
            })
            .child(
                div().flex().flex_wrap().items_center().justify_center().gap_2().child(act).child(
                    button("mo-ngoai", t!("Open in the default app"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                ),
            )
            .children(match doing {
                Some(plugins::Doing::Failed(why)) => Some(error(why).text_xs()),
                _ => None,
            })
    }

    /// Bảng của trang đang xem, dưới là tên các trang như Excel.
    fn workbook(&self, leaves: &[Leaf], at: usize, cx: &mut Context<Self>) -> Div {
        let tabs = leaves.iter().enumerate().map(|(i, leaf)| {
            chip(("trang", i), leaf.name.clone(), i == at).flex_none().text_xs().on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Content::Workbook(_, at) = &mut this.content {
                        *at = i;
                    }
                    cx.notify();
                },
            ))
        });
        let leaf = &leaves[at];
        div().size_full().flex().flex_col().child(div().flex_1().min_h_0().child(leaf.view.clone())).child(
            div()
                .id("cac-trang")
                .flex_none()
                .h(px(34.))
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .overflow_x_scroll()
                .border_t_1()
                .border_color(tokens::line())
                .children(tabs)
                .when(leaf.cut, |d| {
                    d.child(note(t!("Too large to show in full, this is the first part.")).text_xs())
                }),
        )
    }
}

impl Render for FilePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Ô mật khẩu vừa hiện: gõ được luôn, không phải bấm vào.
        if let Content::Locked { input, .. } = &self.content
            && self.focus.is_focused(window)
        {
            window.focus(&input.read(cx).focus.clone(), cx);
        }
        let middle = || div().size_full().flex().flex_col().items_center().justify_center().gap_4();
        let mark = self.content.has_source() && !self.bare;
        let zoom = self.zoom;
        // Vừa khung thì thu lại cho đủ, phóng to thì cuộn để xem từng chỗ.
        let shown = |image: &Arc<Image>, paper: bool| {
            let sheet = div().when(paper, |d| d.bg(gpui::white()).rounded(tokens::radius()).p_4());
            if zoom <= 1. {
                let mut image = img(image.clone());
                // Ảnh lớn giải nén mất một lúc: giữ bản nhỏ cho tới khi có bản đủ, đừng để trống.
                if let Some(small) = crate::pictures::glimpse(&self.path) {
                    image = image.with_loading(move || {
                        img(small.clone()).size_full().object_fit(ObjectFit::ScaleDown).into_any_element()
                    });
                }
                let image = image.max_w_full().max_h_full().object_fit(ObjectFit::ScaleDown);
                let sheet = sheet.max_w_full().max_h_full().flex().justify_center();
                return middle().p_4().child(sheet.child(image)).into_any_element();
            }
            let image = img(image.clone()).w_full().object_fit(ObjectFit::Contain);
            let whole = div().id("phong-to").size_full().overflow_scroll();
            whole.child(sheet.flex_none().w(relative(zoom)).child(image)).into_any_element()
        };
        let body = match &self.content {
            Content::Coming => match crate::pictures::glimpse(&self.path) {
                // Ảnh đã có bản nhỏ trong terminal: hiện luôn, bản đủ tới thì thay vào.
                Some(image) => div()
                    .size_full()
                    .relative()
                    .child(
                        middle()
                            .p_4()
                            .child(img(image).max_w_full().max_h_full().object_fit(ObjectFit::ScaleDown)),
                    )
                    .when(self.slow, |d| d.child(coming_card(self.far)))
                    .into_any_element(),
                None => {
                    let name = self.path.file_name().unwrap_or_default().to_string_lossy();
                    let about = || strong(t!("Opening {name}…")).max_w_full().truncate();
                    middle()
                        .px_4()
                        .when(self.slow, |d| d.child(about()).child(coming_line(self.far)))
                        .into_any_element()
                }
            },
            Content::Note(text) => middle().child(note(text.clone())).into_any_element(),
            Content::Failed(why) => middle().child(error(why.clone())).into_any_element(),
            Content::Other => middle()
                .child(note(t!("This type of file cannot be previewed.")))
                .child(
                    button("mo-ngoai", t!("Open in the default app"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                )
                .into_any_element(),
            Content::Stuck(why) => middle()
                .px_4()
                .child(note(why.clone()))
                .child(
                    button("mo-ngoai", t!("Open in the default app"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                )
                .into_any_element(),
            Content::NeedsOffice => self.invitation(cx).into_any_element(),
            Content::Workbook(leaves, at) => self.workbook(leaves, *at, cx).into_any_element(),
            Content::Text => self.code.clone().into_any_element(),
            _ if mark && self.source => self.code.clone().into_any_element(),
            Content::Table(view) => view.clone().into_any_element(),
            Content::Book(view) => view.clone().into_any_element(),
            Content::Locked { input, wrong, .. } => middle()
                .px_4()
                .key_context("Rename")
                .on_action(cx.listener(|this, _: &Confirm, _, cx| this.unlock(cx)))
                .child(glyph(icon::LOCK, tokens::dim()).size(px(28.)))
                .child(strong(t!("This PDF is locked with a password")))
                .child(div().w(px(260.)).max_w_full().child(input.clone()))
                .when(*wrong, |d| d.child(error(t!("Wrong password, try again."))))
                .child(
                    button("mo-khoa", t!("Unlock"), Some(tokens::accent()))
                        .on_click(cx.listener(|this, _, _, cx| this.unlock(cx))),
                )
                .into_any_element(),
            Content::Markdown(blocks) => {
                let (blocks, count) = (blocks.clone(), blocks.len());
                let render = cx.processor(move |this: &mut Self, i: usize, _, cx| {
                    let owner = cx.weak_entity();
                    let on_touch = Rc::new(move |touch: Touch, window: &mut Window, cx: &mut App| {
                        let _ = owner.update(cx, |this, cx| this.touched(touch, window, cx));
                    });
                    let body = Prose::new(i, &this.images, &this.inks, &this.pick, on_touch)
                        .coming(&this.awaited)
                        .block(&blocks[i]);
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
            Content::Picture(image) => shown(image, false),
            // Sơ đồ vẽ nét tối, nên cần nền giấy trắng.
            Content::Drawing(image) => shown(image, sort(&self.path) == Sort::Diagram),
            Content::Video(thumb) => middle()
                .p_4()
                .children(
                    thumb
                        .clone()
                        .map(|t| img(t).max_w(px(720.)).max_h(px(420.)).object_fit(ObjectFit::Contain)),
                )
                .child({
                    let here = plays_here(&self.path);
                    let outside = (!here).then(tokens::accent);
                    div()
                        .flex()
                        .gap_2()
                        .when(here, |d| {
                            d.child(button("phat-o-day", t!("Play here"), Some(tokens::accent())).on_click(
                                cx.listener(|this, _, _, cx| cx.emit(FileEvent::Preview(this.path.clone()))),
                            ))
                        })
                        .child(
                            button("phat", t!("Play in the system player"), outside)
                                .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                        )
                })
                .into_any_element(),
        };
        let _ = window;
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // Mã nguồn tự lo phần bôi chép của nó.
            .when(matches!(self.content, Content::Markdown(_)) && !self.source, |d| {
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
                        note(match x_agents_core::pictures::is_kept(&self.path) {
                            true => t!("Picture from the terminal").to_owned(),
                            false => plain(&self.path).display().to_string(),
                        })
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs(),
                    )
                    .when(matches!(self.content, Content::Picture(_) | Content::Drawing(_)), |d| {
                        if mark && self.source {
                            return d;
                        }
                        let step = |id: &'static str,
                                    sign: SharedString,
                                    to: Option<f32>,
                                    cx: &mut Context<Self>| {
                            chip(id, sign, false).text_xs().on_click(cx.listener(move |this, _, _, cx| {
                                this.zoom = to.map_or(1., |by| (this.zoom * by).clamp(1., 8.));
                                cx.notify();
                            }))
                        };
                        let now = if zoom <= 1. {
                            t!("Fit").to_owned()
                        } else {
                            format!("{} %", (zoom * 100.).round())
                        };
                        d.child(step("nho", "−".into(), Some(1. / 1.4), cx))
                            .child(step("vua", now.into(), None, cx))
                            .child(step("to", "+".into(), Some(1.4), cx))
                    })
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
                    .when(crate::root::is_page(&self.path), |d| {
                        d.child(chip("xem-trang", t!("Preview the page"), false).text_xs().on_click(
                            cx.listener(|this, _, _, cx| cx.emit(FileEvent::Preview(this.path.clone()))),
                        ))
                    })
                    .child(
                        icon_button("mo-app", icon::EXTERNAL, t!("Open in the default app"))
                            .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
                    ),
            )
            .children(self.trouble.as_ref().map(|why| {
                div()
                    .flex_none()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(tokens::line())
                    .child(error(why.clone()))
            }))
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// File có thật ở máy đó không; dùng khi bấm vào một đường dẫn trong terminal.
pub async fn exists(client: &Arc<Client>, path: &Path) -> bool {
    let request = x_agents_core::proto::Request::FileRead {
        path: path.to_owned(),
        from: 1 << 40,
        unless: None,
        most: None,
        within: None,
    };
    ask(client, request).await.is_ok()
}
