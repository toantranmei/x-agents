//! Màu, cỡ và bo góc dùng chung. Màu lấy từ bộ đang chọn, xem `theme`.

use crate::theme::now;
use gpui::{Hsla, Pixels, rgb, rgba};
use std::sync::atomic::{AtomicU32, Ordering};

macro_rules! colors {
    ($($name:ident)*) => { $(pub fn $name() -> Hsla { rgb(now().$name).into() })* };
}

colors! { base frame side panel raised text dim accent calling good busy danger selection code_text ring }

/// Mọi viền và nền trạng thái đều là một màu `tint` của bộ, chỉ khác độ đậm. Nhờ vậy chúng luôn cùng tông với
/// nhau và với bất kỳ nền nào bên dưới. Cần một mức mới thì thêm ở đây, đừng tự pha ở nơi dùng.
fn wash(strength: u32) -> Hsla {
    rgba(now().tint << 8 | strength).into()
}

macro_rules! washes {
    ($($(#[$doc:meta])* $name:ident $strength:literal)*) => {
        $($(#[$doc])* pub fn $name() -> Hsla { wash($strength) })*
    };
}

washes! {
    /// Chuột đang ở trên, nút phụ, thẻ nằm yên.
    hover 0x0e
    /// Nơi chứa thứ đang chọn: nhạt hơn chính thứ đó, để mỗi vùng chỉ có một chỗ đậm.
    around 0x0c
    /// Thứ đang chọn.
    chosen 0x1c
    /// Đang kéo tới, sắp thả vào.
    target 0x3c
    /// Vạch chia trong cùng một vùng.
    soft_line 0x14
    /// Viền giữa hai vùng, viền tấm nổi.
    line 0x22
    /// Viền thứ bấm hay gõ vào được.
    field_line 0x34
}

/// Quầng quanh ô đang gõ.
pub fn halo() -> Hsla {
    Hsla { a: 0.4, ..ring() }
}

pub fn veil() -> Hsla {
    rgba(if now().light { 0x00000040 } else { 0x00000099 }).into()
}

/// Nền của ô nhập.
pub fn field() -> Hsla {
    if now().light { rgba(0xffffffb0).into() } else { wash(0x0b) }
}

/// Mức phóng của cả giao diện và của riêng phần nội dung (terminal, file, diff).
static ZOOM: [AtomicU32; 2] = [AtomicU32::new(1f32.to_bits()), AtomicU32::new(1f32.to_bits())];

pub fn zoom() -> f32 {
    f32::from_bits(ZOOM[0].load(Ordering::Relaxed))
}

pub fn set_zoom(ui: f32, content: f32) {
    ZOOM[0].store(ui.to_bits(), Ordering::Relaxed);
    ZOOM[1].store(content.to_bits(), Ordering::Relaxed);
}

/// Cỡ theo bản thiết kế, đã nhân mức phóng. Toạ độ đo được từ cửa sổ thì dùng `gpui::px`.
pub fn px(size: f32) -> Pixels {
    gpui::px(size * zoom())
}

/// Như `px`, cho chữ và dòng của nội dung: còn theo cỡ chữ người dùng chọn.
pub fn text_px(size: f32) -> Pixels {
    px(size * f32::from_bits(ZOOM[1].load(Ordering::Relaxed)))
}

macro_rules! sizes {
    ($($(#[$doc:meta])* $name:ident $size:literal)*) => { $($(#[$doc])* pub fn $name() -> Pixels { px($size) })* };
}

sizes! {
    /// Chiều cao thanh trên cùng, chung cho cột dự án và hàng tab.
    bar 36.
    /// Thanh dưới cùng.
    status 24.
    field_height 32.
    /// Bo góc cho thứ nhỏ nằm trong thứ khác: nút biểu tượng, nhãn, dòng trong thẻ.
    radius_small 6.
    /// Bo góc cho nút, ô nhập, dòng chọn.
    radius 8.
    /// Bo góc cho tấm nổi và thẻ.
    radius_large 12.
}

/// Phông người dùng chọn; trống là phông của máy.
static CHOSEN: std::sync::RwLock<&'static str> = std::sync::RwLock::new("");

pub fn set_mono(name: &str) {
    let mut chosen = CHOSEN.write().unwrap_or_else(|e| e.into_inner());
    if *chosen != name {
        // Chỉ đổi khi người dùng bấm, nên mỗi lần giữ lại một cái tên là không đáng kể.
        *chosen = String::leak(name.to_owned());
    }
}

pub fn mono() -> &'static str {
    match *CHOSEN.read().unwrap_or_else(|e| e.into_inner()) {
        "" => own_mono(),
        name => name,
    }
}

fn own_mono() -> &'static str {
    // Windows 11 có sẵn Cascadia, bản trước thì chỉ có Consolas.
    static WINDOWS: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| {
        let folder = std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into());
        let new = std::path::Path::new(&folder).join("Fonts/CascadiaMono.ttf");
        if new.is_file() { "Cascadia Mono" } else { "Consolas" }
    });
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(windows) {
        *WINDOWS
    } else {
        "DejaVu Sans Mono"
    }
}

/// Màu gắn cho tab. Sắc giữa thang, nên thấy rõ trên cả nền tối lẫn nền sáng.
pub fn tint(tint: crate::layout::Tint) -> Hsla {
    use crate::layout::Tint::*;
    let hex = match tint {
        Blue => 0x4a90f0,
        Purple => 0xa06be8,
        Pink => 0xe5609f,
        Red => 0xe5564f,
        Orange => 0xec8136,
        Yellow => 0xd9ad2b,
        Green => 0x43b364,
        Teal => 0x2aada0,
        Gray => 0x949ca8,
    };
    rgb(hex).into()
}
