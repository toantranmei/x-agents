//! Phím của Mac thành phím của Windows.
//!
//! Mặc định ⌘ thành Ctrl, để ⌘C, ⌘V, ⌘Z vẫn đúng thói quen tay; ⌥ thành Alt.

use super::choice::Command;
use gpui::Modifiers;

pub const SHIFT: u16 = 0x10;
pub const CTRL: u16 = 0x11;
pub const ALT: u16 = 0x12;
pub const TAB: u16 = 0x09;
pub const CAPS: u16 = 0x14;
pub const V: u16 = 0x56;
pub const WINDOWS: u16 = 0x5b;

/// Mã phím ảo của Windows cho tên phím của GPUI. Ký tự gõ cùng Shift cũng tính về phím gốc.
pub fn code(name: &str) -> Option<u16> {
    let mut letters = name.chars();
    if let (Some(c), None) = (letters.next(), letters.next()) {
        return Some(match c.to_ascii_uppercase() {
            c @ ('A'..='Z' | '0'..='9') => c as u16,
            ')' => 0x30,
            '!' => 0x31,
            '@' => 0x32,
            '#' => 0x33,
            '$' => 0x34,
            '%' => 0x35,
            '^' => 0x36,
            '&' => 0x37,
            '*' => 0x38,
            '(' => 0x39,
            ' ' => 0x20,
            ';' | ':' => 0xba,
            '=' | '+' => 0xbb,
            ',' | '<' => 0xbc,
            '-' | '_' => 0xbd,
            '.' | '>' => 0xbe,
            '/' | '?' => 0xbf,
            '`' | '~' => 0xc0,
            '[' | '{' => 0xdb,
            '\\' | '|' => 0xdc,
            ']' | '}' => 0xdd,
            '\'' | '"' => 0xde,
            _ => return None,
        });
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then_some(0x6f + n);
    }
    Some(match name {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0d,
        "escape" => 0x1b,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2d,
        "delete" => 0x2e,
        _ => return None,
    })
}

/// Phím giữ kèm nào phải đang nhấn bên Windows.
pub fn held(m: &Modifiers, command: Command) -> Vec<u16> {
    let (ctrl, windows) = match command {
        Command::Both => (m.control || m.platform, false),
        Command::Swapped => (m.platform, m.control),
        Command::Straight => (m.control, m.platform),
    };
    let all = [(ctrl, CTRL), (windows, WINDOWS), (m.alt, ALT), (m.shift, SHIFT)];
    all.into_iter().filter(|h| h.0).map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_keys_land_on_windows_keys() {
        let same = [("a", "A"), ("1", "!"), ("/", "?"), ("space", " "), ("'", "\"")];
        for (plain, shifted) in same {
            assert!(code(plain).is_some() && code(plain) == code(shifted), "{plain}");
        }
        assert_eq!(
            [code("f1"), code("f12"), code("f25"), code("f")],
            [Some(0x70), Some(0x7b), None, Some(0x46)]
        );
        assert_eq!([code("left"), code("delete"), code("é"), code("")], [Some(0x25), Some(0x2e), None, None]);
        let copy = Modifiers { platform: true, shift: true, ..Default::default() };
        assert_eq!(held(&copy, Command::Both), [CTRL, SHIFT]);
        assert_eq!(held(&copy, Command::Straight), [WINDOWS, SHIFT]);
        let control = Modifiers { control: true, ..Default::default() };
        assert_eq!(
            [Command::Both, Command::Swapped, Command::Straight].map(|c| held(&control, c)[0]),
            [CTRL, WINDOWS, CTRL]
        );
    }
}
