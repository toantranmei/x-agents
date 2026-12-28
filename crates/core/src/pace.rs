//! Gửi cho máy ở xa vừa đủ, để chữ bạn vừa gõ không phải xếp hàng.
//!
//! Mạng chậm mà cứ đổ đầy vào thì mọi thứ nằm chờ trên đường, có khi vài giây, và chữ dội lại của phím vừa bấm đứng
//! cuối hàng đó. Vậy nên máy nhận báo đã đọc tới đâu, còn bên gửi chỉ để trên đường chừng `QUEUE` nữa ngoài phần mạng
//! chở nổi trong một lượt đi về. Phần còn lại nằm ở đây, nơi còn bỏ được thứ đã cũ.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Hàng chờ được phép trên đường, tính bằng thời gian.
const QUEUE: Duration = Duration::from_millis(40);
const LEAST: u64 = 16 * 1024;
const MOST: u64 = 4 * 1024 * 1024;

struct Mark {
    sent: u64,
    /// Lúc gửi mẩu này thì bên kia đã nhận tới đâu.
    seen: u64,
    at: Instant,
}

pub struct Pace {
    sent: u64,
    seen: u64,
    marks: VecDeque<Mark>,
    trips: VecDeque<(Instant, Duration)>,
    /// Byte mỗi giây ở những lần báo gần đây.
    rates: VecDeque<f64>,
    size: u64,
}

impl Default for Pace {
    fn default() -> Self {
        let empty = VecDeque::new;
        Self {
            sent: 0,
            seen: 0,
            marks: empty(),
            trips: VecDeque::new(),
            rates: VecDeque::new(),
            size: LEAST * 3,
        }
    }
}

impl Pace {
    /// Còn gửi thêm được bao nhiêu byte lúc này.
    pub fn room(&self) -> u64 {
        self.size.saturating_sub(self.sent - self.seen)
    }

    /// Để chờ ở nhà quá mức này thì bỏ chữ cũ, gửi thẳng màn hình mới nhất.
    pub fn backlog(&self) -> usize {
        (self.size as usize * 2).max(192 * 1024)
    }

    /// Đã gửi tới byte thứ `total`.
    pub fn sent(&mut self, total: u64, now: Instant) {
        if total > self.sent {
            self.sent = total;
            self.marks.push_back(Mark { sent: total, seen: self.seen, at: now });
        }
    }

    /// Bên kia báo đã đọc tới byte thứ `total`.
    pub fn seen(&mut self, total: u64, now: Instant) {
        let total = total.min(self.sent);
        if total <= self.seen {
            return;
        }
        let mut last = None;
        while self.marks.front().is_some_and(|m| m.sent <= total) {
            last = self.marks.pop_front();
        }
        self.seen = total;
        let Some(mark) = last else { return };
        let trip = now.duration_since(mark.at).max(Duration::from_micros(200));
        self.trips.push_back((now, trip));
        // Đường có thể đã đổi, từ Wi-Fi sang 4G chẳng hạn: số cũ quá thì quên.
        while self.trips.front().is_some_and(|(at, _)| now.duration_since(*at) > Duration::from_secs(10)) {
            self.trips.pop_front();
        }
        self.rates.push_back((total - mark.seen) as f64 / trip.as_secs_f64());
        if self.rates.len() > 24 {
            self.rates.pop_front();
        }
        let quickest = self.trips.iter().map(|t| t.1).min().unwrap_or(trip);
        let rate = self.rates.iter().copied().fold(0., f64::max);
        self.size = ((rate * (quickest + QUEUE).as_secs_f64()) as u64).clamp(LEAST, MOST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Đường giả: `speed` byte mỗi giây, đi về mất `trip`. Trả về phần đường được dùng và lúc chờ lâu nhất.
    fn run(speed: f64, trip: Duration) -> (f64, Duration) {
        let start = Instant::now();
        let (mut pace, mut now, mut sent) = (Pace::default(), start, 0u64);
        // Đường bận tới lúc nào, và các lời báo đang trên đường về.
        let (mut free, mut back) = (start, VecDeque::<(Instant, u64)>::new());
        let (mut worst, mut useful) = (Duration::ZERO, 0u64);
        while now < start + Duration::from_secs(12) {
            while back.front().is_some_and(|(at, _)| *at <= now) {
                let (_, total) = back.pop_front().unwrap();
                pace.seen(total, now);
            }
            while pace.room() >= 4096 {
                sent += 4096;
                pace.sent(sent, now);
                free = free.max(now) + Duration::from_secs_f64(4096. / speed);
                back.push_back((free + trip, sent));
                if now > start + Duration::from_secs(4) {
                    worst = worst.max(free - now);
                    useful += 4096;
                }
            }
            now += Duration::from_millis(1);
        }
        (useful as f64 / 8. / speed, worst)
    }

    #[test]
    fn keeps_the_line_busy_without_a_long_queue() {
        // 4G yếu, 4G thường, Wi-Fi nhà, và đường vòng qua trạm.
        for (speed, trip) in [(120e3, 90), (600e3, 60), (6e6, 25), (60e3, 180)] {
            let (used, wait) = run(speed, Duration::from_millis(trip));
            assert!(used > 0.85, "{speed} {trip}: dùng {used}");
            let most = Duration::from_millis(130).max(Duration::from_secs_f64(LEAST as f64 * 1.3 / speed));
            assert!(wait < most, "{speed} {trip}: chờ {wait:?}");
        }
    }
}
