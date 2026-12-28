//! Đưa hình và tiếng đi bằng gói rời.
//!
//! Một hình được cắt thành nhiều mảnh, thêm vài mảnh dự phòng tính từ các mảnh thật. Rơi mảnh nào cũng được,
//! miễn số mảnh rơi không quá số dự phòng thì bên kia dựng lại ngay, không mất thêm một vòng đi về. Rơi nhiều
//! hơn nữa thì xin lại đúng những mảnh thiếu.

use super::wire::{Picture, number};
use bytes::Bytes;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

pub(crate) const HERE: u8 = 0;
pub(crate) const SOUND: u8 = 1;
pub(crate) const PART: u8 = 2;

/// Loại, số hình, mảnh thứ mấy, số mảnh thật, số mảnh dự phòng, độ dài cả hình (bit cao nhất: trọn vẹn), thời
/// gian nén tính bằng phần mười mili giây.
const HEAD: usize = 1 + 4 + 2 + 2 + 2 + 4 + 2;
const WHOLE: u32 = 1 << 31;
/// Lớn hơn mức này là có gì đó sai.
const BIGGEST: u32 = 32 * 1024 * 1024;

/// Nên thêm bao nhiêu mảnh dự phòng cho `parts` mảnh, khi đường đang rơi chừng `lost` phần số gói.
pub(crate) fn spare(parts: usize, lost: f64) -> usize {
    // Một mảnh lúc nào cũng có: rẻ, và gói rơi đầu tiên luôn tới bất ngờ. Gói hay rơi theo chùm vài gói một.
    let burst = if lost > 0.001 { 2 } else { 0 };
    1 + burst + (parts as f64 * (lost * 2.5).min(0.4)).ceil() as usize
}

/// Cắt hình thành các gói; `most` là cỡ gói lớn nhất đường cho phép.
pub(crate) fn cut(n: u32, picture: &Picture, most: usize, lost: f64) -> Vec<Bytes> {
    // Phép tính dự phòng cần mảnh có số byte chẵn.
    let each = (most - HEAD) & !1;
    let mut parts: Vec<Vec<u8>> = picture.bytes.chunks(each).map(<[u8]>::to_vec).collect();
    if parts.is_empty() || parts.len() > usize::from(u16::MAX) / 2 {
        return Vec::new();
    }
    let real = parts.len();
    // Mọi mảnh phải dài bằng nhau. Hình bé thì mảnh bé, khỏi gửi toàn số 0.
    let side = if real == 1 { (parts[0].len() + 1) & !1 } else { each };
    parts.iter_mut().for_each(|p| p.resize(side, 0));
    let spare = spare(real, lost);
    let more = reed_solomon_simd::encode(real, spare, &parts).unwrap_or_default();
    let spare = more.len();
    let length = picture.bytes.len() as u32 | if picture.whole { WHOLE } else { 0 };
    let took = u16::try_from(picture.took.as_micros() / 100).unwrap_or(u16::MAX);
    let wrap = |(i, part): (usize, Vec<u8>)| {
        let mut out = Vec::with_capacity(HEAD + part.len());
        out.push(PART);
        out.extend(n.to_le_bytes());
        out.extend((i as u16).to_le_bytes());
        out.extend((real as u16).to_le_bytes());
        out.extend((spare as u16).to_le_bytes());
        out.extend(length.to_le_bytes());
        out.extend(took.to_le_bytes());
        out.extend(part);
        Bytes::from(out)
    };
    parts.into_iter().chain(more).enumerate().map(wrap).collect()
}

/// Hình đang gom dở.
struct Pile {
    whole: bool,
    took: Duration,
    length: usize,
    real: usize,
    parts: Vec<Option<Bytes>>,
    have: usize,
    /// Mảnh gần nhất tới lúc nào.
    touched: Instant,
    /// Lần xin lại gần nhất.
    asked: Option<Instant>,
}

/// Gom mảnh thành hình, đưa ra đúng thứ tự.
pub(crate) struct Gather {
    piles: BTreeMap<u32, Pile>,
    ready: BTreeMap<u32, Picture>,
    /// Số của hình phải đưa ra tiếp theo; `None` là đang chờ một hình trọn vẹn.
    next: Option<u32>,
    stuck: Option<Instant>,
}

/// Kẹt lâu hơn chừng này thì thôi chờ, xin luôn hình trọn vẹn mới.
const HOPELESS: Duration = Duration::from_millis(600);
/// Các gói của một hình ra khỏi máy gần như cùng lúc; chậm hơn chừng này thì coi như đã rơi.
const STRAGGLER: Duration = Duration::from_millis(8);

/// Bên kia cần làm gì.
#[derive(Debug, PartialEq)]
pub(crate) enum Want {
    Parts(u32, Vec<u16>),
    Whole,
}

impl Gather {
    pub fn new() -> Self {
        Self { piles: BTreeMap::new(), ready: BTreeMap::new(), next: None, stuck: None }
    }

    /// Nhận một gói; trả về những hình vừa đủ, theo thứ tự.
    pub fn take(&mut self, packet: &Bytes, now: Instant) -> Vec<(u32, Picture)> {
        let Some(head) = packet.get(1..HEAD) else { return Vec::new() };
        let two = |at: usize| usize::from(u16::from_le_bytes([head[at], head[at + 1]]));
        let (n, at, real, spare) = (number(&head[..4]), two(4), two(6), two(8));
        let length = number(&head[10..14]);
        let took = Duration::from_micros(two(14) as u64 * 100);
        let (whole, length) = (length & WHOLE != 0, length & !WHOLE);
        let sane = real > 0 && at < real + spare && length <= BIGGEST;
        if !sane || self.next.is_some_and(|next| n < next) || self.ready.contains_key(&n) {
            return Vec::new();
        }
        let pile = self.piles.entry(n).or_insert_with(|| Pile {
            whole,
            took,
            length: length as usize,
            real,
            parts: vec![None; real + spare],
            have: 0,
            touched: now,
            asked: None,
        });
        pile.touched = now;
        match pile.parts.get_mut(at) {
            Some(place @ None) => *place = Some(packet.slice(HEAD..)),
            _ => return Vec::new(),
        }
        pile.have += 1;
        if pile.have < pile.real {
            return Vec::new();
        }
        let pile = self.piles.remove(&n);
        if let Some(picture) = pile.and_then(join) {
            self.ready.insert(n, picture);
        }
        self.release()
    }

    fn release(&mut self) -> Vec<(u32, Picture)> {
        if self.next.is_none() {
            self.next = self.ready.iter().find(|(_, p)| p.whole).map(|(n, _)| *n);
        }
        let mut out = Vec::new();
        while let Some(next) = self.next {
            // Có hình trọn vẹn mới hơn thì nhảy thẳng tới đó, khỏi chờ hình đang kẹt.
            let jump = self.ready.iter().rev().find(|(_, p)| p.whole).map(|(n, _)| *n);
            let at = if self.ready.contains_key(&next) { next } else { jump.unwrap_or(next) };
            let Some(picture) = self.ready.remove(&at) else { break };
            out.push((at, picture));
            self.next = Some(at + 1);
            self.stuck = None;
        }
        if let Some(next) = self.next {
            self.piles.retain(|n, _| *n >= next);
            self.ready.retain(|n, _| *n >= next);
        }
        out
    }

    /// Bỏ hết, chờ hình trọn vẹn tới.
    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// Còn thiếu gì cần xin. Gọi đều đều; `trip` là một vòng đi về.
    pub fn wants(&mut self, now: Instant, trip: Duration) -> Vec<Want> {
        let newest = self.piles.keys().chain(self.ready.keys()).max().copied();
        let Some(newest) = newest else { return Vec::new() };
        let stuck = *self.stuck.get_or_insert(now);
        // Hình đang chặn vẫn nhận thêm mảnh thì là đường chậm, không phải kẹt.
        let block = self.next.map_or_else(|| self.piles.values().next(), |next| self.piles.get(&next));
        let stuck = block.map_or(stuck, |pile| pile.touched.max(stuck));
        if now.duration_since(stuck) > HOPELESS + trip * 2 {
            self.restart();
            return vec![Want::Whole];
        }
        // Gói xin lại phải xếp hàng sau những gói đang chờ, nên đường dài thì chờ dư ra.
        let again = trip + trip / 4 + Duration::from_millis(10);
        let straggler = STRAGGLER.max(trip / 4);
        let mut out = Vec::new();
        for (&n, pile) in &mut self.piles {
            let late = n < newest || now.duration_since(pile.touched) > straggler;
            if late && pile.asked.is_none_or(|at| now.duration_since(at) > again) {
                pile.asked = Some(now);
                // Chỉ cần đủ số, nên xin đúng số còn thiếu, và dư một mảnh phòng gói xin lại cũng rơi.
                let need = pile.real - pile.have + 1;
                let gone = (0..pile.parts.len()).filter(|i| pile.parts[*i].is_none());
                out.push(Want::Parts(n, gone.take(need).map(|i| i as u16).collect()));
            }
        }
        // Mất sạch cả một hình thì không có đống nào để nhìn: xin từ mảnh đầu, nó cho biết còn bao nhiêu mảnh.
        if let Some(next) = self.next {
            for n in (next..newest).take(20) {
                if !self.piles.contains_key(&n) && !self.ready.contains_key(&n) {
                    out.push(Want::Parts(n, vec![0]));
                }
            }
        }
        out
    }
}

fn join(pile: Pile) -> Option<Picture> {
    let Pile { whole, took, length, real, parts, .. } = pile;
    let some = |range: std::ops::Range<usize>| {
        range.clone().zip(&parts[range]).filter_map(|(i, p)| p.as_ref().map(|p| (i, p)))
    };
    let mut lost = if parts[..real].iter().all(Option::is_some) {
        Default::default()
    } else {
        let more = some(real..parts.len()).map(|(i, p)| (i - real, p));
        reed_solomon_simd::decode(real, parts.len() - real, some(0..real), more).ok()?
    };
    let mut bytes = Vec::with_capacity(length + 2048);
    for (i, part) in parts[..real].iter().enumerate() {
        match part {
            Some(part) => bytes.extend_from_slice(part),
            None => bytes.append(lost.get_mut(&i)?),
        }
    }
    (bytes.len() >= length).then(|| {
        bytes.truncate(length);
        Picture { whole, bytes: bytes.into(), took }
    })
}

/// Vài hình vừa gửi, giữ lại để bên kia xin mảnh thiếu.
#[derive(Default)]
pub(crate) struct Recent(VecDeque<(u32, Vec<Bytes>)>);

impl Recent {
    pub fn keep(&mut self, n: u32, parts: Vec<Bytes>) {
        self.0.push_back((n, parts));
        // Hơn một giây hình; cũ hơn nữa thì bên kia đã thôi chờ.
        if self.0.len() > 90 {
            self.0.pop_front();
        }
    }

    pub fn find(&self, n: u32, wanted: &[u16]) -> Vec<Bytes> {
        let parts = self.0.iter().find(|r| r.0 == n).map_or(&[][..], |r| &r.1);
        wanted.iter().filter_map(|i| parts.get(usize::from(*i)).cloned()).collect()
    }
}

/// Mỗi gói tiếng mang theo gói liền trước: rơi một gói thì gói sau bù lại.
pub(crate) fn sound(n: u32, now: &[u8], before: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(7 + now.len() + before.len());
    out.push(SOUND);
    out.extend(n.to_le_bytes());
    out.extend((now.len() as u16).to_le_bytes());
    out.extend_from_slice(now);
    out.extend_from_slice(before);
    out.into()
}

/// Nhận tiếng: đúng thứ tự, không lặp.
#[derive(Default)]
pub(crate) struct Ear {
    last: Option<u32>,
}

impl Ear {
    /// Từng gói phải phát; `None` là gói mất hẳn, để bộ giải nén đoán.
    pub fn take(&mut self, packet: &[u8]) -> Vec<Option<Vec<u8>>> {
        let Some((head, body)) = packet.split_at_checked(7) else { return Vec::new() };
        let n = number(&head[1..5]);
        let Some((now, before)) = body.split_at_checked(usize::from(u16::from_le_bytes([head[5], head[6]])))
        else {
            return Vec::new();
        };
        let gap = self.last.map_or(1, |last| i64::from(n) - i64::from(last));
        if gap <= 0 {
            return Vec::new();
        }
        self.last = Some(n);
        // Hụt nhiều quá thì đoán cũng không ra tiếng gì.
        let mut out = vec![None; (gap - 2).clamp(0, 5) as usize];
        if gap >= 2 {
            out.push((!before.is_empty()).then(|| before.to_vec()));
        }
        out.push(Some(now.to_vec()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(n: u32, size: usize, whole: bool) -> Picture {
        let bytes: Vec<_> = (0..size).map(|i| (i as u32 * 7 + n) as u8).collect();
        Picture { whole, bytes: bytes.into(), took: Duration::from_millis(3) }
    }

    #[test]
    fn a_slow_road_is_not_a_broken_one() {
        let (start, trip) = (Instant::now(), Duration::from_millis(400));
        let parts = cut(1, &picture(1, 60_000, true), 1100, 0.);
        let mut gather = Gather::new();
        // Mỗi mảnh cách nhau 60 ms: cả hình mất hơn ba giây mới tới đủ.
        for (i, part) in parts.iter().enumerate() {
            let now = start + Duration::from_millis(60 * i as u64);
            assert!(gather.wants(now, trip).is_empty(), "mảnh {i}");
            if !gather.take(part, now).is_empty() {
                assert!(now.duration_since(start) > Duration::from_secs(3));
                return;
            }
        }
        panic!("không ra hình");
    }

    #[test]
    fn a_picture_survives_lost_packets() {
        let now = Instant::now();
        for (n, size) in [(1, 1), (2, 1000), (3, 1201), (4, 44_000), (5, 300_001)] {
            let whole = picture(n, size, true);
            let parts = cut(n, &whole, 1200, 0.02);
            let real = size.div_ceil((1200 - HEAD) & !1);
            let spare = parts.len() - real;
            assert!(spare >= 3 && parts.iter().all(|p| p.len() <= 1200));
            let mut gather = Gather::new();
            // Rơi đúng bằng số dự phòng, và tới ngược thứ tự.
            let out: Vec<_> = parts[spare..].iter().rev().flat_map(|p| gather.take(p, now)).collect();
            assert_eq!(out, [(n, whole)], "{size}");
        }
    }

    #[test]
    fn asks_only_for_what_is_missing() {
        let now = Instant::now();
        let trip = Duration::from_millis(40);
        let mut gather = Gather::new();
        let all: Vec<_> = (0..4).map(|n| cut(n, &picture(n, 20_000, n == 0), 1200, 0.)).collect();
        let feed = |gather: &mut Gather, parts: &[Bytes]| -> Vec<u32> {
            parts.iter().flat_map(|p| gather.take(p, now)).map(|p| p.0).collect()
        };
        assert_eq!(feed(&mut gather, &all[0]), [0]);
        assert_eq!(gather.wants(now, trip), []);
        // Hình 1 thiếu ba mảnh mà chỉ có một dự phòng; hình 2 mất sạch; hình 3 đủ nhưng phải chờ.
        assert!(feed(&mut gather, &all[1][3..]).is_empty());
        assert!(feed(&mut gather, &all[3]).is_empty());
        let asked = gather.wants(now, trip);
        assert_eq!(asked, [Want::Parts(1, vec![0, 1, 2]), Want::Parts(2, vec![0])]);
        let mut recent = Recent::default();
        all.iter().enumerate().for_each(|(n, p)| recent.keep(n as u32, p.clone()));
        assert_eq!(feed(&mut gather, &recent.find(1, &[0, 1, 2])), [1]);
        assert!(feed(&mut gather, &recent.find(2, &[0])).is_empty());
        let later = now + STRAGGLER * 2;
        let Want::Parts(2, rest) = &gather.wants(later, trip)[0] else { panic!() };
        assert_eq!(feed(&mut gather, &recent.find(2, rest)), [2, 3]);
        // Vừa xin xong thì chưa xin lại.
        assert_eq!(gather.wants(later, trip), []);
    }

    #[test]
    fn gives_up_and_starts_over_from_a_whole_picture() {
        let now = Instant::now();
        let mut gather = Gather::new();
        for p in cut(0, &picture(0, 9000, true), 1200, 0.) {
            gather.take(&p, now);
        }
        gather.take(&cut(1, &picture(1, 9000, false), 1200, 0.)[0], now);
        assert!(matches!(gather.wants(now + STRAGGLER * 2, Duration::ZERO)[..], [Want::Parts(1, _)]));
        assert_eq!(gather.wants(now + HOPELESS * 2, Duration::ZERO), [Want::Whole]);
        // Hình thường tới lúc này không giải nén được, nên bỏ qua.
        let feed = |gather: &mut Gather, n: u32, whole: bool| -> Vec<u32> {
            let parts = cut(n, &picture(n, 9000, whole), 1200, 0.);
            parts.iter().flat_map(|p| gather.take(p, now)).map(|p| p.0).collect()
        };
        assert!(feed(&mut gather, 5, false).is_empty());
        assert_eq!(feed(&mut gather, 6, true), [6]);
        assert_eq!(feed(&mut gather, 7, false), [7]);
    }

    #[test]
    fn sound_fills_a_single_gap() {
        let mut ear = Ear::default();
        let packet = |n: u32| sound(n, &[n as u8], &[n as u8 - 1]);
        let some = |n: u8| Some(vec![n]);
        assert_eq!(ear.take(&packet(5)), [some(5)]);
        assert_eq!(ear.take(&packet(5)), Vec::<Option<Vec<u8>>>::new());
        assert_eq!(ear.take(&packet(7)), [some(6), some(7)]);
        assert_eq!(ear.take(&packet(10)), [None, some(9), some(10)]);
        assert!(ear.take(&packet(9)).is_empty() && ear.take(&[1, 2]).is_empty());
    }
}
