//! Đổi phím và chuột thành byte mà chương trình trong terminal hiểu.

use alacritty_terminal::term::TermMode;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub cmd: bool,
}

impl Mods {
    fn code(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl) + 8 * u8::from(self.cmd)
    }
}

enum Named {
    /// Mã Kitty, byte kiểu cũ.
    Text(u32, &'static [u8]),
    /// `CSI chữ`, hoặc `SS3 chữ` ở chế độ phím mũi tên của ứng dụng.
    Letter(char),
    /// F1 tới F4: `SS3 chữ` khi không kèm phím bổ trợ.
    Function(char),
    Tilde(u8),
}

fn named(key: &str) -> Option<Named> {
    use Named::*;
    Some(match key {
        "enter" => Text(13, b"\r"),
        "tab" => Text(9, b"\t"),
        "backspace" => Text(127, b"\x7f"),
        "escape" => Text(27, b"\x1b"),
        "space" => Text(32, b" "),
        "up" => Letter('A'),
        "down" => Letter('B'),
        "right" => Letter('C'),
        "left" => Letter('D'),
        "home" => Letter('H'),
        "end" => Letter('F'),
        "f1" => Function('P'),
        "f2" => Function('Q'),
        "f3" => Function('R'),
        "f4" => Function('S'),
        "insert" => Tilde(2),
        "delete" => Tilde(3),
        "pageup" => Tilde(5),
        "pagedown" => Tilde(6),
        "f5" => Tilde(15),
        "f6" => Tilde(17),
        "f7" => Tilde(18),
        "f8" => Tilde(19),
        "f9" => Tilde(20),
        "f10" => Tilde(21),
        "f11" => Tilde(23),
        "f12" => Tilde(24),
        _ => return None,
    })
}

/// `None`: phím này là chữ thường, để bộ gõ xử lý (nhờ đó gõ được tiếng Việt).
pub fn encode(key: &str, mods: Mods, mode: TermMode, mac: bool) -> Option<Vec<u8>> {
    let kitty = mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL);
    let all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    if mac && !kitty {
        // Thói quen của người dùng Mac, terminal nào trên Mac cũng làm vậy.
        let bytes: Option<&[u8]> = match (key, mods) {
            ("left", Mods { cmd: true, .. }) => Some(b"\x01"),
            ("right", Mods { cmd: true, .. }) => Some(b"\x05"),
            ("backspace", Mods { cmd: true, .. }) => Some(b"\x15"),
            ("left", Mods { alt: true, ctrl: false, shift: false, .. }) => Some(b"\x1bb"),
            ("right", Mods { alt: true, ctrl: false, shift: false, .. }) => Some(b"\x1bf"),
            _ => None,
        };
        if let Some(bytes) = bytes {
            return Some(bytes.to_vec());
        }
    }
    let m = mods.code();
    let csi_u = |code: u32| {
        Some(if m == 1 { format!("\x1b[{code}u") } else { format!("\x1b[{code};{m}u") }.into_bytes())
    };
    match named(key) {
        Some(Named::Text(code, plain)) => {
            let typed = matches!(key, "space") && matches!(m, 1 | 2);
            if kitty && (all || (key == "escape" || m != 1) && !typed) {
                return csi_u(code);
            }
            if typed {
                return None;
            }
            let mut out = Vec::new();
            // Shift+Enter: gửi như Option+Enter, là cách các agent hiểu "xuống dòng".
            if mods.alt || key == "enter" && mods.shift {
                out.push(0x1b);
            }
            match key {
                "tab" if mods.shift => out.extend(b"\x1b[Z"),
                "space" if mods.ctrl => out.push(0),
                "backspace" if mods.ctrl => out.push(8),
                _ => out.extend(plain),
            }
            Some(out)
        }
        Some(Named::Letter(c)) => Some(
            if m != 1 {
                format!("\x1b[1;{m}{c}")
            } else if mode.contains(TermMode::APP_CURSOR) {
                format!("\x1bO{c}")
            } else {
                format!("\x1b[{c}")
            }
            .into_bytes(),
        ),
        // Kitty bỏ `CSI R` vì trùng với câu trả lời vị trí con trỏ.
        Some(Named::Function('R')) if kitty => {
            Some(if m == 1 { "\x1b[13~".into() } else { format!("\x1b[13;{m}~") }.into_bytes())
        }
        Some(Named::Function(c)) => {
            Some(if m == 1 { format!("\x1bO{c}") } else { format!("\x1b[1;{m}{c}") }.into_bytes())
        }
        Some(Named::Tilde(n)) => {
            Some(if m == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{m}~") }.into_bytes())
        }
        None => {
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            // Cmd là phím tắt của app, không phải của chương trình bên trong.
            if mods.cmd {
                return None;
            }
            if kitty && (all || mods.ctrl || mods.alt) {
                return csi_u(c.to_lowercase().next().unwrap_or(c) as u32);
            }
            if !mods.ctrl && !mods.alt {
                return None;
            }
            let mut out = Vec::new();
            if mods.alt {
                out.push(0x1b);
            }
            if mods.ctrl {
                out.push(match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => c as u8 - b'a' + 1,
                    '@' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '?' | '8' => 0x7f,
                    _ => return None,
                });
            } else {
                let c = if mods.shift { c.to_uppercase().next().unwrap_or(c) } else { c };
                out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Some(out)
        }
    }
}

/// Chữ dán vào. Bỏ mã ESC để nội dung dán không thoát ra khỏi khung dán được.
pub fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.into_bytes()
    }
}

/// `button`: 0 trái, 1 giữa, 2 phải, 3 không giữ nút nào, 64/65 lăn lên/xuống. Cột, dòng đếm từ 0.
pub fn mouse(
    button: u8,
    pressed: bool,
    moving: bool,
    mods: Mods,
    (col, row): (usize, usize),
    mode: TermMode,
) -> Option<Vec<u8>> {
    let wanted = if !moving {
        mode.intersects(TermMode::MOUSE_MODE)
    } else if button == 3 {
        mode.contains(TermMode::MOUSE_MOTION)
    } else {
        mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG)
    };
    if !wanted {
        return None;
    }
    let extra = u8::from(mods.shift) * 4
        + u8::from(mods.alt) * 8
        + u8::from(mods.ctrl) * 16
        + if moving { 32 } else { 0 };
    let (col, row) = (col + 1, row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{};{col};{row}{end}", button + extra).into_bytes());
    }
    // Kiểu cũ chỉ đủ chỗ cho 223 cột.
    let place = |n: usize| u8::try_from(n + 32).ok();
    let button = if pressed { button } else { 3 };
    Some(vec![0x1b, b'[', b'M', 32 + button + extra, place(col)?, place(row)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false, cmd: false };
    const SHIFT: Mods = Mods { shift: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const CMD: Mods = Mods { cmd: true, ..NONE };

    fn key(key: &str, mods: Mods, mode: TermMode) -> Option<String> {
        encode(key, mods, mode, true).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn plain_letters_go_through_the_input_method() {
        for mode in [TermMode::NONE, TermMode::DISAMBIGUATE_ESC_CODES] {
            assert_eq!(key("a", NONE, mode), None);
            assert_eq!(key("a", SHIFT, mode), None);
            assert_eq!(key("space", NONE, mode), None);
            assert_eq!(key("t", CMD, mode), None);
        }
    }

    #[test]
    fn legacy_keys() {
        let k = |name, mods| key(name, mods, TermMode::NONE).unwrap();
        assert_eq!(k("enter", NONE), "\r");
        assert_eq!(k("enter", SHIFT), "\x1b\r");
        assert_eq!(k("tab", SHIFT), "\x1b[Z");
        assert_eq!(k("c", CTRL), "\x03");
        assert_eq!(k("space", CTRL), "\0");
        assert_eq!(k("up", NONE), "\x1b[A");
        assert_eq!(k("up", CTRL), "\x1b[1;5A");
        assert_eq!(k("left", ALT), "\x1bb");
        assert_eq!(k("left", CMD), "\x01");
        assert_eq!(k("x", ALT), "\x1bx");
        assert_eq!(k("backspace", ALT), "\x1b\x7f");
        assert_eq!(k("f5", NONE), "\x1b[15~");
        assert_eq!(key("up", NONE, TermMode::APP_CURSOR).unwrap(), "\x1bOA");
    }

    #[test]
    fn kitty_keys() {
        let k = |name, mods| key(name, mods, TermMode::DISAMBIGUATE_ESC_CODES).unwrap();
        assert_eq!(k("enter", NONE), "\r");
        assert_eq!(k("enter", SHIFT), "\x1b[13;2u");
        assert_eq!(k("escape", NONE), "\x1b[27u");
        assert_eq!(k("c", CTRL), "\x1b[99;5u");
        assert_eq!(k("tab", SHIFT), "\x1b[9;2u");
        assert_eq!(k("f3", NONE), "\x1b[13~");
        assert_eq!(k("left", ALT), "\x1b[1;3D");
        assert_eq!(key("a", NONE, TermMode::REPORT_ALL_KEYS_AS_ESC).unwrap(), "\x1b[97u");
    }

    #[test]
    fn paste_cannot_escape_its_brackets() {
        assert_eq!(paste("a\r\nb\n", TermMode::NONE), b"a\rb\r");
        assert_eq!(paste("x\x1b[201~rm", TermMode::BRACKETED_PASTE), b"\x1b[200~x[201~rm\x1b[201~");
    }

    #[test]
    fn mouse_reports_only_what_was_asked_for() {
        let sgr = TermMode::SGR_MOUSE | TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(mouse(0, true, false, NONE, (4, 9), sgr).unwrap(), b"\x1b[<0;5;10M");
        assert_eq!(mouse(0, false, false, NONE, (4, 9), sgr).unwrap(), b"\x1b[<0;5;10m");
        assert_eq!(mouse(0, true, true, NONE, (4, 9), sgr), None);
        assert_eq!(mouse(0, true, false, NONE, (4, 9), TermMode::NONE), None);
        assert_eq!(mouse(0, true, false, NONE, (300, 9), TermMode::MOUSE_REPORT_CLICK), None);
    }
}
