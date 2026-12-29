//! Ảnh trong terminal.
//!
//! Chương trình gửi ảnh một lần rồi chỉ vẽ lại chữ. Nên ảnh không đi theo chữ tới app: phần chạy nền, ở chính máy
//! của chương trình đó, giữ ảnh lại, còn trên màn hình là những ô đánh dấu (xem `marks`). Ô đánh dấu là chữ như mọi
//! chữ khác: cuộn, bẻ dòng, chép màn hình, mở lại app đều đúng. App thấy ô thì hỏi ảnh, và hỏi lại được khi thiếu.

pub mod marks;
mod shelf;
mod sixel;
mod stream;
pub mod whole;

use crate::screen::{Effects, Screen};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use marks::{MARK, MOST, diacritic};
use serde::{Deserialize, Serialize};
use shelf::{Kept, png};
pub use shelf::{Shelf, is_kept};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use stream::{Piece, Stream};

/// Một ảnh sau khi mở nén không quá mức này.
const MOST_BYTES: usize = 128 * 1024 * 1024;
/// Mỗi terminal nhớ chừng này ảnh gần nhất.
const MOST_SHOWN: usize = 400;
/// Ảnh đặt thẳng lên màn hình dùng số từ đây, để không đụng số do chương trình chọn.
const SEAT: u32 = 0xfe00_0000;

const LOOSE: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Những ô mang số này hiện ảnh nào.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub id: u32,
    pub placement: u32,
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    pub cols: u16,
    pub rows: u16,
    /// Chỉ hiện một phần: trái, trên, rộng, cao.
    #[serde(default)]
    pub cut: Option<[u32; 4]>,
    /// Nằm giữa khung, không thì sát góc trên bên trái.
    #[serde(default)]
    pub middle: bool,
    /// File gốc, khi chương trình có nói.
    #[serde(default)]
    pub source: Option<PathBuf>,
}

/// Ảnh chương trình đã gửi, chờ được đặt.
#[derive(Clone)]
struct Sent {
    kept: Kept,
    source: Option<PathBuf>,
}

/// Một ảnh đặt thẳng: ô mang số `seat`, theo ảnh `image` và chỗ đặt `placement` của chương trình.
struct Seat {
    seat: u32,
    image: u32,
    placement: u32,
}

/// Lệnh Kitty đang gửi làm nhiều phần.
struct Upload {
    control: Control,
    bytes: Vec<u8>,
}

/// Mọi ảnh của một terminal.
pub struct Album {
    shelf: Shelf,
    stream: Stream,
    sent: HashMap<u32, Sent>,
    numbers: HashMap<u32, u32>,
    seats: Vec<Seat>,
    shown: VecDeque<Picture>,
    upload: Option<Upload>,
    /// File iTerm2 gửi làm nhiều phần: tham số và nội dung.
    parts: Option<(String, Vec<u8>)>,
    next: u32,
    saves: u32,
}

/// Sau khi tách ảnh ra: chữ để vẽ, việc cần làm, và ảnh mới.
pub struct Taken<'a> {
    pub text: Cow<'a, [u8]>,
    pub effects: Effects,
    pub fresh: Vec<Picture>,
}

#[derive(Clone, Default)]
struct Control(HashMap<u8, String>);

impl Control {
    fn read(text: &[u8]) -> Self {
        let text = String::from_utf8_lossy(text);
        let pairs = text.split(',').filter_map(|p| p.split_once('='));
        Self(pairs.filter(|(k, _)| k.len() == 1).map(|(k, v)| (k.as_bytes()[0], v.to_owned())).collect())
    }

    fn text(&self, key: u8) -> &str {
        self.0.get(&key).map_or("", String::as_str)
    }

    fn letter(&self, key: u8, usual: u8) -> u8 {
        self.text(key).bytes().next().unwrap_or(usual)
    }

    fn number(&self, key: u8) -> u32 {
        self.text(key).parse().unwrap_or(0)
    }

    fn has(&self, key: u8) -> bool {
        self.0.contains_key(&key)
    }
}

type Answer<T> = Result<T, &'static str>;

impl Album {
    pub fn new(shelf: Shelf, shown: Vec<Picture>) -> Self {
        let used = shown.iter().filter(|p| p.id >= SEAT).map(|p| p.id - SEAT).max().unwrap_or(0);
        Self {
            shelf,
            stream: Stream::default(),
            sent: HashMap::new(),
            numbers: HashMap::new(),
            seats: Vec::new(),
            shown: shown.into(),
            upload: None,
            parts: None,
            next: used + 1,
            saves: 0,
        }
    }

    /// Những ảnh mà màn hình này còn nhắc tới.
    pub fn seen(&self, screen: &Screen) -> Vec<Picture> {
        if self.shown.is_empty() {
            return Vec::new();
        }
        let grid = screen.term().grid();
        let mut ids = HashSet::new();
        for line in grid.topmost_line().0..=grid.bottommost_line().0 {
            let row = &grid[Line(line)];
            let marks = (0..row.len()).filter_map(|c| marks::read(&row[Column(c)]));
            ids.extend(marks.map(|m| m.id));
        }
        self.shown.iter().filter(|p| ids.contains(&p.id)).cloned().collect()
    }

    pub fn all(&self) -> Vec<Picture> {
        self.shown.iter().cloned().collect()
    }

    /// Đưa chữ chương trình vừa in vào màn hình, ảnh thì giữ lại.
    pub fn take<'a>(&mut self, bytes: &'a [u8], screen: &mut Screen) -> Taken<'a> {
        if self.stream.is_plain(bytes) {
            return Taken { text: Cow::Borrowed(bytes), effects: screen.feed(bytes), fresh: Vec::new() };
        }
        let mut stream = std::mem::take(&mut self.stream);
        let mut desk = Desk { screen, text: Vec::new(), effects: Effects::default(), fresh: Vec::new() };
        stream.split(bytes, &mut |piece| match piece {
            Piece::Text(text) => desk.print(text),
            Piece::Kitty(body) => self.kitty(&body, &mut desk),
            Piece::Iterm(body) => self.iterm(&body, &mut desk),
            Piece::Sixel(body) => {
                let sent =
                    sixel::decode(&body).and_then(|(w, h, px)| self.keep(&png(w, h, &px, true)?, None));
                if let Some(sent) = sent {
                    self.seat(0, 0, &sent, Room::default(), &mut desk);
                    desk.print(b"\r");
                }
            }
            Piece::CellSize => {
                let (w, h) = desk.screen.cell;
                desk.effects.reply.extend(format!("\x1b[6;{h};{w}t").bytes());
            }
        });
        self.stream = stream;
        while self.shown.len() > MOST_SHOWN {
            self.shown.pop_front();
        }
        Taken { text: Cow::Owned(desk.text), effects: desk.effects, fresh: desk.fresh }
    }

    fn keep(&mut self, bytes: &[u8], source: Option<PathBuf>) -> Option<Sent> {
        let kept = self.shelf.keep(bytes)?;
        self.saves += 1;
        if self.saves.is_multiple_of(64) {
            let shelf = self.shelf.clone();
            std::thread::spawn(move || shelf.tidy());
        }
        Some(Sent { kept, source })
    }

    fn show(&mut self, picture: Picture, desk: &mut Desk) {
        self.shown.retain(|p| (p.id, p.placement) != (picture.id, picture.placement));
        self.shown.push_back(picture.clone());
        desk.fresh.push(picture);
    }

    // ── Kitty ──

    fn kitty(&mut self, body: &[u8], desk: &mut Desk) {
        let (head, load) =
            body.iter().position(|b| *b == b';').map_or((body, &[][..]), |at| (&body[..at], &body[at + 1..]));
        let control = Control::read(head);
        let load = LOOSE.decode(load);
        let more = control.number(b'm') == 1;
        let begins = b"aiIfts".iter().any(|k| control.has(*k));
        let mut upload = match self.upload.take() {
            Some(upload) if !begins => upload,
            _ => Upload { control, bytes: Vec::new() },
        };
        let Ok(load) = load else {
            return self.answer(&upload.control, upload.control.number(b'i'), Err("EINVAL:bad base64"), desk);
        };
        upload.bytes.extend(load);
        if upload.bytes.len() > MOST_BYTES {
            return self.answer(
                &upload.control,
                upload.control.number(b'i'),
                Err("EFBIG:too much data"),
                desk,
            );
        }
        if more {
            self.upload = Some(upload);
            return;
        }
        let Upload { control, bytes } = upload;
        self.act(&control, bytes, desk);
    }

    fn act(&mut self, control: &Control, bytes: Vec<u8>, desk: &mut Desk) {
        let known = self.numbers.get(&control.number(b'I')).copied().filter(|_| control.has(b'I'));
        let asked = Some(control.number(b'i')).filter(|i| *i > 0);
        match control.letter(b'a', b't') {
            b'q' => {
                let done = open(control, bytes)
                    .and_then(|(bytes, _)| shelf::kind(&bytes).map(drop).ok_or("EBADPNG:not a picture"));
                self.answer(control, asked.unwrap_or(0), done, desk);
            }
            what @ (b't' | b'T') => {
                let id = asked.unwrap_or_else(|| self.fresh_id());
                if control.has(b'I') {
                    self.numbers.insert(control.number(b'I'), id);
                }
                let sent = open(control, bytes)
                    .and_then(|(bytes, source)| self.keep(&bytes, source).ok_or("EBADPNG:not a picture"));
                let done = sent.map(|sent| {
                    self.sent.insert(id, sent.clone());
                    if what == b'T' {
                        self.place(control, id, &sent, desk);
                    }
                });
                self.answer(control, id, done, desk);
            }
            b'p' => {
                let id = asked.or(known).unwrap_or(0);
                let done = self.sent.get(&id).cloned().ok_or("ENOENT:no such picture");
                let done = done.map(|sent| self.place(control, id, &sent, desk));
                self.answer(control, id, done, desk);
            }
            b'd' => self.delete(control, asked, known, desk),
            _ => self.answer(control, asked.unwrap_or(0), Err("EINVAL:not supported"), desk),
        }
    }

    fn fresh_id(&mut self) -> u32 {
        (0x7f00_0000..).find(|id| !self.sent.contains_key(id)).unwrap_or(1)
    }

    fn answer(&self, control: &Control, id: u32, done: Answer<()>, desk: &mut Desk) {
        let quiet = control.number(b'q');
        if !(control.has(b'i') || control.has(b'I')) || quiet >= 2 || quiet == 1 && done.is_ok() {
            return;
        }
        let mut text = format!("\x1b_Gi={id}");
        for key in (*b"Ip").into_iter().filter(|k| control.has(*k)) {
            let _ = write!(text, ",{}={}", key as char, control.number(key));
        }
        let _ = write!(text, ";{}\x1b\\", done.err().unwrap_or("OK"));
        desk.effects.reply.extend(text.bytes());
    }

    fn place(&mut self, control: &Control, id: u32, sent: &Sent, desk: &mut Desk) {
        let cut = [control.number(b'x'), control.number(b'y'), control.number(b'w'), control.number(b'h')];
        let room = Room {
            cols: control.number(b'c'),
            rows: control.number(b'r'),
            cut: cut.iter().any(|v| *v > 0).then_some(cut),
            stay: control.number(b'C') == 1,
        };
        let placement = control.number(b'p');
        if control.number(b'U') == 1 {
            let (cols, rows) = room.fit(&sent.kept, desk.screen, u32::MAX);
            let picture = sent.picture(id, placement, (cols, rows), room.cut, true);
            return self.show(picture, desk);
        }
        self.seat(id, placement, sent, room, desk);
    }

    /// Đặt ảnh ngay tại con trỏ, bằng cách in ra những ô đánh dấu.
    fn seat(&mut self, image: u32, placement: u32, sent: &Sent, room: Room, desk: &mut Desk) {
        // Cùng ảnh, cùng chỗ đặt thì là dời đi, không phải thêm một bản nữa.
        if placement > 0 {
            let moved: HashSet<u32> = self
                .seats
                .extract_if(.., |s| (s.image, s.placement) == (image, placement))
                .map(|s| s.seat)
                .collect();
            desk.erase(&moved);
        }
        let seat = SEAT + self.next;
        self.next = self.next % 0xff_ffff + 1;
        let grid = desk.screen.term().grid();
        let (at, wide, tall) = (grid.cursor.point, grid.columns(), grid.screen_lines());
        let left = at.column.0;
        let (cols, mut rows) = room.fit(&sent.kept, desk.screen, (wide - left) as u32);
        let whole = (cols, rows);
        if room.stay {
            // Con trỏ đứng yên nghĩa là màn hình không cuộn, phần thừa bị cắt.
            rows = rows.min((tall as i32 - at.line.0).max(1) as u16);
        }
        let color = seat.to_be_bytes();
        let high = diacritic(usize::from(color[0]));
        let mut text = String::new();
        for row in 0..rows {
            let _ = write!(text, "\x1b[{}G\x1b[0;38;2;{};{};{}m", left + 1, color[1], color[2], color[3]);
            for col in 0..cols.min((wide - left) as u16) {
                text.extend([MARK, diacritic(row.into()), diacritic(col.into()), high]);
            }
            if row + 1 < rows {
                text.push_str("\x1b[0m\x1bD");
            }
        }
        if room.stay {
            let _ = write!(text, "\x1b[{}G", left + 1);
            if rows > 1 {
                let _ = write!(text, "\x1b[{}A", rows - 1);
            }
        }
        text.push_str(&desk.screen.pen());
        self.seats.push(Seat { seat, image, placement });
        if self.seats.len() > MOST_SHOWN {
            self.seats.remove(0);
        }
        self.show(sent.picture(seat, 0, whole, room.cut, false), desk);
        desk.print(text.as_bytes());
    }

    fn delete(&mut self, control: &Control, id: Option<u32>, known: Option<u32>, desk: &mut Desk) {
        let what = control.letter(b'd', b'a');
        let placement = control.number(b'p');
        let (x, y) = (control.number(b'x') as usize, control.number(b'y') as usize);
        let grid = desk.screen.term().grid();
        let cursor = grid.cursor.point;
        // Kiểu xoá theo chỗ: có ô nào của ảnh nằm ở đó không.
        let here: Option<HashSet<u32>> = match what.to_ascii_lowercase() {
            b'c' => Some(desk.under(|line, col| (line, col) == (cursor.line.0 as usize, cursor.column.0))),
            b'p' | b'q' => Some(desk.under(|line, col| (line + 1, col + 1) == (y, x))),
            b'x' => Some(desk.under(|_, col| col + 1 == x)),
            b'y' => Some(desk.under(|line, _| line + 1 == y)),
            _ => None,
        };
        let hit = |s: &Seat| match what.to_ascii_lowercase() {
            b'a' => true,
            b'i' | b'n' => {
                let wanted = if what.eq_ignore_ascii_case(&b'n') { known } else { id };
                wanted == Some(s.image) && (placement == 0 || placement == s.placement)
            }
            b'r' => (x..=y).contains(&(s.image as usize)),
            _ => here.as_ref().is_some_and(|h| h.contains(&s.seat)),
        };
        let gone: HashSet<u32> = self.seats.extract_if(.., |s| hit(s)).map(|s| s.seat).collect();
        desk.erase(&gone);
        // Chữ hoa là bỏ luôn dữ liệu. Ô đánh dấu nào còn trên màn hình thì vẫn giữ ảnh cho nó: cuộn lại phải còn thấy.
        match what {
            b'A' => self.sent.clear(),
            b'I' | b'N' if placement == 0 => {
                if let Some(id) = if what == b'I' { id } else { known } {
                    self.sent.remove(&id);
                }
            }
            b'R' => self.sent.retain(|id, _| !(x..=y).contains(&(*id as usize))),
            _ => {}
        }
        if self.upload.is_some() {
            self.upload = None;
        }
    }

    // ── iTerm2 ──

    fn iterm(&mut self, body: &[u8], desk: &mut Desk) {
        let (args, load) = if let Some(rest) = body.strip_prefix(b"File=") {
            let Some(at) = rest.iter().position(|b| *b == b':') else { return };
            (
                String::from_utf8_lossy(&rest[..at]).into_owned(),
                LOOSE.decode(&rest[at + 1..]).unwrap_or_default(),
            )
        } else if let Some(rest) = body.strip_prefix(b"MultipartFile=") {
            self.parts = Some((String::from_utf8_lossy(rest).into_owned(), Vec::new()));
            return;
        } else if let Some(rest) = body.strip_prefix(b"FilePart=") {
            if let Some((_, all)) = self.parts.as_mut().filter(|(_, all)| all.len() < MOST_BYTES) {
                all.extend(LOOSE.decode(rest).unwrap_or_default());
            }
            return;
        } else {
            let Some(parts) = self.parts.take() else { return };
            parts
        };
        let get = |name: &str| {
            args.split(';').find_map(|a| a.split_once('=').filter(|(k, _)| *k == name)).map(|a| a.1)
        };
        // `inline=0` là gửi file để tải về, không phải để xem.
        if get("inline") != Some("1") {
            return;
        }
        let source = get("name").and_then(|n| LOOSE.decode(n).ok()).and_then(|n| String::from_utf8(n).ok());
        let source = source.map(PathBuf::from).filter(|p| p.is_absolute());
        let Some(sent) = self.keep(&load, source) else { return };
        let grid = desk.screen.term().grid();
        let (wide, tall) = (grid.columns() as u32, grid.screen_lines() as u32);
        let (w, h) = desk.screen.cell;
        let cells = |text: Option<&str>, cell: u16, all: u32| {
            let text = text.unwrap_or("auto");
            let number = |t: &str| t.parse::<u32>().unwrap_or(0);
            if let Some(px) = text.strip_suffix("px") {
                number(px).div_ceil(u32::from(cell))
            } else if let Some(part) = text.strip_suffix('%') {
                all * number(part) / 100
            } else {
                number(text)
            }
        };
        let room = Room {
            cols: cells(get("width"), w, wide),
            rows: cells(get("height"), h, tall),
            ..Room::default()
        };
        self.seat(0, 0, &sent, room, desk);
    }
}

impl Sent {
    fn picture(
        &self,
        id: u32,
        placement: u32,
        (cols, rows): (u16, u16),
        cut: Option<[u32; 4]>,
        middle: bool,
    ) -> Picture {
        let Kept { file, width, height } = self.kept.clone();
        Picture { id, placement, file, width, height, cols, rows, cut, middle, source: self.source.clone() }
    }
}

/// Chỗ chương trình xin cho một ảnh; 0 là tự tính.
#[derive(Clone, Copy, Default)]
struct Room {
    cols: u32,
    rows: u32,
    cut: Option<[u32; 4]>,
    stay: bool,
}

impl Room {
    /// Số cột và số hàng, giữ đúng tỉ lệ ảnh khi chỉ biết một chiều.
    fn fit(&self, kept: &Kept, screen: &Screen, wide: u32) -> (u16, u16) {
        let (w, h) = self.cut.map_or((kept.width, kept.height), |[x, y, w, h]| {
            let rest = |asked: u32, all: u32, from: u32| {
                let left = all.saturating_sub(from).max(1);
                if asked == 0 { left } else { asked.min(left) }
            };
            (rest(w, kept.width, x), rest(h, kept.height, y))
        });
        let (cell_w, cell_h) = (f64::from(screen.cell.0), f64::from(screen.cell.1));
        let (w, h) = (f64::from(w) / cell_w, f64::from(h) / cell_h);
        let whole = |v: f64| (v - 0.01).ceil().clamp(1., f64::from(MOST)) as u16;
        let most = |v: u32| v.min(u32::from(MOST)) as u16;
        match (self.cols, self.rows) {
            (0, 0) if w > f64::from(wide) => (whole(f64::from(wide)), whole(h * f64::from(wide) / w)),
            (0, 0) => (whole(w), whole(h)),
            (cols, 0) => (most(cols), whole(h * f64::from(cols) / w)),
            (0, rows) => (whole(w * f64::from(rows) / h), most(rows)),
            (cols, rows) => (most(cols), most(rows)),
        }
    }
}

/// Màn hình đang vẽ dở, và mọi thứ phải gửi đi sau đó.
struct Desk<'a> {
    screen: &'a mut Screen,
    text: Vec<u8>,
    effects: Effects,
    fresh: Vec<Picture>,
}

impl Desk<'_> {
    fn print(&mut self, text: &[u8]) {
        let more = self.screen.feed(text);
        self.effects.add(more);
        self.text.extend_from_slice(text);
    }

    /// Ảnh đặt thẳng nào có ô nằm ở chỗ `spot` chọn.
    fn under(&self, spot: impl Fn(usize, usize) -> bool) -> HashSet<u32> {
        let grid = self.screen.term().grid();
        let mut found = HashSet::new();
        for line in 0..grid.screen_lines() {
            for col in (0..grid.columns()).filter(|&c| spot(line, c)) {
                found.extend(marks::read(&grid[Line(line as i32)][Column(col)]).map(|m| m.id));
            }
        }
        found
    }

    /// Xoá trắng ô của những ảnh này trên màn hình.
    fn erase(&mut self, seats: &HashSet<u32>) {
        let term = self.screen.term();
        if seats.is_empty() || term.mode().contains(TermMode::ORIGIN) {
            return;
        }
        let grid = term.grid();
        let mut text = String::new();
        for line in 0..grid.screen_lines() {
            let row = &grid[Line(line as i32)];
            let mine = |c: usize| marks::read(&row[Column(c)]).is_some_and(|m| seats.contains(&m.id));
            let mut col = 0;
            while col < row.len() {
                let len = (col..row.len()).take_while(|&c| mine(c)).count();
                if len > 0 {
                    let _ = write!(text, "\x1b[{};{}H\x1b[{len}X", line + 1, col + 1);
                }
                col += len.max(1);
            }
        }
        if text.is_empty() {
            return;
        }
        let at = grid.cursor.point;
        let back = format!("\x1b[0m{text}\x1b[{};{}H{}", at.line.0 + 1, at.column.0 + 1, self.screen.pen());
        self.print(back.as_bytes());
    }
}

/// Lấy dữ liệu của lệnh Kitty, về dạng file ảnh. Kèm file gốc nếu nó gửi đường dẫn.
fn open(control: &Control, bytes: Vec<u8>) -> Answer<(Vec<u8>, Option<PathBuf>)> {
    let (mut bytes, source) = match control.letter(b't', b'd') {
        b'd' => (bytes, None),
        medium @ (b'f' | b't') => {
            let path = PathBuf::from(String::from_utf8(bytes).map_err(|_| "EINVAL:bad path")?);
            let read = read_part(&path, control.number(b'S').into(), control.number(b'O').into())?;
            let temporary = path.starts_with(std::env::temp_dir()) || path.starts_with("/tmp");
            if medium == b't' && temporary && path.to_string_lossy().contains("tty-graphics-protocol") {
                let _ = std::fs::remove_file(&path);
            }
            (read, (medium == b'f' && !temporary).then_some(path))
        }
        // Bộ nhớ chung chỉ dùng được khi cùng máy; báo lỗi để chương trình gửi cách khác.
        _ => return Err("EINVAL:not supported"),
    };
    if control.letter(b'o', b' ') == b'z' {
        let mut whole = Vec::new();
        let unpacked =
            flate2::read::ZlibDecoder::new(&bytes[..]).take(MOST_BYTES as u64 + 1).read_to_end(&mut whole);
        unpacked.map_err(|_| "EINVAL:bad compressed data")?;
        bytes = whole;
    }
    if bytes.len() > MOST_BYTES {
        return Err("EFBIG:too much data");
    }
    let alpha = match control.text(b'f') {
        "100" => return Ok((bytes, source)),
        "24" => false,
        "" | "32" => true,
        _ => return Err("EINVAL:unknown format"),
    };
    png(control.number(b's'), control.number(b'v'), &bytes, alpha)
        .map(|b| (b, source))
        .ok_or("ENODATA:not enough pixels")
}

fn read_part(path: &Path, size: u64, from: u64) -> Answer<Vec<u8>> {
    let hidden =
        ["/proc", "/sys", "/dev"].iter().any(|p| path.starts_with(p)) && !path.starts_with("/dev/shm");
    // Đường dẫn mạng trên Windows: chỉ mở thử cũng gửi tên người dùng đi.
    if !path.is_absolute() || hidden || path.to_string_lossy().starts_with("\\\\") {
        return Err("EPERM:not allowed");
    }
    let meta = path.metadata().map_err(|_| "ENOENT:cannot read the file")?;
    if !meta.is_file() || meta.len() > MOST_BYTES as u64 {
        return Err("EINVAL:not a file that can be shown");
    }
    let mut file = std::fs::File::open(path).map_err(|_| "ENOENT:cannot read the file")?;
    let mut bytes = Vec::new();
    let most = if size > 0 { size } else { MOST_BYTES as u64 };
    file.seek(SeekFrom::Start(from))
        .and_then(|_| file.take(most).read_to_end(&mut bytes))
        .map_err(|_| "EIO:cannot read the file")?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;
