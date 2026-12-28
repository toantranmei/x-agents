//! Đi trên mạng thật: wifi quán, 4G, nơi gói tin rơi vì sóng chứ không phải vì đường nghẽn.
//!
//! Cách mặc định của QUIC (Cubic) coi mỗi gói rơi là nghẽn và giảm tốc. Chỉ cần rơi 0,5% là hình 30 Mbit/s tụt
//! còn chưa tới 2. Ở đây dấu hiệu nghẽn là hàng đợi dài ra, tức thời gian đi về tăng; gói rơi chỉ tính khi quá
//! nhiều. Ngưỡng 10% cũng là ngưỡng các cuộc gọi video trên trình duyệt đang dùng.

use iroh::endpoint::{Controller, ControllerFactory, QuicTransportConfig, RttEstimator};
use std::any::Any;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Chỗ cho gói chờ được gửi.
pub(crate) const WAITING_ROOM: usize = 8 * 1024 * 1024;

pub(crate) fn config() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .congestion_controller_factory(Arc::new(Steady))
        // Đầy chỗ chờ thì gói cũ bị bỏ, nên phải rộng hơn hình lớn nhất.
        .datagram_send_buffer_size(WAITING_ROOM)
        .build()
}

/// Hàng đợi chừng này thì coi như chưa nghẽn.
const EASY: Duration = Duration::from_millis(30);
const JAMMED: Duration = Duration::from_millis(80);
/// Đường qua trạm có khi chỉ 0,5 Mbit/s: vài gói một vòng đi về là vừa.
const SMALLEST: u64 = 32 * 1024;
/// Đường rộng thì chỉ hai ba vòng đi về là lên đủ.
const START: u64 = 64 * 1024;
const BIGGEST: u64 = 4 * 1024 * 1024;
/// Trong mười gói rơi hơn một thì đường thật sự quá tải, dù chưa thấy chậm đi.
const TOO_MANY_LOST: f64 = 0.1;

#[derive(Debug)]
struct Steady;

impl ControllerFactory for Steady {
    fn build(self: Arc<Self>, now: Instant, _: u16) -> Box<dyn Controller> {
        Box::new(Window::new(now))
    }
}

/// Bao nhiêu byte được ở trên đường cùng lúc.
#[derive(Clone, Debug)]
struct Window {
    size: u64,
    /// Lần thu nhỏ gần nhất.
    cut: Instant,
    /// Đi về nhanh nhất trong từng quãng; cũ quá thì quên, vì đường có thể đã đổi.
    quickest: VecDeque<(Instant, Duration)>,
    came: u64,
    lost: u64,
    /// Lúc bắt đầu đếm hai số trên.
    since: Instant,
    /// Giây vừa rồi rơi quá nhiều.
    flooded: bool,
}

impl Window {
    fn new(now: Instant) -> Self {
        Self {
            size: START,
            cut: now,
            quickest: VecDeque::new(),
            came: 0,
            lost: 0,
            since: now,
            flooded: false,
        }
    }

    fn base(&mut self, now: Instant, trip: Duration) -> Duration {
        while self.quickest.front().is_some_and(|q| now.duration_since(q.0) > Duration::from_secs(20)) {
            self.quickest.pop_front();
        }
        match self.quickest.back_mut() {
            Some(last) if now.duration_since(last.0) < Duration::from_secs(1) => last.1 = last.1.min(trip),
            _ => self.quickest.push_back((now, trip)),
        }
        self.quickest.iter().map(|q| q.1).min().unwrap_or(trip)
    }

    /// `idle` là lúc không có gì để gửi: khi đó mọi thứ trôi chảy chưa nói lên điều gì.
    fn arrived(&mut self, now: Instant, bytes: u64, idle: bool, trip: Duration) {
        let base = self.base(now, trip);
        let queue = trip.saturating_sub(base);
        // Đường dài thì tự nó cũng dao động nhiều hơn.
        let (easy, jammed) = (EASY.max(base / 8), JAMMED.max(base / 3));
        self.came += bytes;
        if now.duration_since(self.since) > Duration::from_secs(1) {
            let part = self.lost as f64 / (self.came + self.lost).max(1) as f64;
            // Vài gói lẻ thì chưa nói lên điều gì.
            self.flooded = part > TOO_MANY_LOST && self.lost > 20 * 1200;
            if self.flooded {
                self.size = (self.size / 2).max(SMALLEST);
            }
            (self.came, self.lost, self.since) = (0, 0, now);
        }
        if queue > jammed {
            self.shrink(now, trip);
        } else if queue < easy && !idle && !self.flooded {
            self.size = (self.size + bytes).min(BIGGEST);
        }
    }

    fn shrink(&mut self, now: Instant, trip: Duration) {
        // Mỗi vòng đi về chỉ thu một lần: phải chờ mới thấy kết quả của lần trước.
        if now.duration_since(self.cut) > trip {
            self.size = (self.size / 20 * 17).max(SMALLEST);
            self.cut = now;
        }
    }
}

impl Controller for Window {
    fn on_ack(&mut self, now: Instant, _: Instant, bytes: u64, _: u64, idle: bool, rtt: &RttEstimator) {
        self.arrived(now, bytes, idle, rtt.get());
    }

    fn on_congestion_event(
        &mut self,
        now: Instant,
        _: Instant,
        dead: bool,
        marked: bool,
        bytes: u64,
        _: u64,
    ) {
        self.lost += bytes;
        if dead {
            // Mất sạch một quãng dài: đường vừa đứt, dò lại từ đầu.
            self.size = SMALLEST;
            self.cut = now;
        } else if marked {
            self.shrink(now, Duration::from_millis(50));
        }
    }

    fn on_mtu_update(&mut self, _: u16) {}

    fn window(&self) -> u64 {
        self.size
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        START
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Một giây có `lost` phần gói bị rơi, đi về mất `trip` ms.
    fn second(w: &mut Window, now: &mut Instant, lost: f64, trip: u64) {
        for i in 0..100 {
            *now += Duration::from_millis(10);
            if f64::from(i % 20) < lost * 20. {
                w.on_congestion_event(*now, *now, false, false, 24_000, 0);
            } else {
                w.arrived(*now, 24_000, false, Duration::from_millis(trip));
            }
        }
    }

    #[test]
    fn slows_down_for_a_queue_but_not_for_a_few_lost_packets() {
        let mut now = Instant::now();
        let mut w = Window::new(now);
        second(&mut w, &mut now, 0.05, 40);
        let calm = w.size;
        assert!(calm > START);
        // Cùng số gói rơi nhưng hàng đợi dài ra.
        second(&mut w, &mut now, 0.05, 150);
        assert!(w.size < calm / 2, "{} {calm}", w.size);
        // Đường thông lại thì tăng lại; rơi một phần năm thì dù không chậm cũng phải giảm.
        (0..3).for_each(|_| second(&mut w, &mut now, 0., 40));
        let calm = w.size;
        (0..4).for_each(|_| second(&mut w, &mut now, 0.2, 40));
        assert!(calm > START && w.size < calm / 4, "{calm} {}", w.size);
        w.on_congestion_event(now, now, true, false, 1200, 0);
        assert_eq!(w.size, SMALLEST);
    }
}
