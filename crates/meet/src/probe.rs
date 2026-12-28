//! Đo xem điều khiển máy kia sẽ trễ bao nhiêu: chuột đi về, và bấm rồi thấy hình, lúc có và không có hình chạy cùng.
//!
//! Máy ở nhà chỉ trả lại đúng gói chuột nhận được và gửi hình giả toàn rác.

use crate::{Net, Res};
use bytes::Bytes;
use iroh::Endpoint;
use iroh::endpoint::Connection;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x_agents_lang::t;

/// Chuột bình thường báo 125 lần một giây.
const MOUSE: Duration = Duration::from_millis(8);
const FRAME: Duration = Duration::from_micros(16_667);
const EACH: Duration = Duration::from_secs(4);
/// Tốc độ hình của từng lượt đo, Mbit/s.
const RATES: [u8; 4] = [0, 10, 25, 50];

/// Giữa, 95% và 99%, tính bằng mili giây.
type Spread = [f64; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub mbit: u8,
    pub mouse: Option<Spread>,
    pub picture: Option<Spread>,
    pub frames: f64,
    /// Số lần hai hình cách nhau quá 50 ms.
    pub stalls: usize,
    /// Phần trăm gói chuột không về.
    pub lost: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Nối được sau bao lâu.
    pub connected: Duration,
    /// Tìm được đường thẳng sau bao lâu; `None` là phải đi qua trạm trung gian.
    pub direct: Option<Duration>,
    pub rows: Vec<Row>,
    /// Mạng của máy này, và của máy kia nếu nó trả lời được.
    pub away: Net,
    pub home: Option<Net>,
}

// ── Máy ở nhà ──

pub(crate) async fn serve(connection: Connection, endpoint: &Endpoint) {
    // 0 là không gửi hình.
    let (rate, last) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU64::new(0)));
    let sending = tokio::spawn(send_pictures(connection.clone(), rate.clone(), last.clone()));
    while let Ok(message) = connection.read_datagram().await {
        match message.split_first() {
            Some((b'm', rest)) if rest.len() == 8 => {
                last.store(number(rest), Relaxed);
                let _ = connection.send_datagram(message.clone());
            }
            Some((&b'n', _)) => {
                let body = serde_json::to_vec(&Net::of(endpoint)).unwrap_or_default();
                let _ = connection.send_datagram([&b"n"[..], &body].concat().into());
            }
            Some((b'r', rest)) if rest.len() == 1 => rate.store(u32::from(rest[0]).min(60), Relaxed),
            _ => {}
        }
    }
    sending.abort();
}

fn number(bytes: &[u8]) -> u64 {
    bytes.try_into().map_or(0, u64::from_le_bytes)
}

async fn send_pictures(connection: Connection, rate: Arc<AtomicU32>, last: Arc<AtomicU64>) {
    let mut clock = tokio::time::interval(FRAME);
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Đường không kịp thì bỏ hình, đừng để hình cũ xếp hàng.
    let room = Arc::new(tokio::sync::Semaphore::new(3));
    loop {
        clock.tick().await;
        let mbit = rate.load(Relaxed) as usize;
        let (true, Ok(place)) = (mbit > 0, room.clone().try_acquire_owned()) else { continue };
        let mut picture = vec![0x5a; mbit * 1_000_000 / 8 / 60];
        picture[..8].copy_from_slice(&last.load(Relaxed).to_le_bytes());
        let connection = connection.clone();
        tokio::spawn(async move {
            let Ok(mut stream) = connection.open_uni().await else { return };
            let _ = stream.set_priority(-1);
            if stream.write_all(&picture).await.is_ok() {
                let _ = stream.finish();
                let _ = stream.stopped().await;
            }
            drop(place);
        });
    }
}

// ── Máy mang đi ──

#[derive(Default)]
struct Log {
    sent: HashMap<u64, Instant>,
    back: Vec<f64>,
    seen: Vec<f64>,
    gaps: Vec<f64>,
    picture: Option<Instant>,
    newest: u64,
}

type Shared = Arc<Mutex<Log>>;

fn lock(log: &Shared) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_direct(connection: &Connection) -> bool {
    connection.paths().iter().any(|p| p.is_selected() && p.is_ip())
}

pub(crate) async fn run(
    connection: &Connection,
    endpoint: &Endpoint,
    start: Instant,
    mut on_step: impl FnMut(String),
) -> Res<Report> {
    let connected = start.elapsed();
    on_step(t!("Connected, looking for a direct path…").into());
    // Lần nối nào cũng bắt đầu qua trạm, rồi mới tìm đường thẳng.
    let direct = loop {
        if is_direct(connection) {
            break Some(start.elapsed());
        }
        if start.elapsed() > connected + Duration::from_secs(15) {
            break None;
        }
        // Máy kia đóng cửa thì khỏi chờ.
        if let Some(why) = connection.close_reason() {
            return Err(refused(&why.to_string()));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    // Bản cũ không trả lời câu này, nên chỉ hỏi vài lần.
    let mut home = None;
    for _ in 0..4 {
        let _ = connection.send_datagram(Bytes::from_static(b"n"));
        let answer = tokio::time::timeout(Duration::from_secs(1), connection.read_datagram()).await;
        if let Ok(Ok(said)) = answer {
            home = said.strip_prefix(b"n").and_then(|body| serde_json::from_slice(body).ok());
            break;
        }
    }
    let log = Shared::default();
    let work = [
        tokio::spawn(move_mouse(connection.clone(), log.clone())),
        tokio::spawn(read_echo(connection.clone(), log.clone())),
        tokio::spawn(read_pictures(connection.clone(), log.clone())),
    ];
    let mut rows = Vec::new();
    for (i, mbit) in RATES.into_iter().enumerate() {
        on_step(t!("Measuring {}/{}…", i + 1, RATES.len()));
        // Gói này rớt thì cả lượt đo sai, nên gửi hai lần.
        for _ in 0..2 {
            let _ = connection.send_datagram(Bytes::from(vec![b'r', mbit]));
            // Cũng là lúc để đường truyền dò ra tốc độ của nó.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        std::mem::take(&mut *lock(&log));
        tokio::time::sleep(EACH).await;
        rows.push(summary(mbit, std::mem::take(&mut *lock(&log))));
        if let Some(why) = connection.close_reason() {
            work.iter().for_each(|w| w.abort());
            return Err(refused(&why.to_string()));
        }
    }
    work.iter().for_each(|w| w.abort());
    // Đường có thể đổi giữa chừng: chỉ nói là đi thẳng khi lúc kết thúc vẫn vậy.
    let direct = direct.or_else(|| is_direct(connection).then(|| start.elapsed()));
    let direct = direct.filter(|_| is_direct(connection));
    Ok(Report { connected, direct, rows, away: Net::of(endpoint), home })
}

fn refused(why: &str) -> String {
    if why.contains("stranger") {
        t!("The other machine removed this one from its list. Please pair again.").into()
    } else {
        t!("The connection was lost halfway: {why}")
    }
}

async fn move_mouse(connection: Connection, log: Shared) {
    let mut clock = tokio::time::interval(MOUSE);
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    for number in 1u64.. {
        clock.tick().await;
        let mut message = vec![b'm'];
        message.extend(number.to_le_bytes());
        lock(&log).sent.insert(number, Instant::now());
        if connection.send_datagram(message.into()).is_err() {
            return;
        }
    }
}

fn millis(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1000.
}

async fn read_echo(connection: Connection, log: Shared) {
    while let Ok(message) = connection.read_datagram().await {
        let Some((b'm', rest)) = message.split_first() else { continue };
        let mut log = lock(&log);
        if let Some(&at) = log.sent.get(&number(rest)) {
            log.back.push(millis(at));
        }
    }
}

async fn read_pictures(connection: Connection, log: Shared) {
    while let Ok(mut stream) = connection.accept_uni().await {
        let log = log.clone();
        tokio::spawn(async move {
            let Ok(picture) = stream.read_to_end(4 * 1024 * 1024).await else { return };
            let Some(newest) = picture.get(..8).map(number) else { return };
            let mut log = lock(&log);
            // Hình tới trễ hơn hình sau nó thì không ai xem nữa.
            if newest < log.newest {
                return;
            }
            if let Some(before) = log.picture.replace(Instant::now()) {
                log.gaps.push(millis(before));
            }
            // Mỗi cú bấm chỉ tính một lần, ở hình đầu tiên có nó. Bấm trước lượt đo này thì bỏ.
            let first = log.newest.max(newest.saturating_sub(1000)) + 1;
            for click in first..=newest {
                if let Some(&at) = log.sent.get(&click) {
                    log.seen.push(millis(at));
                }
            }
            log.newest = newest;
        });
    }
}

fn spread(mut all: Vec<f64>) -> Option<Spread> {
    all.sort_by(f64::total_cmp);
    let last = all.len().checked_sub(1)?;
    Some([0.5, 0.95, 0.99].map(|part| all[(last as f64 * part) as usize]))
}

fn summary(mbit: u8, log: Log) -> Row {
    // Gói vừa gửi chưa kịp về thì chưa tính là rớt.
    let old = log.sent.values().filter(|at| at.elapsed() > Duration::from_secs(1)).count() as f64;
    let lost = if old > 0. { (old - log.back.len() as f64).max(0.) / old * 100. } else { 0. };
    Row {
        mbit,
        lost,
        frames: log.gaps.len() as f64 / EACH.as_secs_f64(),
        stalls: log.gaps.iter().filter(|g| **g > 50.).count(),
        mouse: spread(log.back),
        picture: spread(log.seen),
    }
}
