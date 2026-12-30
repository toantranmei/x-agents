//! Một ô terminal: giữ bản sao màn hình, vẽ nó, nhận phím, chuột và bộ gõ.

use crate::guess::Guess;
use crate::keys;
use crate::links::{self, Click, How, Link, Row, Strip, Target};
use crate::pictures::{self, Look};
use crate::theme;
use crate::ui::atoms::Hint;
use crate::ui::atoms::{button, floating};
use crate::ui::tokens;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point as Spot, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::{TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_core::client::Client;
use x_agents_core::files::Spot as FileSpot;
use x_agents_core::pictures::Picture;
use x_agents_core::pictures::marks::{self, MARK, Mark};
use x_agents_core::proto::{Request, TermId};
use x_agents_core::scope::machine_of_term;
use x_agents_core::screen::{HISTORY, Screen, Size as GridSize, palette};
use x_agents_lang::t;

const PAD: Pixels = px(6.);
/// Thu nhỏ hơn nữa thì không đọc được.
const SMALLEST: Pixels = px(5.);

pub enum TermEvent {
    /// Người dùng bấm phím trong một terminal đã kết thúc.
    Dismiss,
    /// Bấm vào một liên kết hoặc đường dẫn.
    Link { at: Point<Pixels>, target: Target, how: How },
    /// Bấm chuột phải: chỗ bấm, và liên kết dưới con trỏ.
    Menu { at: Point<Pixels>, link: Option<Target> },
    /// Thả file vào đây.
    Files(Vec<PathBuf>),
    /// Dán ảnh mà chương trình bên trong không tự đọc được từ clipboard.
    Picture(Image),
    /// Đưa mọi terminal về vừa khung trên máy này.
    FitAll,
}

/// Số cột và hàng vừa khung, và cỡ một ô tính bằng điểm ảnh thật.
type Fit = (GridSize, (u16, u16));

/// Đổi cỡ liên tục thì chương trình bên trong vẽ lại không kịp, và để lại nhiều bản cũ trong phần đã cuộn.
const STILL: Duration = Duration::from_millis(120);
/// Quá chừng này mà cỡ chưa đổi thì coi như không giành được.
const CLAIM_WITHIN: Duration = Duration::from_millis(1500);

thread_local! {
    /// Các terminal đang theo cỡ của một cửa sổ khác.
    static ELSEWHERE: RefCell<HashSet<TermId>> = RefCell::default();
}

pub struct TermView {
    pub id: TermId,
    pub focus: FocusHandle,
    client: Arc<Client>,
    screen: Screen,
    font_size: f32,
    /// Cỡ vừa khung vừa xin daemon, để không xin lặp lại mỗi lần vẽ.
    asked: Option<Fit>,
    /// Khung còn đang đổi cỡ: đợi nó đứng yên rồi mới xin.
    settling: Option<Fit>,
    /// Lần cuối thấy khung đổi cỡ.
    moved: Option<Instant>,
    /// Vừa giành cỡ, đang đợi daemon đổi.
    claiming: Option<Instant>,
    /// Vừa nối lại: màn hình mới đang tải về đây, trong lúc đó vẫn hiện màn hình cũ.
    coming: Option<Coming>,
    /// Chữ bộ gõ đang ghép, chưa gửi đi.
    marked: String,
    exited: bool,
    reported_focus: bool,
    selecting: bool,
    pressed: Option<u8>,
    last_cell: (usize, usize),
    wheel: f32,
    spin: Spin,
    metrics: Metrics,
    find: Option<Finding>,
    /// Chữ vừa gõ mà máy ở xa chưa kịp dội lại.
    guess: Guess,
    /// Đang hẹn giờ bỏ phần đoán đã quá lâu.
    checking: Option<Task<()>>,
    /// Chỗ làm việc của terminal này, để tìm file mà chữ trong đó nhắc tới.
    place: PathBuf,
    /// Ô chuột đang đứng, và liên kết ở đó.
    pointer: Option<(usize, usize, bool)>,
    hover: Option<Link>,
    /// Chữ vừa đổi, nên liên kết dưới chuột phải tìm lại.
    stale: bool,
    held: Option<Held>,
    /// Đường dẫn nào có thật, theo câu trả lời gần đây.
    known: HashMap<Vec<String>, (Instant, Known)>,
    /// Ảnh của những ô đánh dấu, theo số ảnh và chỗ đặt.
    pictures: HashMap<(u32, u32), Picture>,
    _subscriptions: Vec<Subscription>,
}

struct Coming {
    screen: Screen,
    /// Đã có chữ nào tới chưa.
    fed: bool,
    _wait: Task<()>,
}

/// Đã bấm xuống một liên kết. Thả ra tại chỗ là mở nó; kéo đi thì là bôi chữ, hoặc là việc của chương trình bên trong.
struct Held {
    event: MouseDownEvent,
    link: Link,
    how: How,
    /// Đã thả, đang chờ biết đường dẫn có thật không.
    released: bool,
}

/// Kéo quá mức này thì không còn là bấm.
const SLIP: f32 = 4.;

#[derive(Clone)]
enum Known {
    Asking,
    Yes(FileSpot),
    No,
    /// Máy ở xa còn dùng bản cũ, không trả lời được.
    Unsure,
}

struct Finding {
    regex: RegexSearch,
    /// Chỗ khớp đang đứng.
    at: Option<Match>,
}

#[derive(Clone, Copy)]
struct Metrics {
    bounds: Bounds<Pixels>,
    cell: Size<Pixels>,
}

impl EventEmitter<TermEvent> for TermView {}

fn mods(m: &Modifiers) -> keys::Mods {
    keys::Mods { shift: m.shift, alt: m.alt, ctrl: m.control, cmd: m.platform }
}

impl TermView {
    pub fn new(
        (id, place): (TermId, PathBuf),
        grid: (u16, u16),
        exited: bool,
        font_size: f32,
        client: Arc<Client>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.on_focus(&focus, window, |this, window, cx| this.report_focus(window, cx)),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.marked.clear();
                this.report_focus(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| this.report_focus(window, cx)),
        ];
        client.call_then(Request::TermAttach { term: id }, |_| {});
        Self {
            id,
            focus,
            client,
            screen: Screen::new(GridSize::new(grid.0, grid.1), HISTORY),
            font_size,
            asked: None,
            settling: None,
            moved: None,
            claiming: None,
            coming: None,
            marked: String::new(),
            exited,
            reported_focus: false,
            selecting: false,
            pressed: None,
            last_cell: (0, 0),
            wheel: 0.,
            spin: Spin::default(),
            metrics: Metrics { bounds: Bounds::default(), cell: size(px(8.), px(16.)) },
            find: None,
            guess: Guess::default(),
            checking: None,
            place,
            pointer: None,
            hover: None,
            stale: false,
            held: None,
            known: HashMap::new(),
            pictures: HashMap::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if let Some(coming) = &mut self.coming {
            coming.screen.feed(bytes);
            coming.fed = true;
            return;
        }
        // Câu trả lời cho chương trình do daemon lo, ở đây chỉ cần hình.
        self.screen.feed(bytes);
        self.stale = true;
        self.guess.seen(&self.screen, Instant::now());
        cx.notify();
    }

    pub fn add_pictures(&mut self, new: Vec<Picture>, cx: &mut Context<Self>) {
        self.pictures.extend(new.into_iter().map(|p| ((p.id, p.placement), p)));
        cx.notify();
    }

    fn picture(&self, id: u32, placement: u32) -> Option<&Picture> {
        // Chương trình không nói chỗ đặt nào thì chỗ nào của ảnh đó cũng được.
        let any = || self.pictures.values().find(|p| p.id == id);
        self.pictures.get(&(id, placement)).or_else(any)
    }

    /// Mảnh ảnh trong một ô: ảnh nào, hàng và cột nào của nó.
    fn mark_at(&self, at: Spot) -> Option<(Mark, u32, u16, u16)> {
        let row = &self.screen.term().grid()[at.line];
        let mut left = None;
        // Ô không ghi đủ hàng, cột thì phải đếm từ ô gần nhất bên trái có ghi.
        let from = (0..=at.column.0).rev().take_while(|&c| row[Column(c)].c == MARK).last()?;
        for col in from..=at.column.0 {
            let mark = marks::read(&row[Column(col)])?;
            let (id, r, c) = mark.after(left);
            left = Some((Mark { id, ..mark }, r, c));
        }
        left.map(|(mark, r, c)| (mark, mark.id, r, c))
    }

    /// Vừa nối lại: daemon coi đây là người mới, nên xin lại cả màn hình. Tải xong mới thay, và vẫn đứng ở chỗ đang đọc.
    pub fn rejoin(&mut self, (cols, rows): (u16, u16), exited: bool, cx: &mut Context<Self>) {
        self.exited = exited;
        let (tx, rx) = async_channel::bounded(1);
        self.client.call_then(Request::TermAttach { term: self.id }, move |r| {
            let _ = tx.try_send(r.is_ok());
        });
        let wait = cx.spawn(async move |this, cx| {
            if rx.recv().await != Ok(true) {
                return;
            }
            // Câu trả lời đi đường tắt, nên chữ có thể còn nằm trong hàng chờ của cửa sổ.
            for _ in 0..40 {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let done = this.update(cx, |this, cx| {
                    let fed = this.coming.as_ref().is_some_and(|c| c.fed);
                    if fed {
                        this.arrived(cx);
                    }
                    fed
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| this.arrived(cx));
        });
        let screen = Screen::new(GridSize::new(cols, rows), HISTORY);
        self.coming = Some(Coming { screen, fed: false, _wait: wait });
        // Không giành cỡ: trong lúc đứt có thể đã có người dùng ở máy khác.
        if let Some(fit) = self.asked {
            self.ask(fit, false, cx);
        }
    }

    fn arrived(&mut self, cx: &mut Context<Self>) {
        let Some(coming) = self.coming.take() else { return };
        // Đang đọc phần trên thì đứng ở đúng dòng đó: trong lúc đứt có thêm chữ mới, nên đếm từ dòng đầu chứ
        // đừng đếm từ cuối.
        let old = self.screen.term().grid();
        let (up, above) = (old.display_offset(), old.history_size() - old.display_offset());
        self.screen = coming.screen;
        let far = self.screen.term().grid().history_size().saturating_sub(above);
        if up > 0 {
            self.screen.term_mut().scroll_display(Scroll::Delta(far as i32));
        }
        self.stale = true;
        self.guess.clear();
        self.note_elsewhere(cx);
        cx.notify();
    }

    pub fn reset(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        if let Some(coming) = &mut self.coming {
            coming.screen = Screen::new(GridSize::new(cols, rows), HISTORY);
            return;
        }
        self.screen = Screen::new(GridSize::new(cols, rows), HISTORY);
        self.stale = true;
        self.guess.clear();
        cx.notify();
    }

    pub fn resized(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        if let Some(coming) = &mut self.coming {
            return coming.screen.resize(GridSize::new(cols, rows));
        }
        if self.screen.size() != GridSize::new(cols, rows) {
            self.screen.resize(GridSize::new(cols, rows));
            self.stale = true;
            self.guess.clear();
        }
        if self.asked.is_some_and(|(fit, _)| fit == self.screen.size()) {
            self.claiming = None;
        }
        self.note_elsewhere(cx);
        cx.notify();
    }

    /// Terminal đang theo cỡ của một cửa sổ khác chứ không vừa khung này.
    fn is_elsewhere(&self) -> bool {
        !self.exited
            && self.settling.is_none()
            && self.claiming.is_none()
            && self.asked.is_some_and(|(fit, _)| fit != self.screen.size())
    }

    fn note_elsewhere(&self, cx: &mut Context<Self>) {
        let there = self.is_elsewhere();
        let changed =
            ELSEWHERE.with_borrow_mut(|e| if there { e.insert(self.id) } else { e.remove(&self.id) });
        if changed {
            // Nút "Vừa khung tất cả" ở các ô khác hiện hay ẩn theo số này.
            cx.refresh_windows();
        }
    }

    /// Xin cỡ vừa khung. `claim`: người dùng đang ở đây, nên giành cỡ dù cửa sổ khác đang giữ.
    fn ask(&mut self, (fit, cell): Fit, claim: bool, cx: &mut Context<Self>) {
        let own = self.asked.is_some_and(|(had, _)| had == self.screen.size());
        (self.asked, self.settling) = (Some((fit, cell)), None);
        let (cols, rows) = (fit.cols, fit.rows);
        let request = Request::TermResize { term: self.id, cols, rows, cell: Some(cell), claim };
        self.client.call_then(request, |_| {});
        // Đang giữ cỡ mà khung đổi thì cỡ mới sắp tới: đợi, chứ đừng coi như của cửa sổ khác mà thu chữ lại.
        if (claim || own) && self.screen.size() != fit {
            self.claiming = Some(Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CLAIM_WITHIN).await;
                let _ = this.update(cx, |this, cx| {
                    if this.claiming.take_if(|at| at.elapsed() >= CLAIM_WITHIN).is_some() {
                        this.note_elsewhere(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.note_elsewhere(cx);
    }

    /// Đưa terminal về vừa khung này, nếu nó đang theo cỡ của cửa sổ khác.
    pub fn fit_here(&mut self, cx: &mut Context<Self>) {
        if let Some(fit) = self.asked.filter(|_| self.is_elsewhere()) {
            self.ask(fit, true, cx);
            cx.notify();
        }
    }

    /// Khung vừa đo được một cỡ khác lần xin trước.
    fn measured(&mut self, fit: Fit, active: bool, cx: &mut Context<Self>) {
        if self.asked == Some(fit) {
            self.settling = None;
            return;
        }
        if self.asked.is_none() {
            return self.ask(fit, active, cx);
        }
        // Đang bôi chọn mà chữ chạy sang dòng khác thì hỏng vùng chọn.
        if self.settling == Some(fit) || self.selecting {
            return;
        }
        // Khung đang yên mà đổi cỡ thì thường là chia ô, đổi một lần rồi thôi: xin ngay. Đổi liên tiếp là đang kéo mép
        // cửa sổ, khi đó mới đợi, kẻo agent vẽ lại cả chục lần.
        let calm = self.moved.replace(Instant::now()).is_none_or(|at| at.elapsed() > STILL * 3);
        if calm {
            return self.ask(fit, active, cx);
        }
        self.settling = Some(fit);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STILL).await;
            let _ = this.update(cx, |this, cx| {
                if this.settling == Some(fit) {
                    this.ask(fit, active, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn set_exited(&mut self, cx: &mut Context<Self>) {
        self.exited = true;
        cx.notify();
    }

    /// Chỗ của terminal trong cửa sổ, ở lần vẽ gần nhất.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.metrics.bounds
    }

    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.font_size = size;
        cx.notify();
    }

    /// Tìm chữ (không phải biểu thức), bắt đầu từ dưới lên vì thứ vừa in ra ở dưới cùng.
    pub fn find(&mut self, text: &str, cx: &mut Context<Self>) {
        let escaped: String = text
            .chars()
            .flat_map(|c| ("\\.+*?()|[]{}^$#&-~/".contains(c)).then_some('\\').into_iter().chain([c]))
            .collect();
        self.find = (!text.is_empty())
            .then(|| RegexSearch::new(&escaped).ok())
            .flatten()
            .map(|regex| Finding { regex, at: None });
        self.find_step(true, cx);
    }

    /// Tới chỗ khớp kế tiếp, về phía cũ hơn hoặc mới hơn; hết thì vòng lại.
    pub fn find_step(&mut self, older: bool, cx: &mut Context<Self>) {
        if let Some(finding) = &mut self.find {
            let term = self.screen.term_mut();
            let (direction, side) =
                if older { (Direction::Left, Side::Left) } else { (Direction::Right, Side::Right) };
            let last = Spot::new(term.bottommost_line(), term.last_column());
            let from = match &finding.at {
                Some(at) if older => at.start().sub(term, Boundary::None, 1),
                Some(at) => at.end().add(term, Boundary::None, 1),
                None => last,
            };
            finding.at = term.search_next(&mut finding.regex, from, direction, side, None);
            if let Some(at) = &finding.at {
                let spot = *at.start();
                term.scroll_to_point(spot);
            }
        }
        cx.notify();
    }

    pub fn find_failed(&self) -> bool {
        self.find.as_ref().is_some_and(|f| f.at.is_none())
    }

    fn mode(&self) -> TermMode {
        *self.screen.term().mode()
    }

    fn send(&self, bytes: Vec<u8>) {
        // Mất kết nối thì cửa sổ chính tự báo và nối lại.
        let _ = self.client.input(self.id, bytes);
    }

    /// Gửi chữ người dùng gõ: về cuối màn hình và bỏ vùng chọn, như mọi terminal.
    fn typed(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.exited {
            return cx.emit(TermEvent::Dismiss);
        }
        // Đang đứt thì phím không tới được đâu: đứng yên, thẻ phía trên đã nói rồi.
        if self.client.is_lost() {
            return;
        }
        // Gõ ở máy nào thì terminal vừa khung máy đó.
        self.fit_here(cx);
        self.screen.term_mut().selection = None;
        self.screen.term_mut().scroll_display(Scroll::Bottom);
        if machine_of_term(self.id) != 0 {
            self.guess(&bytes, cx);
        }
        self.send(bytes);
        cx.notify();
    }

    /// Máy ở xa: đoán trước chữ sẽ dội lại, và tự bỏ nếu chờ mãi không thấy.
    fn guess(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.guess.typed(bytes, &self.screen, Instant::now());
        if !self.guess.is_waiting() || self.checking.is_some() {
            return;
        }
        self.checking = Some(cx.spawn(async move |this, cx| {
            let going = |this: &mut Self, cx: &mut Context<Self>| {
                if this.guess.expire(Instant::now()) {
                    cx.notify();
                }
                let going = this.guess.is_waiting();
                if !going {
                    this.checking = None;
                }
                going
            };
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                if !matches!(this.update(cx, going), Ok(true)) {
                    return;
                }
            }
        }));
    }

    fn report_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window) && window.is_window_active();
        if focused != self.reported_focus {
            self.reported_focus = focused;
            if self.mode().contains(TermMode::FOCUS_IN_OUT) && !self.exited {
                self.send(if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
            }
        }
        cx.notify();
    }

    pub fn copy(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.screen.term().selection_to_string().filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(marks::strip(&text)));
        }
    }

    pub fn has_selection(&self) -> bool {
        self.screen.term().selection_to_string().is_some_and(|t| !t.is_empty())
    }

    /// Cả phần đã cuộn qua.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let term = self.screen.term_mut();
        let (start, end) = (term.topmost_line(), term.bottommost_line());
        let mut all = Selection::new(SelectionType::Simple, Spot::new(start, Column(0)), Side::Left);
        all.update(Spot::new(end, term.last_column()), Side::Right);
        term.selection = Some(all);
        cx.notify();
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        if let Some(text) = item.text().filter(|t| !t.is_empty()) {
            self.typed(keys::paste(&text, self.mode()), cx);
            return;
        }
        let image = item.into_entries().find_map(|e| match e {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        });
        match image {
            // Clipboard là của máy này, agent ở máy khác không đọc được. Claude trên Windows cũng không nhận Ctrl+V.
            Some(image) if cfg!(windows) || machine_of_term(self.id) != 0 => {
                cx.emit(TermEvent::Picture(image))
            }
            // Agent tự đọc ảnh trong clipboard khi nhận Ctrl+V.
            Some(_) => self.typed(vec![0x16], cx),
            None => {}
        }
    }

    /// Gõ hộ người dùng, không bấm Enter.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.typed(keys::paste(text, self.mode()), cx);
    }

    /// Như `insert`, không giành con trỏ.
    pub fn put(&mut self, text: &str, cx: &mut Context<Self>) {
        self.typed(keys::paste(text, self.mode()), cx);
    }

    fn drop_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.emit(TermEvent::Files(files.paths().to_vec()));
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Đang ghép chữ thì mọi phím thuộc về bộ gõ.
        if !self.marked.is_empty() {
            return;
        }
        let key = &event.keystroke;
        let m = mods(&key.modifiers);
        if !cfg!(target_os = "macos") {
            // Đóng cửa sổ và menu hệ thống là việc của Windows.
            if m.alt && !m.ctrl && matches!(key.key.as_str(), "f4" | "space") {
                return;
            }
            // Như Windows Terminal: đang bôi chữ thì Ctrl+C là chép, không thì vẫn là dừng lệnh. Ctrl+V là dán.
            if m.ctrl && !m.alt && !m.shift && !m.cmd {
                match key.key.as_str() {
                    "c" if self.has_selection() => {
                        self.copy(cx);
                        self.screen.term_mut().selection = None;
                        cx.notify();
                        return cx.stop_propagation();
                    }
                    "v" => {
                        self.paste(cx);
                        return cx.stop_propagation();
                    }
                    _ => {}
                }
            }
        }
        if let Some(bytes) = keys::encode(&key.key, m, self.mode(), cfg!(target_os = "macos")) {
            self.typed(bytes, cx);
            cx.stop_propagation();
        } else if event.is_held
            && !m.cmd
            && !m.ctrl
            && let Some(text) = &key.key_char
        {
            // macOS hiện bảng dấu khi giữ phím; trong terminal thì giữ phím phải lặp chữ.
            self.typed(text.clone().into_bytes(), cx);
            cx.stop_propagation();
        }
    }

    /// Ô dưới con trỏ chuột trong khung nhìn, và con trỏ ở nửa nào của ô.
    fn cell_at(&self, at: Point<Pixels>) -> (usize, usize, Side) {
        let Metrics { bounds, cell } = self.metrics;
        let size = self.screen.size();
        let x = f32::from((at.x - bounds.left() - PAD).max(px(0.))) / f32::from(cell.width);
        let y = f32::from((at.y - bounds.top() - PAD).max(px(0.))) / f32::from(cell.height);
        let col = (x as usize).min(size.cols as usize - 1);
        let side = if x - col as f32 > 0.5 { Side::Right } else { Side::Left };
        (col, (y as usize).min(size.rows as usize - 1), side)
    }

    fn spot(&self, col: usize, row: usize) -> Spot {
        viewport_to_point(self.screen.term().grid().display_offset(), Spot::new(row, Column(col)))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (col, row, _) = self.cell_at(event.position);
        let m = mods(&event.modifiers);
        // Lần bấm trước còn chờ câu trả lời thì thôi, người dùng đã làm việc khác.
        self.held = None;
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        // Chuột phải là menu của app; giữ Alt thì mới đưa cho chương trình (vim, htop…).
        if button == 2 && !m.alt {
            let link = self.link_at(self.spot(col, row)).and_then(|link| match self.sure(link, cx) {
                Sure::Yes(link) => Some(link.target),
                Sure::Wait(link) => Some(link.target).filter(likely),
                Sure::No => None,
            });
            return cx.emit(TermEvent::Menu { at: event.position, link });
        }
        if let Some(how) = self.how(event)
            && let Some(link) = self.link_at(self.spot(col, row))
            && let Sure::Yes(link) | Sure::Wait(link) = self.sure(link, cx)
        {
            self.held = Some(Held { event: event.clone(), link, how, released: false });
            return;
        }
        self.press(event, cx);
    }

    /// Cú bấm này muốn làm gì nếu trúng một liên kết. `None` là không liên quan tới liên kết.
    fn how(&self, event: &MouseDownEvent) -> Option<How> {
        let m = &event.modifiers;
        let held = if cfg!(target_os = "macos") { m.platform } else { m.control };
        match event.button {
            MouseButton::Left if held => Some(if m.shift { How::Other } else { How::Open }),
            MouseButton::Middle if !m.modified() => Some(How::Open),
            // Đang bôi chữ thì bấm là để bỏ bôi.
            MouseButton::Left if !m.modified() && event.click_count == 1 && !self.has_selection() => {
                match links::click() {
                    Click::Ask => Some(How::Ask),
                    Click::Open => Some(How::Open),
                    Click::Held => None,
                }
            }
            _ => None,
        }
    }

    /// Cú bấm không dành cho liên kết: đưa cho chương trình, hoặc bắt đầu bôi chữ.
    fn press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (col, row, side) = self.cell_at(event.position);
        let m = mods(&event.modifiers);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            _ => 2,
        };
        // Giữ Shift để chọn chữ ngay cả khi chương trình đang nhận chuột.
        if !m.shift
            && !self.exited
            && let Some(bytes) = keys::mouse(button, true, false, m, (col, row), self.mode())
        {
            self.pressed = Some(button);
            self.last_cell = (col, row);
            return self.send(bytes);
        }
        if button != 0 {
            return;
        }
        let spot = self.spot(col, row);
        let term = self.screen.term_mut();
        if m.shift
            && let Some(selection) = &mut term.selection
        {
            selection.update(spot, side);
        } else {
            let kind = match event.click_count {
                1 => SelectionType::Simple,
                2 => SelectionType::Semantic,
                _ => SelectionType::Lines,
            };
            term.selection = Some(Selection::new(kind, spot, side));
        }
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, inside: bool, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take_if(|h| !h.released && slipped(h.event.position, event.position)) {
            self.press(&held.event, cx);
        }
        let (col, row, side) = self.cell_at(event.position);
        let free = inside && self.held.is_none() && self.pressed.is_none() && !self.selecting;
        let open = if cfg!(target_os = "macos") { event.modifiers.platform } else { event.modifiers.control };
        let pointer = free.then_some((col, row, open));
        if pointer != self.pointer && self.held.is_none() {
            self.pointer = pointer;
            self.look_under(true, cx);
        }
        if self.held.is_some() {
            return;
        }
        if self.selecting {
            // Kéo ra ngoài mép thì cuộn theo.
            let top = self.metrics.bounds.top();
            let past = if event.position.y < top {
                1
            } else if event.position.y > self.metrics.bounds.bottom() {
                -1
            } else {
                0
            };
            self.screen.term_mut().scroll_display(Scroll::Delta(past));
            let spot = self.spot(col, row);
            if let Some(selection) = &mut self.screen.term_mut().selection {
                selection.update(spot, side);
            }
            cx.notify();
        } else if (self.pressed.is_some() || inside) && self.last_cell != (col, row) && !self.exited {
            self.last_cell = (col, row);
            let button = self.pressed.unwrap_or(3);
            if let Some(bytes) =
                keys::mouse(button, true, true, mods(&event.modifiers), (col, row), self.mode())
            {
                self.send(bytes);
            }
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(mut held) = self.held.take_if(|h| !h.released) {
            held.released = true;
            return self.let_go(held, cx);
        }
        if std::mem::take(&mut self.selecting) {
            let term = self.screen.term_mut();
            if term.selection.as_ref().is_some_and(Selection::is_empty) {
                term.selection = None;
            }
            cx.notify();
        }
        if let Some(button) = self.pressed.take() {
            let (col, row, _) = self.cell_at(event.position);
            if let Some(bytes) =
                keys::mouse(button, false, false, mods(&event.modifiers), (col, row), self.mode())
            {
                self.send(bytes);
            }
        }
    }

    /// Đã bấm rồi thả tại chỗ trên một liên kết.
    fn let_go(&mut self, held: Held, cx: &mut Context<Self>) {
        match self.sure(held.link.clone(), cx) {
            Sure::Yes(link) => {
                let at = held.event.position;
                // Bảng chọn sắp hiện: cất lời nhắc đi, tới khi chuột sang chỗ khác.
                self.hover = None;
                cx.emit(TermEvent::Link { at, target: link.target, how: held.how });
            }
            Sure::Wait(_) => self.held = Some(held),
            // Không phải file thật: cú bấm này vẫn là của chương trình bên trong.
            Sure::No => {
                self.press(&held.event, cx);
                let Held { event, .. } = held;
                let up = MouseUpEvent {
                    button: event.button,
                    position: event.position,
                    modifiers: event.modifiers,
                    click_count: event.click_count,
                };
                self.mouse_up(&up, cx);
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let program = self.mode().intersects(TermMode::MOUSE_MODE | TermMode::ALT_SCREEN);
        let taken = program && !event.modifiers.shift && !self.exited;
        let line = f32::from(self.metrics.cell.height);
        let rows = match (event.delta, taken) {
            (ScrollDelta::Pixels(d), true) => f32::from(d.y) / line,
            (ScrollDelta::Pixels(d), false) => f32::from(d.y) * SWIPE / line,
            (ScrollDelta::Lines(d), true) => self.spin.rows(d.y / NOTCH * NOTCH_LONG / line, Instant::now()),
            (ScrollDelta::Lines(d), false) => d.y / NOTCH * NOTCH_SHORT / line,
        } * links::pace();
        // Đổi chiều thì phần lẻ của chiều cũ không còn nghĩa gì.
        if rows * self.wheel < 0. {
            self.wheel = 0.;
        }
        self.wheel += rows;
        let lines = self.wheel.trunc();
        if lines == 0. {
            return;
        }
        self.wheel -= lines;
        let (up, count) = (lines > 0., lines.abs().min(100.) as usize);
        let mode = self.mode();
        let m = mods(&event.modifiers);
        if !m.shift && !self.exited {
            let (col, row, _) = self.cell_at(event.position);
            let button = if up { 64 } else { 65 };
            if let Some(bytes) = keys::mouse(button, true, false, m, (col, row), mode) {
                return self.send(bytes.repeat(count));
            }
            if mode.contains(TermMode::ALT_SCREEN) {
                if mode.contains(TermMode::ALTERNATE_SCROLL) {
                    let arrow =
                        keys::encode(if up { "up" } else { "down" }, keys::Mods::default(), mode, false);
                    self.send(arrow.unwrap_or_default().repeat(count));
                }
                return;
            }
        }
        self.screen.term_mut().scroll_display(Scroll::Delta(lines as i32));
        self.stale = true;
        cx.notify();
    }

    /// Tìm lại liên kết dưới chuột. `ask`: được hỏi xem file có thật không.
    fn look_under(&mut self, ask: bool, cx: &mut Context<Self>) {
        self.stale = false;
        let link = self.pointer.filter(|&(.., open)| open || links::click() != Click::Held);
        let link = link.and_then(|(col, row, _)| self.link_at(self.spot(col, row)));
        let link = link.and_then(|link| match if ask { self.sure(link, cx) } else { self.recall(link) } {
            Sure::Yes(link) => Some(link),
            _ => None,
        });
        if link != self.hover {
            self.hover = link;
            cx.notify();
        }
    }

    /// Đường dẫn này có thật không, theo những gì đã biết.
    fn recall(&self, mut link: Link) -> Sure {
        const FRESH: Duration = Duration::from_secs(10);
        let Target::File(place) = &mut link.target else { return Sure::Yes(link) };
        match self.known.get(&place.names()).filter(|(when, _)| when.elapsed() < FRESH) {
            Some((_, Known::Yes(spot))) => {
                place.spot = Some(spot.clone());
                Sure::Yes(link)
            }
            // Chương trình đã tự khai đây là liên kết thì bấm vào phải có gì đó xảy ra, dù chỉ là báo không thấy.
            Some((_, Known::No)) if !link.declared => Sure::No,
            Some((_, Known::Unsure)) if !likely(&link.target) => Sure::No,
            Some((_, Known::No | Known::Unsure)) => Sure::Yes(link),
            _ => Sure::Wait(link),
        }
    }

    /// Như `recall`, chưa biết thì hỏi.
    fn sure(&mut self, link: Link, cx: &mut Context<Self>) -> Sure {
        let answer = self.recall(link);
        let Sure::Wait(Link { target: Target::File(place), .. }) = &answer else { return answer };
        let names = place.names();
        let asking = |(when, known): &(Instant, Known)| {
            matches!(known, Known::Asking) && when.elapsed() < Duration::from_secs(5)
        };
        if self.known.get(&names).is_some_and(asking) {
            return answer;
        }
        if self.known.len() > 300 {
            self.known.clear();
        }
        self.known.insert(names.clone(), (Instant::now(), Known::Asking));
        let (client, id, home) = (self.client.clone(), self.id, self.place.clone());
        cx.spawn(async move |this, cx| {
            let known = match links::look(&client, id, home, names.clone()).await {
                Ok(Some(spot)) => Known::Yes(spot),
                Ok(None) => Known::No,
                Err(_) => Known::Unsure,
            };
            let _ = this.update(cx, |this, cx| {
                this.known.insert(names, (Instant::now(), known));
                this.look_under(false, cx);
                if let Some(held) = this.held.take_if(|h| h.released) {
                    this.let_go(held, cx);
                }
            });
        })
        .detach();
        answer
    }

    fn link_at(&self, at: Spot) -> Option<Link> {
        if let Some((mark, id, ..)) = self.mark_at(at) {
            let picture = self.picture(id, mark.placement)?.clone();
            return Some(Link {
                target: Target::Picture(Box::new(picture)),
                cells: Vec::new(),
                declared: true,
            });
        }
        let grid = self.screen.term().grid();
        let from = (at.line - links::FAR).max(grid.topmost_line());
        let to = (at.line + links::FAR).min(grid.bottommost_line());
        let row = (at.line.0 - from.0) as usize;
        let mut link = match grid[at].hyperlink().and_then(|h| Some((links::declared(h.uri())?, h))) {
            Some((target, own)) => {
                let lines = |all: &mut dyn Iterator<Item = i32>| -> Vec<Strip> {
                    let strips = all.map_while(|line| {
                        let same = |c: usize| grid[Line(line)][Column(c)].hyperlink().as_ref() == Some(&own);
                        let mut strips: Vec<Strip> = Vec::new();
                        for col in (0..grid.columns()).filter(|&c| same(c)) {
                            match strips.last_mut() {
                                Some((_, _, end)) if *end == col => *end += 1,
                                _ => strips.push(((line - from.0) as usize, col, col + 1)),
                            }
                        }
                        // Claude đóng liên kết sau dấu cách, gạch chân cả dấu cách thì thừa một ô.
                        for (_, start, end) in &mut strips {
                            while *end > *start + 1 && grid[Line(line)][Column(*end - 1)].c == ' ' {
                                *end -= 1;
                            }
                        }
                        (!strips.is_empty()).then_some(strips)
                    });
                    strips.flatten().collect()
                };
                let mut cells = lines(&mut (from.0..at.line.0).rev());
                cells.extend(lines(&mut (at.line.0..=to.0)));
                Link { target, cells, declared: true }
            }
            None => {
                let rows: Vec<Row> = (from.0..=to.0).map(|line| self.row(Line(line))).collect();
                links::at(&rows, row, at.column.0)?
            }
        };
        // Từ đây tính theo hàng đang nhìn thấy, phần đã cuộn khuất thì bỏ.
        let shift = from.0 + grid.display_offset() as i32;
        let seen = 0..grid.screen_lines() as i32;
        link.move_rows(|row| {
            usize::try_from(row as i32 + shift).ok().filter(|r| seen.contains(&(*r as i32)))
        });
        Some(link)
    }

    fn row(&self, line: Line) -> Row {
        let row = &self.screen.term().grid()[line];
        let cells = (0..row.len()).map(|c| &row[Column(c)]);
        let chars = cells.map(|c| {
            let filler = c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            match c.c {
                _ if filler => links::FILLER,
                MARK => ' ',
                c => c,
            }
        });
        Row { chars: chars.collect(), flows: row[Column(row.len() - 1)].flags.contains(Flags::WRAPLINE) }
    }

    fn hint(&self) -> Option<SharedString> {
        self.hover.as_ref()?;
        let key = links::keys(false);
        Some(match links::click() {
            Click::Ask => t!("Click for choices, {key} to open").into(),
            Click::Open => t!("Click to open").into(),
            Click::Held => return None,
        })
    }
}

/// Liên kết đã chắc, chắc là không, hoặc còn chờ trả lời.
enum Sure {
    Yes(Link),
    No,
    Wait(Link),
}

/// Một nấc bánh lăn hệ điều hành báo là mấy dòng.
const NOTCH: f32 = if cfg!(target_os = "macos") { 1. } else { 3. };

// Các số dưới đây theo cách Orca cuộn (xterm.js trên Chromium), để chuyển qua lại giữa hai app không thấy lạ tay.
/// Một nấc dài bao nhiêu điểm khi đưa cho chương trình.
const NOTCH_LONG: f32 = if cfg!(target_os = "macos") { 40. } else { 100. };
/// Và khi cuộn phần đã trôi qua.
const NOTCH_SHORT: f32 = 57.5;
/// Hai ngón đi một điểm thì phần đã trôi qua đi chừng này điểm.
const SWIPE: f32 = 1.44;

/// Bánh lăn đang quay nhanh hay chậm.
#[derive(Default)]
struct Spin {
    last: Option<Instant>,
    before: f32,
    streak: f32,
}

impl Spin {
    /// Số hàng chương trình nên cuộn cho lần lăn này. Lăn dồn dập thì hệ điều hành gộp thành con số rất lớn; đi hết
    /// chừng đó là mất dấu chỗ đang đọc, nên càng xa thì mỗi phần càng ngắn lại.
    fn rows(&mut self, rows: f32, now: Instant) -> f32 {
        let far = rows.abs().max(1.);
        let gap = self.last.replace(now).map_or(f32::MAX, |l| (now - l).as_secs_f32() * 1000.);
        let slowing = far < self.before * 0.85;
        self.before = far;
        let bonus = if slowing || gap > 45. {
            self.streak = 0.;
            0.
        } else {
            self.streak = (self.streak + 1.).min(4.);
            3. * ((45. - gap) / 29.).min(1.) * self.streak / 4.
        };
        ((1. + far.log2() * 1.6).min(6.) + bonus).min(9.).copysign(rows)
    }
}

fn slipped(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    f32::from((a.x - b.x).abs()).max(f32::from((a.y - b.y).abs())) > SLIP
}

/// Chưa hỏi được thì chỉ tin thứ rất giống đường dẫn.
fn likely(target: &Target) -> bool {
    let Target::File(place) = target else { return true };
    let read = place.reading();
    let tail = read.name.rsplit(['/', '\\']).next().is_some_and(|n| n.contains('.'));
    place.spot.is_some() || read.line.is_some() || tail && read.name.contains(['/', '\\'])
}

impl EntityInputHandler for TermView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<u16> = self.marked.encode_utf16().collect();
        let range = range.start.min(units.len())..range.end.min(units.len());
        *actual = Some(range.clone());
        Some(String::from_utf16_lossy(&units[range]))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.marked.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // Bộ gõ chốt chữ đang ghép mà không gửi lại: chữ đó phải vào terminal.
        let text = std::mem::take(&mut self.marked);
        if !text.is_empty() {
            self.typed(text.into_bytes(), cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if !text.is_empty() {
            self.typed(text.replace('\n', "\r").into_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        cx.notify();
    }

    /// Chỗ hiện bảng chọn của bộ gõ: ngay tại con trỏ.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let mut cursor = self.screen.term().grid().cursor.point;
        if let Some(shown) = self.guess.shown(&self.screen) {
            cursor = Spot::new(Line(shown.line), Column(shown.cursor));
        }
        let Metrics { bounds, cell } = self.metrics;
        let origin = bounds.origin
            + point(PAD + cell.width * cursor.column.0 as f32, PAD + cell.height * cursor.line.0 as f32);
        Some(Bounds::new(origin, cell))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Focusable for TermView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TermView {
    /// Báo terminal đang theo cỡ của cửa sổ khác, kèm nút lấy lại.
    fn fit_chip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let many = ELSEWHERE.with_borrow(|e| e.len()) > 1;
        floating(div())
            .absolute()
            .top_2()
            .right_2()
            .flex()
            .items_center()
            .gap_2()
            .pl_3()
            .pr_1()
            .py_1()
            .text_xs()
            .text_color(tokens::dim())
            .child(t!("Sized for another window"))
            .child(button("fit-here", t!("Fit here"), Some(tokens::accent())).h(px(22.)).px_2().on_click(
                cx.listener(|this, _, window, cx| {
                    this.fit_here(cx);
                    window.focus(&this.focus, cx);
                }),
            ))
            .when(many, |d| {
                d.child(button("fit-all", t!("Fit all"), None).h(px(22.)).px_2().on_click(cx.listener(
                    |this, _, window, cx| {
                        cx.emit(TermEvent::FitAll);
                        window.focus(&this.focus, cx);
                    },
                )))
            })
    }
}

impl Render for TermView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = self.hint();
        div()
            .id("terminal")
            .when_some(hint, |d, hint| d.tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()))
            .size_full()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_drop(cx.listener(Self::drop_files))
            .child(TermElement(cx.entity()))
            .when(self.is_elsewhere() && self.find.is_none(), |d| d.child(self.fit_chip(cx)))
    }
}

fn hsla(c: alacritty_terminal::vte::ansi::Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32).into()
}

/// Màu chữ: như `color`, nhưng trắng và xám viết cứng thì theo bộ màu đang dùng.
fn ink(c: Color, colors: &Colors) -> Hsla {
    let fixed = match c {
        Color::Spec(c) => c,
        Color::Indexed(i @ 16..) if colors[i as usize].is_none() => palette(i as usize),
        _ => return color(c, colors),
    };
    rgb(theme::now().tamed(u32::from_be_bytes([0, fixed.r, fixed.g, fixed.b]))).into()
}

fn color(c: Color, colors: &Colors) -> Hsla {
    let at = |i: usize| hsla(colors[i].unwrap_or_else(|| palette(i)));
    match c {
        Color::Spec(c) => hsla(c),
        Color::Indexed(i) => at(i as usize),
        Color::Named(n) => match n {
            NamedColor::DimForeground => at(NamedColor::Foreground as usize).opacity(0.66),
            n if (n as usize) >= NamedColor::DimBlack as usize && n <= NamedColor::DimWhite => {
                at(n as usize - NamedColor::DimBlack as usize).opacity(0.66)
            }
            n => at(n as usize),
        },
    }
}

/// Đoạn ô liền nhau cùng kiểu chữ.
struct Span {
    col: usize,
    row: usize,
    text: String,
    run: TextRun,
}

/// Ký tự đặt thẳng vào ô của nó, khỏi qua bước xếp chữ.
struct Glyph {
    col: usize,
    row: usize,
    face: Face,
    tint: Hsla,
}

/// Hình của một ký tự: phông nào, số mấy, có phải emoji màu không.
#[derive(Clone, Copy)]
struct Face {
    font: FontId,
    id: GlyphId,
    emoji: bool,
}

/// Hình của những ký tự đã gặp. Xếp chữ đắt hơn tra bảng nhiều lần, mà terminal lặp lại vài trăm ký tự.
#[derive(Default)]
struct Faces {
    seen: HashMap<(char, bool, bool), Option<Face>>,
}

thread_local! {
    static FACES: RefCell<Faces> = RefCell::default();
}

/// Những chữ mà hình không phụ thuộc ký tự bên cạnh. Chữ Ả Rập, Thái, Ấn… phải xếp cả cụm.
fn stands_alone(c: char) -> bool {
    matches!(c, ' '..='\u{02ff}' | '\u{0370}'..='\u{058f}' | '\u{1e00}'..='\u{1fff}' | '\u{2010}'..='\u{2027}'
        | '\u{2030}'..='\u{205e}' | '\u{2070}'..='\u{2bff}' | '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}'
        | '\u{e000}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

impl Faces {
    fn of(&mut self, c: char, font: &Font, size: Pixels, text: &WindowTextSystem) -> Option<Face> {
        let key = (c, font.weight == FontWeight::BOLD, font.style == FontStyle::Italic);
        *self.seen.entry(key).or_insert_with(|| {
            let run = TextRun {
                len: c.len_utf8(),
                font: font.clone(),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = text.shape_line(c.to_string().into(), size, &[run], None);
            let [run] = line.runs.as_slice() else { return None };
            let [glyph] = run.glyphs.as_slice() else { return None };
            Some(Face { font: run.font_id, id: glyph.id, emoji: glyph.is_emoji })
        })
    }
}

/// Màu của một ô trước khi tính con trỏ, vùng bôi và chỗ khớp.
fn look(c: &Cell, colors: &Colors) -> (Hsla, Hsla, bool) {
    let mut fg = ink(c.fg, colors);
    let bg = color(c.bg, colors);
    if c.flags.contains(Flags::DIM) {
        fg = fg.opacity(0.66);
    }
    if c.flags.contains(Flags::INVERSE) {
        return (bg, fg, true);
    }
    (fg, bg, c.bg != Color::Named(NamedColor::Background))
}

impl Drop for TermView {
    fn drop(&mut self) {
        ELSEWHERE.with_borrow_mut(|e| e.remove(&self.id));
    }
}

struct TermElement(Entity<TermView>);

struct Drawn {
    hitbox: Hitbox,
    cell: Size<Pixels>,
    fills: Vec<(usize, usize, usize, Hsla)>,
    glyphs: Vec<Glyph>,
    font_size: Pixels,
    /// Từ đỉnh ô xuống chân chữ.
    base: Pixels,
    lines: Vec<(usize, usize, ShapedLine)>,
    cursor: Option<(usize, usize, usize, CursorShape, Hsla)>,
    marked: Option<(usize, usize, ShapedLine)>,
    /// Vị trí thanh cuộn: phần trên và chiều cao, theo tỉ lệ khung.
    thumb: Option<(f32, f32)>,
    /// Liên kết dưới chuột, để gạch chân.
    link: Vec<Strip>,
    linked: bool,
    pictures: Vec<Shot>,
}

/// Một mảnh ảnh liền nhau trên màn hình.
#[derive(Clone, Copy)]
struct Piece {
    id: u32,
    placement: u32,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    /// Mảnh này bắt đầu từ hàng và cột nào của ảnh.
    top: u16,
    left: u16,
}

/// Ảnh đã tính xong chỗ vẽ. Không có hình thì vẽ khung kèm lời giải thích.
struct Shot {
    clip: Bounds<Pixels>,
    whole: Bounds<Pixels>,
    image: Option<Arc<RenderImage>>,
    said: Option<ShapedLine>,
}

impl Element for TermElement {
    type RequestLayoutState = ();
    type PrepaintState = Drawn;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Style::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mut font = font(tokens::mono());
        font.features = FontFeatures::disable_ligatures();
        let mut font_size = gpui::px(self.0.read(cx).font_size);
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&font);
        // Tròn theo điểm ảnh thật, nếu không nền màu giữa hai ô sẽ hở một vạch mảnh.
        let snap = |v: Pixels| px((f32::from(v) * window.scale_factor()).round() / window.scale_factor());
        let cell_of = |font_size: Pixels| {
            let advance = text_system.advance(font_id, font_size, 'M').map_or(px(8.), |s| s.width);
            let height =
                text_system.ascent(font_id, font_size) + text_system.descent(font_id, font_size).abs();
            size(snap(advance).max(px(1.)), snap(height * 1.12).max(px(1.)))
        };
        let mut cell = cell_of(font_size);
        let room = bounds.size - size(PAD * 2., PAD * 2.);
        let fits = |cell: Size<Pixels>| {
            GridSize::new(
                (f32::from(room.width) / f32::from(cell.width)).max(0.) as u16,
                (f32::from(room.height) / f32::from(cell.height)).max(0.) as u16,
            )
        };
        let active = window.is_window_active();
        let focused = self.0.read(cx).focus.is_focused(window) && active;
        // Đang kéo vạch chia thì đợi thả tay.
        if !cx.has_active_drag() {
            let dots = |v: Pixels| (f32::from(v) * window.scale_factor()).round() as u16;
            let fit = (fits(cell), (dots(cell.width), dots(cell.height)));
            self.0.update(cx, |view, cx| view.measured(fit, active, cx));
        }
        // Cửa sổ kia to hơn: thu chữ lại cho thấy đủ, chứ cắt mất thì không còn thấy dòng đang gõ.
        if self.0.read(cx).is_elsewhere() {
            let grid = self.0.read(cx).screen.size();
            while font_size > SMALLEST && (fits(cell).cols < grid.cols || fits(cell).rows < grid.rows) {
                font_size = (font_size - px(0.5)).max(SMALLEST);
                cell = cell_of(font_size);
            }
        }
        self.0.update(cx, |view, cx| {
            view.metrics = Metrics { bounds, cell };
            if view.stale && view.pointer.is_some() {
                view.look_under(false, cx);
            }
        });
        // Mọi chỗ khớp đang nhìn thấy, và chỗ đang đứng.
        let (found, current): (Vec<Match>, Option<Match>) = self.0.update(cx, |view, _| {
            let Some(finding) = &mut view.find else { return (Vec::new(), None) };
            let term = view.screen.term();
            let top = Line(-(term.grid().display_offset() as i32));
            let start = Spot::new(top, Column(0));
            let end = Spot::new(top + term.screen_lines() - 1, term.last_column());
            let all = RegexIter::new(start, end, Direction::Right, term, &mut finding.regex);
            (all.take_while(|m| *m.start() <= end).take(500).collect(), finding.at.clone())
        });
        let view = self.0.read(cx);
        let content = view.screen.term().renderable_content();
        let grid = view.screen.term().grid();
        let offset = content.display_offset;
        let (cols, rows) = (grid.columns(), grid.screen_lines());

        let composing = !view.marked.is_empty();
        let guess = view.guess.shown(&view.screen);
        let mut at = content.cursor.point;
        if let Some(guess) = guess.as_ref().filter(|_| content.cursor.shape != CursorShape::Hidden) {
            at.column = Column(guess.cursor);
        }
        let cursor_at = point_to_viewport(offset, at)
            .filter(|p| p.line < rows && content.cursor.shape != CursorShape::Hidden && !view.exited);
        let cursor_color = color(Color::Named(NamedColor::Cursor), content.colors);
        let block = focused && !composing && content.cursor.shape == CursorShape::Block;

        let mut fills: Vec<(usize, usize, usize, Hsla)> = Vec::new();
        let mut spans: Vec<Span> = Vec::new();
        let mut glyphs: Vec<Glyph> = Vec::with_capacity(cols * rows / 4);
        let faces = [(false, false), (true, false), (false, true), (true, true)].map(|(bold, italic)| {
            let mut font = font.clone();
            font.weight = if bold { FontWeight::BOLD } else { font.weight };
            font.style = if italic { FontStyle::Italic } else { font.style };
            font
        });
        let mut cursor = None;
        let mut pieces: Vec<Piece> = Vec::new();
        // Ô liền nhau thường cùng kiểu, nên nhớ màu của ô vừa rồi.
        let mut last: Option<(&Cell, (Hsla, Hsla, bool))> = None;
        for row in 0..rows {
            let line = Line(row as i32 - offset as i32);
            let mut open = false;
            let mut left = None;
            for col in 0..cols {
                let at = Spot::new(line, Column(col));
                let c = guess.as_ref().and_then(|g| g.cell(line.0, col)).unwrap_or(&grid[at]);
                if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    open = false;
                    continue;
                }
                let wide = if c.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
                let (mut fg, mut bg, mut filled) = match last {
                    Some((l, seen)) if l.fg == c.fg && l.bg == c.bg && l.flags == c.flags => seen,
                    _ => {
                        let seen = look(c, content.colors);
                        last = Some((c, seen));
                        seen
                    }
                };
                if !found.is_empty() && found.iter().any(|m| m.contains(&at)) {
                    let here = current.as_ref().is_some_and(|m| m.contains(&at));
                    bg = if here { tokens::calling() } else { tokens::calling().opacity(0.35) };
                    if here {
                        fg = tokens::side();
                    }
                    filled = true;
                }
                if content.selection.is_some_and(|s| s.contains(at)) {
                    bg = tokens::selection();
                    filled = true;
                }
                if cursor_at.is_some_and(|p| p.line == row && p.column.0 == col) {
                    let shape = if focused { content.cursor.shape } else { CursorShape::HollowBlock };
                    cursor = Some((col, row, wide, shape, cursor_color));
                    if block {
                        fg = tokens::base();
                    }
                }
                if filled {
                    match fills.last_mut() {
                        Some((r, from, len, same)) if *r == row && *from + *len == col && *same == bg => {
                            *len += wide;
                        }
                        _ => fills.push((row, col, wide, bg)),
                    }
                }
                if let Some(mark) = marks::read(c) {
                    let (id, top, from) = mark.after(left);
                    left = Some((Mark { id, ..mark }, top, from));
                    open = false;
                    match pieces.last_mut() {
                        Some(p)
                            if (p.row, p.id, p.placement, p.top) == (row, id, mark.placement, top)
                                && p.col + p.cols == col
                                && usize::from(p.left) + p.cols == usize::from(from) =>
                        {
                            p.cols += 1;
                        }
                        _ => {
                            let placement = mark.placement;
                            pieces.push(Piece { id, placement, row, col, rows: 1, cols: 1, top, left: from });
                        }
                    }
                    continue;
                }
                left = None;
                let lined = c.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
                if c.flags.contains(Flags::HIDDEN) || matches!(c.c, ' ' | '\t' | '\0') && !lined {
                    // Khoảng trắng nằm giữa chữ cùng kiểu thì gộp luôn cho đỡ vụn.
                    // Đoạn đang gạch chân thì không, kẻo vạch kéo dài quá chữ.
                    if open
                        && !c.flags.contains(Flags::HIDDEN)
                        && let Some(span) = spans.last_mut()
                        && span.run.underline.is_none()
                        && span.run.strikethrough.is_none()
                    {
                        span.text.push(' ');
                        span.run.len += 1;
                    } else {
                        open = false;
                    }
                    continue;
                }
                let kind = usize::from(c.flags.contains(Flags::BOLD))
                    + 2 * usize::from(c.flags.contains(Flags::ITALIC));
                let font = &faces[kind];
                if !lined
                    && c.zerowidth().is_none()
                    && stands_alone(c.c)
                    && let Some(face) = FACES.with_borrow_mut(|f| f.of(c.c, font, font_size, &text_system))
                {
                    glyphs.push(Glyph { col, row, face, tint: fg });
                    open = false;
                    continue;
                }
                let run = TextRun {
                    len: 0,
                    font: font.clone(),
                    color: fg,
                    background_color: None,
                    underline: c.flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
                        thickness: px(1.),
                        color: Some(c.underline_color().map_or(fg, |u| color(u, content.colors))),
                        wavy: c.flags.contains(Flags::UNDERCURL),
                    }),
                    strikethrough: c
                        .flags
                        .contains(Flags::STRIKEOUT)
                        .then(|| StrikethroughStyle { thickness: px(1.), color: Some(fg) }),
                };
                // Chữ Ả Rập, Thái, Ấn: vẽ riêng từng ô. Nét có thể không nối, nhưng luôn đúng cột và không mất chữ.
                let alone = stands_alone(c.c);
                let same = open
                    && alone
                    && wide == 1
                    && spans.last().is_some_and(|s| TextRun { len: 0, ..s.run.clone() } == run);
                if !same {
                    spans.push(Span { col, row, text: String::new(), run });
                }
                let span = spans.last_mut().expect("just added");
                span.text.push(if c.c == '\t' { ' ' } else { c.c });
                span.text.extend(c.zerowidth().unwrap_or_default());
                span.run.len = span.text.len();
                open = wide == 1 && alone;
            }
        }
        let shape = |text: String, run: TextRun, width: Option<Pixels>| {
            text_system.shape_line(text.into(), font_size, &[run], width)
        };
        let lines = spans
            .into_iter()
            .map(|s| {
                let mut chars = s.text.chars();
                let one = chars.next().is_some() && chars.next().is_none();
                // Một ký tự lẻ (kể cả ký tự rộng) thì đứng đúng chỗ sẵn, không cần ép.
                (s.col, s.row, shape(s.text, s.run, (!one).then_some(cell.width)))
            })
            .collect();
        let marked = cursor_at.filter(|_| composing).map(|p| {
            let fg = tokens::text();
            let run = TextRun {
                len: view.marked.len(),
                font: font.clone(),
                color: fg,
                background_color: None,
                underline: Some(UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false }),
                strikethrough: None,
            };
            (p.column.0, p.line, shape(view.marked.clone(), run, None))
        });
        let history = grid.history_size();
        let thumb = (offset > 0).then(|| {
            let total = (history + rows) as f32;
            ((history - offset) as f32 / total, rows as f32 / total)
        });
        let (up, down) =
            (text_system.ascent(font_id, font_size), text_system.descent(font_id, font_size).abs());
        let base = (cell.height - up - down) / 2. + up;
        let linked = view.hover.is_some();
        let link = view.hover.as_ref().map(|l| l.cells().to_vec()).unwrap_or_default();
        let (client, all) = (view.client.clone(), stack(pieces));
        let known: Vec<_> = all.iter().map(|p| view.picture(p.id, p.placement).cloned()).collect();
        let place = |col: usize, row: usize| {
            bounds.origin + point(PAD, PAD) + point(cell.width * col as f32, cell.height * row as f32)
        };
        let small = TextRun {
            len: 0,
            font: font.clone(),
            color: tokens::dim(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let say = |text: SharedString| {
            let run = TextRun { len: text.len(), ..small.clone() };
            text_system.shape_line(text, font_size, &[run], None)
        };
        let pictures = all
            .iter()
            .zip(known)
            .map(|(p, picture)| {
                let clip = Bounds::new(
                    place(p.col, p.row),
                    size(cell.width * p.cols as f32, cell.height * p.rows as f32),
                );
                let Some(picture) = picture else {
                    return Shot { clip, whole: clip, image: None, said: None };
                };
                let whole = fit_picture(p, &picture, clip.origin, cell, window.scale_factor());
                let dots = |v: Pixels| (f32::from(v) * window.scale_factor()).round().max(1.) as u32;
                let want = (dots(whole.size.width), dots(whole.size.height));
                let said = match pictures::get(&picture.file, want, &client, cx) {
                    Look::Ready(image) => {
                        return Shot { clip, whole, image: Some(image), said: None };
                    }
                    Look::Loading(None) => t!("Loading the picture…").into(),
                    Look::Loading(Some((got, whole))) => {
                        t!("Loading {}", crate::ui::molecules::so_far(got, whole)).into()
                    }
                    Look::Failed => t!("The picture did not load. Click to try again.").into(),
                };
                Shot { clip, whole, image: None, said: (p.top == 0).then(|| say(said)) }
            })
            .collect();
        Drawn {
            hitbox,
            cell,
            fills,
            glyphs,
            font_size,
            base,
            lines,
            cursor,
            marked,
            thumb,
            link,
            linked,
            pictures,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let shape = if drawn.linked { CursorStyle::PointingHand } else { CursorStyle::IBeam };
        window.set_cursor_style(shape, &drawn.hitbox);

        let cell = drawn.cell;
        let origin = bounds.origin + point(PAD, PAD);
        let place =
            |col: usize, row: usize| origin + point(cell.width * col as f32, cell.height * row as f32);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Cả nền là một lớp, cả chữ là một lớp: khỏi phải xét từng ký tự có đè lên gì không.
            window.paint_layer(|window| {
                for &(row, col, len, bg) in &drawn.fills {
                    window.paint_quad(fill(
                        Bounds::new(place(col, row), size(cell.width * len as f32, cell.height)),
                        bg,
                    ));
                }
                if let Some((col, row, wide, shape, tint)) = drawn.cursor {
                    let all = Bounds::new(place(col, row), size(cell.width * wide as f32, cell.height));
                    match shape {
                        CursorShape::Beam => {
                            window.paint_quad(fill(Bounds::new(all.origin, size(px(2.), cell.height)), tint));
                        }
                        CursorShape::Underline => {
                            let low = all.origin + point(px(0.), cell.height - px(2.));
                            window.paint_quad(fill(Bounds::new(low, size(all.size.width, px(2.))), tint));
                        }
                        CursorShape::HollowBlock => window.paint_quad(outline(all, tint, BorderStyle::Solid)),
                        _ => window.paint_quad(fill(all, tint)),
                    }
                }
            });
            for shot in &drawn.pictures {
                shot.paint(cell.height, window, cx);
            }
            window.paint_layer(|window| {
                for g in &drawn.glyphs {
                    let at = place(g.col, g.row) + point(px(0.), drawn.base);
                    let Face { font, id, emoji } = g.face;
                    let _ = if emoji {
                        window.paint_emoji(at, font, id, drawn.font_size)
                    } else {
                        window.paint_glyph(at, font, id, drawn.font_size, g.tint)
                    };
                }
            });
            for (col, row, line) in &drawn.lines {
                let _ = line.paint(place(*col, *row), cell.height, TextAlign::Left, None, window, cx);
            }
            for &(row, from, to) in &drawn.link {
                let low = place(from, row) + point(px(0.), drawn.base + px(2.));
                let wide = cell.width * (to - from) as f32;
                window.paint_quad(fill(Bounds::new(low, size(wide, px(1.))), tokens::text()));
            }
            if let Some((col, row, line)) = &drawn.marked {
                let at = place(*col, *row);
                window.paint_quad(fill(Bounds::new(at, size(line.width, cell.height)), tokens::raised()));
                let _ = line.paint(at, cell.height, TextAlign::Left, None, window, cx);
            }
            if let Some((top, height)) = drawn.thumb {
                let at = point(bounds.right() - px(6.), bounds.top() + bounds.size.height * top);
                let tall = (bounds.size.height * height).max(px(24.));
                window.paint_quad(
                    fill(Bounds::new(at, size(px(4.), tall)), tokens::dim().opacity(0.6))
                        .corner_radii(px(2.)),
                );
            }
        });

        let (view, hitbox) = (self.0.clone(), drawn.hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                view.update(cx, |view, cx| view.mouse_down(event, window, cx));
                cx.stop_propagation();
            }
        });
        let (view, hitbox) = (self.0.clone(), drawn.hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let inside = hitbox.is_hovered(window);
                view.update(cx, |view, cx| view.mouse_move(event, inside, cx));
            }
        });
        let view = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |view, cx| view.mouse_up(event, cx));
            }
        });
        let (view, hitbox) = (self.0.clone(), drawn.hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                view.update(cx, |view, cx| view.scroll(event, cx));
                cx.stop_propagation();
            }
        });
    }
}

/// Gộp những hàng liền nhau của cùng một ảnh, để mỗi ảnh chỉ vẽ một lần.
fn stack(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for p in pieces {
        let above = out.iter_mut().find(|o| {
            (o.id, o.placement, o.col, o.cols, o.left) == (p.id, p.placement, p.col, p.cols, p.left)
                && o.row + o.rows == p.row
                && usize::from(o.top) + o.rows == usize::from(p.top)
        });
        match above {
            Some(o) => o.rows += 1,
            None => out.push(p),
        }
    }
    out
}

/// Cả tấm ảnh nằm ở đâu, tính từ mảnh `p` có góc ở `corner`. Phần bị cắt đi thì thò ra ngoài khung.
fn fit_picture(
    p: &Piece,
    picture: &Picture,
    corner: Point<Pixels>,
    cell: Size<Pixels>,
    sharp: f32,
) -> Bounds<Pixels> {
    let origin = corner - point(cell.width * f32::from(p.left), cell.height * f32::from(p.top));
    let (wide, tall) = (picture.width as f32, picture.height as f32);
    let [x, y, w, h] = picture.cut.map_or([0., 0., wide, tall], |[x, y, w, h]| {
        let (x, y) = (x as f32, y as f32);
        let rest = |asked: u32, left: f32| if asked == 0 { left } else { (asked as f32).min(left) }.max(1.);
        [x, y, rest(w, wide - x), rest(h, tall - y)]
    });
    let room =
        (f32::from(cell.width) * f32::from(picture.cols), f32::from(cell.height) * f32::from(picture.rows));
    let own = 1. / sharp;
    // Khung chỉ rộng hơn ảnh chưa tới một ô là khung tính theo cỡ thật: vẽ đúng cỡ thật cho nét.
    let near =
        |room: f32, side: f32, cell: Pixels| (0. ..f32::from(cell)).contains(&(room - side * own + 0.01));
    let scale = if near(room.0, w, cell.width) && near(room.1, h, cell.height) {
        own
    } else {
        (room.0 / w).min(room.1 / h)
    };
    let spare =
        if picture.middle { ((room.0 - w * scale) / 2., (room.1 - h * scale) / 2.) } else { (0., 0.) };
    let at = point(px(spare.0 - x * scale), px(spare.1 - y * scale));
    Bounds::new(origin + at, size(px(wide * scale), px(tall * scale)))
}

impl Shot {
    fn paint(&self, line: Pixels, window: &mut Window, cx: &mut App) {
        if let Some(image) = &self.image {
            let _ = window.paint_image(self.clip, self.whole, Corners::default(), image.clone(), 0, false);
            return;
        }
        window.paint_quad(fill(self.clip, tokens::hover()).corner_radii(px(3.)));
        if let Some(said) = &self.said {
            window.with_content_mask(Some(ContentMask { bounds: self.clip }), |window| {
                let _ = said.paint(
                    self.clip.origin + point(px(6.), px(2.)),
                    line,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Piece, Spin, fit_picture, stack};
    use gpui::{Bounds, point, px, size};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use x_agents_core::pictures::Picture;

    #[test]
    fn a_fast_wheel_does_not_run_away() {
        let (mut spin, start) = (Spin::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!([spin.rows(0.2, at(0)), spin.rows(-2., at(500))], [1., -2.6]);
        // Một nấc trên Windows với chữ cỡ thường.
        assert!((4.5..5.1).contains(&spin.rows(100. / 18., at(1000))));
        let fast: Vec<f32> = (0..9).map(|i| spin.rows(40., at(2000 + i * 10))).collect();
        assert!(fast.iter().all(|r| (6. ..=9.).contains(r)) && fast[8] == 9., "{fast:?}");
    }

    #[test]
    fn draws_each_picture_once_and_in_the_right_place() {
        let row = |row, top| Piece { id: 7, placement: 0, row, col: 4, rows: 1, cols: 3, top, left: 1 };
        let all = stack(vec![row(2, 5), row(3, 6), row(4, 7), row(6, 9)]);
        assert_eq!(all.iter().map(|p| (p.row, p.rows, p.top)).collect::<Vec<_>>(), [(2, 3, 5), (6, 1, 9)]);
        let picture = Picture {
            id: 7,
            placement: 0,
            file: PathBuf::new(),
            width: 100,
            height: 100,
            cols: 10,
            rows: 10,
            cut: None,
            middle: true,
            source: None,
        };
        let cell = size(px(10.), px(20.));
        let whole = fit_picture(&all[0], &picture, point(px(40.), px(40.)), cell, 1.);
        // Khung 100 × 200, ảnh vuông nằm giữa theo chiều dọc; mảnh này bắt đầu từ cột 1, hàng 5.
        assert_eq!(whole, Bounds::new(point(px(30.), px(-10.)), size(px(100.), px(100.))));
        let cut = Picture { cut: Some([50, 0, 50, 100]), middle: false, ..picture };
        let whole = fit_picture(&all[0], &cut, point(px(40.), px(40.)), cell, 1.);
        assert_eq!(whole, Bounds::new(point(px(-70.), px(-60.)), size(px(200.), px(200.))));
    }
}
