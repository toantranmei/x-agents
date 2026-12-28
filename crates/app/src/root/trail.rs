//! Đi lại đường cũ: Ctrl+Tab giữa các tab vừa dùng, và lùi tiến giữa các chỗ làm việc đã xem.

use super::*;

/// Các chỗ làm việc đã xem, theo thứ tự thời gian.
#[derive(Default)]
pub(crate) struct Steps {
    all: Vec<PathBuf>,
    at: usize,
}

impl Steps {
    const MOST: usize = 50;

    /// Đang đứng ở `place`. Vừa lùi về đó thì không có gì mới; tự đi chỗ khác thì nhánh phía trước bị bỏ.
    fn note(&mut self, place: &Path) {
        if self.all.get(self.at).is_some_and(|p| p == place) {
            return;
        }
        self.all.truncate(self.at + 1);
        self.all.push(place.to_owned());
        if self.all.len() > Self::MOST {
            self.all.remove(0);
        }
        self.at = self.all.len() - 1;
    }

    /// Bước tới chỗ gần nhất về phía `by` mà vẫn còn đó.
    fn step(&mut self, by: isize, alive: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let mut at = self.at;
        loop {
            at = at.checked_add_signed(by)?;
            let place = self.all.get(at)?;
            if alive(place) && self.all.get(self.at) != Some(place) {
                self.at = at;
                return Some(place.clone());
            }
        }
    }
}

/// Bảng các tab vừa dùng, hiện khi còn giữ phím.
pub(crate) struct Switcher {
    /// Ô đang chọn của từng tab, mới dùng đứng trước.
    pub tabs: Vec<TermId>,
    pub index: usize,
    /// Bấm rồi thả ngay thì đổi tab luôn, không kịp thấy bảng.
    pub shown: bool,
    _wait: Task<()>,
}

/// Tab nào vừa dùng thì đứng trước; tab chưa từng xem giữ thứ tự trên hàng, đứng sau.
pub(crate) fn by_use<'a>(
    tabs: impl Iterator<Item = &'a crate::layout::Tab>,
    trail: &[TermId],
) -> Vec<TermId> {
    let rank = |t: &crate::layout::Tab| {
        let panes = t.pane.terms();
        trail.iter().position(|id| panes.contains(id)).unwrap_or(usize::MAX)
    };
    let mut all: Vec<(usize, TermId)> = tabs.map(|t| (rank(t), t.focus)).collect();
    all.sort_by_key(|(rank, _)| *rank);
    all.into_iter().map(|(_, id)| id).collect()
}

fn holding_keys(m: &Modifiers) -> bool {
    m.control || m.alt || m.platform
}

impl Root {
    /// Gọi sau mỗi lần đổi bố cục.
    pub(super) fn note_steps(&mut self) {
        if let Some(place) = &self.layout.selected {
            self.steps.note(place);
        }
        if let Some(id) = self.layout.focused().filter(|id| self.trail.first() != Some(id)) {
            self.trail.retain(|t| *t != id);
            self.trail.insert(0, id);
            self.trail.truncate(200);
        }
    }

    pub(crate) fn walk(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.places();
        if let Some(place) = self.steps.step(by, |p| known.iter().any(|k| k == p)) {
            self.select(place, window, cx);
        }
    }

    pub(crate) fn switch_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(switcher) = &mut self.switcher {
            switcher.index = turn(switcher.index, switcher.tabs.len(), by);
            switcher.shown = true;
            return cx.notify();
        }
        let tabs = self.layout.current().map_or_else(Vec::new, |p| by_use(p.tabs(), &self.trail));
        if tabs.len() < 2 {
            return;
        }
        let index = turn(0, tabs.len(), by);
        let wait = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(110)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(switcher) = &mut this.switcher {
                    switcher.shown = true;
                    cx.notify();
                }
            });
        });
        self.switcher = Some(Switcher { tabs, index, shown: false, _wait: wait });
        // Gọi từ bảng nhảy nhanh thì chẳng có phím nào để thả.
        self.settle_switch(&window.modifiers(), window, cx);
    }

    /// Phím giữ vừa đổi: thả hết thì tới tab đang sáng.
    pub(crate) fn settle_switch(&mut self, keys: &Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher.is_some() && !holding_keys(keys) {
            self.finish_switch(None, window, cx);
        }
    }

    pub(crate) fn finish_switch(&mut self, pick: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(switcher) = self.switcher.take() else { return };
        if let Some(&id) = switcher.tabs.get(pick.unwrap_or(switcher.index)) {
            self.layout.reveal(id);
            self.changed(window, cx);
        }
    }

    pub(crate) fn cancel_switch(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.switcher.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{Steps, by_use};
    use crate::layout::Tab;
    use std::path::Path;

    #[test]
    fn steps_go_back_and_forth() {
        let mut s = Steps::default();
        for p in ["/a", "/b", "/b", "/c"] {
            s.note(Path::new(p));
        }
        let any = |_: &Path| true;
        assert_eq!(s.step(-1, any).unwrap(), Path::new("/b"));
        s.note(Path::new("/b"));
        assert_eq!(s.step(-1, any).unwrap(), Path::new("/a"));
        assert_eq!(s.step(-1, any), None);
        // Chỗ đã xoá thì nhảy qua.
        assert_eq!(s.step(1, |p| p != Path::new("/b")).unwrap(), Path::new("/c"));
        assert_eq!(s.step(-1, any).unwrap(), Path::new("/b"));
        s.note(Path::new("/d"));
        assert_eq!(s.step(1, any), None);
        assert_eq!(s.step(-1, any).unwrap(), Path::new("/b"));
    }

    #[test]
    fn tabs_come_in_the_order_they_were_used() {
        let tabs = [1, 2, 3, 4].map(Tab::of);
        assert_eq!(by_use(tabs.iter(), &[3, 9, 1]), [3, 1, 2, 4]);
    }
}
