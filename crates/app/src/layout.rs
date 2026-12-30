//! Tab và ô chia của từng chỗ làm việc, nhớ lại giữa các lần mở app.

use crate::links::Click;
use gpui::{Bounds, Pixels, point, px, size};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use x_agents_core::agents::Kind;
use x_agents_core::proto::TermId;
use x_agents_core::scope::machine_of_path;

/// Ô không phải terminal (xem file, thay đổi, trình duyệt) dùng số có bit này, nên chung một cây với terminal.
pub const LOCAL: TermId = 1 << 63;

/// Nội dung của ô không phải terminal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extra {
    File {
        path: PathBuf,
    },
    Changes,
    /// Xem Chrome mà agent đang lái, khi chưa có plugin Trình duyệt.
    Web,
    /// Một trang của plugin Trình duyệt.
    Page {
        id: String,
        /// Chỗ làm việc ở máy khác, nhưng trang chạy trên máy này; cổng của máy kia được đưa về đây.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        here: bool,
    },
    /// Tìm chữ trong cả chỗ làm việc.
    Search,
    /// Lịch sử commit, của một file nếu có `file`.
    History {
        file: Option<String>,
    },
    /// Mọi bot của một máy.
    Bots,
    Bot {
        bot: u32,
    },
    /// Nhóm bot.
    Room {
        room: u32,
    },
}

/// Trang chạy trên máy này mà máy này chưa có plugin: xem Chrome ở đây.
pub const CHROME: &str = "chrome";

impl Extra {
    /// Trình duyệt của máy nào vẽ ô này.
    pub fn web_machine(&self, place: &Path) -> u16 {
        if matches!(self, Extra::Page { here: true, .. }) { 0 } else { machine_of_path(place) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Các ô nằm cạnh nhau.
    Row,
    /// Các ô chồng lên nhau.
    Column,
}

/// Mép nào của một ô.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

impl Side {
    pub fn axis(self) -> Axis {
        if matches!(self, Side::Left | Side::Right) { Axis::Row } else { Axis::Column }
    }

    fn is_before(self) -> bool {
        matches!(self, Side::Left | Side::Up)
    }
}

/// Tốc độ cuộn terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl Pace {
    pub fn times(self) -> f32 {
        match self {
            Pace::Slow => 0.5,
            Pace::Normal => 1.,
            Pace::Fast => 2.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edges {
    pub top: bool,
    pub left: bool,
    pub right: bool,
}

/// Cây chia ô. Lá là một terminal trong tab, hoặc một nhóm tab trong chỗ làm việc.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tree {
    #[serde(rename = "term")]
    Leaf(u64),
    Split {
        axis: Axis,
        items: Vec<Tree>,
        /// Phần chia của từng ô; thiếu hoặc lệch số lượng thì coi như đều nhau.
        #[serde(default)]
        weights: Vec<f32>,
    },
}

impl Tree {
    pub fn terms(&self) -> Vec<TermId> {
        match self {
            Tree::Leaf(id) => vec![*id],
            Tree::Split { items, .. } => items.iter().flat_map(Tree::terms).collect(),
        }
    }

    /// Đặt `new` sát mép `side` của `at`. Chia tiếp cùng chiều thì các ô vẫn đều nhau.
    fn insert(&mut self, at: u64, side: Side, new: u64) -> bool {
        match self {
            Tree::Leaf(id) if *id == at => {
                let mut items = vec![Tree::Leaf(at), Tree::Leaf(new)];
                if side.is_before() {
                    items.reverse();
                }
                *self = Tree::Split { axis: side.axis(), items, weights: vec![] };
                true
            }
            Tree::Leaf(_) => false,
            Tree::Split { axis: own, items, weights } => {
                if *own == side.axis()
                    && let Some(i) = items.iter().position(|p| *p == Tree::Leaf(at))
                {
                    items.insert(if side.is_before() { i } else { i + 1 }, Tree::Leaf(new));
                    // Đã kéo tay thì ô mới lấy nửa chỗ của ô cũ, các ô khác giữ nguyên.
                    if let Some(w) = weights.get_mut(i) {
                        *w /= 2.;
                        let half = *w;
                        weights.insert(i + 1, half);
                    }
                    return true;
                }
                items.iter_mut().any(|p| p.insert(at, side, new))
            }
        }
    }

    /// Lá nằm ngay bên phải lá này; bên đó còn chia trên dưới thì lấy cái trên cùng.
    fn right_of(&self, leaf: u64) -> Option<u64> {
        let Tree::Split { axis, items, .. } = self else { return None };
        let at = items.iter().position(|i| i.terms().contains(&leaf))?;
        let next = items.get(at + 1).filter(|_| *axis == Axis::Row);
        items[at].right_of(leaf).or_else(|| next?.terms().first().copied())
    }

    /// Lá này chạm những mép nào của cả cây: trên, trái, phải.
    pub fn edges(&self, leaf: u64) -> Option<Edges> {
        match self {
            Tree::Leaf(id) => (*id == leaf).then_some(Edges { top: true, left: true, right: true }),
            Tree::Split { axis, items, .. } => items.iter().enumerate().find_map(|(i, item)| {
                let mut own = item.edges(leaf)?;
                match axis {
                    Axis::Row => {
                        own.left &= i == 0;
                        own.right &= i + 1 == items.len();
                    }
                    Axis::Column => own.top &= i == 0,
                }
                Some(own)
            }),
        }
    }

    /// Mọi ô trong từng khung chia lại rộng như nhau.
    fn even(&mut self) {
        if let Tree::Split { items, weights, .. } = self {
            weights.clear();
            items.iter_mut().for_each(Tree::even);
        }
    }

    fn keep(self, wanted: &dyn Fn(TermId) -> bool) -> Option<Tree> {
        match self {
            Tree::Leaf(id) => wanted(id).then_some(self),
            Tree::Split { axis, items, weights } => {
                let even = weights.len() != items.len();
                let (mut kept, mut left) = (Vec::new(), Vec::new());
                for (i, pane) in items.into_iter().enumerate() {
                    if let Some(pane) = pane.keep(wanted) {
                        kept.push(pane);
                        if !even {
                            left.push(weights[i]);
                        }
                    }
                }
                match kept.len() {
                    0 => None,
                    1 => kept.pop(),
                    _ => Some(Tree::Split { axis, items: kept, weights: left }),
                }
            }
        }
    }

    /// Dời vạch chia sau ô `index` của khung chia ở `path`, tới tỉ lệ `at` (0..1) của khung đó.
    fn drag_divider(&mut self, path: &[usize], index: usize, at: f32) {
        let Tree::Split { items, weights, .. } = self else { return };
        if let Some((&first, rest)) = path.split_first() {
            if let Some(pane) = items.get_mut(first) {
                pane.drag_divider(rest, index, at);
            }
            return;
        }
        if index + 1 >= items.len() || !at.is_finite() {
            return;
        }
        if weights.len() != items.len() {
            *weights = vec![1. / items.len() as f32; items.len()];
        }
        let total: f32 = weights.iter().sum();
        let before: f32 = weights[..index].iter().sum();
        let pair = weights[index] + weights[index + 1];
        // Không ô nào nhỏ quá mức còn đọc được.
        let least = (0.08 * total).min(pair / 2.);
        let first = (at * total - before).clamp(least, pair - least);
        weights[index] = first;
        weights[index + 1] = pair - first;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub pane: Tree,
    pub focus: TermId,
    /// Tên người dùng tự đặt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Đang phóng to ô được chọn, giấu các ô khác.
    #[serde(default)]
    pub zoomed: bool,
    /// Đứng đầu hàng, và không đóng nhầm được.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Tint>,
}

/// Màu người dùng gắn cho tab để dễ nhận.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Gray,
}

impl Tint {
    pub const ALL: [Self; 9] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Gray,
    ];
}

impl Tab {
    pub fn of(id: TermId) -> Self {
        Self { pane: Tree::Leaf(id), focus: id, name: None, zoomed: false, pinned: false, tint: None }
    }
}

/// Một hàng tab và phần nội dung bên dưới nó.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

/// Chỗ làm việc: một hoặc nhiều nhóm tab đặt cạnh nhau.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedPlace")]
pub struct Place {
    area: Tree,
    groups: BTreeMap<u64, Group>,
    /// Nhóm đang nhận phím.
    focus: u64,
}

impl Default for Place {
    fn default() -> Self {
        Self { area: Tree::Leaf(0), groups: [(0, Group::default())].into(), focus: 0 }
    }
}

/// Bản cũ chỉ có một hàng tab, ghi thẳng `tabs` và `active`.
#[derive(Deserialize)]
struct SavedPlace {
    area: Option<Tree>,
    #[serde(default)]
    groups: BTreeMap<u64, Group>,
    #[serde(default)]
    focus: u64,
    #[serde(default)]
    tabs: Vec<Tab>,
    #[serde(default)]
    active: usize,
}

impl From<SavedPlace> for Place {
    fn from(old: SavedPlace) -> Self {
        let whole = |area: &Tree| {
            let mut leaves = area.terms();
            leaves.sort_unstable();
            leaves.iter().eq(old.groups.keys())
        };
        match old.area {
            Some(area) if whole(&area) => {
                let mut place = Self { area, groups: old.groups, focus: old.focus };
                place.tidy();
                place
            }
            // File sửa tay sai: gom hết tab về một nhóm, không mất tab nào.
            _ => {
                let tabs: Vec<Tab> =
                    old.tabs.into_iter().chain(old.groups.into_values().flat_map(|g| g.tabs)).collect();
                let active = old.active.min(tabs.len().saturating_sub(1));
                Self { groups: [(0, Group { tabs, active })].into(), ..Self::default() }
            }
        }
    }
}

/// Thứ đang được kéo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carried {
    /// Cả tab chứa ô này.
    Tab(TermId),
    /// Chỉ riêng ô này.
    Pane(TermId),
    /// Thứ chưa mở: một phiên cũ kéo từ danh sách ra.
    New,
}

impl Carried {
    pub fn term(self) -> Option<TermId> {
        match self {
            Carried::Tab(term) | Carried::Pane(term) => Some(term),
            Carried::New => None,
        }
    }
}

/// Nơi thả nó xuống.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Hàng tab của nhóm, trước tab thứ `at`.
    Strip { group: u64, at: usize },
    /// Tách thành nhóm mới sát mép nhóm này.
    Edge { group: u64, side: Side },
    /// Giữa nội dung của nhóm: vào cuối hàng tab.
    Body { group: u64 },
    /// Sát một ô khác, trong cùng tab với ô đó.
    Beside { term: TermId, side: Side },
}

impl Place {
    pub fn area(&self) -> &Tree {
        &self.area
    }

    pub fn group(&self) -> &Group {
        &self.groups[&self.focus]
    }

    pub fn group_mut(&mut self) -> &mut Group {
        self.groups.get_mut(&self.focus).expect("there is always a selected group")
    }

    pub fn group_at(&self, id: u64) -> Option<&Group> {
        self.groups.get(&id)
    }

    pub fn focus(&self) -> u64 {
        self.focus
    }

    pub fn set_focus(&mut self, group: u64) {
        if self.groups.contains_key(&group) {
            self.focus = group;
        }
    }

    pub fn is_split(&self) -> bool {
        self.groups.len() > 1
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.group().tab()
    }

    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.area.terms().into_iter().filter_map(|id| self.groups.get(&id)).flat_map(|g| &g.tabs)
    }

    pub fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.groups.values_mut().flat_map(|g| &mut g.tabs)
    }

    pub fn terms(&self) -> impl Iterator<Item = TermId> + '_ {
        self.tabs().flat_map(|t| t.pane.terms())
    }

    /// Mọi ô đang nhìn thấy, trái sang phải, trên xuống dưới.
    pub fn shown(&self) -> Vec<TermId> {
        let open = self.area.terms().into_iter().filter_map(|id| self.groups.get(&id)?.tab());
        open.flat_map(|t| if t.zoomed { vec![t.focus] } else { t.pane.terms() }).collect()
    }

    /// Thêm một tab vào cuối nhóm đang chọn và mở nó. Tab ghim thì đứng cùng các tab ghim.
    fn take_in(&mut self, tab: Tab) -> &mut Tab {
        let group = self.group_mut();
        let first = group.tabs.iter().filter(|t| t.pinned).count();
        group.active = if tab.pinned { first } else { group.tabs.len() };
        group.tabs.insert(group.active, tab);
        &mut group.tabs[group.active]
    }

    /// Đưa ô này ra trước mắt, nếu nó ở đây.
    fn reveal(&mut self, term: TermId) -> bool {
        let Some((id, index)) = self.find(term) else { return false };
        self.focus = id;
        let group = self.group_mut();
        group.active = index;
        let tab = &mut group.tabs[index];
        // Đang phóng to một ô khác thì ô cần xem đang khuất.
        tab.zoomed &= tab.focus == term;
        tab.focus = term;
        true
    }

    fn is_empty(&self) -> bool {
        self.groups.values().all(|g| g.tabs.is_empty())
    }

    /// Nhóm và số thứ tự của tab chứa ô này.
    pub fn find(&self, term: TermId) -> Option<(u64, usize)> {
        self.groups
            .iter()
            .find_map(|(&id, g)| Some((id, g.tabs.iter().position(|t| t.pane.terms().contains(&term))?)))
    }

    fn keep(&mut self, wanted: &dyn Fn(TermId) -> bool) {
        self.groups.values_mut().for_each(|g| g.keep(wanted));
        self.tidy();
    }

    /// Nhóm hết tab thì biến mất, nhóm bên cạnh lấy chỗ của nó.
    fn tidy(&mut self) {
        let before = self.area.terms();
        self.groups.retain(|_, g| !g.tabs.is_empty());
        let Some(area) = self.area.clone().keep(&|id| self.groups.contains_key(&id)) else {
            *self = Self::default();
            return;
        };
        self.area = area;
        if !self.groups.contains_key(&self.focus) {
            let at = before.iter().position(|id| *id == self.focus).unwrap_or(0);
            let near = before[..at].iter().rev().chain(&before[at..]);
            self.focus =
                near.copied().find(|id| self.groups.contains_key(id)).expect("at least one group is left");
        }
        for group in self.groups.values_mut() {
            group.active = group.active.min(group.tabs.len() - 1);
        }
    }

    /// Nhấc tab hoặc ô ra khỏi chỗ cũ. Chỗ trống dọn sau, khi đã đặt xong.
    fn lift(&mut self, what: Carried) -> Option<Tab> {
        let term = what.term()?;
        let (group, index) = self.find(term)?;
        let group = self.groups.get_mut(&group)?;
        let tab = group.tabs.get_mut(index)?;
        if matches!(what, Carried::Pane(_)) && matches!(tab.pane, Tree::Split { .. }) {
            tab.pane = tab.pane.clone().keep(&|id| id != term)?;
            tab.zoomed = false;
            if tab.focus == term {
                tab.focus = tab.pane.terms()[0];
            }
            return Some(Tab::of(term));
        }
        let tab = group.tabs.remove(index);
        if index < group.active || group.active == group.tabs.len() {
            group.active = group.active.saturating_sub(1);
        }
        Some(tab)
    }

    /// `new` vừa mở lên từ tab `from`: đưa nó sang bên phải, còn bên này vẫn là tab đang xem lúc nãy.
    fn put_beside(&mut self, new: TermId, from: TermId) -> bool {
        let (Some((home, _)), Some((now, _))) = (self.find(from), self.find(new)) else { return false };
        // Đã mở sẵn ở nhóm khác từ trước thì để yên đó.
        if now != home {
            return false;
        }
        let spot = match self.area.right_of(home) {
            Some(group) => Spot::Body { group },
            None => Spot::Edge { group: home, side: Side::Right },
        };
        if !self.drop_at(Carried::Tab(new), spot) {
            return false;
        }
        if let Some((group, index)) = self.find(from) {
            self.groups.get_mut(&group).expect("just seen").active = index;
        }
        true
    }

    fn drop_at(&mut self, what: Carried, spot: Spot) -> bool {
        let Some(term) = what.term() else { return false };
        let Some((home, index)) = self.find(term) else { return false };
        let whole =
            matches!(what, Carried::Tab(_)) || self.groups[&home].tabs[index].pane == Tree::Leaf(term);
        let alone = whole && self.groups[&home].tabs.len() == 1;
        match spot {
            Spot::Beside { term: near, side } => {
                if near == term || matches!(what, Carried::Tab(_)) || self.find(near).is_none() {
                    return false;
                }
                if self.lift(what).is_none() {
                    return false;
                }
                let (group, index) = self.find(near).expect("just seen");
                let group_of = self.groups.get_mut(&group).expect("just seen");
                let tab = &mut group_of.tabs[index];
                tab.pane.insert(near, side, term);
                (tab.focus, tab.zoomed) = (term, false);
                group_of.active = index;
                self.focus = group;
            }
            // Tách tab duy nhất ra khỏi chính nhóm của nó thì vẫn y như cũ.
            Spot::Edge { group, .. } if alone && group == home => return false,
            Spot::Edge { group, side } => {
                if !self.groups.contains_key(&group) {
                    return false;
                }
                let Some(tab) = self.lift(what) else { return false };
                let new = self.groups.keys().next_back().map_or(0, |last| last + 1);
                self.area.insert(group, side, new);
                self.groups.insert(new, Group { tabs: vec![tab], active: 0 });
                self.focus = new;
            }
            Spot::Body { group } if whole && group == home => return false,
            Spot::Body { group } => {
                let Some(at) = self.groups.get(&group).map(|g| g.tabs.len()) else { return false };
                return self.drop_at(what, Spot::Strip { group, at });
            }
            Spot::Strip { group, at } => {
                if !self.groups.contains_key(&group) {
                    return false;
                }
                // Rút tab ra khỏi chính hàng này thì mọi tab sau nó lùi một chỗ.
                let at = if whole && group == home && index < at { at - 1 } else { at };
                if whole && group == home && index == at {
                    return false;
                }
                let Some(tab) = self.lift(what) else { return false };
                let to = self.groups.get_mut(&group).expect("just seen");
                // Tab ghim và tab thường không lẫn vào nhau.
                let first = to.tabs.iter().filter(|t| t.pinned).count();
                let at = if tab.pinned { at.min(first) } else { at.clamp(first, to.tabs.len()) };
                to.tabs.insert(at, tab);
                to.active = at;
                self.focus = group;
            }
        }
        self.tidy();
        true
    }
}

impl Group {
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn keep(&mut self, wanted: &dyn Fn(TermId) -> bool) {
        let mut active = self.active;
        let mut tabs = Vec::new();
        for (i, tab) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let before = tab.pane.terms();
            match tab.pane.keep(wanted) {
                Some(pane) => {
                    let left = pane.terms();
                    // Ô đang chọn vừa đóng: chuyển sang ô đứng ngay trước nó.
                    let focus = if left.contains(&tab.focus) {
                        tab.focus
                    } else {
                        before
                            .iter()
                            .take_while(|&&id| id != tab.focus)
                            .filter(|id| left.contains(id))
                            .last()
                            .copied()
                            .unwrap_or(left[0])
                    };
                    let zoomed = tab.zoomed && matches!(pane, Tree::Split { .. }) && focus == tab.focus;
                    tabs.push(Tab { pane, focus, zoomed, ..tab });
                }
                None if i < self.active => active -= 1,
                None => {}
            }
        }
        self.active = active.min(tabs.len().saturating_sub(1));
        self.tabs = tabs;
    }
}

/// Các tab đã tách khỏi chỗ làm việc của chúng để hiện ở một cửa sổ riêng.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Apart {
    pub path: PathBuf,
    pub place: Place,
}

/// Chỗ đứng của cửa sổ và màn hình chứa nó.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub screen: Option<String>,
}

impl Frame {
    pub fn new(b: Bounds<Pixels>, screen: Option<String>) -> Self {
        let [x, y, w, h] = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
        Self { x, y, w, h, screen }
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        // File bố cục sửa tay sai cũng không được mở ra cửa sổ tí xíu.
        Bounds::new(point(px(self.x), px(self.y)), size(px(self.w.max(420.)), px(self.h.max(300.))))
    }
}

/// Cỡ chữ mặc định của terminal. Mọi cỡ chữ khác của nội dung tính theo nó.
pub const FONT: f32 = 14.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub places: BTreeMap<PathBuf, Place>,
    pub selected: Option<PathBuf>,
    /// Tab tách ra cửa sổ riêng. Mở lại app thì chúng về chỗ cũ.
    pub apart: BTreeMap<u64, Apart>,
    /// Cửa sổ này đang xem phần tách nào; trống là xem cả chỗ làm việc.
    #[serde(skip)]
    pub own: Option<u64>,
    /// Cỡ chữ của terminal, không đi theo mức phóng của app.
    pub font_size: f32,
    /// Mức phóng của phần để đọc: file, chat, thay đổi. Bản cũ chưa có, đọc lên là 0.
    #[serde(default)]
    pub reading: f32,
    /// Phông chữ của terminal và mã; trống là phông của máy.
    #[serde(default)]
    pub font: String,
    /// Bản cũ có cỡ mặc định 13. Chưa có dấu này mà đang 13 thì là chưa từng chỉnh.
    #[serde(default)]
    pub sized: bool,
    pub sidebar: bool,
    /// Mở agent bằng chat thay vì terminal.
    pub chat: bool,
    /// Bấm vào liên kết trong terminal thì làm gì.
    #[serde(default)]
    pub link_click: Click,
    /// Mở trang web trong trình duyệt của x-agents trước, thay vì trình duyệt của máy.
    #[serde(default)]
    pub links_inside: bool,
    /// Đã tắt lời mời cài trình duyệt của x-agents.
    #[serde(default)]
    pub chrome_known: bool,
    /// Lăn chuột một nấc thì đi nhiều hay ít.
    #[serde(default)]
    pub scroll: Pace,
    /// Báo qua hệ điều hành khi agent xong hoặc cần bạn.
    pub notify: bool,
    /// Ô không phải terminal và chỗ làm việc của nó.
    pub extras: BTreeMap<TermId, (PathBuf, Extra)>,
    /// Trang đang xem trong khung Chrome, để mở lại app thì về đúng chỗ.
    #[serde(default)]
    pub seen: BTreeMap<TermId, String>,
    /// Cổng ở đây ứng với cổng nào của máy kia, khi hai số khác nhau. Để mở lại đúng trang cũ.
    pub brought: BTreeMap<u16, u16>,
    /// Thứ tự dự án do người dùng kéo; dự án không có ở đây thì đứng sau.
    pub order: Vec<String>,
    pub pinned: BTreeSet<String>,
    pub collapsed: BTreeSet<String>,
    /// Bộ màu, xem `theme`.
    pub theme: String,
    /// Mức phóng của cả giao diện.
    pub scale: f32,
    pub window: Option<Frame>,
    /// Đang hiện cây thư mục.
    pub tree: bool,
    /// Cột bên phải đang hiện các phiên cũ thay vì cây thư mục.
    pub past: bool,
    /// Đã qua màn chào lần đầu.
    pub welcomed: bool,
    /// Agent mở bằng phím tắt, và đứng đầu mọi danh sách.
    pub agent: Option<Kind>,
    /// Nơi đặt dự án mới ở lần gần nhất.
    pub into: Option<String>,
    /// Bề rộng người dùng kéo cho cột dự án và cây thư mục.
    pub side_width: f32,
    pub tree_width: f32,
    /// Thư mục đang mở trong cây của từng chỗ làm việc.
    pub opened: BTreeMap<PathBuf, BTreeSet<String>>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            places: BTreeMap::new(),
            selected: None,
            apart: BTreeMap::new(),
            own: None,
            font_size: FONT,
            reading: 1.,
            font: String::new(),
            sized: true,
            sidebar: true,
            chat: false,
            link_click: Click::Ask,
            links_inside: false,
            chrome_known: false,
            scroll: Pace::Normal,
            notify: true,
            extras: BTreeMap::new(),
            seen: BTreeMap::new(),
            brought: BTreeMap::new(),
            order: Vec::new(),
            pinned: BTreeSet::new(),
            collapsed: BTreeSet::new(),
            theme: crate::theme::OWN.id.into(),
            scale: 1.,
            window: None,
            tree: false,
            past: false,
            welcomed: false,
            agent: None,
            into: None,
            side_width: 280.,
            tree_width: 250.,
            opened: BTreeMap::new(),
        }
    }
}

impl Layout {
    pub fn load(path: &Path) -> Self {
        let mut layout: Self =
            std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !layout.sized && layout.font_size == 13. {
            layout.font_size = FONT;
        }
        layout.sized = true;
        if layout.reading <= 0. {
            // Trước đây một con số lo cả ba chỗ: tách ra mà nhìn vẫn như cũ.
            layout.reading = layout.font_size / FONT;
            layout.font_size *= layout.scale;
        }
        layout.set_reading(layout.reading);
        layout.set_font_size(layout.font_size);
        layout.set_scale(layout.scale);
        layout.set_side_width(layout.side_width);
        layout.set_tree_width(layout.tree_width);
        for id in layout.apart.keys().copied().collect::<Vec<_>>() {
            layout.bring_back(id);
        }
        layout
    }

    pub fn set_side_width(&mut self, width: f32) {
        self.side_width = if width.is_finite() { width.clamp(220., 500.) } else { 280. };
    }

    pub fn set_tree_width(&mut self, width: f32) {
        self.tree_width = if width.is_finite() { width.clamp(200., 700.) } else { 250. };
    }

    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = if size.is_finite() { size.clamp(8., 32.) } else { FONT };
    }

    pub fn set_reading(&mut self, reading: f32) {
        self.reading = if reading.is_finite() { (reading.clamp(0.6, 2.5) * 10.).round() / 10. } else { 1. };
    }

    /// Làm tròn tới 10% để bấm lên rồi bấm xuống về đúng cỡ cũ.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = if scale.is_finite() { (scale.clamp(0.7, 2.) * 10.).round() / 10. } else { 1. };
    }

    /// Phần mọi cửa sổ dùng chung, bỏ những gì là của riêng một cửa sổ.
    pub fn common(&self) -> Self {
        Self::default().own_of(self.clone())
    }

    /// Phần chung này ghép với phần riêng của `own`.
    pub fn beside(self, own: &Self) -> Self {
        own.own_of(self)
    }

    fn own_of(&self, common: Self) -> Self {
        Self {
            selected: self.selected.clone(),
            sidebar: self.sidebar,
            own: self.own,
            tree: self.tree,
            past: self.past,
            window: self.window.clone(),
            ..common
        }
    }

    pub fn current(&self) -> Option<&Place> {
        match self.own {
            Some(id) => self.apart.get(&id).map(|a| &a.place),
            None => self.places.get(self.selected.as_ref()?),
        }
    }

    pub fn current_mut(&mut self) -> Option<&mut Place> {
        match self.own {
            Some(id) => self.apart.get_mut(&id).map(|a| &mut a.place),
            None => self.places.get_mut(self.selected.as_ref()?),
        }
    }

    /// Xem cả một chỗ làm việc.
    pub fn select(&mut self, place: Option<PathBuf>) {
        (self.selected, self.own) = (place, None);
    }

    /// Mọi nơi có tab, kể cả phần đã tách ra cửa sổ riêng.
    pub fn everywhere(&self) -> impl Iterator<Item = (&PathBuf, &Place)> {
        self.places.iter().chain(self.apart.values().map(|a| (&a.path, &a.place)))
    }

    pub fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.everywhere().flat_map(|(_, p)| p.tabs())
    }

    fn all_places_mut(&mut self) -> impl Iterator<Item = (&PathBuf, &mut Place)> {
        self.places.iter_mut().chain(self.apart.values_mut().map(|a| (&a.path, &mut a.place)))
    }

    pub fn all_tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.all_places_mut().flat_map(|(_, p)| p.tabs_mut())
    }

    /// Mọi ô của một chỗ làm việc, ở bất cứ cửa sổ nào.
    pub fn terms_at<'a>(&'a self, place: &'a Path) -> impl Iterator<Item = TermId> + 'a {
        self.everywhere().filter(move |(path, _)| *path == place).flat_map(|(_, p)| p.terms())
    }

    /// Các cửa sổ riêng đang giữ tab của chỗ này, và số tab trong mỗi cái.
    pub fn apart_of<'a>(&'a self, place: &'a Path) -> impl Iterator<Item = (u64, usize)> + 'a {
        let here = self.apart.iter().filter(move |(_, a)| a.path == place);
        here.map(|(&id, a)| (id, a.place.tabs().count()))
    }

    /// Tách tab hoặc ô này khỏi nơi đang xem, để hiện ở cửa sổ riêng. Còn mỗi nó thì tách ra cũng vậy.
    pub fn pull_out(&mut self, what: Carried) -> Option<u64> {
        let path = self.selected.clone()?;
        let place = self.current_mut()?;
        if place.tabs().count() == 1 && place.tabs().all(|t| t.pane.terms().len() == 1) {
            return None;
        }
        let whole = place.tabs().count() == 1 && matches!(what, Carried::Tab(_));
        let tab = if whole { None } else { place.lift(what) }?;
        place.tidy();
        let id = self.apart.keys().next_back().map_or(1, |last| last + 1);
        let place = Place { groups: [(0, Group { tabs: vec![tab], active: 0 })].into(), ..Place::default() };
        self.apart.insert(id, Apart { path, place });
        Some(id)
    }

    /// Chuyển tab đang xem sang một nơi khác của cùng chỗ làm việc: cửa sổ riêng `to`, hoặc chỗ gốc.
    pub fn hand_over(&mut self, what: Carried, to: Option<u64>) -> bool {
        if self.own == to {
            return false;
        }
        let Some(path) = self.selected.clone() else { return false };
        let Some(place) = self.current_mut() else { return false };
        let Some(tab) = place.lift(what) else { return false };
        place.tidy();
        let place = match to.and_then(|id| self.apart.get_mut(&id)) {
            Some(apart) => &mut apart.place,
            None => self.places.entry(path).or_default(),
        };
        place.take_in(tab);
        self.sweep();
        true
    }

    /// Trả mọi tab của một cửa sổ riêng về chỗ gốc.
    pub fn bring_back(&mut self, id: u64) -> bool {
        let Some(Apart { path, place }) = self.apart.remove(&id) else { return false };
        let home = self.places.entry(path).or_default();
        for tab in place.area.terms().iter().filter_map(|id| place.groups.get(id)).flat_map(|g| &g.tabs) {
            home.take_in(tab.clone());
        }
        true
    }

    fn sweep(&mut self) {
        self.places.retain(|_, p| !p.is_empty());
        self.apart.retain(|_, a| !a.place.is_empty());
    }

    /// Terminal đang nhận phím.
    pub fn focused(&self) -> Option<TermId> {
        Some(self.current()?.tab()?.focus)
    }

    /// Mở tab ở chỗ này. Đang xem phần tách ra của chính chỗ đó thì tab nằm luôn ở đấy.
    pub fn add_tab(&mut self, place: &Path, term: TermId) -> &mut Tab {
        let own = self.own.and_then(|id| self.apart.get_mut(&id)).filter(|a| a.path == place);
        let place = match own {
            Some(apart) => &mut apart.place,
            None => self.places.entry(place.to_owned()).or_default(),
        };
        place.take_in(Tab::of(term))
    }

    pub fn split(&mut self, at: TermId, axis: Axis, new: TermId) -> bool {
        let side = if axis == Axis::Row { Side::Right } else { Side::Down };
        self.all_tabs_mut().any(|tab| {
            let done = tab.pane.insert(at, side, new);
            if done {
                tab.focus = new;
                tab.zoomed = false;
            }
            done
        })
    }

    /// Thả thứ đang kéo xuống chỗ mới, trong chỗ làm việc đang xem.
    pub fn drop_at(&mut self, what: Carried, spot: Spot) -> bool {
        self.current_mut().is_some_and(|p| p.drop_at(what, spot))
    }

    /// Đưa ô vừa mở sang bên phải ô `from`.
    pub fn put_beside(&mut self, new: TermId, from: TermId) -> bool {
        self.current_mut().is_some_and(|p| p.put_beside(new, from))
    }

    pub fn current_tab_mut(&mut self) -> Option<&mut Tab> {
        let group = self.current_mut()?.group_mut();
        group.tabs.get_mut(group.active)
    }

    /// Đặt một ô không phải terminal vào tab mới; đã mở đúng nội dung đó rồi thì chuyển tới nó.
    pub fn show_extra(&mut self, place: &Path, extra: Extra) -> TermId {
        if let Some((&id, _)) = self.extras.iter().find(|(_, (p, e))| p == place && *e == extra) {
            self.reveal(id);
            return id;
        }
        let id = self.extras.keys().next_back().map_or(LOCAL, |last| last + 1);
        self.extras.insert(id, (place.to_owned(), extra));
        self.add_tab(place, id);
        id
    }

    /// Thêm một ô mà không chuyển sang nó: ngay sau ô `after` nếu còn, không thì ở cuối.
    pub fn add_behind(&mut self, place: &Path, extra: Extra, after: Option<TermId>) -> TermId {
        let id = self.extras.keys().next_back().map_or(LOCAL, |last| last + 1);
        self.extras.insert(id, (place.to_owned(), extra));
        for (_, home) in self.all_places_mut().filter(|(path, _)| *path == place) {
            for group in home.groups.values_mut() {
                let near = |t: &Tab| after.is_some_and(|a| t.pane.terms().contains(&a));
                if let Some(at) = group.tabs.iter().position(near) {
                    let first = group.tabs.iter().filter(|t| t.pinned).count();
                    let at = (at + 1).max(first);
                    group.tabs.insert(at, Tab::of(id));
                    group.active += usize::from(group.active >= at);
                    return id;
                }
            }
        }
        self.places.entry(place.to_owned()).or_default().group_mut().tabs.push(Tab::of(id));
        id
    }

    /// Ô đang giữ trang này của plugin Trình duyệt.
    pub fn page(&self, id: &str) -> Option<TermId> {
        self.extras
            .iter()
            .find(|(_, (_, e))| matches!(e, Extra::Page { id: own, .. } if own == id))
            .map(|(&t, _)| t)
    }

    /// Vạch giữa hai nhóm (`group` trống) hoặc giữa hai ô trong tab đang mở của nhóm.
    pub fn drag_divider(&mut self, group: Option<u64>, path: &[usize], index: usize, at: f32) {
        let Some(place) = self.current_mut() else { return };
        let tree = match group {
            None => Some(&mut place.area),
            Some(id) => place.groups.get_mut(&id).and_then(|g| Some(&mut g.tabs.get_mut(g.active)?.pane)),
        };
        if let Some(tree) = tree {
            tree.drag_divider(path, index, at);
        }
    }

    /// Chia đều: các ô trong tab đang mở, và các nhóm.
    pub fn even_panes(&mut self) {
        if let Some(tab) = self.current_tab_mut() {
            tab.pane.even();
        }
        if let Some(place) = self.current_mut() {
            place.area.even();
        }
    }

    /// Ghim hoặc bỏ ghim tab thứ `index` của một nhóm. Tab đang mở vẫn là tab đó.
    pub fn pin_tab(&mut self, group: u64, index: usize) {
        let Some(group) = self.current_mut().and_then(|p| p.groups.get_mut(&group)) else { return };
        let (Some(tab), Some(now)) = (group.tabs.get(index), group.tab()) else { return };
        let (pinned, focus) = (!tab.pinned, now.focus);
        let mut tab = group.tabs.remove(index);
        tab.pinned = pinned;
        let first = group.tabs.iter().filter(|t| t.pinned).count();
        group.tabs.insert(first, tab);
        group.active = group.tabs.iter().position(|t| t.focus == focus).unwrap_or(0);
    }

    /// File hoặc thư mục vừa đổi chỗ: ô đang xem nó đi theo. Trả về những ô phải dựng lại.
    pub fn move_files(&mut self, from: &Path, to: &Path) -> Vec<TermId> {
        let mut moved = Vec::new();
        for (&id, (_, extra)) in &mut self.extras {
            if let Extra::File { path } = extra
                && let Ok(rest) = path.strip_prefix(from)
            {
                // `join` với phần rỗng sẽ thêm dấu `/` thừa ở cuối.
                *path = if rest.as_os_str().is_empty() { to.to_owned() } else { to.join(rest) };
                moved.push(id);
            }
        }
        moved
    }

    /// Thứ tự hiện dự án: ghim trước, rồi theo thứ tự đã kéo, rồi theo thứ tự thêm.
    pub fn rank(&self, project: &str) -> (bool, usize) {
        let at = self.order.iter().position(|id| id == project).unwrap_or(usize::MAX);
        (!self.pinned.contains(project), at)
    }

    /// Đặt `project` ngay trước `before`; `all` là thứ tự đang hiện.
    pub fn move_project(&mut self, project: &str, before: &str, all: Vec<String>) {
        if project == before {
            return;
        }
        let down = all.iter().position(|p| p == project) < all.iter().position(|p| p == before);
        self.order = all.into_iter().filter(|id| id != project).collect();
        let at = self.order.iter().position(|id| id == before).unwrap_or(self.order.len());
        self.order.insert(if down { (at + 1).min(self.order.len()) } else { at }, project.to_owned());
    }

    pub fn remove(&mut self, term: TermId) {
        self.extras.remove(&term);
        self.seen.remove(&term);
        for (_, place) in self.all_places_mut() {
            place.keep(&|id| id != term);
        }
        self.sweep();
    }

    /// Chuyển tới terminal này, đổi cả chỗ làm việc và tab nếu cần.
    pub fn reveal(&mut self, term: TermId) {
        for (path, place) in &mut self.places {
            if place.reveal(term) {
                (self.selected, self.own) = (Some(path.clone()), None);
                return;
            }
        }
        for (&id, apart) in &mut self.apart {
            if apart.place.reveal(term) {
                (self.selected, self.own) = (Some(apart.path.clone()), Some(id));
                return;
            }
        }
    }

    /// Khớp lại với những terminal daemon đang giữ: bỏ cái đã mất, thêm cái mở từ nơi khác.
    /// Terminal mới thêm không cướp tab đang xem.
    /// `quiet`: có thật nhưng chỉ thành tab khi được mở, như từng lần chạy của bot.
    pub fn reconcile(
        &mut self,
        mut terms: BTreeMap<TermId, PathBuf>,
        away: impl Fn(TermId) -> bool,
        quiet: impl Fn(TermId) -> bool,
    ) {
        for (place, tabs) in self.everywhere() {
            terms
                .extend(tabs.terms().filter(|&id| id & LOCAL == 0 && away(id)).map(|id| (id, place.clone())));
        }
        terms.extend(self.extras.iter().map(|(&id, (place, _))| (id, place.clone())));
        for (path, place) in self.all_places_mut() {
            place.keep(&|id| terms.get(&id) == Some(path));
        }
        self.sweep();
        let placed: BTreeSet<TermId> = self.everywhere().flat_map(|(_, p)| p.terms()).collect();
        for (&id, path) in terms.iter().filter(|(id, _)| !placed.contains(id) && !quiet(**id)) {
            let place = self.places.entry(path.clone()).or_default();
            place.group_mut().tabs.push(Tab::of(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_share_tabs_but_keep_their_own_view() {
        let mut first = sample();
        let mut second = first.clone();
        (second.selected, second.sidebar) = (Some("/b".into()), false);
        first.add_tab(Path::new("/b"), 9);
        let seen = first.common().beside(&second);
        assert_eq!(seen.places, first.places);
        assert_eq!((seen.selected, seen.sidebar), (Some("/b".into()), false));
        // Chỉ đổi chỗ đang xem thì các cửa sổ khác không có gì để nhận.
        let before = first.common();
        first.selected = None;
        assert_eq!(first.common(), before);
    }

    #[test]
    fn tabs_leave_for_their_own_window_and_come_back() {
        let mut l = Layout::default();
        l.select(Some("/a".into()));
        for id in [1, 2, 3] {
            l.add_tab(Path::new("/a"), id);
        }
        l.current_tab_mut().unwrap().tint = Some(Tint::Pink);
        let id = l.pull_out(Carried::Tab(3)).unwrap();
        assert_eq!(l.current().unwrap().terms().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(l.terms_at(Path::new("/a")).collect::<Vec<_>>(), [1, 2, 3]);
        // Cửa sổ riêng mở thêm tab thì tab nằm ở đó, và nhảy tới terminal nào cũng đúng nơi giữ nó.
        l.reveal(3);
        assert_eq!((l.own, l.focused()), (Some(id), Some(3)));
        l.add_tab(Path::new("/a"), 4);
        assert_eq!(l.apart_of(Path::new("/a")).collect::<Vec<_>>(), [(id, 2)]);
        assert!(l.hand_over(Carried::Tab(4), None));
        l.reveal(1);
        assert_eq!(l.own, None);
        // Terminal mất thì cả hai nơi đều bỏ nó.
        let left = [1, 2, 3].map(|id| (id, PathBuf::from("/a"))).into();
        l.reconcile(left, |_| false, |_| false);
        assert_eq!(l.terms_at(Path::new("/a")).collect::<Vec<_>>(), [1, 2, 3]);
        let file = std::env::temp_dir().join(format!("x-agents-bo-cuc-{}", std::process::id()));
        std::fs::write(&file, serde_json::to_vec(&l).unwrap()).unwrap();
        let again = Layout::load(&file);
        std::fs::remove_file(file).unwrap();
        assert!(again.apart.is_empty() && again.own.is_none());
        let tabs: Vec<_> = again.places[Path::new("/a")].tabs().map(|t| (t.focus, t.tint)).collect();
        assert_eq!(tabs, [(1, None), (2, None), (3, Some(Tint::Pink))]);
    }

    #[test]
    fn a_page_opened_behind_does_not_take_the_view() {
        let mut l = sample();
        l.reveal(1);
        let page = |id: &str| Extra::Page { id: id.into(), here: false };
        let first = l.add_behind(Path::new("/a"), page("x"), Some(1));
        let last = l.add_behind(Path::new("/a"), page("y"), None);
        l.reveal(2);
        let near = l.add_behind(Path::new("/a"), page("z"), Some(first));
        let order: Vec<_> = l.current().unwrap().tabs().map(|t| t.focus).collect();
        assert_eq!(order, [1, first, near, 2, last]);
        assert_eq!(l.current().unwrap().tab().unwrap().pane.terms(), [2, 4, 3, 5]);
        assert_eq!((l.page("z"), l.page("?")), (Some(near), None));
        l.add_behind(Path::new("/moi"), page("w"), None);
        assert_eq!(l.places[Path::new("/moi")].terms().count(), 1);
    }

    #[test]
    fn the_only_tab_stays() {
        let mut l = Layout::default();
        l.select(Some("/a".into()));
        l.add_tab(Path::new("/a"), 1);
        assert_eq!(l.pull_out(Carried::Tab(1)), None);
        l.split(1, Axis::Row, 2);
        assert_eq!(l.pull_out(Carried::Tab(1)), None);
        assert!(l.pull_out(Carried::Pane(2)).is_some());
        assert_eq!(l.current().unwrap().terms().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn scale_steps_come_back_to_where_they_started() {
        let mut l = Layout::default();
        for by in [0.1, 0.1, 0.1, -0.1, -0.1, -0.1] {
            l.set_scale(l.scale + by);
        }
        assert_eq!(l.scale, 1.);
        l.set_scale(f32::NAN);
        assert_eq!(l.scale, 1.);
    }

    fn sample() -> Layout {
        let mut l = Layout { selected: Some("/a".into()), ..Layout::default() };
        l.add_tab(Path::new("/a"), 1);
        l.add_tab(Path::new("/a"), 2);
        assert!(l.split(2, Axis::Row, 3));
        assert!(l.split(2, Axis::Row, 4));
        assert!(l.split(3, Axis::Column, 5));
        l
    }

    #[test]
    fn opening_beside_keeps_the_tab_you_were_on() {
        let mut p = Place::default();
        for id in [1, 2, 3] {
            p.take_in(Tab::of(id));
        }
        p.reveal(1);
        // Mở file thì nó thành tab cuối và được chọn, rồi mới sang bên phải.
        p.take_in(Tab::of(9));
        assert!(p.put_beside(9, 1));
        assert_eq!(p.shown(), [1, 9]);
        assert_eq!(p.tab().unwrap().focus, 9);
        // Lần sau thì vào chung ô bên phải đã có, không chia thêm.
        p.reveal(2);
        p.take_in(Tab::of(10));
        assert!(p.put_beside(10, 2));
        assert_eq!(p.shown(), [2, 10]);
        assert_eq!(p.area.terms().len(), 2);
        // Đang đứng ở ô bên phải thì bên phải nó là ô mới.
        p.take_in(Tab::of(11));
        assert!(p.put_beside(11, 10));
        assert_eq!(p.shown(), [2, 10, 11]);
        // Nội dung đã mở sẵn ở ô khác thì chỉ chuyển tới nó.
        p.reveal(11);
        assert!(!p.put_beside(11, 2));
        assert_eq!(p.shown(), [2, 10, 11]);
    }

    #[test]
    fn splits_stay_even_and_collapse_when_closed() {
        let mut l = sample();
        let tab = l.current().unwrap().tab().unwrap();
        assert_eq!(tab.pane.terms(), [2, 4, 3, 5]);
        assert!(matches!(&tab.pane, Tree::Split { items, .. } if items.len() == 3));
        assert_eq!(l.focused(), Some(5));
        l.remove(5);
        assert_eq!(l.focused(), Some(3));
        l.remove(3);
        assert_eq!(l.focused(), Some(4));
        l.remove(4);
        assert_eq!(l.current().unwrap().tab().unwrap().pane, Tree::Leaf(2));
        l.remove(2);
        assert_eq!(l.focused(), Some(1));
        l.remove(1);
        assert!(l.places.is_empty());
    }

    #[test]
    fn closing_an_earlier_tab_keeps_the_one_in_view() {
        let mut l = sample();
        l.remove(1);
        assert_eq!(l.current().unwrap().group().active, 0);
        assert_eq!(l.focused(), Some(5));
    }

    #[test]
    fn reconcile_drops_the_dead_and_adopts_the_new() {
        let mut l = sample();
        // 1 giờ là một terminal khác ở chỗ khác: daemon khởi động lại thì số đếm lại từ đầu.
        let now = [(1, "/b"), (2, "/a"), (3, "/a"), (9, "/a")].map(|(i, p)| (i, PathBuf::from(p)));
        l.reconcile(now.into(), |_| false, |_| false);
        assert_eq!(l.places[Path::new("/a")].terms().collect::<Vec<_>>(), [2, 3, 9]);
        assert_eq!(l.current().unwrap().group().active, 0);
        assert_eq!(l.places[Path::new("/b")].terms().collect::<Vec<_>>(), [1]);
        let json = serde_json::to_vec(&l).unwrap();
        assert_eq!(serde_json::from_slice::<Layout>(&json).unwrap(), l);
        l.reveal(1);
        assert_eq!(l.focused(), Some(1));
    }

    #[test]
    fn dividers_move_only_their_two_neighbours() {
        let mut l = sample();
        // [2, 4, [3 trên 5]]
        l.drag_divider(Some(0), &[], 0, 0.5);
        let weights = |l: &Layout| match &l.current().unwrap().tab().unwrap().pane {
            Tree::Split { weights, .. } => weights.clone(),
            _ => panic!(),
        };
        let w = weights(&l);
        assert!((w[0] - 0.5).abs() < 0.001 && (w[2] - 1. / 3.).abs() < 0.001, "{w:?}");
        // Kéo quá tay thì ô bên cạnh vẫn còn chỗ.
        l.drag_divider(Some(0), &[], 0, 2.);
        assert!(weights(&l)[1] > 0.07);
        l.drag_divider(Some(0), &[2], 0, 0.25);
        l.drag_divider(Some(0), &[9], 0, 0.25);
        l.remove(4);
        assert_eq!(weights(&l).len(), 2);
        // Bố cục lưu từ bản cũ không có `weights`.
        let old = r#"{"split":{"axis":"row","items":[{"term":1},{"term":2}]}}"#;
        assert_eq!(serde_json::from_str::<Tree>(old).unwrap().terms(), [1, 2]);
    }

    #[test]
    fn extra_panes_live_beside_terminals() {
        let mut l = sample();
        let a = Path::new("/a");
        let id = l.show_extra(a, Extra::Changes);
        assert_eq!(l.focused(), Some(id));
        let file = l.show_extra(a, Extra::File { path: "/a/x.md".into() });
        assert_ne!(file, id);
        assert_eq!(l.show_extra(a, Extra::Changes), id);
        l.reconcile([(1, PathBuf::from("/a"))].into(), |_| false, |_| false);
        assert_eq!(l.places[a].terms().collect::<Vec<_>>(), [1, id, file]);
        assert!(l.drop_at(Carried::Tab(file), Spot::Strip { group: 0, at: 0 }));
        assert_eq!(l.places[a].terms().next(), Some(file));
        l.remove(file);
        assert_eq!(l.extras.len(), 1);
    }

    #[test]
    fn pinned_tabs_stay_first() {
        let place = Path::new("/a");
        let mut l = Layout { selected: Some(place.into()), ..Layout::default() };
        for id in 1..=4 {
            l.add_tab(place, id);
        }
        let order = |l: &Layout| l.current().unwrap().tabs().map(|t| t.focus).collect::<Vec<_>>();
        l.pin_tab(0, 2);
        l.pin_tab(0, 3);
        assert_eq!(order(&l), [3, 4, 1, 2]);
        assert_eq!(l.focused(), Some(4));
        l.drop_at(Carried::Tab(2), Spot::Strip { group: 0, at: 0 });
        assert_eq!(order(&l), [3, 4, 2, 1]);
        l.drop_at(Carried::Tab(3), Spot::Strip { group: 0, at: 4 });
        assert_eq!(order(&l), [4, 3, 2, 1]);
        l.pin_tab(0, 0);
        assert_eq!(order(&l), [3, 4, 2, 1]);
        l.remove(4);
        assert!(l.current().unwrap().group().tabs[0].pinned);
    }

    #[test]
    fn open_files_follow_a_rename() {
        let mut l = Layout::default();
        let file = |p: &str| Extra::File { path: p.into() };
        let a = l.show_extra(Path::new("/a"), file("/a/src/x.rs"));
        let b = l.show_extra(Path::new("/a"), file("/a/src2/x.rs"));
        assert_eq!(l.move_files(Path::new("/a/src"), Path::new("/a/lib")), [a]);
        assert_eq!((&l.extras[&a].1, &l.extras[&b].1), (&file("/a/lib/x.rs"), &file("/a/src2/x.rs")));
        l.move_files(Path::new("/a/lib/x.rs"), Path::new("/a/y.rs"));
        assert_eq!(l.extras[&a].1, file("/a/y.rs"));
    }

    #[test]
    fn projects_can_be_dragged_and_pinned() {
        let mut l = Layout::default();
        let shown = |l: &Layout| {
            let mut all = ["a", "b", "c"].map(str::to_owned).to_vec();
            all.sort_by_key(|p| l.rank(p));
            all
        };
        l.move_project("c", "a", shown(&l));
        assert_eq!(shown(&l), ["c", "a", "b"]);
        l.move_project("c", "b", shown(&l));
        assert_eq!(shown(&l), ["a", "b", "c"]);
        l.pinned.insert("b".into());
        assert_eq!(shown(&l), ["b", "a", "c"]);
    }

    fn groups(l: &Layout) -> Vec<Vec<TermId>> {
        let place = l.current().unwrap();
        let ids = place.area().terms();
        ids.iter().map(|id| place.group_at(*id).unwrap().tabs.iter().map(|t| t.focus).collect()).collect()
    }

    #[test]
    fn dragging_a_tab_to_an_edge_opens_a_new_group() {
        let place = Path::new("/a");
        let mut l = Layout { selected: Some(place.into()), ..Layout::default() };
        l.add_tab(place, 1);
        // Một tab duy nhất thì tách ra vẫn như cũ.
        assert!(!l.drop_at(Carried::Tab(1), Spot::Edge { group: 0, side: Side::Right }));
        for id in 2..=4 {
            l.add_tab(place, id);
        }
        assert!(l.drop_at(Carried::Tab(2), Spot::Edge { group: 0, side: Side::Right }));
        assert_eq!(groups(&l), [vec![1, 3, 4], vec![2]]);
        assert_eq!(l.focused(), Some(2));
        assert_eq!(l.current().unwrap().shown(), [4, 2]);
        assert!(l.drop_at(Carried::Tab(3), Spot::Edge { group: 0, side: Side::Left }));
        assert_eq!(groups(&l), [vec![3], vec![1, 4], vec![2]]);
        // Tab mới mở ở nhóm đang chọn.
        l.add_tab(place, 5);
        assert_eq!(groups(&l), [vec![3, 5], vec![1, 4], vec![2]]);
        // Đưa hết tab đi thì nhóm biến mất, các nhóm khác giữ nguyên.
        assert!(l.drop_at(Carried::Tab(2), Spot::Body { group: 0 }));
        assert_eq!(groups(&l), [vec![3, 5], vec![1, 4, 2]]);
        assert!(!l.drop_at(Carried::Tab(2), Spot::Body { group: 0 }));
        assert!(l.drop_at(Carried::Tab(5), Spot::Strip { group: 0, at: 1 }));
        assert_eq!(groups(&l), [vec![3], vec![1, 5, 4, 2]]);
        l.remove(3);
        assert_eq!(groups(&l), [vec![1, 5, 4, 2]]);
        assert_eq!(l.focused(), Some(5));
        let json = serde_json::to_vec(&l).unwrap();
        assert_eq!(serde_json::from_slice::<Layout>(&json).unwrap(), l);
    }

    #[test]
    fn only_outer_groups_touch_the_window_edges() {
        let mut tree = Tree::Leaf(0);
        tree.insert(0, Side::Right, 1);
        tree.insert(1, Side::Down, 2);
        let at = |id| tree.edges(id).map(|e| (e.top, e.left, e.right));
        assert_eq!(at(0), Some((true, true, false)));
        assert_eq!(at(1), Some((true, false, true)));
        assert_eq!(at(2), Some((false, false, true)));
        assert_eq!(at(9), None);
    }

    #[test]
    fn panes_move_inside_a_tab_and_out_of_it() {
        // Tab thứ hai: [2, 4, [3 trên 5]]
        let mut l = sample();
        assert!(l.drop_at(Carried::Pane(5), Spot::Beside { term: 2, side: Side::Left }));
        assert_eq!(l.current().unwrap().tab().unwrap().pane.terms(), [5, 2, 4, 3]);
        assert!(!l.drop_at(Carried::Pane(5), Spot::Beside { term: 5, side: Side::Left }));
        // Sang tab khác, rồi ra thành tab riêng, rồi thành nhóm riêng.
        assert!(l.drop_at(Carried::Pane(5), Spot::Beside { term: 1, side: Side::Down }));
        assert_eq!(l.current().unwrap().shown(), [1, 5]);
        assert!(l.drop_at(Carried::Pane(4), Spot::Strip { group: 0, at: 0 }));
        assert_eq!(l.current().unwrap().tabs().count(), 3);
        assert!(l.drop_at(Carried::Pane(3), Spot::Edge { group: 0, side: Side::Down }));
        assert_eq!(l.current().unwrap().area().terms().len(), 2);
        assert_eq!(l.focused(), Some(3));
        let mut all: Vec<_> = l.current().unwrap().terms().collect();
        all.sort_unstable();
        assert_eq!(all, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn old_and_broken_files_keep_every_tab() {
        let tab = |id: u64| format!(r#"{{"pane":{{"term":{id}}},"focus":{id}}}"#);
        let old = format!(r#"{{"tabs":[{},{}],"active":1}}"#, tab(1), tab(2));
        let place: Place = serde_json::from_str(&old).unwrap();
        assert_eq!((place.shown(), place.terms().count()), (vec![2], 2));
        let bad = format!(r#"{{"area":{{"term":7}},"groups":{{"0":{{"tabs":[{}],"active":9}}}}}}"#, tab(1));
        assert_eq!(serde_json::from_str::<Place>(&bad).unwrap().shown(), [1]);
    }
}
