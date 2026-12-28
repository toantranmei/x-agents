//! Các bộ màu. Mỗi bộ gồm màu của app và màu của terminal, đổi cùng lúc.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use x_agents_lang::t;

pub struct Theme {
    /// Tên lưu trong file; đổi là người dùng mất lựa chọn cũ.
    pub id: &'static str,
    pub name: fn() -> &'static str,
    pub light: bool,
    /// Nền vùng làm việc và terminal.
    pub base: u32,
    /// Khung ngoài: thanh trên cùng, cột dự án, thanh trạng thái là một mảng liền.
    pub frame: u32,
    /// Hàng tab, và chữ trên nút màu nhấn.
    pub side: u32,
    /// Tấm nổi: hộp thoại, menu, chú thích.
    pub panel: u32,
    pub raised: u32,
    /// Một màu duy nhất cho mọi viền và mọi nền trạng thái, pha loãng theo bậc trong `tokens`.
    pub tint: u32,
    pub text: u32,
    pub dim: u32,
    pub accent: u32,
    pub calling: u32,
    pub good: u32,
    /// Agent đang làm việc.
    pub busy: u32,
    pub danger: u32,
    pub selection: u32,
    /// Chữ mã trong văn bản.
    pub code_text: u32,
    /// Viền ô nhập khi đang gõ, và chữ phụ nhất như số dòng.
    pub ring: u32,
    /// 16 màu cơ bản của terminal.
    pub ansi: [u32; 16],
    /// Kéo màu trắng và xám mà chương trình tự gửi (Claude Code chẳng hạn) về tông chữ của bộ này.
    pub tame: bool,
}

/// Bộ màu riêng của x-agents, và là mặc định. Căn cứ và cách tính: `docs/vi/mau.md`.
pub const OWN: Theme = Theme {
    id: "x-agents",
    name: || t!("Default"),
    light: false,
    base: 0x1b211e,
    frame: 0x252d29,
    side: 0x141916,
    panel: 0x28312c,
    raised: 0x37433d,
    tint: 0xb4d9c6,
    text: 0xd4c6a2,
    dim: 0xb0ad99,
    accent: 0xe0b357,
    calling: 0xf0964e,
    good: 0x8bc487,
    busy: 0x83afe5,
    danger: 0xee795f,
    selection: 0x40594d,
    code_text: 0xf3c082,
    ring: 0x829c8e,
    ansi: [
        0x2a332e, 0xee795f, 0x8bc487, 0xe7a349, 0x83afe5, 0xb785b9, 0x78d6da, 0xc5b896, 0x8f8d7c, 0xf69c87,
        0xafd9ab, 0xf3c082, 0xa6c7f0, 0xc8a2c9, 0xa9ebef, 0xe9dcbc,
    ],
    tame: true,
};

pub const DARK: Theme = Theme {
    id: "toi",
    name: || t!("Dark"),
    light: false,
    base: 0x161616,
    frame: 0x262626,
    side: 0x0c0c0c,
    panel: 0x232323,
    raised: 0x3a3a3a,
    tint: 0xffffff,
    text: 0xf0f0f0,
    dim: 0xacacac,
    accent: 0xe5e5e5,
    calling: 0xf5b83d,
    good: 0x5fb878,
    busy: 0x6ea8fe,
    danger: 0xf2777a,
    selection: 0x3d5475,
    code_text: 0xf0c38a,
    ring: 0x737373,
    ansi: [
        0x1d1f27, 0xf2777a, 0x8fce7e, 0xe9c46a, 0x7aa7f0, 0xc792ea, 0x6cc7c1, 0xd0d4de, 0x7d8494, 0xff9a9c,
        0xb1e3a2, 0xffdc8f, 0xa3c4ff, 0xdcb3ff, 0x97e4de, 0xffffff,
    ],
    tame: false,
};

pub const LIGHT: Theme = Theme {
    id: "sang",
    name: || t!("Light"),
    light: true,
    base: 0xfcfcfb,
    frame: 0xf0f0ee,
    side: 0xe4e4e1,
    panel: 0xffffff,
    raised: 0xd9d9d6,
    tint: 0x000000,
    text: 0x1f1f1e,
    dim: 0x5b5b58,
    accent: 0x2b2b2a,
    calling: 0x9a5700,
    good: 0x22713e,
    busy: 0x235cc0,
    danger: 0xb82c32,
    selection: 0xbcd4f7,
    code_text: 0x8a4f0c,
    ring: 0x8f8f8c,
    ansi: [
        0x1f2328, 0xb82c32, 0x22713e, 0x7f5600, 0x235cc0, 0x7d3fc4, 0x146b72, 0x5f6872, 0x57606a, 0xa40e26,
        0x1a6e33, 0x7d4e00, 0x0550ae, 0x6639ba, 0x0b6a70, 0x24292f,
    ],
    tame: false,
};

static ALL: [Theme; 3] = [OWN, DARK, LIGHT];

/// Sáng hay tối theo hệ điều hành.
pub const AUTO: &str = "theo-may";

static NOW: AtomicUsize = AtomicUsize::new(0);

pub fn now() -> &'static Theme {
    &ALL[NOW.load(Ordering::Relaxed)]
}

/// Lựa chọn đang có hiệu lực: tên lạ hoặc của bộ đã bỏ thì là bộ mặc định.
pub fn chosen(id: &str) -> &'static str {
    if id == AUTO { AUTO } else { ALL.iter().find(|t| t.id == id).map_or(OWN.id, |t| t.id) }
}

pub fn choose(id: &str, system_light: bool) {
    let id = match chosen(id) {
        AUTO if system_light => LIGHT.id,
        AUTO => DARK.id,
        id => id,
    };
    NOW.store(ALL.iter().position(|t| t.id == id).unwrap_or(0), Ordering::Relaxed);
}

/// Độ sáng thật của một thành phần màu, 0 tới 1.
fn linear(part: u8) -> f32 {
    let v = f32::from(part) / 255.;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn luminance(c: u32) -> f32 {
    let part = |shift: u32| linear((c >> shift) as u8);
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

impl Theme {
    /// Trắng và xám đổi sang tông chữ của bộ màu, giữ nguyên độ sáng nên chữ mờ vẫn đọc được như chương trình tính;
    /// chỉ thứ sáng hơn chữ thường mới bị hạ xuống bằng nó. Màu thật sự thì để yên.
    pub fn tamed(&self, c: u32) -> u32 {
        static GRAYS: OnceLock<[u32; 256]> = OnceLock::new();
        let [_, r, g, b] = c.to_be_bytes();
        if !self.tame || r.max(g).max(b) - r.min(g).min(b) > 12 {
            return c;
        }
        let grays = GRAYS.get_or_init(|| {
            let full = luminance(OWN.text);
            std::array::from_fn(|v| {
                let share = (linear(v as u8) / full).min(1.);
                let part = |shift: u32| {
                    let v = linear((OWN.text >> shift) as u8) * share;
                    let v = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
                    ((v * 255.).round() as u32) << shift
                };
                part(16) | part(8) | part(0)
            })
        });
        grays[((u16::from(r) + u16::from(g) + u16::from(b)) / 3) as usize]
    }

    /// Dạng daemon hiểu: 16 màu cơ bản, chữ, nền, con trỏ.
    pub fn terminal(&self) -> Vec<u32> {
        self.ansi.iter().copied().chain([self.text, self.base, self.accent]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tỉ lệ tương phản theo WCAG.
    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (f64::from(luminance(a)), f64::from(luminance(b)));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn everything_stays_readable() {
        for t in &ALL {
            for ground in [t.base, t.frame, t.panel] {
                assert!(contrast(t.text, ground) >= 7., "{}", t.id);
                for c in [t.dim, t.calling, t.good, t.busy, t.danger, t.code_text] {
                    assert!(contrast(c, ground) >= 4.5, "{} {c:06x} trên {ground:06x}", t.id);
                }
            }
            // Dòng đang chọn trong cột dự án: màu `tint` pha loãng hai lần, cho thẻ rồi cho dòng.
            let over = |ground: u32, strength: u32| {
                let mix = |s: u32| {
                    let (g, c) = (ground >> s & 255, t.tint >> s & 255);
                    ((g * (255 - strength) + c * strength) / 255) << s
                };
                mix(16) | mix(8) | mix(0)
            };
            let row = over(over(t.frame, 0x0c), 0x1c);
            assert!(
                contrast(t.text, row) >= 5.5 && contrast(t.dim, row) >= 4.,
                "{} dòng chọn {} {}",
                t.id,
                contrast(t.text, row),
                contrast(t.dim, row)
            );
            // Chữ trên dòng đang chọn, và chữ trên nút màu nhấn.
            assert!(contrast(t.dim, t.raised) >= 4.4 && contrast(t.side, t.accent) >= 7., "{}", t.id);
            for c in t.ansi[1..8].iter().chain(&t.ansi[8..15]) {
                assert!(contrast(*c, t.base) >= 4.5, "{} {c:06x}", t.id);
            }
        }
    }

    /// Khoảng nghiên cứu ủng hộ cho chữ sáng trên nền tối, xem `docs/vi/mau.md`.
    #[test]
    fn own_text_is_neither_glaring_nor_faint() {
        assert!((7. ..=10.).contains(&contrast(OWN.text, OWN.base)));
        let lightness = |c| 116. * luminance(c).cbrt() - 16.;
        assert!((60. ..=75.).contains(&(lightness(OWN.text) - lightness(OWN.base))));
    }

    #[test]
    fn hard_coded_whites_follow_the_theme() {
        assert_eq!(OWN.tamed(0xffffff), OWN.text);
        assert_eq!(OWN.tamed(0xf5f5f0), OWN.text);
        assert_eq!(OWN.tamed(0x000000), 0);
        // Chữ mờ đổi tông nhưng không mờ thêm.
        let gray = OWN.tamed(0x999999);
        assert_ne!(gray, 0x999999);
        assert!((contrast(gray, OWN.base) - contrast(0x999999, OWN.base)).abs() < 0.1);
        // Màu thật, và các bộ màu khác, thì không đụng.
        assert_eq!(OWN.tamed(0xd77757), 0xd77757);
        assert_eq!(DARK.tamed(0xffffff), 0xffffff);
    }
}
