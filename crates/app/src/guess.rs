//! Hiện ngay chữ vừa gõ vào terminal của máy ở xa, trước khi máy đó dội lại.
//!
//! Chỉ đoán khi đã thấy đúng ô này vừa dội lại một chữ, nên mật khẩu hay phím lệnh của vim không bao giờ hiện ra. Đoán
//! chỉ là lớp vẽ đè: màn hình thật vẫn do máy kia quyết định, và khác đi là bỏ phần đoán ngay.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use x_agents_core::screen::Screen;

/// Dội lại nhanh hơn mức này thì mắt không thấy trễ, khỏi đoán.
const QUICK: Duration = Duration::from_millis(25);
/// Dán cả đoạn dài thì cứ chờ máy kia.
const LONGEST: usize = 64;

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Char(char),
    Erase,
}

#[derive(Default)]
pub struct Guess {
    waiting: VecDeque<(Key, Instant)>,
    /// Cột con trỏ trước phím đầu tiên còn chờ.
    base: usize,
    /// Đã thấy ô này dội lại chữ.
    sure: bool,
    /// Màn hình đang ở chỗ không khớp phím nào.
    astray: bool,
    /// Bao nhiêu chữ liền trước con trỏ là do mình vừa gõ, để biết được phép đoán xoá tới đâu.
    own: usize,
    /// Từ lúc gõ tới lúc chữ dội lại.
    trip: Option<Duration>,
    /// Vừa gửi thứ không đoán được: chờ nó xong đã.
    hold: Option<Instant>,
}

/// Phần vẽ đè lên một dòng.
pub struct Shown {
    pub line: i32,
    pub from: usize,
    pub cells: Vec<Cell>,
    pub cursor: usize,
}

impl Shown {
    pub fn cell(&self, line: i32, col: usize) -> Option<&Cell> {
        if line != self.line {
            return None;
        }
        self.cells.get(col.checked_sub(self.from)?)
    }
}

/// Con trỏ nằm đâu. Vài agent giấu con trỏ thật rồi tự vẽ một ô đảo màu: khi đó lấy ô ấy, miễn là chỉ có một.
fn cursor(screen: &Screen) -> Option<(Point, bool)> {
    let term = screen.term();
    let grid = term.grid();
    if term.mode().contains(TermMode::SHOW_CURSOR) {
        return (!grid.cursor.input_needs_wrap).then_some((grid.cursor.point, false));
    }
    let mut found = None;
    for line in 0..grid.screen_lines() as i32 {
        for col in 0..grid.columns() {
            let at = Point::new(Line(line), Column(col));
            if grid[at].flags.contains(Flags::INVERSE) && found.replace(at).is_some() {
                return None;
            }
        }
    }
    Some((found?, true))
}

/// Gõ đè lên ô này được: ô trống, hoặc chữ gợi ý mờ của shell.
fn is_free(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\0')
        || cell.flags.contains(Flags::DIM)
        || matches!(cell.fg, Color::Named(NamedColor::BrightBlack) | Color::Indexed(8))
}

/// Chữ chiếm đúng một ô và không dính vào chữ bên cạnh.
fn is_simple(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{2ff}' | '\u{370}'..='\u{52f}' | '\u{1e00}'..='\u{1fff}'
        | '\u{2010}'..='\u{2027}')
}

impl Guess {
    pub fn clear(&mut self) {
        self.waiting.clear();
        (self.sure, self.astray, self.own) = (false, false, 0);
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Chưa biết đường này trễ bao nhiêu thì chờ lâu: lúc đó cũng chưa vẽ gì.
    fn patience(&self) -> Duration {
        const LONG: Duration = Duration::from_secs(4);
        self.trip.map_or(LONG, |t| (t * 5 / 2).clamp(Duration::from_millis(500), LONG))
    }

    /// Chờ quá lâu mà không thấy dội lại: ô này không hiện chữ. `true` nếu phải vẽ lại.
    pub fn expire(&mut self, now: Instant) -> bool {
        let late = self.waiting.front().is_some_and(|(_, at)| now.duration_since(*at) > self.patience());
        if late {
            self.clear();
        }
        late
    }

    /// Người dùng vừa gõ những byte này, `screen` là màn hình trước đó.
    pub fn typed(&mut self, bytes: &[u8], screen: &Screen, now: Instant) {
        self.expire(now);
        let keys: Option<Vec<Key>> = match std::str::from_utf8(bytes) {
            Ok("\x7f" | "\x08") => Some(vec![Key::Erase]),
            Ok(text) if text.len() <= LONGEST * 3 && text.chars().all(is_simple) => {
                Some(text.chars().map(Key::Char).collect())
            }
            _ => None,
        };
        let Some(keys) = keys else {
            self.clear();
            self.hold = Some(now);
            return;
        };
        if let Some(since) = self.hold {
            if now.duration_since(since) < self.trip.unwrap_or(QUICK) * 3 / 2 {
                return;
            }
            self.hold = None;
        }
        if self.waiting.is_empty() {
            let Some((at, _)) = cursor(screen) else { return self.clear() };
            (self.base, self.astray) = (at.column.0, false);
        }
        for key in keys {
            // Hết chữ của mình thì không biết phím xoá sẽ làm gì, có khi là ăn vào dấu nhắc.
            let (_, end, low) = self.outcome(self.waiting.len());
            if key == Key::Erase && (self.base - low >= self.own && end == low) {
                self.waiting.clear();
                self.own = 0;
                self.hold = Some(now);
                return;
            }
            self.waiting.push_back((key, now));
        }
        if self.waiting.len() > LONGEST {
            self.clear();
        }
    }

    /// Sau `count` phím đầu: chữ mới gõ, cột con trỏ, và cột thấp nhất đã xoá tới.
    fn outcome(&self, count: usize) -> (Vec<char>, usize, usize) {
        let (mut text, mut low) = (Vec::new(), self.base);
        for (key, _) in self.waiting.iter().take(count) {
            match key {
                Key::Char(c) => text.push(*c),
                Key::Erase if text.pop().is_none() => low = low.saturating_sub(1),
                Key::Erase => {}
            }
        }
        let end = low + text.len();
        (text, end, low)
    }

    /// Màn hình vừa đổi: xem máy kia đã làm tới phím nào.
    pub fn seen(&mut self, screen: &Screen, now: Instant) {
        if self.waiting.is_empty() {
            return;
        }
        let Some((at, _)) = cursor(screen) else {
            self.astray = true;
            return;
        };
        // Phím vừa gửi chưa kịp tới nơi thì chưa thể có kết quả.
        let soonest = self.trip.map_or(Duration::ZERO, |t| t * 3 / 5);
        let ripe = self.waiting.iter().take_while(|(_, sent)| now.duration_since(*sent) >= soonest).count();
        let row = &screen.term().grid()[at.line];
        let done = (0..=ripe).rev().find(|&count| {
            let (text, end, low) = self.outcome(count);
            end == at.column.0 && text.iter().enumerate().all(|(i, c)| row[Column(low + i)].c == *c)
        });
        self.astray = done.is_none();
        let Some(count @ 1..) = done else { return };
        let mut last = now;
        for (key, sent) in self.waiting.drain(..count) {
            last = sent;
            match key {
                Key::Char(_) => (self.own, self.sure) = (self.own + 1, true),
                Key::Erase => self.own = self.own.saturating_sub(1),
            }
        }
        self.base = at.column.0;
        let trip = now.duration_since(last);
        self.trip = Some(self.trip.map_or(trip, |t| (t * 7 + trip * 3) / 10));
    }

    /// Những ô cần vẽ khác màn hình thật.
    pub fn shown(&self, screen: &Screen) -> Option<Shown> {
        if !self.sure || self.astray || self.waiting.is_empty() || self.trip? < QUICK {
            return None;
        }
        let (at, drawn) = cursor(screen)?;
        let grid = screen.term().grid();
        let (text, end, low) = self.outcome(self.waiting.len());
        let row = &grid[at.line];
        // Chèn vào giữa dòng hay sắp hết dòng thì phần sau còn xô đi, đoán dễ sai.
        let last = end.max(self.base);
        if at.column.0 != self.base || last + 1 >= grid.columns() {
            return None;
        }
        let free = |col: usize| {
            is_free(&row[Column(col)]) || (drawn && col == self.base && row[Column(col)].c == ' ')
        };
        if !(self.base..=last).all(free) {
            return None;
        }
        let mut cells: Vec<Cell> = (low..=last)
            .map(|col| {
                let under = &row[Column(col)];
                let mut cell = Cell { c: text.get(col - low).copied().unwrap_or(' '), ..Cell::default() };
                if !under.flags.contains(Flags::INVERSE) {
                    cell.bg = under.bg;
                }
                cell
            })
            .collect();
        if drawn && let Some(cell) = cells.get_mut(end - low) {
            cell.flags.insert(Flags::INVERSE);
        }
        Some(Shown { line: at.line.0, from: low, cells, cursor: end })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x_agents_core::screen::Size;

    struct Far {
        screen: Screen,
        guess: Guess,
        now: Instant,
    }

    impl Far {
        fn new(prompt: &str) -> Self {
            let mut screen = Screen::new(Size::new(40, 5), 100);
            screen.feed(prompt.as_bytes());
            Self { screen, guess: Guess::default(), now: Instant::now() }
        }

        fn key(&mut self, text: &str) {
            self.guess.typed(text.as_bytes(), &self.screen, self.now);
        }

        fn echo(&mut self, after: u64, text: &str) {
            self.now += Duration::from_millis(after);
            self.screen.feed(text.as_bytes());
            self.guess.seen(&self.screen, self.now);
        }

        fn drawn(&self) -> Option<(usize, String, usize)> {
            let shown = self.guess.shown(&self.screen)?;
            Some((shown.from, shown.cells.iter().map(|c| c.c).collect(), shown.cursor))
        }
    }

    #[test]
    fn shows_letters_early_once_the_field_has_echoed() {
        let mut far = Far::new("$ ");
        far.key("l");
        assert!(far.drawn().is_none(), "chưa biết ô này có hiện chữ không");
        far.echo(80, "l");
        far.key("s");
        far.key(" ế");
        assert_eq!(far.drawn(), Some((3, "s ế ".into(), 6)));
        far.echo(80, "s");
        assert_eq!(far.drawn(), Some((4, " ế ".into(), 6)));
        far.echo(5, " ế");
        assert!(far.drawn().is_none() && !far.guess.is_waiting());
    }

    #[test]
    fn erases_only_what_was_typed_here() {
        let mut far = Far::new("$ ");
        far.key("a");
        far.echo(80, "a");
        far.key("\x7f");
        assert_eq!(far.drawn(), Some((2, "  ".into(), 2)));
        // Xoá tiếp là chạm vào dấu nhắc: thôi đoán.
        far.key("\x7f");
        assert!(far.drawn().is_none());
        far.echo(80, "\x08 \x08");
        assert!(far.drawn().is_none());
    }

    #[test]
    fn a_typing_tool_that_rewrites_letters_does_not_flicker() {
        let mut far = Far::new("$ ");
        far.key("x");
        far.echo(80, "x");
        far.key("a");
        far.now += Duration::from_millis(10);
        far.key("\x7f");
        far.key("â");
        assert_eq!(far.drawn(), Some((3, "â ".into(), 4)));
        far.echo(70, "a");
        assert_eq!(far.drawn(), Some((3, "â ".into(), 4)));
        far.echo(10, "\x08 \x08â");
        assert!(!far.guess.is_waiting());
    }

    #[test]
    fn passwords_and_commands_never_show() {
        let mut far = Far::new("$ ");
        far.key("a");
        far.echo(80, "a");
        far.key("\r");
        far.echo(80, "\r\nPassword: ");
        far.now += Duration::from_millis(200);
        far.key("b");
        far.key("i");
        assert!(far.drawn().is_none());
        far.now += Duration::from_millis(700);
        assert!(far.guess.expire(far.now) && !far.guess.is_waiting());
        far.key("m");
        assert!(far.drawn().is_none());
    }

    #[test]
    fn follows_agents_that_draw_their_own_cursor() {
        let mut far = Far::new("\x1b[?25l> \x1b[7m \x1b[0m\r\n-----\r\n? help");
        far.key("h");
        far.echo(90, "\x1b[1;1H> h\x1b[7m \x1b[0m\x1b[3;1H");
        far.key("i");
        let shown = far.guess.shown(&far.screen).unwrap();
        assert_eq!((shown.line, shown.from, shown.cursor), (0, 3, 4));
        assert!(shown.cells[1].flags.contains(Flags::INVERSE) && shown.cells[0].c == 'i');
        // Dòng gõ bị đẩy xuống vì có chữ mới ở trên: vẫn đi theo.
        far.echo(10, "\x1b[2J\x1b[1;1Hxin\r\n> h\x1b[7m \x1b[0m");
        assert_eq!(far.guess.shown(&far.screen).unwrap().line, 1);
    }

    #[test]
    fn leaves_the_middle_of_a_line_alone() {
        let mut far = Far::new("$ ");
        far.key("a");
        far.echo(80, "a");
        far.screen.feed(b"bc\x1b[2D");
        far.key("x");
        assert!(far.drawn().is_none());
        // Chữ gợi ý mờ của shell thì đè lên được.
        let mut far = Far::new("$ ");
        far.key("g");
        far.echo(80, "g\x1b[90mit push\x1b[0m\x1b[7D");
        far.key("i");
        assert!(far.drawn().is_some());
    }
}
