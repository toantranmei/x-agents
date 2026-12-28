//! Thứ tự gửi cho một app. Terminal đang đổ chữ ào ạt có làn riêng, nên chữ dội lại của phím vừa gõ ở terminal khác
//! không phải đứng sau nó.
//!
//! Trong cùng một terminal thì thứ tự luôn giữ nguyên, kể cả các tin về nó như đổi cỡ hay vẽ lại từ đầu.

use crate::proto::{Frame, TermId};
use std::collections::{HashMap, VecDeque};

/// Chờ quá mức này thì terminal đó sang làn riêng.
const HEAVY: usize = 8 * 1024;

#[derive(Default)]
struct Lane {
    frames: VecDeque<Frame>,
    bytes: usize,
}

#[derive(Default)]
pub struct Lanes {
    /// Làn chung, kèm terminal mà khung nói tới.
    light: VecDeque<(Option<TermId>, Frame)>,
    /// Mỗi terminal còn bao nhiêu khung và byte ở làn chung.
    inside: HashMap<TermId, (usize, usize)>,
    heavy: HashMap<TermId, Lane>,
    /// Các làn riêng thay phiên nhau.
    turns: VecDeque<TermId>,
    /// Lượt kế tiếp dành cho làn riêng.
    heavy_next: bool,
    bytes: usize,
}

fn weight(frame: &Frame) -> usize {
    if let Frame::Data(_, body) = frame { body.len() } else { 0 }
}

impl Lanes {
    pub fn is_empty(&self) -> bool {
        self.light.is_empty() && self.turns.is_empty()
    }

    /// Byte chữ còn chờ.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn push(&mut self, term: Option<TermId>, frame: Frame) {
        let size = weight(&frame);
        self.bytes += size;
        let Some(id) = term else { return self.light.push_back((None, frame)) };
        if let Some(lane) = self.heavy.get_mut(&id) {
            lane.bytes += size;
            return lane.frames.push_back(frame);
        }
        if self.inside.get(&id).map_or(0, |(_, bytes)| *bytes) + size > HEAVY {
            self.heavy.insert(id, Lane { frames: [frame].into(), bytes: size });
            return self.turns.push_back(id);
        }
        let (count, bytes) = self.inside.entry(id).or_default();
        (*count, *bytes) = (*count + 1, *bytes + size);
        self.light.push_back((term, frame));
    }

    pub fn pop(&mut self) -> Option<Frame> {
        // Một khung nhẹ, một khung nặng: không bên nào bỏ đói bên nào.
        let heavy = self.heavy_next;
        self.heavy_next = !heavy;
        let frame = if heavy || self.light.is_empty() {
            self.pop_heavy().or_else(|| self.pop_light())
        } else {
            self.pop_light()
        }?;
        self.bytes -= weight(&frame);
        Some(frame)
    }

    fn pop_light(&mut self) -> Option<Frame> {
        let (term, frame) = self.light.pop_front()?;
        if let Some(id) = term
            && let Some((count, bytes)) = self.inside.get_mut(&id)
        {
            (*count, *bytes) = (*count - 1, *bytes - weight(&frame));
            if *count == 0 {
                self.inside.remove(&id);
            }
        }
        Some(frame)
    }

    fn pop_heavy(&mut self) -> Option<Frame> {
        // Terminal còn khung ở làn chung thì những khung đó có trước.
        let at = self.turns.iter().position(|id| !self.inside.contains_key(id))?;
        let id = self.turns.remove(at)?;
        let lane = self.heavy.get_mut(&id)?;
        let frame = lane.frames.pop_front();
        lane.bytes -= frame.as_ref().map_or(0, weight);
        if lane.frames.is_empty() {
            self.heavy.remove(&id);
        } else {
            self.turns.push_back(id);
        }
        frame
    }

    /// Bỏ hết chữ của terminal đang chờ nhiều nhất, giữ lại các tin về nó. Màn hình của nó sẽ được gửi lại sau.
    pub fn drop_heaviest(&mut self) -> Option<TermId> {
        let id = *self.heavy.iter().max_by_key(|(_, lane)| lane.bytes)?.0;
        let lane = self.heavy.get_mut(&id)?;
        self.bytes -= lane.bytes;
        lane.bytes = 0;
        lane.frames.retain(|f| !matches!(f, Frame::Data(..)));
        if lane.frames.is_empty() {
            self.heavy.remove(&id);
            self.turns.retain(|t| *t != id);
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(id: TermId, n: usize) -> Frame {
        Frame::Data(id, vec![n as u8; 3000])
    }

    #[test]
    fn a_flood_does_not_hold_back_the_others() {
        let mut lanes = Lanes::default();
        for n in 0..100 {
            lanes.push(Some(1), data(1, n));
        }
        lanes.push(Some(1), Frame::Json(vec![9]));
        lanes.push(Some(2), Frame::Data(2, vec![7]));
        assert_eq!(lanes.bytes(), 300_001);
        let order: Vec<Frame> = std::iter::from_fn(|| lanes.pop()).collect();
        assert_eq!(order.len(), 102);
        let at = order.iter().position(|f| matches!(f, Frame::Data(2, _))).unwrap();
        assert!(at < 6, "{at}");
        // Chữ của terminal đổ ào ạt vẫn đúng thứ tự, và tin về nó đứng cuối như lúc gửi.
        let own: Vec<u8> =
            order.iter().filter_map(|f| if let Frame::Data(1, b) = f { Some(b[0]) } else { None }).collect();
        assert_eq!(own, (0..100).collect::<Vec<u8>>());
        assert!(matches!(order.last(), Some(Frame::Json(_))));
        assert!(lanes.is_empty() && lanes.bytes() == 0 && lanes.inside.is_empty());
    }

    #[test]
    fn one_big_frame_goes_out_too() {
        let mut lanes = Lanes::default();
        lanes.push(Some(1), Frame::Data(1, vec![0; HEAVY * 2]));
        assert!(lanes.pop().is_some() && lanes.is_empty());
    }

    #[test]
    fn drops_only_what_the_loudest_one_said() {
        let mut lanes = Lanes::default();
        for n in 0..20 {
            lanes.push(Some(1), data(1, n));
        }
        for n in 0..5 {
            lanes.push(Some(2), data(2, n));
        }
        lanes.push(Some(1), Frame::Json(vec![9]));
        assert_eq!(lanes.drop_heaviest(), Some(1));
        let left: Vec<Frame> = std::iter::from_fn(|| lanes.pop()).collect();
        assert_eq!(left.iter().filter(|f| matches!(f, Frame::Data(2, _))).count(), 5);
        assert_eq!(left.iter().filter(|f| matches!(f, Frame::Data(1, _))).count(), 2);
        assert!(left.iter().any(|f| matches!(f, Frame::Json(_))));
        assert_eq!(lanes.bytes(), 0);
    }
}
