//! Màn hình của một terminal: daemon giữ nó để app mở lại vẫn thấy đúng những gì đang có.

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, RwLock};

/// Số dòng cũ daemon giữ lại. Mỗi ô tốn khoảng 24 byte nên con số này quyết định RAM.
pub const HISTORY: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    pub fn new(cols: u16, rows: u16) -> Self {
        // Alacritty cần ít nhất 2 cột (ký tự rộng) và 1 dòng.
        Self { cols: cols.clamp(2, 1000), rows: rows.clamp(1, 1000) }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// Gom sự kiện của Alacritty lại để xử lý sau khi nó đọc xong một đợt chữ.
#[derive(Clone, Default)]
pub struct Queue(Arc<Mutex<Vec<Event>>>);

impl EventListener for Queue {
    fn send_event(&self, event: Event) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(event);
    }
}

impl Queue {
    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    /// Trả lời các câu hỏi chương trình gửi cho terminal (vị trí con trỏ, màu...).
    pub reply: Vec<u8>,
    pub title: Option<String>,
    pub bell: bool,
    pub copy: Option<String>,
    /// Vừa thoát màn hình phụ (vim, less...), nên màn hình chính hiện lại.
    pub left_alt: bool,
}

impl Effects {
    /// Gộp phần của đợt chữ ngay sau.
    pub fn add(&mut self, next: Self) {
        self.reply.extend(next.reply);
        self.title = next.title.or(self.title.take());
        self.copy = next.copy.or(self.copy.take());
        self.bell |= next.bell;
        self.left_alt |= next.left_alt;
    }
}

pub struct Screen {
    term: Term<Queue>,
    parser: Processor,
    queue: Queue,
    size: Size,
    /// Một ô rộng và cao bao nhiêu điểm ảnh, theo app đang xem.
    pub cell: (u16, u16),
}

impl Screen {
    pub fn new(size: Size, history: usize) -> Self {
        let queue = Queue::default();
        let config = Config { scrolling_history: history, kitty_keyboard: true, ..Config::default() };
        Self {
            term: Term::new(config, &size, queue.clone()),
            parser: Processor::new(),
            queue,
            size,
            cell: (10, 20),
        }
    }

    pub fn term(&self) -> &Term<Queue> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<Queue> {
        &mut self.term
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.term.resize(size);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Effects {
        let was_alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        self.parser.advance(&mut self.term, bytes);
        let mut out = Effects {
            left_alt: was_alt && !self.term.mode().contains(TermMode::ALT_SCREEN),
            ..Effects::default()
        };
        for event in self.queue.take() {
            match event {
                Event::PtyWrite(text) => out.reply.extend_from_slice(text.as_bytes()),
                Event::ColorRequest(index, format) => {
                    out.reply.extend_from_slice(format(palette(index)).as_bytes());
                }
                Event::TextAreaSizeRequest(format) => {
                    let size = WindowSize {
                        num_lines: self.size.rows,
                        num_cols: self.size.cols,
                        cell_width: self.cell.0,
                        cell_height: self.cell.1,
                    };
                    out.reply.extend_from_slice(format(size).as_bytes());
                }
                Event::Title(title) => out.title = Some(title),
                Event::ResetTitle => out.title = Some(String::new()),
                Event::Bell => out.bell = true,
                Event::ClipboardStore(_, text) => out.copy = Some(text),
                _ => {}
            }
        }
        out
    }

    /// Lệnh đưa màu và kiểu chữ về đúng như đang bật.
    pub fn pen(&self) -> String {
        let mut out = String::from("\x1b[0m");
        Pen::default().set(&mut out, &self.term.grid().cursor.template);
        out
    }

    /// Bỏ phần đã cuộn qua.
    pub fn forget_history(&mut self) {
        self.feed(b"\x1b[3J");
    }

    /// Chỉ giữ dòng có con trỏ, đưa nó lên đầu. Cho shell không tự vẽ lại dấu nhắc được.
    pub fn keep_last_line(&mut self) {
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let at = self.term.grid().cursor.point;
        let (above, column) = (at.line.0, at.column.0 + 1);
        if above > 0 {
            self.feed(format!("\x1b[r\x1b[{above}S\x1b[1;{column}H").as_bytes());
        }
        self.forget_history();
    }

    /// Đưa mọi chế độ về như terminal mới mở, giữ nguyên chữ đang có.
    pub fn repair(&mut self) {
        self.feed(
            b"\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l\x1b[?1l\x1b>\x1b[=0u\x1b[?7h\x1b[?25h\x1b[0 q\x1b[0m\x1b(B",
        );
    }

    /// Chuỗi lệnh dựng lại đúng màn hình này trên một terminal trống cùng kích thước.
    ///
    /// Khi đang ở màn hình phụ, chỉ có màn hình phụ: màn hình chính được gửi lại lúc thoát ra.
    pub fn snapshot(&self) -> Vec<u8> {
        self.last_lines(usize::MAX)
    }

    /// Số dòng đã cuộn qua.
    pub fn history(&self) -> usize {
        self.term.grid().history_size()
    }

    /// Như `snapshot`, nhưng phần đã cuộn qua chỉ lấy `most` dòng gần nhất.
    pub fn last_lines(&self, most: usize) -> Vec<u8> {
        let mode = *self.term.mode();
        let grid = self.term.grid();
        let mut out = String::new();
        if mode.contains(TermMode::ALT_SCREEN) {
            out.push_str("\x1b[?1049h\x1b[H");
        }
        let top = -(grid.history_size().min(most) as i32);
        let bottom = grid.screen_lines() as i32;
        let mut pen = Pen::default();
        // Dòng trống cuối màn hình không cần in, trừ khi con trỏ đứng ở đó (đặt lại ở dưới).
        let last = (top..bottom).rev().find(|&l| l < 0 || row_len(&grid[Line(l)]) > 0).unwrap_or(top - 1);
        for l in top..=last {
            let row = &grid[Line(l)];
            let wrapped = row[Column(self.size.cols as usize - 1)].flags.contains(Flags::WRAPLINE);
            let len = if wrapped { self.size.cols as usize } else { row_len(row) };
            for c in 0..len {
                write_cell(&mut out, &mut pen, &row[Column(c)]);
            }
            // Dòng tự xuống hàng thì để nó tự xuống, app co giãn cửa sổ mới nối lại được.
            if l < last && !wrapped {
                // Nền màu mà không trả về mặc định thì cuộn dòng sẽ loang màu.
                pen.reset(&mut out);
                out.push_str("\r\n");
            }
        }
        // Cuộn cho phần lịch sử nằm đúng trên mép màn hình.
        if grid.history_size() > 0 && last < bottom - 1 {
            pen.reset(&mut out);
            for _ in last..bottom - 1 {
                out.push_str("\r\n");
            }
        }
        pen.reset(&mut out);
        for (flag, code) in MODES {
            if mode.contains(*flag) {
                let _ = write!(out, "\x1b[?{code}h");
            }
        }
        if !mode.contains(TermMode::LINE_WRAP) {
            out.push_str("\x1b[?7l");
        }
        if mode.contains(TermMode::APP_KEYPAD) {
            out.push_str("\x1b=");
        }
        let kitty =
            (mode & TermMode::KITTY_KEYBOARD_PROTOCOL).bits() / TermMode::DISAMBIGUATE_ESC_CODES.bits();
        if kitty != 0 {
            let _ = write!(out, "\x1b[={kitty}u");
        }
        let style = self.term.cursor_style();
        let shape = match style.shape {
            CursorShape::Underline => 3,
            CursorShape::Beam => 5,
            _ => 1,
        } + u8::from(!style.blinking);
        let _ = write!(out, "\x1b[{shape} q");
        let cursor = &grid.cursor;
        let _ = write!(out, "\x1b[{};{}H", cursor.point.line.0 + 1, cursor.point.column.0 + 1);
        pen.set(&mut out, &cursor.template);
        if !mode.contains(TermMode::SHOW_CURSOR) {
            out.push_str("\x1b[?25l");
        }
        out.into_bytes()
    }

    /// Chữ thuần của `lines` dòng cuối, bỏ dòng trống ở cuối màn hình.
    pub fn text(&self, lines: usize) -> String {
        let grid = self.term.grid();
        let top = -(grid.history_size() as i32);
        let mut rows: Vec<String> = Vec::new();
        // Dòng dài bị màn hình bẻ thì nối lại như lúc chương trình in ra.
        let mut wrapped = false;
        for l in top..grid.screen_lines() as i32 {
            let row = &grid[Line(l)];
            let mut text = String::new();
            // Dòng bị bẻ thì ô trống cuối dòng là dấu cách thật.
            let folded = row[Column(grid.columns() - 1)].flags.contains(Flags::WRAPLINE);
            for c in 0..if folded { grid.columns() } else { row_len(row) } {
                let cell = &row[Column(c)];
                let hidden = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
                if !cell.flags.intersects(hidden) && cell.c != crate::pictures::marks::MARK {
                    text.push(cell.c);
                    text.extend(cell.zerowidth().unwrap_or_default());
                }
            }
            let whole = if wrapped { rows.pop().unwrap_or_default() + &text } else { text };
            wrapped = folded;
            rows.push(if wrapped { whole } else { whole.trim_end().to_owned() });
        }
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows.split_off(rows.len().saturating_sub(lines)).join("\n")
    }
}

const MODES: &[(TermMode, u16)] = &[
    (TermMode::APP_CURSOR, 1),
    (TermMode::MOUSE_REPORT_CLICK, 1000),
    (TermMode::MOUSE_DRAG, 1002),
    (TermMode::MOUSE_MOTION, 1003),
    (TermMode::FOCUS_IN_OUT, 1004),
    (TermMode::UTF8_MOUSE, 1005),
    (TermMode::SGR_MOUSE, 1006),
    (TermMode::BRACKETED_PASTE, 2004),
];

/// Số ô có nội dung, tính cả ô chỉ có màu nền.
fn row_len(row: &Row<Cell>) -> usize {
    (0..row.len())
        .rev()
        .find(|&c| {
            let cell = &row[Column(c)];
            cell.c != ' '
                || cell.bg != Color::Named(NamedColor::Background)
                || cell.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
        })
        .map_or(0, |c| c + 1)
}

fn write_cell(out: &mut String, pen: &mut Pen, cell: &Cell) {
    if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
        return;
    }
    if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
        // Ký tự rộng không vừa cuối dòng: in lại nó là terminal tự chừa ô này.
        return;
    }
    pen.set(out, cell);
    out.push(if cell.c == '\t' { ' ' } else { cell.c });
    out.extend(cell.zerowidth().unwrap_or_default());
}

/// Màu và kiểu chữ đang bật, để chỉ ghi khi có thay đổi.
#[derive(PartialEq, Clone)]
struct Pen {
    fg: Color,
    bg: Color,
    underline: Option<Color>,
    flags: Flags,
    link: Option<String>,
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            fg: Color::Named(NamedColor::Foreground),
            bg: Color::Named(NamedColor::Background),
            underline: None,
            flags: Flags::empty(),
            link: None,
        }
    }
}

impl Pen {
    fn reset(&mut self, out: &mut String) {
        self.change(out, Self::default());
    }

    fn set(&mut self, out: &mut String, cell: &Cell) {
        let style = Flags::INVERSE
            | Flags::BOLD
            | Flags::ITALIC
            | Flags::DIM
            | Flags::HIDDEN
            | Flags::STRIKEOUT
            | Flags::ALL_UNDERLINES;
        self.change(
            out,
            Self {
                fg: cell.fg,
                bg: cell.bg,
                underline: cell.underline_color(),
                flags: cell.flags & style,
                link: cell.hyperlink().map(|l| l.uri().to_owned()),
            },
        );
    }

    fn change(&mut self, out: &mut String, next: Self) {
        if *self == next {
            return;
        }
        if self.link != next.link {
            let _ = write!(out, "\x1b]8;;{}\x1b\\", next.link.as_deref().unwrap_or(""));
        }
        out.push_str("\x1b[0");
        for (flag, code) in [
            (Flags::BOLD, "1"),
            (Flags::DIM, "2"),
            (Flags::ITALIC, "3"),
            (Flags::UNDERLINE, "4"),
            (Flags::DOUBLE_UNDERLINE, "4:2"),
            (Flags::UNDERCURL, "4:3"),
            (Flags::DOTTED_UNDERLINE, "4:4"),
            (Flags::DASHED_UNDERLINE, "4:5"),
            (Flags::INVERSE, "7"),
            (Flags::HIDDEN, "8"),
            (Flags::STRIKEOUT, "9"),
        ] {
            if next.flags.contains(flag) {
                let _ = write!(out, ";{code}");
            }
        }
        write_color(out, next.fg, 38);
        write_color(out, next.bg, 48);
        if let Some(color) = next.underline {
            write_color(out, color, 58);
        }
        out.push('m');
        *self = next;
    }
}

fn write_color(out: &mut String, color: Color, base: u8) {
    let _ = match color {
        Color::Spec(Rgb { r, g, b }) => write!(out, ";{base};2;{r};{g};{b}"),
        Color::Indexed(i) => write!(out, ";{base};5;{i}"),
        // 30–37 và 90–97 (nền: 40–47, 100–107): màu có tên, khác với màu theo số.
        Color::Named(n) if (n as usize) < 8 => write!(out, ";{}", base - 8 + n as u8),
        Color::Named(n) if (n as usize) < 16 => write!(out, ";{}", base + 52 + n as u8 - 8),
        Color::Named(_) => Ok(()),
    };
}

/// Bảng màu chung cho app và cho câu trả lời "màu nền là gì" mà agent hay hỏi.
pub fn palette(index: usize) -> Rgb {
    const BASE: [u32; 16] = [
        0x1d1f27, 0xf2777a, 0x8fce7e, 0xe9c46a, 0x7aa7f0, 0xc792ea, 0x6cc7c1, 0xd0d4de, 0x5c6270, 0xff9a9c,
        0xb1e3a2, 0xffdc8f, 0xa3c4ff, 0xdcb3ff, 0x97e4de, 0xffffff,
    ];
    let set = COLORS.read().unwrap_or_else(|e| e.into_inner());
    let own = |i: usize| set.get(i).copied();
    let hex = |v: u32| Rgb { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 };
    match index {
        0..=15 => hex(own(index).unwrap_or(BASE[index])),
        16..=231 => {
            let i = index - 16;
            let level = |n: usize| if n == 0 { 0 } else { (55 + n * 40) as u8 };
            Rgb { r: level(i / 36), g: level(i / 6 % 6), b: level(i % 6) }
        }
        232..=255 => {
            let v = (8 + (index - 232) * 10) as u8;
            Rgb { r: v, g: v, b: v }
        }
        i if i == NamedColor::Background as usize => hex(own(17).unwrap_or(BACKGROUND)),
        i if i == NamedColor::Cursor as usize => hex(own(18).unwrap_or(CURSOR)),
        _ => hex(own(16).unwrap_or(FOREGROUND)),
    }
}

/// 16 màu cơ bản, chữ, nền, con trỏ. Trống là bộ mặc định.
static COLORS: RwLock<Vec<u32>> = RwLock::new(Vec::new());

/// Đổi bảng màu cho cả tiến trình này.
pub fn set_colors(colors: Vec<u32>) {
    *COLORS.write().unwrap_or_else(|e| e.into_inner()) = colors;
}

pub const BACKGROUND: u32 = 0x161616;
pub const FOREGROUND: u32 = 0xf0f0f0;
pub const CURSOR: u32 = 0xe5e5e5;

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: u16, rows: u16, input: &str) -> Screen {
        let mut s = Screen::new(Size::new(cols, rows), 100);
        s.feed(input.as_bytes());
        s
    }

    fn cells(s: &Screen) -> Vec<Vec<Cell>> {
        let g = s.term().grid();
        (-(g.history_size() as i32)..g.screen_lines() as i32)
            .map(|l| (0..g.columns()).map(|c| g[Line(l)][Column(c)].clone()).collect())
            .collect()
    }

    fn check(name: &str, cols: u16, rows: u16, input: &str) {
        let a = screen(cols, rows, input);
        let mut b = Screen::new(a.size(), 100);
        b.feed(&a.snapshot());
        let (ca, cb) = (cells(&a), cells(&b));
        assert_eq!(ca.len(), cb.len(), "{name}: số dòng");
        for (i, (x, y)) in ca.iter().zip(&cb).enumerate() {
            for (j, (p, q)) in x.iter().zip(y).enumerate() {
                assert_eq!(
                    (p.c, p.fg, p.bg, p.flags, p.zerowidth()),
                    (q.c, q.fg, q.bg, q.flags, q.zerowidth()),
                    "{name}: dòng {i} cột {j}"
                );
            }
        }
        assert_eq!(a.term().grid().cursor.point, b.term().grid().cursor.point, "{name}: con trỏ");
        assert_eq!(a.term().mode(), b.term().mode(), "{name}: chế độ");
    }

    #[test]
    fn snapshot_rebuilds_the_same_screen() {
        check("trống", 20, 5, "");
        check("tiếng Việt", 30, 5, "Xin chào, Đường phố\r\nTiê\u{301}ng Viê\u{323}t");
        check("màu", 30, 5, "\x1b[1;31mđỏ\x1b[0m \x1b[48;2;1;2;3mnền\x1b[0m \x1b[4:3;38;5;200mgợn\x1b[0m");
        check("chữ rộng", 7, 4, "日本語日本語日本語 abc");
        check("tự xuống dòng", 10, 6, "0123456789abcdefghij\r\nngắn");
        check("cuộn", 12, 4, &(0..40).map(|i| format!("dòng {i}\r\n")).collect::<String>());
        check("cuộn rồi xoá", 12, 4, &format!("{}\x1b[2J\x1b[Hmới", "a\r\n".repeat(20)));
        check("con trỏ giữa màn hình", 20, 6, "một\r\nhai\r\nba\x1b[2;2H");
        check("màn hình phụ", 20, 5, "trước\x1b[?1049h\x1b[2;3Hvim\x1b[?25l");
        check("chế độ", 20, 5, "\x1b[?1h\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[=5u\x1b[4 q$ ");
        check("bút đang bật", 20, 5, "\x1b[32mxanh chưa tắt");
        check("nền loang", 10, 4, "\x1b[41m\x1b[Kđỏ\r\n\x1b[Khai\x1b[0m\r\nba");
    }

    #[test]
    fn clearing_keeps_the_line_being_typed() {
        let mut s = screen(20, 4, "một\r\nhai\r\nba\r\nbốn\r\nnăm\r\n$ git st");
        s.keep_last_line();
        assert_eq!(s.text(100), "$ git st");
        assert_eq!(s.term().grid().cursor.point.line.0, 0);
        s.feed(b"atus");
        assert_eq!(s.text(100), "$ git status");
    }

    #[test]
    fn repair_undoes_what_a_crashed_program_left() {
        let mut s = screen(20, 4, "$ vim\r\n");
        s.feed(b"\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[?25l\x1b[>1u~");
        s.repair();
        let mode = *s.term().mode();
        assert!(!mode.intersects(
            TermMode::ALT_SCREEN
                | TermMode::MOUSE_MODE
                | TermMode::SGR_MOUSE
                | TermMode::KITTY_KEYBOARD_PROTOCOL
        ));
        assert!(mode.contains(TermMode::SHOW_CURSOR));
        assert_eq!(s.text(100), "$ vim");
    }

    #[test]
    fn answers_queries_and_reports_effects() {
        let mut s = Screen::new(Size::new(20, 5), 10);
        let fx = s.feed(b"ab\x1b[6n\x1b]0;ti\xc3\xaau \xc4\x91\xe1\xbb\x81\x07\x07");
        assert_eq!(fx.reply, b"\x1b[1;3R");
        assert_eq!(fx.title.as_deref(), Some("tiêu đề"));
        let fx = s.feed(b"\x1b]11;?\x07");
        assert!(String::from_utf8(fx.reply).unwrap().contains("rgb:1616/1616/1616"));
        assert!(!s.feed(b"\x1b[?1049h").left_alt);
        assert!(s.feed(b"\x1b[?1049l").left_alt);
    }

    #[test]
    fn text_joins_what_the_screen_folded() {
        let mut s = Screen::new(Size::new(4, 5), 50);
        s.feed(b"abc defgh ij\r\nk");
        assert_eq!(s.text(9), "abc defgh ij\nk");
    }

    #[test]
    fn text_keeps_the_last_lines_only() {
        let s = screen(20, 5, "một\r\nhai  \r\n\r\nba\r\n");
        assert_eq!(s.text(100), "một\nhai\n\nba");
        assert_eq!(s.text(2), "\nba");
    }
}
