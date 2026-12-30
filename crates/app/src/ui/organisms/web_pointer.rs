//! Viền sáng và con trỏ khi agent lái trang. Chỉ là hình vẽ đè lên trang: chuột của bạn vẫn đi xuyên qua.

use crate::ui::tokens;
use gpui::*;
use std::time::{Duration, Instant};
use x_agents_core::web::{Drive, FLIGHT};

const FADE: Duration = Duration::from_millis(300);
const RING: Duration = Duration::from_millis(450);
/// Đứng yên quá mức này thì mờ đi, kẻo che mất thứ bạn đang đọc.
const IDLE: Duration = Duration::from_millis(1500);
const DIM: Duration = Duration::from_millis(600);
const BREATH: Duration = Duration::from_millis(2400);

#[derive(Default)]
pub struct Pointer {
    drive: Option<Drive>,
    /// Lúc bắt đầu, hoặc lúc thôi lái.
    turned: Option<Instant>,
    lit: bool,
    from: (f32, f32),
    moved: Option<Instant>,
    /// Nhịp thở của viền tính từ đây, và lần agent động đậy gần nhất.
    wave: Option<Instant>,
    stirred: Option<Instant>,
    /// Vừa hiện ra ngay chỗ bấm, không bay từ đâu tới.
    fresh: bool,
}

impl Pointer {
    /// Tin mới từ trình duyệt. Trả về lần trỏ cần báo là đã thấy.
    pub fn told(&mut self, drive: Option<&Drive>, now: Instant) -> Option<u64> {
        if drive.is_some() != self.lit {
            (self.lit, self.turned) = (drive.is_some(), Some(now));
            self.stir(now, now);
        }
        let drive = drive?;
        let before = self.drive.as_ref().filter(|d| d.n > 0 && self.moved.is_some());
        if before.is_some_and(|b| b.n == drive.n) || drive.n == 0 {
            if self.drive.is_none() || drive.n == 0 {
                (self.drive, self.moved) = (Some(drive.clone()), None);
            }
            return None;
        }
        self.fresh = before.is_none();
        self.from = if self.fresh { (drive.x, drive.y) } else { self.at(now).unwrap_or((drive.x, drive.y)) };
        (self.drive, self.moved) = (Some(drive.clone()), Some(now));
        if self.rest().is_none_or(|rest| now >= rest) {
            // Đang nghỉ ở lúc sáng nhất: thở tiếp từ đúng chỗ đó, đừng giật.
            self.stir(now, now - BREATH / 2);
        } else {
            self.stirred = Some(now);
        }
        Some(drive.n)
    }

    fn stir(&mut self, now: Instant, wave: Instant) {
        (self.stirred, self.wave) = (Some(now), Some(wave));
    }

    /// Viền thở vài nhịp rồi đứng yên lúc sáng nhất: thở mãi thì cả cửa sổ phải vẽ lại mãi, tốn pin.
    fn rest(&self) -> Option<Instant> {
        let (wave, stirred) = (self.wave?, self.stirred?);
        let turns = (stirred + BREATH).saturating_duration_since(wave).as_secs_f32() / BREATH.as_secs_f32();
        Some(wave + BREATH.mul_f32(turns.ceil() + 0.5))
    }

    /// Còn phải vẽ lại, và sau bao lâu. Trống là xong hẳn.
    pub fn beat(&self, now: Instant) -> Option<Duration> {
        let since = |at: Option<Instant>| at.map_or(Duration::MAX, |at| now.saturating_duration_since(at));
        let (moved, turned) = (since(self.moved), since(self.turned));
        let flying = moved < FLIGHT + RING || (IDLE..IDLE + DIM).contains(&moved) || turned < FADE;
        // Đứng yên một lúc thì mờ đi, mà lúc đó viền có thể đã nghỉ.
        let dims = self.lit && moved < IDLE;
        let breathes = self.lit && self.rest().is_some_and(|rest| now < rest);
        if flying {
            return Some(Duration::from_millis(16));
        }
        // Viền chỉ đậm nhạt từ từ: vẽ dày hơn là thừa.
        (dims || breathes).then_some(Duration::from_millis(80))
    }

    fn at(&self, now: Instant) -> Option<(f32, f32)> {
        let (drive, moved) = (self.drive.as_ref()?, self.moved?);
        let t = part(now, moved, FLIGHT);
        // Vọt đi rồi hãm dần tới đích.
        let t = 1. - (1. - t).powi(3);
        Some((self.from.0 + (drive.x - self.from.0) * t, self.from.1 + (drive.y - self.from.1) * t))
    }

    /// `room`: cả khung; `page`: chỗ trang được vẽ trong đó.
    pub fn paint(&self, room: Bounds<Pixels>, page: Bounds<Pixels>, now: Instant, window: &mut Window) {
        let Some(turned) = self.turned else { return };
        let on = part(now, turned, FADE);
        let on = if self.lit { on } else { 1. - on };
        if on <= 0. {
            return;
        }
        let page = page.intersect(&room);
        window.with_content_mask(Some(ContentMask { bounds: page }), |window| {
            let now = self.rest().map_or(now, |rest| now.min(rest));
            let wave = now.saturating_duration_since(self.wave.unwrap_or(turned)).as_secs_f32();
            let wave = wave / BREATH.as_secs_f32() * std::f32::consts::TAU;
            let glow = on * (0.78 - 0.22 * wave.cos());
            let ink = |a: f32| Hsla { a, ..tokens::accent() };
            let shade = |blur: f32, spread: f32, a: f32| BoxShadow {
                color: ink(a * glow),
                offset: Point::default(),
                blur_radius: px(blur),
                spread_radius: px(spread),
                inset: true,
            };
            window.paint_inset_shadows(page, Corners::default(), &[shade(38., 4., 0.8), shade(0., 2., 1.)]);
        });
        window.with_content_mask(Some(ContentMask { bounds: page }), |window| {
            self.paint_arrow(page, now, on, window);
        });
    }

    fn paint_arrow(&self, page: Bounds<Pixels>, now: Instant, on: f32, window: &mut Window) {
        let (Some(at), Some(moved), Some(drive)) = (self.at(now), self.moved, &self.drive) else { return };
        let gone = now.saturating_duration_since(moved);
        let ink = |a: f32| Hsla { a, ..tokens::accent() };
        let place = |(x, y): (f32, f32)| page.origin + point(page.size.width * x, page.size.height * y);
        let flight = part(now, moved, FLIGHT);
        let tip = {
            // Bay hơi vòng cung như tay người, đường càng dài càng cong.
            let (a, b) = (place(self.from), place((drive.x, drive.y)));
            let (dx, dy) = (f32::from(b.x - a.x), f32::from(b.y - a.y));
            let far = dx.hypot(dy).max(1.);
            let bend = (far * 0.12).min(40.) * (flight * std::f32::consts::PI).sin();
            place(at) + point(px(dy / far * bend), px(-dx / far * bend))
        };
        if drive.press && gone > FLIGHT && gone < FLIGHT + RING {
            let t = (gone - FLIGHT).as_secs_f32() / RING.as_secs_f32();
            let size = px(12. + 30. * (1. - (1. - t).powi(2)));
            let ring = Bounds::centered_at(place((drive.x, drive.y)), gpui::size(size, size));
            let fade = (1. - t) * on;
            window.paint_quad(quad(ring, size / 2., ink(0.35 * fade), px(3.), ink(fade), BorderStyle::Solid));
        }
        let shown = if self.fresh { flight } else { 1. };
        let idle = gone.saturating_sub(IDLE).as_secs_f32() / DIM.as_secs_f32();
        let shown = shown * on * (1. - 0.5 * idle.min(1.));
        // Lúc bấm thì mũi tên nhún xuống một chút.
        let dip = if drive.press && gone > FLIGHT {
            let t = ((gone - FLIGHT).as_secs_f32() / 0.18).min(1.);
            1. - 0.16 * (t * std::f32::consts::PI).sin()
        } else {
            1.
        };
        let scale = dip * if self.fresh { 1.5 - 0.5 * flight } else { 1. };
        let halo = Bounds::centered_at(tip + point(px(6.), px(9.)), gpui::size(px(8.), px(8.)));
        let light = BoxShadow {
            color: ink(0.95 * shown),
            offset: Point::default(),
            blur_radius: px(18.),
            spread_radius: px(4.),
            inset: false,
        };
        window.paint_drop_shadows(halo, Corners::all(px(4.)), &[light]);
        // Viền ngoài sáng, trong tối: trang nền nào cũng nhìn ra.
        for (width, color) in [(5., gpui::white()), (2.5, gpui::black())] {
            if let Some(line) = arrow(PathBuilder::stroke(px(width)), tip, scale) {
                window.paint_path(line, Hsla { a: shown * 0.9, ..color });
            }
        }
        if let Some(body) = arrow(PathBuilder::fill(), tip, scale) {
            window.paint_path(body, ink(shown));
        }
    }
}

/// Mũi tên có đầu nhọn nằm đúng ở `tip`.
fn arrow(mut path: PathBuilder, tip: Point<Pixels>, scale: f32) -> Option<Path> {
    let spots = [(0., 0.), (0., 17.), (4.4, 13.), (7.2, 19.4), (10.2, 18.1), (7.5, 11.9), (13.2, 11.6)];
    let spots = spots.map(|(x, y)| tip + point(px(x * scale), px(y * scale)));
    path.add_polygon(&spots, true);
    path.build().ok()
}

fn part(now: Instant, since: Instant, whole: Duration) -> f32 {
    (now.saturating_duration_since(since).as_secs_f32() / whole.as_secs_f32()).min(1.)
}

#[cfg(test)]
mod tests {
    use super::{FLIGHT, Pointer};
    use std::time::{Duration, Instant};
    use x_agents_core::web::Drive;

    fn drive(n: u64, x: f32, press: bool) -> Drive {
        Drive { n, x, y: 0.5, press }
    }

    #[test]
    fn appears_where_it_acts_then_flies_to_the_next_place() {
        let (mut p, t) = (Pointer::default(), Instant::now());
        let later = |ms| t + Duration::from_millis(ms);
        assert_eq!(p.beat(t), None);
        // Mới đọc trang, chưa trỏ vào đâu: chỉ có viền sáng.
        assert_eq!(p.told(Some(&drive(0, 0., false)), t), None);
        assert!(p.at(t).is_none() && p.beat(t).is_some());
        assert_eq!(p.told(Some(&drive(1, 0.2, true)), later(1000)), Some(1));
        assert_eq!(p.at(later(1000)), Some((0.2, 0.5)));
        // Tin lặp lại thì không bay lại từ đầu, và không báo lần nữa.
        assert_eq!(p.told(Some(&drive(1, 0.2, true)), later(1100)), None);
        assert_eq!(p.told(Some(&drive(2, 0.8, false)), later(2000)), Some(2));
        let mid = p.at(later(2060)).unwrap().0;
        assert!(mid > 0.2 && mid < 0.8, "{mid}");
        assert_eq!(p.at(later(2000 + FLIGHT.as_millis() as u64)).unwrap().0, 0.8);
        // Đứng yên thì vẽ thưa, thôi lái thì tắt dần rồi nghỉ hẳn.
        assert_eq!(p.beat(later(4500)), Some(Duration::from_millis(80)));
        assert_eq!(p.beat(later(9000)), None, "nghỉ rồi thì không vẽ gì nữa");
        p.told(None, later(9000));
        assert_eq!(p.beat(later(9100)), Some(Duration::from_millis(16)));
        assert_eq!(p.beat(later(9400)), None);
    }
}
