//! Giữ nhịp gửi hình: bao nhiêu hình được ở trên đường cùng lúc, và mỗi giây bao nhiêu bit.
//!
//! Dấu hiệu nghẽn là hình đến nơi chậm hơn hẳn lúc đường rảnh. Khi đó giảm độ nét, không để hình xếp hàng.

use super::wire::Quality;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const SLOWEST: u32 = 150_000;
const START: u32 = 10_000_000;
/// Khởi đầu khi phải đi vòng qua trạm: trạm công cộng thường chỉ cho chừng này.
const DETOUR: u32 = 700_000;
/// Màn hình đứng yên thì không biết đường chở được bao nhiêu, nên chỉ đoán tới mức này.
const GUESS: u32 = 6_000_000;
const FRAME: Duration = Duration::from_micros(16_667);
/// Thời gian đi về dài hơn lúc rảnh chừng này là hàng đợi đang dài ra.
const LATE: Duration = Duration::from_millis(18);
/// Ngắn hơn chừng này thì còn chỗ để tăng độ nét. Ở giữa hai mức thì giữ nguyên.
const EASY: Duration = Duration::from_millis(8);
/// Quên dần mốc "lúc rảnh" cũ, vì đường có thể đổi (wifi sang 4G).
const MEMORY: Duration = Duration::from_secs(30);

/// Hình to và dày tới đâu là vừa với đường.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Size {
    Full,
    Lean,
    Thin,
}

impl Size {
    pub fn widest(self) -> u32 {
        match self {
            Self::Full => u32::MAX,
            Self::Lean => 1600,
            Self::Thin => 1280,
        }
    }

    pub fn gap(self) -> Duration {
        Duration::from_millis(match self {
            Self::Full => 0,
            Self::Lean => 33,
            Self::Thin => 66,
        })
    }
}

struct Flight {
    n: u32,
    at: Instant,
    whole: bool,
    bytes: usize,
    landed: bool,
}

pub(crate) struct Pace {
    /// Hình chưa hiện.
    flying: VecDeque<Flight>,
    /// Đi về một vòng, đo bằng gói nhỏ của đường truyền. Không lấy từ hình: máy xem giải nén chậm thì số đó
    /// phình theo, rồi lại cho gửi thêm, và hình xếp hàng dài mãi.
    trips: VecDeque<(Instant, Duration)>,
    /// Từng hình đã tới nơi, để biết đường thật sự chở được bao nhiêu.
    landed: VecDeque<(Instant, usize)>,
    pub rate: u32,
    /// Người xem không muốn quá mức này.
    most: u32,
    pub size: Size,
    resized: Instant,
    changed: Instant,
    jammed: Instant,
    /// Lần nghẽn gần nhất, và mức lúc đó.
    wall: Option<(Instant, u32)>,
}

impl Pace {
    /// `trip` đo lúc vừa nối, khi chưa có hình nào trên đường.
    pub fn new(trip: Duration, detour: bool, now: Instant) -> Self {
        let mut own = Self {
            flying: VecDeque::new(),
            trips: VecDeque::new(),
            landed: VecDeque::new(),
            rate: START,
            most: Quality::default().most(),
            size: Size::Full,
            resized: now,
            changed: now,
            jammed: now,
            wall: None,
        };
        own.reroute(trip, detour, now);
        own
    }

    /// Đường vừa đổi, như từ trạm sang đi thẳng: những gì biết về đường cũ không còn đúng.
    pub fn reroute(&mut self, trip: Duration, detour: bool, now: Instant) {
        self.trips = VecDeque::from([(now, trip)]);
        self.landed.clear();
        self.wall = None;
        self.rate = if detour { DETOUR } else { START }.min(self.most);
        (self.changed, self.jammed, self.resized) = (now, now, now);
        self.size = if detour { Size::Thin } else { Size::Full };
    }

    pub fn limit(&mut self, most: u32) {
        self.most = most;
        self.rate = self.rate.min(most);
    }

    fn trip(&self) -> Duration {
        self.trips.iter().map(|t| t.1).min().unwrap_or(Duration::from_millis(60))
    }

    /// Đường dài thì phải cho nhiều hình bay cùng lúc mới đủ số hình một giây.
    fn flock(&self) -> usize {
        (3 + self.trip().as_micros() / FRAME.max(self.size.gap()).as_micros()).min(20) as usize
    }

    /// Gửi thêm được một hình nữa không. `waiting` là số byte còn nằm chờ ở máy này, chưa lên đường.
    pub fn room(&mut self, waiting: usize, now: Instant) -> bool {
        // Hơn một phần mười giây mà chưa gửi được là đường không kịp: nén thêm chỉ làm hình tới trễ hơn.
        if waiting > (self.rate as usize / 80).max(16 * 1024) {
            self.slow_down(3, now);
            return false;
        }
        self.flying.len() < self.flock()
    }

    pub fn sent(&mut self, n: u32, whole: bool, bytes: usize, now: Instant) {
        self.flying.push_back(Flight { n, at: now, whole, bytes, landed: false });
    }

    /// Một hình nên nặng bao nhiêu byte.
    fn frame(&self) -> u32 {
        (f64::from(self.rate) / 8. * FRAME.max(self.size.gap()).as_secs_f64()) as u32
    }

    /// Bit mỗi giây thật sự tới nơi, tính trong giây vừa rồi.
    fn carried(&self) -> u32 {
        (self.landed.iter().map(|l| l.1).sum::<usize>() * 8).try_into().unwrap_or(u32::MAX)
    }

    /// Hình đã tới máy kia. Đây là lúc biết đường có nghẽn không.
    pub fn came(&mut self, n: u32, trip: Duration, now: Instant) {
        self.trips.push_back((now, trip));
        while self.trips.front().is_some_and(|t| now.duration_since(t.0) > MEMORY) {
            self.trips.pop_front();
        }
        let base = self.trip();
        let Some(flight) = self.flying.iter_mut().find(|f| f.n == n && !f.landed) else { return };
        flight.landed = true;
        let (at, whole, bytes) = (flight.at, flight.whole, flight.bytes);
        self.landed.push_back((now, bytes));
        while self.landed.front().is_some_and(|l| now.duration_since(l.0) > Duration::from_secs(1)) {
            self.landed.pop_front();
        }
        // Hình trọn vẹn to hơn nhiều nên đến chậm là thường.
        if whole {
            return;
        }
        // Đường dài thì tự nó cũng dao động nhiều hơn.
        let (late, easy) = (LATE.max(base / 5), EASY.max(base / 10));
        // Hàng đợi dài ra thì mọi gói cùng chậm, kể cả gói nhỏ. Chỉ mình hình chậm thì thường là có gói rơi phải
        // gửi lại, giảm nét cũng không giúp gì, trừ khi chậm quá lâu.
        let queue = trip.saturating_sub(base);
        if queue > late || now.duration_since(at) > trip * 2 + late * 4 {
            // Hàng đã quá dài thì giảm hẳn một nửa cho nó rút nhanh.
            self.slow_down(if queue > late * 4 { 2 } else { 3 }, now);
        } else if queue < easy {
            self.speed_up(now);
        }
    }

    /// Hình đã hiện, tính luôn các hình trước nó.
    pub fn seen(&mut self, n: u32) {
        while self.flying.front().is_some_and(|f| f.n.wrapping_sub(n) as i32 <= 0) {
            self.flying.pop_front();
        }
    }

    /// Rơi quá nhiều gói: đường không chở nổi, dù chưa thấy chậm đi.
    pub fn overload(&mut self, now: Instant) {
        self.slow_down(3, now);
    }

    /// Còn lại `quarters` phần tư.
    fn slow_down(&mut self, quarters: u32, now: Instant) {
        self.jammed = now;
        if now.duration_since(self.changed) < Duration::from_millis(400).max(self.trip()) {
            return;
        }
        self.wall = Some((now, self.rate));
        self.rate = (self.rate / 4 * quarters).max(SLOWEST).min(self.most);
        self.changed = now;
        self.resize(now);
    }

    fn speed_up(&mut self, now: Instant) {
        let calm = now.duration_since(self.jammed) > Duration::from_secs(2);
        if !calm || now.duration_since(self.changed) < Duration::from_millis(500) {
            return;
        }
        let mut most = self.most;
        let each = self.carried() / 8 / self.landed.len().max(1) as u32;
        if each < self.frame() / 2 {
            // Màn hình gần như đứng yên: trôi chảy lúc này không chứng tỏ đường rộng.
            let wall = self.wall.filter(|w| now.duration_since(w.0) < Duration::from_secs(60));
            most = most.min(wall.map_or(GUESS, |w| w.1).max(self.rate));
        }
        self.rate = (self.rate / 100 * 108).min(most);
        self.changed = now;
        self.resize(now);
    }

    /// Mức xuống thì thu hình ngay; lên thì chờ chắc rồi mới phóng, kẻo hình đổi cỡ qua lại.
    fn resize(&mut self, now: Instant) {
        let down = match self.rate {
            0..1_000_000 => Size::Thin,
            1_000_000..2_500_000 => Size::Lean,
            _ => Size::Full,
        };
        let up = match self.rate {
            0..1_600_000 => Size::Thin,
            1_600_000..4_000_000 => Size::Lean,
            _ => Size::Full,
        };
        let settled = now.duration_since(self.resized) > Duration::from_secs(4);
        // `Size` càng lớn hình càng nhỏ.
        if down > self.size || (up < self.size && settled) {
            self.size = if down > self.size { down } else { up };
            self.resized = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(t: f64) -> Duration {
        Duration::from_secs_f64(t / 1000.)
    }

    struct Road {
        capacity: f64,
        trip: f64,
        /// Máy xem mất chừng này để hiện một hình.
        decode: f64,
    }

    /// Chạy thử `seconds` giây; trả về độ trễ của hình cuối cùng được hiện.
    fn drive(pace: &mut Pace, road: &Road, seconds: f64, clock: &mut (Instant, u32)) -> f64 {
        let (start, mut n) = *clock;
        let (mut line, mut eye) = (0f64, 0f64);
        // Lúc xảy ra, hình số, lúc gửi, đã hiện hay mới tới.
        let mut coming: Vec<(f64, u32, f64, f64, bool)> = Vec::new();
        let (mut t, mut last, mut shot) = (0., 0., -100.);
        while t < seconds * 1000. {
            coming.sort_by(|a, b| a.0.total_cmp(&b.0));
            while coming.first().is_some_and(|c| c.0 <= t) {
                let (at, of, sent, trip, shown) = coming.remove(0);
                if shown {
                    last = at - sent;
                    pace.seen(of);
                } else {
                    pace.came(of, ms(trip), start + ms(at));
                }
            }
            let gap = pace.size.gap().as_secs_f64() * 1000.;
            if t - shot >= gap && pace.room(0, start + ms(t)) {
                (n, shot) = (n + 1, t);
                let bytes = pace.frame() as usize;
                pace.sent(n, false, bytes, start + ms(t));
                line = line.max(t) + bytes as f64 * 8. / road.capacity * 1000.;
                let there = line + road.trip / 2.;
                // Gói nhỏ cũng phải đứng sau hàng đợi đó.
                let trip = line - t + road.trip;
                eye = eye.max(there) + road.decode;
                coming.push((there + road.trip / 2., n, t, trip, false));
                coming.push((eye + road.trip / 2., n, t, trip, true));
            }
            t += 16.667;
        }
        for c in coming {
            pace.seen(c.1);
        }
        *clock = (start + ms(t), n);
        last
    }

    #[test]
    fn finds_the_speed_of_the_line_without_queueing() {
        let start = Instant::now();
        let (mut pace, mut clock) = (Pace::new(ms(20.), false, start), (start, 0));
        // Đường rộng: nét dần lên.
        let wide = Road { capacity: 100e6, trip: 20., decode: 4. };
        let delay = drive(&mut pace, &wide, 15., &mut clock);
        assert!(pace.rate > 25_000_000 && delay < 40., "{} {delay}", pace.rate);
        // Tụt xuống còn 5 Mbit/s: giảm độ nét, hình không trễ thêm mãi.
        let delay = drive(&mut pace, &Road { capacity: 5e6, ..wide }, 15., &mut clock);
        assert!(pace.rate < 7_000_000 && delay < 160., "{} {delay}", pace.rate);
    }

    #[test]
    fn never_spends_more_than_asked() {
        let start = Instant::now();
        let mut pace = Pace::new(ms(20.), false, start);
        pace.limit(Quality::Saver.most());
        assert_eq!(pace.rate, 3_000_000);
        drive(&mut pace, &Road { capacity: 100e6, trip: 20., decode: 4. }, 10., &mut (start, 0));
        assert_eq!(pace.rate, 3_000_000);
    }

    #[test]
    fn a_thin_road_gets_a_small_picture_and_a_wide_one_grows_back() {
        let start = Instant::now();
        let (mut pace, mut clock) = (Pace::new(ms(400.), true, start), (start, 0));
        assert_eq!(pace.size, Size::Thin);
        let thin = Road { capacity: 0.5e6, trip: 400., decode: 4. };
        let delay = drive(&mut pace, &thin, 20., &mut clock);
        assert!(pace.rate < 700_000 && delay < 900., "{} {delay}", pace.rate);
        // Tìm được đường thẳng: quên đường cũ, về cỡ đầy đủ ngay.
        pace.reroute(ms(40.), false, clock.0);
        assert_eq!((pace.rate, pace.size), (START, Size::Full));
        // Còn chờ gửi cả đống thì đừng nén thêm.
        assert!(!pace.room(300_000, clock.0 + ms(500.)) && pace.rate < START);
    }

    #[test]
    fn a_still_screen_proves_nothing() {
        let start = Instant::now();
        let mut pace = Pace::new(ms(40.), false, start);
        for n in 0..2000 {
            let now = start + ms(f64::from(n) * 50.);
            pace.sent(n, false, 100, now);
            pace.came(n, ms(40.), now + ms(30.));
            pace.seen(n);
        }
        assert_eq!(pace.rate, START);
    }

    #[test]
    fn a_slow_viewer_never_builds_a_queue() {
        let start = Instant::now();
        let mut pace = Pace::new(ms(20.), false, start);
        let slow = Road { capacity: 100e6, trip: 20., decode: 50. };
        let delay = drive(&mut pace, &slow, 20., &mut (start, 0));
        // Hai ba hình là cùng, và không đổ lỗi cho đường truyền.
        assert!(delay < 200. && pace.rate > 25_000_000, "{delay} {}", pace.rate);
    }

    #[test]
    fn stops_when_nothing_comes_back() {
        let start = Instant::now();
        let mut pace = Pace::new(ms(20.), false, start);
        let sent = (1..100)
            .take_while(|&n| pace.room(0, start) && (pace.sent(n, false, 1000, start), true).1)
            .count();
        assert!(sent < 8);
        // Một lời báo cho hình cuối tính luôn cho các hình trước.
        pace.seen(sent as u32);
        assert!(pace.room(0, start) && pace.flying.is_empty());
    }
}
