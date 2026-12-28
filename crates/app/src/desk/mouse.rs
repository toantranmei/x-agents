//! Đổi vị trí và vòng cuộn của chuột.

use gpui::{
    Bounds, CursorStyle, DevicePixels, MouseButton, NavigationDirection, Pixels, Point, Size, point, px, size,
};
use x_agents_meet::{Button, Cursor};

/// Khung lớn nhất cùng tỉ lệ với hình, nằm giữa.
pub fn contain(room: Bounds<Pixels>, picture: Size<DevicePixels>) -> Bounds<Pixels> {
    let (w, h) = (picture.width.0.max(1) as f32, picture.height.0.max(1) as f32);
    let fit = (f32::from(room.size.width) / w).min(f32::from(room.size.height) / h);
    let inner = size(px(w * fit), px(h * fit));
    let corner = point((room.size.width - inner.width) / 2., (room.size.height - inner.height) / 2.);
    Bounds::new(room.origin + corner, inner)
}

/// Vị trí trên màn hình kia, từ 0 tới 65535. Ra ngoài hình thì kẹt lại ở mép, như màn hình thật.
pub fn spot(at: Point<Pixels>, drawn: Bounds<Pixels>) -> (u16, u16) {
    let part = |at: Pixels, from: Pixels, long: Pixels| {
        let part = f32::from(at - from) / f32::from(long).max(1.);
        (part.clamp(0., 1.) * 65535.).round() as u16
    };
    (part(at.x, drawn.left(), drawn.size.width), part(at.y, drawn.top(), drawn.size.height))
}

pub fn button(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Navigate(NavigationDirection::Back) => Button::Back,
        MouseButton::Navigate(NavigationDirection::Forward) => Button::Forward,
    }
}

/// Bàn di của Mac cuộn từng điểm ảnh; Windows đếm bằng nấc 120. Phần lẻ để dành cho lần sau.
#[derive(Default)]
pub struct Wheel {
    rest: (f32, f32),
}

impl Wheel {
    /// Một nấc của Windows cuộn ba dòng, chừng này điểm ảnh.
    const NOTCH: f32 = 60.;

    /// `speed` là 1 khi để nguyên; số âm là ngược chiều.
    pub fn turn(&mut self, by: Point<Pixels>, speed: f32) -> Option<(i16, i16)> {
        // Windows: dương là sang phải; Mac: dương là nội dung chạy sang phải, tức là nhìn sang trái.
        self.rest.0 -= f32::from(by.x) / Self::NOTCH * 120. * speed;
        self.rest.1 += f32::from(by.y) / Self::NOTCH * 120. * speed;
        let whole = (self.rest.0.trunc() as i16, self.rest.1.trunc() as i16);
        (self.rest.0, self.rest.1) = (self.rest.0.fract(), self.rest.1.fract());
        (whole != (0, 0)).then_some(whole)
    }
}

pub fn style(cursor: Cursor) -> CursorStyle {
    match cursor {
        Cursor::Arrow => CursorStyle::Arrow,
        Cursor::Text => CursorStyle::IBeam,
        Cursor::Hand => CursorStyle::PointingHand,
        Cursor::Cross => CursorStyle::Crosshair,
        Cursor::LeftRight => CursorStyle::ResizeLeftRight,
        Cursor::UpDown => CursorStyle::ResizeUpDown,
        Cursor::Falling => CursorStyle::ResizeUpLeftDownRight,
        Cursor::Rising => CursorStyle::ResizeUpRightDownLeft,
        Cursor::All => CursorStyle::OpenHand,
        Cursor::No => CursorStyle::OperationNotAllowed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_on_the_picture_is_the_same_point_over_there() {
        let room = Bounds::new(point(px(0.), px(40.)), size(px(1000.), px(1000.)));
        let drawn = contain(room, size(DevicePixels(2000), DevicePixels(1000)));
        assert_eq!(drawn, Bounds::new(point(px(0.), px(290.)), size(px(1000.), px(500.))));
        assert_eq!(spot(point(px(500.), px(540.)), drawn), (32768, 32768));
        assert_eq!(spot(point(px(-5.), px(5000.)), drawn), (0, 65535));
    }

    #[test]
    fn slow_scrolling_adds_up() {
        let mut wheel = Wheel::default();
        let step = point(px(0.), px(0.4));
        let total: i32 = (0..150).filter_map(|_| wheel.turn(step, 1.)).map(|w| i32::from(w.1)).sum();
        assert!((119..=120).contains(&total), "{total}");
        assert_eq!(wheel.turn(point(px(60.), px(0.)), 1.).map(|w| w.0), Some(-120));
        let mut wheel = Wheel::default();
        assert_eq!(wheel.turn(point(px(0.), px(60.)), -2.), Some((0, -240)));
    }
}
