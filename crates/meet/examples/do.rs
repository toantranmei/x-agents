//! Đo độ trễ của hình qua một mạng giả: `do nha <thư mục>` và `do xem <thư mục> <địa chỉ> <giây>`.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_meet::*;

fn now() -> u64 {
    // Hai tiến trình trên cùng một máy dùng chung đồng hồ này.
    let up = std::fs::read_to_string("/proc/uptime").map(|_| ()).is_ok();
    assert!(up);
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as u64
}

struct Screen;
impl Desk for Screen {
    fn stream(&self, link: &Link) -> Result<(), String> {
        let (mut seed, mut next, mut n, mut rates) = (1u32, Instant::now(), 0u32, 0u64);
        while link.is_open() {
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            next = (next + Duration::from_micros(16_667).max(link.gap())).max(Instant::now());
            if !link.has_room() {
                continue;
            }
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            n += 1;
            let whole = link.wants_whole();
            // Như bộ nén thật có giới hạn cỡ hình: dao động quanh mức trung bình, hình trọn vẹn to gấp bốn.
            let wobble = 0.5 + f64::from(seed >> 16 & 0x7fff) / 32768.;
            let size = f64::from(link.rate()) / 8. / 60. * wobble * if whole { 4. } else { 1. };
            // Hình trọn vẹn của một màn hình đầy chữ không nén nhỏ hơn mức này được.
            let least = if whole { f64::from(link.widest()).powi(2) * 0.028 } else { 0. };
            let size = size.max(least);
            rates += u64::from(link.rate());
            let mut bytes = vec![7u8; (size as usize).max(64)];
            bytes[..8].copy_from_slice(&now().to_le_bytes());
            bytes[8..12].copy_from_slice(&link.rate().to_le_bytes());
            link.send(&Picture { whole, bytes: bytes.into(), took: Duration::ZERO });
        }
        let _ = rates / u64::from(n.max(1));
        Ok(())
    }
    fn input(&self, _: Input) {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "nha" {
        let _host =
            Host::start(Book::at(&args[2]), "PC".into(), Some(Arc::new(Screen)), None, || {}).unwrap();
        std::thread::sleep(Duration::from_secs(3600));
    }
    let mut me = Visitor::new(Book::at(&args[2]), "Mac".into());
    me.main = Some(args[3].parse().unwrap());
    let peer = Book::at(&args[2]).peers()[0].clone();
    let seen: Arc<Mutex<Vec<(f64, u32, usize)>>> = Arc::default();
    let trip = Arc::new(Mutex::new((0., false)));
    let lost = Arc::new(Mutex::new(0));
    let remote = {
        let (seen, trip, drops) = (seen.clone(), trip.clone(), lost.clone());
        watch(me, &peer, Default::default(), move |sight| {
            match sight {
                Sight::Picture(p) => {
                    let sent = u64::from_le_bytes(p.bytes[..8].try_into().unwrap());
                    let rate = u32::from_le_bytes(p.bytes[8..12].try_into().unwrap());
                    seen.lock().unwrap().push(((now() - sent) as f64 / 1000., rate, p.bytes.len()));
                }
                Sight::Line { trip: t, direct, .. } => {
                    *trip.lock().unwrap() = (t.as_secs_f64() * 1000., direct)
                }
                Sight::Joining(Some(_)) => *drops.lock().unwrap() += 1,
                Sight::Ended(e) => eprintln!("hết: {e}"),
                _ => {}
            }
            true
        })
        .unwrap()
    };
    let start = Instant::now();
    while seen.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(40), "không nối được");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Bỏ hai giây đầu: đường còn đang dò tốc độ.
    std::thread::sleep(Duration::from_secs(2));
    seen.lock().unwrap().clear();
    let seconds: u64 = args[4].parse().unwrap();
    std::thread::sleep(Duration::from_secs(seconds));
    let all = std::mem::take(&mut *seen.lock().unwrap());
    drop(remote);
    let mut late: Vec<f64> = all.iter().map(|s| s.0).collect();
    late.sort_by(f64::total_cmp);
    let at = |p: f64| {
        late.get(((late.len() as f64 * p) as usize).min(late.len().max(1) - 1)).copied().unwrap_or(f64::NAN)
    };
    let rate = all.iter().map(|s| f64::from(s.1)).sum::<f64>() / all.len().max(1) as f64 / 1e6;
    let got = all.iter().map(|s| s.2 as f64).sum::<f64>() * 8. / seconds as f64 / 1e6;
    println!(
        "giữa {:5.1}  95% {:6.1}  99% {:6.1}  lâu nhất {:6.1} ms | {:4.1} hình/s | nét {rate:4.1} thực {got:4.1} Mbit/s | rtt {:.0} | đứt {}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.),
        late.len() as f64 / seconds as f64,
        trip.lock().unwrap().0,
        lost.lock().unwrap()
    );
    std::process::exit(0);
}
