//! Kéo tab và ô đi chỗ khác, kéo vạch chia, kéo rộng hẹp hai cột bên.
//!
//! Lúc kéo thì chỉ nhớ đang nhắm vào đâu và vẽ lại; thả ra mới đổi bố cục và lưu.

use super::*;
use crate::layout::{Carried, Side, Spot};
use crate::ui::molecules::Ghost;
use x_agents_core::sessions::Session;

/// Vạch chia đang được kéo.
pub(crate) struct Divider {
    /// Nhóm có tab chứa vạch này; trống là vạch giữa các nhóm.
    pub group: Option<u64>,
    pub path: Vec<usize>,
    pub index: usize,
}

/// Mép của một cột bên đang được kéo.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Column {
    Sidebar,
    Tree,
}

/// Cần kéo ra khỏi hàng tab chừng này mới tính là muốn tách, để bấm lệch tay không thành kéo.
const PULL: f32 = 18.;

fn share(b: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    ((at.x - b.left()) / b.size.width, (at.y - b.top()) / b.size.height)
}

/// Dải ngoài của một nhóm, mỗi bên một phần năm. Trái phải thắng trên dưới ở góc.
pub(crate) fn outer_side(b: Bounds<Pixels>, at: Point<Pixels>, home: bool) -> Option<Side> {
    if home && at.y - b.top() < tokens::px(PULL) {
        return None;
    }
    let (x, y) = share(b, at);
    match () {
        _ if x < 0.2 => Some(Side::Left),
        _ if x > 0.8 => Some(Side::Right),
        _ if y < 0.2 => Some(Side::Up),
        _ if y > 0.8 => Some(Side::Down),
        _ => None,
    }
}

/// Mép gần con trỏ nhất.
pub(crate) fn nearest_side(b: Bounds<Pixels>, at: Point<Pixels>) -> Side {
    let (x, y) = share(b, at);
    let all = [(x, Side::Left), (1. - x, Side::Right), (y, Side::Up), (1. - y, Side::Down)];
    all.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Side::Right, |s| s.1)
}

/// Thả vào hàng tab thì đứng trước tab thứ mấy. `tabs` là chỗ của từng tab trên màn hình.
pub(crate) fn slot_in(tabs: impl Iterator<Item = Bounds<Pixels>>, x: Pixels) -> usize {
    tabs.filter(|b| x > b.center().x).count()
}

impl Root {
    /// Cho một dòng phiên cũ kéo được ra vùng làm việc. Menu chứa nó đóng lại để thấy chỗ thả.
    pub(crate) fn liftable(row: Stateful<Div>, session: &Session, cx: &mut Context<Self>) -> Stateful<Div> {
        let (root, session) = (cx.weak_entity(), session.clone());
        row.on_drag(Carried::New, move |_, _, _, cx| {
            let _ = root.update(cx, |this, cx| {
                (this.lifted, this.menu) = (Some(session.clone()), None);
                cx.notify();
            });
            let title = SharedString::from(session.title.clone());
            cx.new(|_| Ghost(title))
        })
    }

    /// `spot` là `None` khi con trỏ đã ra khỏi vùng này; chỉ vùng đang được nhắm mới có quyền bỏ nhắm.
    pub(crate) fn take_aim(
        &mut self,
        what: Carried,
        spot: Option<Spot>,
        mine: impl Fn(&Spot) -> bool,
        cx: &mut Context<Self>,
    ) {
        let next = match spot {
            Some(spot) => Some((what, spot)),
            None if self.aim.is_some_and(|(_, now)| mine(&now)) => None,
            None => return,
        };
        if next != self.aim {
            self.aim = next;
            cx.notify();
        }
    }

    /// Đang nhắm vào đâu, để vẽ.
    pub(crate) fn aimed(&self, cx: &App) -> Option<Spot> {
        self.aim.filter(|_| cx.has_active_drag()).map(|(_, spot)| spot)
    }

    /// Nhả chuột, ở bất cứ đâu trong cửa sổ.
    pub(crate) fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let resized = std::mem::take(&mut self.resizing);
        let (aim, held, lifted) = (self.aim.take(), self.held.take(), self.lifted.take());
        let live = cx.has_active_drag();
        let moved = match (aim.filter(|_| live), held.filter(|_| live)) {
            (Some((Carried::New, spot)), _) => {
                if let Some(session) = lifted {
                    self.open_session(Slot::At(spot), &session, window, cx);
                }
                false
            }
            (Some((what, spot)), _) => self.layout.drop_at(what, spot),
            (None, Some(what)) if what != Carried::New => {
                self.drop_outside(what, window, cx);
                false
            }
            _ => false,
        };
        if resized || moved {
            self.changed(window, cx);
        }
    }

    pub(crate) fn give_up_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.aim, self.held) = (None, None);
        if cx.stop_active_drag(window) {
            cx.stop_propagation();
        }
        self.let_go(window, cx);
    }

    pub(crate) fn drag_line(&mut self, line: &Divider, at: f32, cx: &mut Context<Self>) {
        self.resizing = true;
        self.layout.drag_divider(line.group, &line.path, line.index, at);
        cx.notify();
    }

    pub(crate) fn drag_column(&mut self, column: Column, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        self.resizing = true;
        let zoom = tokens::zoom();
        match column {
            Column::Sidebar => self.layout.set_side_width(f32::from(x) / zoom),
            Column::Tree => {
                self.layout.set_tree_width(f32::from(window.viewport_size().width - x) / zoom);
            }
        }
        cx.notify();
    }

    /// Đưa tab đang mở sang trái hoặc phải một chỗ trong hàng của nó.
    pub(crate) fn shift_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.layout.current() else { return };
        let (group, at) = (place.focus(), place.group().active);
        let Some(term) = place.tab().map(|t| t.focus) else { return };
        // Vị trí đích tính theo "đứng trước tab thứ mấy", nên sang phải phải nhảy qua cả chính nó.
        let Some(at) = at.checked_add_signed(if by < 0 { -1 } else { 2 }) else { return };
        if at <= place.group().tabs.len()
            && self.layout.drop_at(Carried::Tab(term), Spot::Strip { group, at })
        {
            self.changed(window, cx);
        }
    }

    /// Đưa tab ra một khung mới sát bên.
    pub(crate) fn tab_to_side(
        &mut self,
        term: TermId,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((group, _)) = self.layout.current().and_then(|p| p.find(term)) else { return };
        if self.layout.drop_at(Carried::Tab(term), Spot::Edge { group, side }) {
            self.changed(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{nearest_side, outer_side, slot_in};
    use crate::layout::Side;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn sides_follow_the_pointer() {
        let b = Bounds::new(point(px(100.), px(50.)), size(px(1000.), px(500.)));
        let at = |x: f32, y: f32| point(px(100. + x), px(50. + y));
        assert_eq!(outer_side(b, at(50., 250.), false), Some(Side::Left));
        assert_eq!(outer_side(b, at(950., 5.), false), Some(Side::Right));
        assert_eq!(outer_side(b, at(500., 60.), false), Some(Side::Up));
        assert_eq!(outer_side(b, at(500., 250.), false), None);
        // Vừa rời hàng tab của chính nó một chút thì chưa tính.
        assert_eq!(outer_side(b, at(50., 10.), true), None);
        assert_eq!(nearest_side(b, at(500., 400.)), Side::Down);
        assert_eq!(nearest_side(b, at(120., 250.)), Side::Left);
        let tabs = [0., 100., 200.].map(|x| Bounds::new(point(px(x), px(0.)), size(px(100.), px(30.))));
        assert_eq!([10., 60., 140., 260., 900.].map(|x| slot_in(tabs.into_iter(), px(x))), [0, 1, 1, 3, 3]);
    }
}
