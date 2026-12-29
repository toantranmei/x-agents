//! Tách ảnh ra khỏi dòng chữ mà chương trình in: Kitty (`ESC _ G`), iTerm2 (`OSC 1337`) và Sixel (`DCS q`).

use memchr::{memchr, memchr2};

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// Một lệnh dài hơn mức này thì bỏ, kẻo chương trình hỏng làm đầy bộ nhớ.
const MOST: usize = 96 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Piece<'a> {
    Text(&'a [u8]),
    /// Phần sau `G`.
    Kitty(Vec<u8>),
    /// Phần sau `1337;`.
    Iterm(Vec<u8>),
    /// Từ tham số trước `q` trở đi.
    Sixel(Vec<u8>),
    /// `CSI 16 t`: một ô rộng cao bao nhiêu điểm ảnh.
    CellSize,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Kitty,
    Iterm,
    Sixel,
}

enum Start {
    No,
    /// Chưa đủ chữ để biết.
    Unsure,
    /// Bỏ qua chừng này byte rồi tới nội dung.
    Body(Kind, usize),
    CellSize,
}

#[derive(Default)]
pub struct Stream {
    /// Phần đầu một lệnh bị cắt ngang giữa hai lần đọc.
    held: Vec<u8>,
    inside: Option<Kind>,
    body: Vec<u8>,
    /// Lần đọc trước dừng ngay sau `ESC` ở trong lệnh.
    esc: bool,
    lost: bool,
}

fn starts(bytes: &[u8]) -> Start {
    let is = |whole: &[u8]| bytes.starts_with(whole);
    let may = |whole: &[u8]| whole.starts_with(bytes);
    match bytes.get(1) {
        None => Start::Unsure,
        Some(b'_') if is(b"\x1b_G") => Start::Body(Kind::Kitty, 3),
        Some(b'_') if bytes.len() == 2 => Start::Unsure,
        Some(b'[') if is(b"\x1b[16t") => Start::CellSize,
        Some(b'[') if may(b"\x1b[16t") => Start::Unsure,
        Some(b']') => {
            let kinds: [&[u8]; 4] = [
                b"\x1b]1337;File=",
                b"\x1b]1337;MultipartFile=",
                b"\x1b]1337;FilePart=",
                b"\x1b]1337;FileEnd",
            ];
            if kinds.iter().any(|k| is(k)) {
                Start::Body(Kind::Iterm, b"\x1b]1337;".len())
            } else if kinds.iter().any(|k| may(k)) {
                Start::Unsure
            } else {
                Start::No
            }
        }
        Some(b'P') => {
            let digits = bytes[2..].iter().take_while(|b| b.is_ascii_digit() || **b == b';').count();
            match bytes.get(2 + digits) {
                Some(b'q') => Start::Body(Kind::Sixel, 2),
                None if digits < 24 => Start::Unsure,
                _ => Start::No,
            }
        }
        _ => Start::No,
    }
}

impl Stream {
    /// Đợt chữ này không dính gì tới ảnh, đưa thẳng cho màn hình được.
    pub fn is_plain(&self, bytes: &[u8]) -> bool {
        if self.inside.is_some() || !self.held.is_empty() {
            return false;
        }
        let mut from = 0;
        while let Some(at) = memchr(ESC, &bytes[from..]) {
            if !matches!(starts(&bytes[from + at..]), Start::No) {
                return false;
            }
            from += at + 1;
        }
        true
    }

    pub fn split(&mut self, bytes: &[u8], each: &mut dyn FnMut(Piece)) {
        let joined;
        let bytes = if self.held.is_empty() {
            bytes
        } else {
            let mut all = std::mem::take(&mut self.held);
            all.extend_from_slice(bytes);
            joined = all;
            &joined
        };
        // `text` là đầu của phần chữ chưa đưa đi, `at` là chỗ đang xét.
        let (mut text, mut at) = (0, 0);
        while at < bytes.len() {
            if let Some(kind) = self.inside {
                at = self.fill(kind, bytes, at, each);
                text = at;
                continue;
            }
            let Some(next) = memchr(ESC, &bytes[at..]) else { break };
            at += next;
            match starts(&bytes[at..]) {
                Start::No => at += 1,
                Start::Unsure => {
                    self.held = bytes[at..].to_vec();
                    if text < at {
                        each(Piece::Text(&bytes[text..at]));
                    }
                    return;
                }
                start => {
                    if text < at {
                        each(Piece::Text(&bytes[text..at]));
                    }
                    match start {
                        Start::Body(kind, skip) => {
                            self.inside = Some(kind);
                            at += skip;
                        }
                        _ => {
                            each(Piece::CellSize);
                            at += b"\x1b[16t".len();
                        }
                    }
                    text = at;
                }
            }
        }
        if text < bytes.len() {
            each(Piece::Text(&bytes[text..]));
        }
    }

    /// Đọc tiếp nội dung lệnh từ `at`. Trả về chỗ đọc tiếp.
    fn fill(&mut self, kind: Kind, bytes: &[u8], mut at: usize, each: &mut dyn FnMut(Piece)) -> usize {
        while at < bytes.len() {
            if std::mem::take(&mut self.esc) {
                if bytes[at] == b'\\' {
                    self.finish(kind, each);
                    return at + 1;
                }
                // Lệnh khác chen vào giữa: lệnh này bị bỏ dở. `ESC` đã đọc thuộc về lệnh mới.
                self.drop_body();
                self.held = vec![ESC];
                let mut rest = std::mem::take(&mut self.held);
                rest.extend_from_slice(&bytes[at..]);
                self.split(&rest, each);
                return bytes.len();
            }
            let left = &bytes[at..];
            let end = if kind == Kind::Iterm { memchr2(ESC, BEL, left) } else { memchr(ESC, left) };
            let part = &left[..end.unwrap_or(left.len())];
            if self.body.len() + part.len() > MOST {
                self.lost = true;
                self.body = Vec::new();
            }
            if !self.lost {
                self.body.extend_from_slice(part);
            }
            let Some(end) = end else { return bytes.len() };
            at += end + 1;
            if left[end] == BEL {
                self.finish(kind, each);
                return at;
            }
            self.esc = true;
        }
        at
    }

    fn drop_body(&mut self) {
        (self.inside, self.body, self.lost) = (None, Vec::new(), false);
    }

    fn finish(&mut self, kind: Kind, each: &mut dyn FnMut(Piece)) {
        let (body, lost) = (std::mem::take(&mut self.body), self.lost);
        self.drop_body();
        if lost {
            return;
        }
        each(match kind {
            Kind::Kitty => Piece::Kitty(body),
            Kind::Iterm => Piece::Iterm(body),
            Kind::Sixel => Piece::Sixel(body),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stream: &mut Stream, bytes: &[u8]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        stream.split(bytes, &mut |piece| {
            let show = |b: &[u8]| String::from_utf8_lossy(b).replace('\x1b', "^");
            match piece {
                // Hai phần chữ liền nhau cũng như một.
                Piece::Text(b) => match out.last_mut().filter(|l| l.starts_with("t:")) {
                    Some(last) => last.push_str(&show(b)),
                    None => out.push(format!("t:{}", show(b))),
                },
                Piece::Kitty(b) => out.push(format!("k:{}", show(&b))),
                Piece::Iterm(b) => out.push(format!("i:{}", show(&b))),
                Piece::Sixel(b) => out.push(format!("s:{}", show(&b))),
                Piece::CellSize => out.push("cell".into()),
            }
        });
        out
    }

    const MIXED: &[u8] = b"a\x1b[1mb\x1b_Gi=1;QUJD\x1b\\c\x1b]1337;File=inline=1:QQ==\x07d\x1b]0;ten\x07\x1bP0;1q#0~\x1b\\e\x1b[16t\x1bP+q54\x1b\\\x1b]1337;SetUserVar=a=b\x07g";

    #[test]
    fn takes_pictures_out_and_leaves_the_rest_alone() {
        let wanted = [
            "t:a^[1mb",
            "k:i=1;QUJD",
            "t:c",
            "i:File=inline=1:QQ==",
            "t:d^]0;ten\u{7}",
            "s:0;1q#0~",
            "t:e",
            "cell",
            "t:^P+q54^\\^]1337;SetUserVar=a=b\u{7}g",
        ];
        assert_eq!(run(&mut Stream::default(), MIXED), wanted);
        assert!(!Stream::default().is_plain(MIXED));
        assert!(Stream::default().is_plain(b"\x1b[1;31mchu\x1b[0m \x1b]0;x\x07\x1b[2J"));
    }

    #[test]
    fn the_same_wherever_the_bytes_are_cut() {
        let whole = run(&mut Stream::default(), MIXED);
        for cut in 1..MIXED.len() {
            let mut stream = Stream::default();
            let mut all = run(&mut stream, &MIXED[..cut]);
            for piece in run(&mut stream, &MIXED[cut..]) {
                match all.last_mut().filter(|l| l.starts_with("t:") && piece.starts_with("t:")) {
                    Some(last) => last.push_str(&piece[2..]),
                    None => all.push(piece),
                }
            }
            assert_eq!(all, whole, "cut at {cut}");
        }
    }

    #[test]
    fn an_unfinished_picture_does_not_eat_the_next_command() {
        let mut stream = Stream::default();
        assert_eq!(run(&mut stream, b"\x1b_Gi=1;QU\x1b[2Jxong"), ["t:^[2Jxong"]);
        assert_eq!(run(&mut stream, b"ok"), ["t:ok"]);
    }
}
