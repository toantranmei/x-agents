//! Nhiều cửa sổ của cùng một app.
//!
//! Mỗi cửa sổ là một `Root` đầy đủ và xem một chỗ làm việc khác nhau; một chỗ chỉ hiện ở một cửa sổ, nên
//! terminal không bao giờ bị hai cửa sổ giành nhau cỡ. Tab, ô chia và cài đặt là của chung: cửa sổ nào đổi
//! thì báo các cửa sổ còn lại. Cửa sổ mở trước lo việc lưu và gọi thông báo.

use super::*;
use crate::layout::Frame;
use std::cell::Cell;
use x_agents_lang::t;

/// Một cửa sổ đang xem gì: chỗ làm việc, và phần tách riêng nào của nó nếu là cửa sổ riêng.
pub(crate) type View = (Option<PathBuf>, Option<u64>);

struct Seen {
    handle: WindowHandle<Root>,
    view: View,
    /// Terminal đang nằm trước mắt trong cửa sổ đó.
    terms: Vec<TermId>,
}

thread_local! {
    static ALL: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) };
    /// Lệnh mở terminal đang chờ trả lời, ở mọi cửa sổ.
    static OPENING: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn opening() -> usize {
    OPENING.get()
}

pub(crate) fn set_opening(count: usize) {
    OPENING.set(count);
}

/// Cửa sổ khác đang hiện chỗ này.
pub(crate) fn showing(place: &Path, me: WindowId) -> Option<WindowHandle<Root>> {
    holding(&(Some(place.to_owned()), None), me)
}

/// Cửa sổ khác đang xem đúng thứ này.
pub(crate) fn holding(view: &View, me: WindowId) -> Option<WindowHandle<Root>> {
    ALL.with_borrow(|all| {
        let other = all.iter().find(|s| s.handle.window_id() != me && s.view == *view);
        other.map(|s| s.handle)
    })
}

fn bring_up(view: &View, me: WindowId, cx: &mut App) {
    if let Some(other) = holding(view, me) {
        cx.defer(move |cx| drop(other.update(cx, |_, window, _| window.activate_window())));
    }
}

fn others(me: WindowId) -> Vec<WindowHandle<Root>> {
    ALL.with_borrow(|all| all.iter().map(|s| s.handle).filter(|h| h.window_id() != me).collect())
}

/// Cửa sổ mở trước nhất trong số còn mở.
pub(crate) fn is_first(me: WindowId) -> bool {
    ALL.with_borrow(|all| all.first().is_none_or(|s| s.handle.window_id() == me))
}

/// Bấm vào thông báo: đưa cửa sổ lên và tới đúng terminal. Chỗ đó đang hiện ở cửa sổ khác thì cửa sổ ấy tự nhận.
pub(crate) fn come_to(term: TermId, cx: &mut App) {
    let Some(first) = ALL.with_borrow(|all| all.first().map(|s| s.handle)) else { return };
    let _ = first.update(cx, |root, window, cx| {
        window.activate_window();
        if root.terms.contains_key(&term) {
            root.go_to(term, window, cx);
        }
    });
}

/// Bạn đang nhìn terminal này, ở cửa sổ nào cũng được.
pub(crate) fn watched(term: TermId, cx: &App) -> bool {
    let Some(active) = cx.active_window() else { return false };
    ALL.with_borrow(|all| {
        all.iter().any(|s| s.handle.window_id() == active.window_id() && s.terms.contains(&term))
    })
}

/// Trả về `true` khi cửa sổ này vừa chuyển sang chỗ khác.
fn note(window: &Window, view: View, terms: Vec<TermId>) -> bool {
    let Some(handle) = window.window_handle().downcast::<Root>() else { return false };
    ALL.with_borrow_mut(|all| match all.iter_mut().find(|s| s.handle.window_id() == handle.window_id()) {
        Some(seen) => {
            seen.terms = terms;
            std::mem::replace(&mut seen.view, view.clone()) != view
        }
        None => {
            all.push(Seen { handle, view, terms });
            true
        }
    })
}

/// Cửa sổ vừa đóng. Là cửa sổ riêng thì các tab của nó về lại chỗ làm việc.
pub(crate) fn closed(id: WindowId, cx: &mut App) {
    let gone = ALL.with_borrow_mut(|all| {
        let at = all.iter().position(|s| s.handle.window_id() == id)?;
        Some((all.remove(at).view.1, all.first()?.handle))
    });
    if let Some((Some(apart), left)) = gone {
        let _ = left.update(cx, |root, window, cx| {
            if root.layout.bring_back(apart) {
                root.changed(window, cx);
            }
        });
    }
}

/// Mở cửa sổ. `from` là bố cục của cửa sổ đang có; không có thì đọc từ file.
pub(crate) fn open(paths: Paths, from: Option<Layout>, cx: &mut App) -> Result<(), String> {
    let layout = from.unwrap_or_else(|| Layout::load(&paths.layout()));
    let screen = layout.window.as_ref().and_then(|f| f.screen.clone());
    let screen = cx.displays().into_iter().find(|d| d.uuid().ok().map(|u| u.to_string()) == screen);
    let saved = layout.window.as_ref().zip(screen.as_ref()).map(|(f, _)| f.bounds());
    let bounds = saved.unwrap_or_else(|| {
        let room = layout.window.as_ref().map_or(size(px(1200.), px(780.)), |f| f.bounds().size);
        Bounds::centered(None, room, cx)
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: screen.map(|d| d.id()),
        window_min_size: Some(size(px(420.), px(300.))),
        // Thanh tiêu đề do app tự vẽ, liền màu với phần còn lại.
        titlebar: Some(TitlebarOptions {
            title: Some("X Agents".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(11.))),
        }),
        // macOS coi dải trên cùng là chỗ kéo cửa sổ. Hàng tab nằm ở đó, nên phải giành lại để kéo được tab;
        // chỗ trống thì `grip` tự kéo cửa sổ.
        app_owns_titlebar_drag: true,
        // Linux: cũng tự vẽ khung. Trên macOS tuỳ chọn này không có tác dụng.
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("x-agents".into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| cx.new(|cx| Root::new(paths, layout, window, cx)));
    opened.map(drop).map_err(|e| t!("Could not open the window: {e}"))
}

impl Root {
    /// Đưa chỗ này sang cửa sổ riêng. Nó đang ở cửa sổ khác rồi thì chỉ đưa cửa sổ đó lên.
    pub(crate) fn move_to_window(&mut self, place: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let me = window.window_handle().window_id();
        if showing(&place, me).is_some() {
            return self.select(place, window, cx);
        }
        let mut layout = self.layout.clone();
        if self.layout.selected.as_ref() == Some(&place) {
            let next = self.free_place(Some(&place), window);
            self.layout.select(next);
            self.changed(window, cx);
        }
        layout.select(Some(place));
        layout.sidebar = false;
        layout.tree = false;
        if let Some(frame) = &mut layout.window {
            (frame.x, frame.y) = (frame.x + 32., frame.y + 32.);
        }
        self.open_beside(layout, cx);
    }

    fn open_beside(&self, layout: Layout, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            if let Err(why) = open(paths, Some(layout), cx) {
                let _ = this.update(cx, |this, cx| this.say(why, cx));
            }
        });
    }

    /// Chỗ có thể hiện ở cửa sổ này: đang có tab thì hơn, và không nằm ở cửa sổ khác.
    pub(crate) fn free_place(&self, except: Option<&PathBuf>, window: &Window) -> Option<PathBuf> {
        let me = window.window_handle().window_id();
        let known = self.places();
        let mut all = self.layout.places.keys().chain(&known);
        all.find(|p| Some(*p) != except && showing(p, me).is_none()).cloned()
    }

    /// Đưa tab hoặc ô này ra một cửa sổ mới. `at` là chỗ thả trên màn hình.
    pub(crate) fn pop_out(
        &mut self,
        what: Carried,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.layout.pull_out(what) else {
            return self.say(t!("There is only one tab here, so splitting changes nothing."), cx);
        };
        let mut layout = self.layout.clone();
        self.changed(window, cx);
        (layout.own, layout.sidebar, layout.tree) = (Some(id), false, false);
        let here = window.bounds().origin;
        // Con trỏ nằm trên hàng tab của cửa sổ mới, như đang cầm nó trên tay.
        let at = at.map_or(here + point(px(48.), px(48.)), |p| p - point(px(120.), px(16.)));
        let screen = window.display(cx).and_then(|d| d.uuid().ok()).map(|u| u.to_string());
        let own = size(px(860.), px(600.));
        // Thả sát mép màn hình thì đẩy vào cho thấy hết cửa sổ.
        let at = window.display(cx).map_or(at, |d| {
            let room = d.bounds();
            let far = room.bottom_right() - point(own.width, own.height);
            point(at.x.min(far.x).max(room.left()), at.y.min(far.y).max(room.top()))
        });
        layout.window = Some(Frame::new(Bounds::new(at, own), screen));
        self.open_beside(layout, cx);
    }

    /// Chuyển tab sang cửa sổ đang giữ phần `to` của cùng chỗ làm việc; trống là cửa sổ chính của nó.
    pub(crate) fn send_to(
        &mut self,
        what: Carried,
        to: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = (self.layout.selected.clone(), to);
        if self.layout.hand_over(what, to) {
            self.changed(window, cx);
            bring_up(&view, window.window_handle().window_id(), cx);
        }
    }

    pub(crate) fn show_apart(&mut self, id: u64, window: &Window, cx: &mut Context<Self>) {
        bring_up(&(self.layout.selected.clone(), Some(id)), window.window_handle().window_id(), cx);
    }

    /// Thả tab ra ngoài cửa sổ: trúng cửa sổ khác của cùng chỗ làm việc thì vào đó, không thì mở cửa sổ mới.
    pub(super) fn drop_outside(&mut self, what: Carried, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let room = window.viewport_size();
        // Trượt tay qua mép một chút thì chưa tính là muốn đưa ra ngoài.
        let slip = px(12.);
        if at.x > -slip && at.y > -slip && at.x < room.width + slip && at.y < room.height + slip {
            return;
        }
        let spot = window.bounds().origin + at;
        let me = window.window_handle().window_id();
        let near: Vec<_> = ALL.with_borrow(|all| {
            let same = all.iter().filter(|s| s.handle.window_id() != me && s.view.0 == self.layout.selected);
            same.map(|s| (s.handle, s.view.1)).collect()
        });
        let under = |handle: &WindowHandle<Root>, cx: &mut App| {
            handle.update(cx, |_, window, _| window.bounds().contains(&spot)).unwrap_or(false)
        };
        match near.into_iter().find(|(handle, _)| under(handle, cx)) {
            Some((_, to)) => self.send_to(what, to, window, cx),
            None => self.pop_out(what, Some(spot), window, cx),
        }
    }

    /// Thứ vừa chọn đang hiện ở cửa sổ khác: đưa cửa sổ đó lên, cửa sổ này giữ chỗ cũ.
    pub(super) fn yield_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = window.window_handle().window_id();
        if self.layout.own.is_some_and(|id| !self.layout.apart.contains_key(&id)) {
            // Cửa sổ riêng hết tab thì đóng, trừ khi nó là cửa sổ cuối cùng.
            self.layout.own = None;
            if !others(me).is_empty() {
                self.shown = (None, None);
                return window.remove_window();
            }
        }
        let view = (self.layout.selected.clone(), self.layout.own);
        if let Some(other) = holding(&view, me).filter(|_| view.0.is_some()) {
            let focus = self.layout.focused();
            let back = Some(self.shown.clone()).filter(|v| holding(v, me).is_none()).unwrap_or_default();
            (self.layout.selected, self.layout.own) = back;
            cx.defer(move |cx| {
                let _ = other.update(cx, |root, window, cx| {
                    if let Some(id) = focus {
                        root.layout.reveal(id);
                    }
                    window.activate_window();
                    root.changed(window, cx);
                });
            });
        }
        // Cửa sổ riêng chuyển sang xem chỗ khác thì các tab nó giữ không được mất dấu.
        if let Some(left) = self.shown.1.filter(|id| self.layout.own != Some(*id)) {
            self.layout.bring_back(left);
        }
        self.shown = (self.layout.selected.clone(), self.layout.own);
    }

    /// Báo cho các cửa sổ khác những gì là của chung.
    pub(super) fn share(&mut self, visible: Vec<TermId>, window: &Window, cx: &mut Context<Self>) {
        let moved = note(window, self.shown.clone(), visible);
        let others = others(window.window_handle().window_id());
        if others.is_empty() {
            return;
        }
        let read = self.layout.focused().filter(|_| window.is_window_active());
        let common = self.layout.common();
        let news = (self.common != common).then(|| common.clone());
        self.common = common;
        if news.is_none() && read.is_none() && !moved {
            return;
        }
        cx.defer(move |cx| {
            for other in others {
                let news = news.clone();
                let _ = other.update(cx, |root, window, cx| {
                    if read.is_some_and(|id| root.calling.remove(&id)) || moved {
                        cx.notify();
                    }
                    if let Some(news) = news {
                        root.adopt(news, window, cx);
                    }
                });
            }
        });
    }

    fn adopt(&mut self, news: Layout, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.layout.clone();
        self.common = news.clone();
        self.layout = news.beside(&old);
        self.extras.retain(|id, _| self.layout.extras.contains_key(id));
        let sizes = |l: &Layout| (l.font_size, l.reading, l.scale);
        if sizes(&old) != sizes(&self.layout) {
            self.use_sizes(window, cx);
        }
        if old.theme != self.layout.theme {
            self.use_theme(window, cx);
        }
        self.sort_projects();
        self.changed(window, cx);
    }

    /// Nhớ cỡ và chỗ đứng của cửa sổ, đợi kéo xong mới lưu.
    pub(crate) fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        self.moving = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let WindowBounds::Windowed(bounds) = window.window_bounds() else { return };
                let screen = window.display(cx).and_then(|d| d.uuid().ok()).map(|u| u.to_string());
                this.layout.window = Some(Frame::new(bounds, screen));
                this.save_layout(window);
            });
        }));
    }
}
