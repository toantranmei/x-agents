//! Một ô terminal: giữ bản sao màn hình, vẽ nó, nhận phím, chuột và bộ gõ.

use crate::guess::Guess;
use crate::keys;
use crate::theme;
use crate::ui::tokens;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point as Spot, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::{TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_core::client::Client;
use x_agents_core::proto::{Request, TermId};
use x_agents_core::scope::machine_of_term;
use x_agents_core::screen::{HISTORY, Screen, Size as GridSize, palette};

const PAD: Pixels = px(6.);

pub enum TermEvent {
    /// Người dùng bấm phím trong một terminal đã kết thúc.
    Dismiss,
    /// Bấm vào một từ trông như đường dẫn.
    OpenPath(String),
    /// Bấm chuột phải: chỗ bấm, liên kết và đường dẫn dưới con trỏ.
    Menu {
        at: Point<Pixels>,
        link: Option<String>,
        path: Option<String>,
    },
    OpenLink(String),
    /// Thả file vào đây.
    Files(Vec<PathBuf>),
    /// Dán ảnh mà chương trình bên trong không tự đọc được từ clipboard.
    Picture(Image),
}

pub struct TermView {
    pub id: TermId,
    pub focus: FocusHandle,
    client: Arc<Client>,
    screen: Screen,
    font_size: f32,
    /// Kích thước vừa xin daemon, để không xin lặp lại mỗi lần vẽ.
    asked: Option<GridSize>,
    /// Chữ bộ gõ đang ghép, chưa gửi đi.
    marked: String,
    exited: bool,
    reported_focus: bool,
    selecting: bool,
    pressed: Option<u8>,
    last_cell: (usize, usize),
    wheel: f32,
    metrics: Metrics,
    find: Option<Finding>,
    /// Chữ vừa gõ mà máy ở xa chưa kịp dội lại.
    guess: Guess,
    /// Đang hẹn giờ bỏ phần đoán đã quá lâu.
    checking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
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
        id: TermId,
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
            marked: String::new(),
            exited,
            reported_focus: false,
            selecting: false,
            pressed: None,
            last_cell: (0, 0),
            wheel: 0.,
            metrics: Metrics { bounds: Bounds::default(), cell: size(px(8.), px(16.)) },
            find: None,
            guess: Guess::default(),
            checking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        // Câu trả lời cho chương trình do daemon lo, ở đây chỉ cần hình.
        self.screen.feed(bytes);
        self.guess.seen(&self.screen, Instant::now());
        cx.notify();
    }

    pub fn reset(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        self.screen = Screen::new(GridSize::new(cols, rows), HISTORY);
        self.guess.clear();
        cx.notify();
    }

    pub fn resized(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        if self.screen.size() != GridSize::new(cols, rows) {
            self.screen.resize(GridSize::new(cols, rows));
            self.guess.clear();
        }
        cx.notify();
    }

    pub fn set_exited(&mut self, cx: &mut Context<Self>) {
        self.exited = true;
        cx.notify();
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
            cx.write_to_clipboard(ClipboardItem::new_string(text));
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
        let (col, row, side) = self.cell_at(event.position);
        let m = mods(&event.modifiers);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        let open_link = if cfg!(target_os = "macos") { m.cmd } else { m.ctrl };
        if button == 0
            && open_link
            && let Some(link) = self.link_at(self.spot(col, row))
        {
            return cx.emit(TermEvent::OpenLink(link));
        }
        if button == 0
            && open_link
            && let Some(path) = self.path_at(self.spot(col, row))
        {
            return cx.emit(TermEvent::OpenPath(path));
        }
        // Chuột phải là menu của app; giữ Alt thì mới đưa cho chương trình (vim, htop…).
        if button == 2 && !m.alt {
            let spot = self.spot(col, row);
            let link = self.link_at(spot);
            let path = if link.is_none() { self.path_at(spot) } else { None };
            return cx.emit(TermEvent::Menu { at: event.position, link, path });
        }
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
        let (col, row, side) = self.cell_at(event.position);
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

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.wheel += match event.delta {
            ScrollDelta::Lines(d) => d.y * 3.,
            ScrollDelta::Pixels(d) => f32::from(d.y) / f32::from(self.metrics.cell.height),
        };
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
        cx.notify();
    }

    fn link_at(&self, at: Spot) -> Option<String> {
        let term = self.screen.term();
        let web = |url: &str| url.starts_with("https://") || url.starts_with("http://");
        if let Some(link) = term.grid()[at].hyperlink() {
            return web(link.uri()).then(|| link.uri().to_owned());
        }
        let (text, hit) = self.line_text(at);
        find_link(&text, hit)
    }

    fn path_at(&self, at: Spot) -> Option<String> {
        let (text, hit) = self.line_text(at);
        find_path(&text, hit)
    }

    /// Cả dòng logic (chữ dài có thể xuống hàng) và vị trí của `at` trong đó.
    fn line_text(&self, at: Spot) -> (Vec<char>, usize) {
        let term = self.screen.term();
        let (start, end) = (term.line_search_left(at), term.line_search_right(at));
        let mut text = Vec::new();
        let mut hit = 0;
        for line in start.line.0..=end.line.0 {
            for col in 0..term.columns() {
                let spot = Spot::new(Line(line), Column(col));
                if spot == at {
                    hit = text.len();
                }
                text.push(term.grid()[spot].c);
            }
        }
        (text, hit)
    }
}

/// Từ dưới con trỏ nếu nó giống đường dẫn: có `/`, hoặc có đuôi file.
fn find_path(text: &[char], hit: usize) -> Option<String> {
    let part = |c: &char| !c.is_whitespace() && !c.is_control() && !"\"'<>`|│()[]{}*⏺⎿".contains(*c);
    if !part(text.get(hit)?) {
        return None;
    }
    let from = text[..hit].iter().rposition(|c| !part(c)).map_or(0, |i| i + 1);
    let to = text[hit..].iter().position(|c| !part(c)).map_or(text.len(), |i| hit + i);
    let word: String = text[from..to].iter().collect();
    let name = word.split(':').next().unwrap_or(&word);
    let tail = name.trim_end_matches('.').rsplit_once('.').is_some_and(|(stem, end)| {
        !stem.is_empty() && (1..=8).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric())
    });
    (tail || (name.contains('/') && name.len() > 1)).then_some(word)
}

fn find_link(text: &[char], hit: usize) -> Option<String> {
    let part_of_link = |c: &char| !c.is_whitespace() && !c.is_control() && !"\"'<>`|│".contains(*c);
    if !part_of_link(text.get(hit)?) {
        return None;
    }
    let from = text[..hit].iter().rposition(|c| !part_of_link(c)).map_or(0, |i| i + 1);
    let to = text[hit..].iter().position(|c| !part_of_link(c)).map_or(text.len(), |i| hit + i);
    let word: String = text[from..to].iter().collect();
    let at = word.rfind("https://").or_else(|| word.rfind("http://"))?;
    let mut url = word[at..].trim_end_matches(['.', ',', ';', ':', '!', '?']);
    // "(xem https://a.b)" không lấy dấu ngoặc đóng, nhưng "/Rust_(lang)" thì giữ.
    for (open, close) in [('(', ')'), ('[', ']')] {
        while url.ends_with(close) && url.matches(close).count() > url.matches(open).count() {
            url = &url[..url.len() - 1];
        }
    }
    (hit - from >= word[..at].chars().count()).then(|| url.to_owned())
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

impl Render for TermView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_drop(cx.listener(Self::drop_files))
            .child(TermElement(cx.entity()))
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
        let font_size = tokens::px(self.0.read(cx).font_size);
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&font);
        // Tròn theo điểm ảnh thật, nếu không nền màu giữa hai ô sẽ hở một vạch mảnh.
        let snap = |v: Pixels| px((f32::from(v) * window.scale_factor()).round() / window.scale_factor());
        let advance = text_system.advance(font_id, font_size, 'M').map_or(px(8.), |s| s.width);
        let height = text_system.ascent(font_id, font_size) + text_system.descent(font_id, font_size).abs();
        let cell = size(snap(advance).max(px(1.)), snap(height * 1.12).max(px(1.)));
        let room = bounds.size - size(PAD * 2., PAD * 2.);
        let fit = GridSize::new(
            (f32::from(room.width) / f32::from(cell.width)).max(0.) as u16,
            (f32::from(room.height) / f32::from(cell.height)).max(0.) as u16,
        );
        let focused = {
            let view = self.0.read(cx);
            view.focus.is_focused(window) && window.is_window_active()
        };
        let dragging = cx.has_active_drag();
        self.0.update(cx, |view, _| {
            view.metrics = Metrics { bounds, cell };
            // So với lần xin trước chứ không với màn hình: nếu máy khác vừa đổi cỡ thì không giành lại.
            // Đang kéo vạch chia thì đợi thả tay: đổi cỡ liên tục làm chương trình bên trong vẽ lại không kịp.
            if view.asked != Some(fit) && !dragging {
                view.asked = Some(fit);
                if view.screen.size() != fit {
                    let request = Request::TermResize { term: view.id, cols: fit.cols, rows: fit.rows };
                    view.client.call_then(request, |_| {});
                }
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
        // Ô liền nhau thường cùng kiểu, nên nhớ màu của ô vừa rồi.
        let mut last: Option<(&Cell, (Hsla, Hsla, bool))> = None;
        for row in 0..rows {
            let line = Line(row as i32 - offset as i32);
            let mut open = false;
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
        Drawn { hitbox, cell, fills, glyphs, font_size, base, lines, cursor, marked, thumb }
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
        window.set_cursor_style(CursorStyle::IBeam, &drawn.hitbox);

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

#[cfg(test)]
mod tests {
    use super::find_link;

    #[test]
    fn finds_the_link_under_the_mouse() {
        let find = |text: &str, near: &str| {
            let hit = text[..text.find(near).unwrap()].chars().count();
            find_link(&text.chars().collect::<Vec<_>>(), hit)
        };
        let text = "Mở (http://localhost:5173/a), hoặc https://vi.wikipedia.org/wiki/Rust_(ngôn_ngữ).";
        assert_eq!(find(text, "5173").as_deref(), Some("http://localhost:5173/a"));
        assert_eq!(find(text, "wiki/").as_deref(), Some("https://vi.wikipedia.org/wiki/Rust_(ngôn_ngữ)"));
        assert_eq!(find(text, "hoặc"), None);
    }
}
