//! Phát tiếng của máy ở nhà.

use std::collections::VecDeque;
use x_agents_meet::voice::BLOCK;

/// Để dành chừng này rồi mới phát, cho gói tới trễ kịp vào hàng: 30 ms.
const READY: usize = BLOCK * 3;
/// Dài hơn chừng này là tiếng đang tụt lại sau hình: bỏ bớt cho kịp.
const LONGEST: usize = BLOCK * 12;

/// Hàng chờ giữa mạng và loa. Hai kênh xen kẽ nhau.
#[derive(Default)]
struct Queue {
    samples: VecDeque<f32>,
    playing: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Queue {
    fn push(&mut self, block: &[f32]) {
        self.samples.extend(block);
        if self.samples.len() > LONGEST {
            let extra = self.samples.len() - READY;
            self.samples.drain(..extra);
        }
        self.playing |= self.samples.len() >= READY;
    }

    /// Hết hàng thì im, rồi để dành lại từ đầu.
    fn pull(&mut self) -> (f32, f32) {
        if self.playing
            && let (Some(left), Some(right)) = (self.samples.pop_front(), self.samples.pop_front())
        {
            return (left, right);
        }
        self.playing = false;
        (0., 0.)
    }
}

/// Loa chạy ở tốc độ khác 48 kHz thì nội suy giữa hai mẫu gần nhất.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Pour {
    step: f64,
    at: f64,
    now: (f32, f32),
    next: (f32, f32),
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Pour {
    fn new(rate: u32) -> Self {
        Self { step: 48_000. / f64::from(rate.max(1)), at: 0., now: (0., 0.), next: (0., 0.) }
    }

    /// Đổ đầy `out`, mỗi khung có `channels` kênh.
    fn fill(&mut self, out: &mut [f32], channels: usize, from: &mut Queue) {
        for frame in out.chunks_mut(channels.max(1)) {
            self.at += self.step;
            while self.at >= 1. {
                self.at -= 1.;
                self.now = std::mem::replace(&mut self.next, from.pull());
            }
            let mix = |a: f32, b: f32| a + (b - a) * self.at as f32;
            let (left, right) = (mix(self.now.0, self.next.0), mix(self.now.1, self.next.1));
            match frame {
                [one] => *one = (left + right) / 2.,
                [a, b, rest @ ..] => {
                    (*a, *b) = (left, right);
                    rest.fill(0.);
                }
                [] => {}
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod real {
    use super::{Pour, Queue};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use x_agents_lang::t;
    use x_agents_meet::voice::Listen;

    pub struct Speaker {
        queue: Arc<Mutex<Queue>>,
        listen: Listen,
        /// Bỏ đi là luồng giữ loa tự đóng.
        _stop: Sender<()>,
    }

    impl Speaker {
        pub fn new() -> Result<Self, String> {
            let queue = Arc::<Mutex<Queue>>::default();
            let (stop, stopped) = channel();
            let own = queue.clone();
            std::thread::spawn(move || {
                if let Err(e) = play(&own, &stopped) {
                    eprintln!("audio: {e}");
                }
            });
            Ok(Self { queue, listen: Listen::new()?, _stop: stop })
        }

        pub fn take(&mut self, packet: Option<&[u8]>) {
            if let Some(block) = self.listen.unpack(packet) {
                self.queue.lock().unwrap_or_else(|e| e.into_inner()).push(&block);
            }
        }
    }

    fn play(queue: &Arc<Mutex<Queue>>, stopped: &Receiver<()>) -> Result<(), Box<dyn std::error::Error>> {
        let device = cpal::default_host().default_output_device().ok_or(t!("this machine has no speaker"))?;
        let config = device.default_output_config()?.config();
        let (mut pour, channels) = (Pour::new(config.sample_rate), usize::from(config.channels));
        let queue = queue.clone();
        let stream = device.build_output_stream(
            config,
            move |out: &mut [f32], _| {
                pour.fill(out, channels, &mut queue.lock().unwrap_or_else(|e| e.into_inner()));
            },
            |e| eprintln!("audio: {e}"),
            None,
        )?;
        stream.play()?;
        // Giữ loa mở tới khi cửa sổ đóng.
        let _ = stopped.recv();
        Ok(())
    }
}

/// Bản Linux chỉ để thử giao diện, chưa phát tiếng. Đặt `X_AGENTS_TIENG=<file>` thì ghi tiếng ra đó để kiểm tra.
#[cfg(not(target_os = "macos"))]
mod real {
    use std::io::Write;
    use x_agents_meet::voice::Listen;

    pub struct Speaker {
        listen: Listen,
        file: Option<std::fs::File>,
    }

    impl Speaker {
        pub fn new() -> Result<Self, String> {
            let file = std::env::var_os("X_AGENTS_TIENG").and_then(|path| std::fs::File::create(path).ok());
            Ok(Self { listen: Listen::new()?, file })
        }

        pub fn take(&mut self, packet: Option<&[u8]>) {
            if let (Some(file), Some(block)) = (&mut self.file, self.listen.unpack(packet)) {
                let _ = block.iter().try_for_each(|s| file.write_all(&s.to_le_bytes()));
            }
        }
    }
}

pub use real::Speaker;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_a_little_then_plays_without_falling_behind() {
        let mut queue = Queue::default();
        queue.push(&[0.5; BLOCK]);
        assert_eq!(queue.pull(), (0., 0.));
        queue.push(&[0.5; BLOCK * 2]);
        let heard = (0..BLOCK * 2).filter(|_| queue.pull() == (0.5, 0.5)).count();
        assert_eq!(heard, BLOCK * 3 / 2);
        // Mạng đứng rồi dồn tới một lúc: không phát lại cả đống cũ.
        (0..40).for_each(|_| queue.push(&[0.1; BLOCK]));
        assert!(queue.samples.len() <= LONGEST);
    }

    #[test]
    fn fits_a_slower_speaker() {
        let mut queue = Queue::default();
        let ramp: Vec<f32> = (0..READY / 2).flat_map(|i| [i as f32, -(i as f32)]).collect();
        queue.push(&ramp);
        let mut out = vec![0.; 1470 * 3];
        // 44,1 kHz, ba kênh: 1470 khung ứng với 1600 mẫu gốc.
        Pour::new(44_100).fill(&mut out, 3, &mut queue);
        let last = &out[out.len() - 3..];
        assert!(last[2] == 0. && (last[0] + last[1]).abs() < 0.01);
        assert!(queue.samples.is_empty() || (last[0] - 1438.).abs() < 170., "{last:?}");
        let mut one = [9.; 4];
        Pour::new(48_000).fill(&mut one, 1, &mut Queue::default());
        assert_eq!(one, [0.; 4]);
    }
}
