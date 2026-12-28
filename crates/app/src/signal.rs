//! Đường nối tới một máy tốt tới đâu, theo vài chục lần đo gần nhất.

use std::collections::VecDeque;
use std::time::Duration;
use x_agents_lang::t;

/// Đo mỗi 3 giây, nên chừng này là một phút.
const KEPT: usize = 20;

#[derive(Default)]
pub struct Signal {
    trips: VecDeque<Duration>,
    /// Đi thẳng tới máy kia, hay phải qua trạm trung gian. `None` là không biết.
    pub direct: Option<bool>,
    /// Lần đo đang chờ đã quá lâu.
    pub stuck: bool,
}

pub fn ms(d: Duration) -> String {
    format!("{} ms", d.as_millis().max(1))
}

impl Signal {
    pub fn add(&mut self, trip: Duration) {
        self.stuck = false;
        self.trips.push_back(trip);
        if self.trips.len() > KEPT {
            self.trips.pop_front();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Trễ thường gặp: số ở giữa của vài lần gần đây, để một lần giật không làm con số nhảy loạn.
    pub fn usual(&self) -> Option<Duration> {
        let mut last: Vec<Duration> = self.trips.iter().rev().take(5).copied().collect();
        last.sort();
        last.get(last.len() / 2).copied()
    }

    /// Lần này lệch lần trước bao nhiêu, lấy trung bình.
    pub fn sway(&self) -> Duration {
        let steps = self.trips.iter().zip(self.trips.iter().skip(1)).map(|(a, b)| a.abs_diff(*b));
        steps.sum::<Duration>() / self.trips.len().saturating_sub(1).max(1) as u32
    }

    /// Số vạch sóng, 1 tới 4; `None` khi chưa đo được lần nào.
    pub fn bars(&self) -> Option<u8> {
        if self.stuck {
            return Some(1);
        }
        let usual = self.usual()?.as_millis();
        let bars = match usual {
            ..60 => 4,
            60..130 => 3,
            130..300 => 2,
            _ => 1,
        };
        // Trễ đều thì quen tay, trễ thất thường mới khó chịu.
        Some(if self.sway().as_millis() > 80 { (bars - 1).max(1) } else { bars })
    }

    pub fn word(&self) -> &'static str {
        match self.bars() {
            _ if self.stuck => t!("The network is stalling"),
            None => t!("Measuring"),
            Some(4) => t!("Very good"),
            Some(3) => t!("Good"),
            Some(2) => t!("Slightly slow"),
            Some(_) => t!("Weak"),
        }
    }

    pub fn about(&self, name: &str) -> String {
        let mut lines = vec![format!("{name}: {}", self.word().to_lowercase())];
        if let (Some(usual), Some(worst)) = (self.usual(), self.trips.iter().max()) {
            lines.push(t!("Round trip {}, slowest in the last minute {}", ms(usual), ms(*worst)));
            lines.push(t!("Varies by about {}", ms(self.sway())));
        }
        lines.extend(self.direct.map(|direct| match direct {
            true => t!("Direct connection between the two machines").into(),
            false => t!("Going through a relay, slower than a direct connection").to_owned(),
        }));
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(trips: &[u64]) -> Signal {
        let mut signal = Signal::default();
        trips.iter().for_each(|t| signal.add(Duration::from_millis(*t)));
        signal
    }

    #[test]
    fn bars_follow_delay_and_how_much_it_sways() {
        assert_eq!(Signal::default().bars(), None);
        assert_eq!(after(&[20, 22, 21]).bars(), Some(4));
        assert_eq!(after(&[90, 95, 90]).bars(), Some(3));
        // Một lần giật không đổi con số, nhưng giật liên tục thì mất một vạch.
        assert_eq!(after(&[40, 41, 40, 300, 42]).usual(), Some(Duration::from_millis(41)));
        assert_eq!(after(&[40, 200, 40, 200, 40]).bars(), Some(3));
        let mut signal = after(&[20, 20]);
        signal.stuck = true;
        assert_eq!(signal.bars(), Some(1));
        signal.add(Duration::from_millis(20));
        assert_eq!(signal.bars(), Some(4));
    }
}
