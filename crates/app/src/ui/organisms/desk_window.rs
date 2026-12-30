//! Cửa sổ hiện màn hình của máy ở nhà. Chuột và phím trong cửa sổ này đi thẳng sang máy đó.

use super::desk_panel::{Act, Toast, grade};
use crate::desk::choice::{Choices, Command, Habits, View};
use crate::desk::decode::{Decoder, Frame};
use crate::desk::grab::{Caught, Grab};
use crate::desk::layer::{self, Layer};
use crate::desk::speaker::Speaker;
use crate::desk::{keys, mouse};
use crate::ui::atoms::*;
use crate::ui::organisms::window_frame::lights;
use crate::ui::tokens::{self, px};
use gpui::{prelude::*, *};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x_agents_lang::t;
use x_agents_meet::{Button, Cursor, Display, Input, Moved, Offer, Peer, Remote, Sight, Visitor, Wants};

/// Trạng thái mới nhất từ luồng mạng. Cửa sổ chỉ lấy cái cuối; hình cũ chưa kịp vẽ thì bỏ.
#[derive(Default)]
struct Inbox {
    frame: Option<Frame>,
    cursor: Cursor,
    line: Option<Line>,
    /// Câu đang chờ, khi chưa nối được.
    waiting: Option<String>,
    /// Vì sao mãi chưa có hình, nếu máy kia đã nói.
    why: Option<String>,
    ended: Option<String>,
    /// Từ lần báo trước: số hình, tổng thời gian nén, tổng thời gian giải nén.
    drawn: (u32, Duration, Duration),
    displays: (Vec<Display>, usize),
    /// Chữ vừa được chép bên máy kia.
    copied: Option<String>,
    /// Chuyến hình hay file đang đi: đã được, trên tổng số byte.
    moving: Option<(u64, u64)>,
    news: Vec<News>,
}

enum News {
    Offered(Offer),
    Told(String),
    Moved(Result<Moved, String>),
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Line {
    pub trip: Duration,
    pub direct: bool,
    pub bits: u64,
    pub frames: u32,
    /// Trung bình mỗi hình: nén bên kia, giải nén bên này.
    pub packing: Duration,
    pub unpacking: Duration,
}

/// Một thứ trong clipboard, đủ để biết hai bên có đang giống nhau không.
#[derive(Clone, PartialEq)]
enum Copied {
    Text(String),
    Image(u64),
    Files(Vec<std::path::PathBuf>),
}

type Shared = Arc<Mutex<Inbox>>;

fn lock(inbox: &Shared) -> MutexGuard<'_, Inbox> {
    inbox.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct DeskWindow {
    pub(super) peer: Peer,
    visitor: Box<dyn Fn() -> Visitor>,
    pub(super) remote: Option<Remote>,
    inbox: Shared,
    frame: Option<Frame>,
    old: Vec<Frame>,
    cursor: Cursor,
    pub(super) line: Option<Line>,
    waiting: Option<String>,
    ended: Option<String>,
    focus: FocusHandle,
    /// Chỗ hình đang được vẽ.
    drawn: Bounds<Pixels>,
    keys: HashSet<u16>,
    caps: bool,
    wheel: mouse::Wheel,
    /// Nút chuột đang giữ bên máy kia.
    buttons: HashSet<Button>,
    pub(super) displays: (Vec<Display>, usize),
    muted: Arc<AtomicBool>,
    /// Thứ hai bên đang cùng có trong clipboard, để không gửi đi gửi lại.
    shared: Option<Copied>,
    /// Thứ đang trên đường sang máy kia.
    leaving: Option<Copied>,
    /// Người dùng đã bấm dán, chờ thứ đó tới nơi.
    paste_after: bool,
    moving: Option<(u64, u64)>,
    pub(super) toast: Option<Toast>,
    /// Mấy giây liền phải đi vòng qua trạm.
    detour: u32,
    /// Đang mở bảng tuỳ chỉnh.
    pub(super) panel: bool,
    /// Cỡ màn hình đang chứa cửa sổ này, tính bằng điểm ảnh thật.
    mine: Option<(u32, u32)>,
    wants: Wants,
    grab: Option<Grab>,
    /// Đang toàn màn hình và lấy cả phím của macOS.
    whole: Arc<AtomicBool>,
    /// Đang giữ ⌘Tab, tức là giữ Alt bên máy kia.
    switching: bool,
    /// Lớp vẽ thẳng; luồng giải nén cũng cầm một bản.
    layer: Arc<Mutex<Option<Layer>>>,
    /// Đang toàn màn hình và người dùng đưa chuột lên mép trên để gọi thanh công cụ.
    peek: bool,
    _watch: [Subscription; 3],
}

thread_local! {
    /// Mỗi máy một cửa sổ.
    static OPEN: RefCell<Vec<(String, AnyWindowHandle)>> = const { RefCell::new(Vec::new()) };
}

/// Mở cửa sổ, hoặc đưa cửa sổ đang mở của máy đó lên trước. `visitor` được gọi lại mỗi lần bấm nối lại.
pub fn open(peer: Peer, visitor: impl Fn() -> Visitor + 'static, cx: &mut App) -> Result<(), String> {
    let old = OPEN.with_borrow(|all| all.iter().find(|o| o.0 == peer.id).map(|o| o.1));
    if old.is_some_and(|old| old.update(cx, |_, window, _| window.activate_window()).is_ok()) {
        return Ok(());
    }
    let id = peer.id.clone();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(gpui::px(1280.), gpui::px(760.)), cx)),
        window_min_size: Some(size(gpui::px(480.), gpui::px(320.))),
        titlebar: Some(TitlebarOptions {
            title: Some(format!("{} · X Agents", peer.name).into()),
            appears_transparent: true,
            traffic_light_position: Some(point(gpui::px(14.), gpui::px(11.))),
        }),
        app_id: Some("x-agents".into()),
        ..Default::default()
    };
    let make = |window: &mut Window, cx: &mut App| cx.new(|cx| DeskWindow::new(peer, visitor, window, cx));
    let opened = cx.open_window(options, make).map_err(|e| t!("Could not open the window: {e}"))?;
    OPEN.with_borrow_mut(|all| {
        all.retain(|o| o.0 != id);
        all.push((id, opened.into()));
    });
    Ok(())
}

impl DeskWindow {
    fn new(
        peer: Peer,
        visitor: impl Fn() -> Visitor + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let me = window.window_handle().window_id();
        // Phím tắt của app không được chen vào: ⌘W ở đây là đóng tab bên Windows, không phải bên này.
        let whole = Arc::<AtomicBool>::default();
        let all = whole.clone();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let ours = !all.load(Relaxed) && is_ours(&event.keystroke);
            if window.window_handle().window_id() == me && !ours {
                cx.stop_propagation();
            }
        });
        let active = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                // Vừa chép ở app khác rồi quay lại đây, hoặc vừa dời cửa sổ sang màn hình khác.
                this.share(false, cx);
                this.mine = mine(window, cx);
                this.tune(cx);
            } else {
                this.release();
            }
            this.guard(window, cx);
        });
        let choices = cx.observe_global_in::<Choices>(window, |this, window, cx| {
            this.tune(cx);
            this.layer_up(window, cx);
            this.guard(window, cx);
            cx.notify();
        });
        let mut this = Self {
            peer,
            visitor: Box::new(visitor),
            remote: None,
            inbox: Shared::default(),
            frame: None,
            old: Vec::new(),
            cursor: Cursor::default(),
            line: None,
            waiting: None,
            ended: None,
            focus,
            drawn: Bounds::default(),
            keys: HashSet::new(),
            caps: false,
            wheel: mouse::Wheel::default(),
            buttons: HashSet::new(),
            displays: Default::default(),
            muted: Arc::default(),
            shared: None,
            leaving: None,
            paste_after: false,
            moving: None,
            toast: None,
            detour: 0,
            panel: false,
            mine: mine(window, cx),
            wants: Wants::default(),
            grab: None,
            whole,
            switching: false,
            layer: Arc::default(),
            peek: false,
            _watch: [keys, active, choices],
        };
        this.layer_up(window, cx);
        this.connect(cx);
        this
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        self.inbox = Shared::default();
        self.ended = None;
        self.waiting = Some(t!("Connecting to {}…", self.peer.name));
        // Một tiếng chuông là đủ: lúc nghe thấy, cửa sổ lấy hết những gì mới.
        let (bell, hear) = async_channel::bounded(1);
        let (inbox, name) = (self.inbox.clone(), self.peer.name.clone());
        let decoder = Mutex::new(Decoder::default());
        let speaker = Speaker::new().map_err(|e| eprintln!("audio: {e}")).ok().map(Mutex::new);
        let muted = self.muted.clone();
        let layer = self.layer.clone();
        (self.shared, self.leaving, self.paste_after, self.moving) = (None, None, false, None);
        self.wants = self.view(cx).wants(self.habits(cx), self.mine);
        self.muted.store(self.view(cx).muted, Relaxed);
        let started = x_agents_meet::watch((self.visitor)(), &self.peer, self.wants.clone(), move |sight| {
            let mut fine = true;
            if let Sight::Picture(picture) = sight {
                let start = Instant::now();
                let done = decoder.lock().unwrap_or_else(|e| e.into_inner()).decode(&picture.bytes);
                match done {
                    Ok(None) => return true,
                    Ok(Some(frame)) => {
                        let direct = layer.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        direct.iter().for_each(|layer| layer.show(&frame));
                        let mut inbox = lock(&inbox);
                        inbox.frame = Some(frame);
                        (inbox.waiting, inbox.why) = (None, None);
                        inbox.drawn.0 += 1;
                        inbox.drawn.1 += picture.took;
                        inbox.drawn.2 += start.elapsed();
                    }
                    Err(e) => {
                        eprintln!("screen: {e}");
                        fine = false;
                    }
                }
            } else if let Sight::Sound(packet) = sight {
                if let Some(speaker) = speaker.as_ref().filter(|_| !muted.load(Relaxed)) {
                    speaker.lock().unwrap_or_else(|e| e.into_inner()).take(packet.as_deref());
                }
                return true;
            } else {
                let mut inbox = lock(&inbox);
                match sight {
                    Sight::Joining(why) => {
                        let why = why.map_or(String::new(), |why| format!("{why} "));
                        inbox.why = None;
                        inbox.waiting = Some(t!("{why}Connecting to {name}…"));
                    }
                    Sight::Cursor(cursor) => inbox.cursor = cursor,
                    Sight::Line { trip, direct, bits } => {
                        let (frames, packing, unpacking) = std::mem::take(&mut inbox.drawn);
                        let (packing, unpacking) = (packing / frames.max(1), unpacking / frames.max(1));
                        if inbox.waiting.is_some() {
                            let why = inbox.why.clone();
                            inbox.waiting =
                                Some(why.unwrap_or_else(|| t!("Connected, waiting for the picture…").into()));
                        }
                        inbox.line = Some(Line { trip, direct, bits, frames, packing, unpacking });
                    }
                    Sight::Ended(why) => inbox.ended = Some(why),
                    Sight::Displays(all, shown) => inbox.displays = (all, shown),
                    Sight::Copied(text) => inbox.copied = Some(text),
                    Sight::Offered(offer) => inbox.news.push(News::Offered(offer)),
                    // Chưa có hình thì lý do phải nằm yên giữa cửa sổ, đừng trôi mất như lời nhắn thường.
                    Sight::Told(text) if inbox.waiting.is_some() => {
                        inbox.waiting = Some(text.clone());
                        inbox.why = Some(text);
                    }
                    Sight::Told(text) => inbox.news.push(News::Told(text)),
                    Sight::Moving(done, all) => inbox.moving = Some((done, all)),
                    Sight::Moved(done) => {
                        inbox.moving = None;
                        inbox.news.push(News::Moved(done));
                    }
                    Sight::Picture(_) | Sight::Sound(_) => {}
                }
            }
            let _ = bell.try_send(());
            fine
        });
        match started {
            Ok(remote) => self.remote = Some(remote),
            Err(e) => self.ended = Some(e),
        }
        cx.spawn(async move |this, cx| {
            while hear.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.collect(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn habits<'a>(&self, cx: &'a App) -> &'a Habits {
        &cx.global::<Choices>().habits
    }

    pub(super) fn view(&self, cx: &App) -> View {
        cx.global::<Choices>().view(&self.peer.id)
    }

    /// Báo cho máy kia nếu cách xem vừa đổi.
    fn tune(&mut self, cx: &mut Context<Self>) {
        let view = self.view(cx);
        self.muted.store(view.muted, Relaxed);
        let wants = view.wants(self.habits(cx), self.mine);
        if wants != self.wants {
            self.wants.clone_from(&wants);
            self.remote.iter().for_each(|r| r.want(wants.clone()));
        }
    }

    /// Có hay không có lớp vẽ thẳng, theo lựa chọn.
    fn layer_up(&mut self, window: &Window, cx: &App) {
        let want = self.habits(cx).direct;
        let mut layer = self.layer.lock().unwrap_or_else(|e| e.into_inner());
        match (&*layer, want) {
            (None, true) => {
                *layer = Layer::new(window);
                if let (Some(layer), Some(frame)) = (&*layer, &self.frame) {
                    layer.show(frame);
                }
            }
            (Some(old), false) => {
                layer::remove(old);
                *layer = None;
            }
            _ => {}
        }
    }

    /// Hình đang phủ kín, không có gì cần vẽ đè lên.
    fn is_clear(&self) -> bool {
        !(self.panel || self.peek || self.toast.is_some() || self.moving.is_some())
            && self.waiting.is_none()
            && self.ended.is_none()
    }

    /// Lấy phím của macOS đúng lúc đang toàn màn hình, và nhả ngay khi thôi.
    fn guard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let want = self.habits(cx).grab && window.is_fullscreen() && window.is_window_active();
        if want == self.whole.swap(want, Relaxed) {
            return;
        }
        self.grab = None;
        if !want {
            return;
        }
        let (tx, rx) = async_channel::unbounded();
        self.grab = Grab::new(move |caught| {
            let _ = tx.try_send(caught);
        });
        if self.grab.is_none() && cfg!(target_os = "macos") {
            let why = t!("⌘Tab cannot be sent yet: turn on x-agents in System Settings › \
                 Privacy & Security › Accessibility.");
            self.say(why, None, cx);
        }
        cx.spawn(async move |this, cx| {
            while let Ok(caught) = rx.recv().await {
                if this.update(cx, |this, _| this.caught(caught)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn caught(&mut self, caught: Caught) {
        if caught.code == keys::TAB && caught.command && caught.down && !self.switching {
            // ⌘Tab là đổi cửa sổ, bên Windows là Alt+Tab. Giữ Alt tới khi nhả ⌘.
            self.switching = true;
            let shift = self.keys.contains(&keys::SHIFT);
            self.match_held(if shift { vec![keys::ALT, keys::SHIFT] } else { vec![keys::ALT] });
        }
        if caught.down {
            self.tap(caught.code);
        }
    }

    fn collect(&mut self, cx: &mut Context<Self>) {
        let mut inbox = lock(&self.inbox);
        let mut fresh = false;
        if let Some(frame) = inbox.frame.take() {
            fresh = self.frame.as_ref().is_none_or(|old| old.size() != frame.size());
            self.old.extend(self.frame.replace(frame));
        }
        fresh |= (self.cursor, self.line) != (inbox.cursor, inbox.line);
        let ticked = self.line != inbox.line;
        (self.cursor, self.line) = (inbox.cursor, inbox.line);
        let joined = self.waiting.is_some() && inbox.waiting.is_none();
        fresh |= (&self.waiting, &self.ended) != (&inbox.waiting, &inbox.ended);
        (self.waiting, self.ended) = (inbox.waiting.clone(), inbox.ended.clone());
        fresh |= self.displays != inbox.displays || self.moving != inbox.moving;
        self.displays.clone_from(&inbox.displays);
        self.moving = inbox.moving;
        let (copied, news) = (inbox.copied.take(), std::mem::take(&mut inbox.news));
        drop(inbox);
        self.watch_road(ticked, cx);
        fresh |= !news.is_empty();
        if joined {
            // Máy kia có thể vừa khởi động lại, đừng tin nó còn giữ thứ cũ.
            self.shared = None;
            self.share(false, cx);
        }
        if let Some(text) = copied.filter(|_| self.habits(cx).copying.receives()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            self.shared = Some(Copied::Text(text));
        }
        for news in news {
            self.hear(news, cx);
        }
        let direct = self.layer.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if direct && self.is_clear() && !fresh {
            // Hình đã lên màn hình bằng đường riêng, giao diện khỏi vẽ lại.
            self.old.clear();
        } else {
            cx.notify();
        }
    }

    /// Lần nối nào cũng bắt đầu qua trạm, nên vài giây sau vẫn vậy mới đáng nói.
    fn watch_road(&mut self, ticked: bool, cx: &mut Context<Self>) {
        match self.line {
            Some(line) if line.direct => self.detour = 0,
            Some(_) if ticked => self.detour += 1,
            _ => return,
        }
        if self.detour == 8 {
            let text = t!("The two machines have no direct connection and are using a relay, so the \
             picture is blurry and slow. Go to Settings › Remote machines and choose Measure to \
             see why.");
            self.say(text, None, cx);
        }
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        let receives = self.habits(cx).copying.receives();
        match news {
            News::Offered(offer) if !receives => drop(offer),
            // Hình thì lấy về luôn cho giống chép chữ. File có thể rất nặng nên để người dùng quyết.
            News::Offered(offer) if offer.image => {
                self.remote.iter().for_each(|r| r.fetch(offer.clone(), Default::default()));
            }
            News::Offered(offer) => {
                let what = if offer.count > 1 {
                    format!("{}, {} file", offer.name, offer.count)
                } else {
                    offer.name.clone()
                };
                let text = t!("Just copied over there: {what}, {}", weight(offer.bytes));
                self.say(text, Some(Act::Fetch(offer)), cx);
            }
            News::Told(text) => self.say(text, None, cx),
            News::Moved(Ok(Moved::Image(png))) => {
                let image = Image::from_bytes(ImageFormat::Png, png);
                self.shared = Some(Copied::Image(image.id()));
                cx.write_to_clipboard(ClipboardItem::new_image(&image));
            }
            News::Moved(Ok(Moved::Files(all))) => {
                let text = t!("Saved {} items to Downloads.", all.len());
                self.say(text, all.into_iter().next().map(Act::Reveal), cx);
            }
            News::Moved(Ok(sent)) => {
                self.shared = self.leaving.take();
                if std::mem::take(&mut self.paste_after) {
                    self.paste();
                } else if let Moved::FilesSent(count) = sent {
                    self.say(t!("Sent {count} items to the other machine, ready to paste."), None, cx);
                }
            }
            News::Moved(Err(why)) => {
                (self.leaving, self.paste_after) = (None, false);
                self.say(why, None, cx);
            }
        }
    }

    /// Ctrl+V bên máy kia, dù tay người dùng đã rời phím hay chưa.
    fn paste(&mut self) {
        let holding = self.keys.contains(&keys::CTRL);
        if !holding {
            self.send(Input::Key { code: keys::CTRL, down: true });
        }
        self.tap(keys::V);
        if !holding {
            self.send(Input::Key { code: keys::CTRL, down: false });
        }
    }

    fn send(&self, input: Input) {
        self.remote.iter().for_each(|r| r.send(input));
    }

    /// Đưa thứ đang chép bên này sang bên kia, nếu bên đó chưa có. File thì chỉ khi người dùng bấm dán.
    /// `true` là thứ đó còn đang đi, phím dán phải chờ.
    fn share(&mut self, pasting: bool, cx: &mut Context<Self>) -> bool {
        if self.waiting.is_some() || self.ended.is_some() || !self.habits(cx).copying.sends() {
            return false;
        }
        let Some(item) = cx.read_from_clipboard() else { return false };
        let files = item.entries().iter().find_map(|e| match e {
            ClipboardEntry::ExternalPaths(all) if !all.paths().is_empty() => Some(all.paths().to_vec()),
            _ => None,
        });
        let image = item.entries().iter().find_map(|e| match e {
            ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        });
        let text = item.text().filter(|t| !t.is_empty());
        let what = match (&files, &image, &text) {
            (Some(all), ..) => Copied::Files(all.clone()),
            (_, _, Some(text)) => Copied::Text(text.clone()),
            (_, Some(image), _) => Copied::Image(image.id()),
            _ => return false,
        };
        if self.shared.as_ref() == Some(&what) {
            return false;
        }
        if self.leaving.as_ref() == Some(&what) {
            self.paste_after |= pasting;
            return pasting;
        }
        match &what {
            Copied::Text(text) => {
                self.remote.iter().for_each(|r| r.copy(text.clone()));
                self.shared = Some(what);
                return false;
            }
            Copied::Files(_) if !pasting => return false,
            Copied::Files(all) => self.remote.iter().for_each(|r| r.send_files(all.clone())),
            Copied::Image(_) => {
                let Some(image) = image else { return false };
                let making = cx.background_spawn(async move { to_png(image) });
                cx.spawn(async move |this, cx| {
                    let made = making.await;
                    let _ = this.update(cx, |this, cx| match made {
                        Ok(png) => this.remote.iter().for_each(|r| r.send_image(png.clone())),
                        Err(e) => this.hear(News::Moved(Err(e)), cx),
                    });
                })
                .detach();
            }
        }
        self.leaving = Some(what);
        self.paste_after = pasting;
        pasting
    }

    fn key(&mut self, code: u16, down: bool) {
        if down {
            self.keys.insert(code)
        } else {
            self.keys.remove(&code)
        };
        self.send(Input::Key { code, down });
    }

    pub(super) fn tap(&self, code: u16) {
        self.send(Input::Key { code, down: true });
        self.send(Input::Key { code, down: false });
    }

    /// Bấm một tổ hợp rồi nhả hết.
    pub(super) fn chord(&self, codes: &[u16]) {
        codes.iter().for_each(|&code| self.send(Input::Key { code, down: true }));
        codes.iter().rev().for_each(|&code| self.send(Input::Key { code, down: false }));
    }

    fn release(&mut self) {
        self.switching = false;
        for code in std::mem::take(&mut self.keys) {
            self.send(Input::Key { code, down: false });
        }
    }

    /// Cho Ctrl, Alt, Shift, Windows bên kia khớp với những gì đang giữ bên này.
    fn hold(&mut self, modifiers: &Modifiers, cx: &App) {
        self.switching &= modifiers.platform;
        let want = if self.switching {
            let shift = modifiers.shift.then_some(keys::SHIFT);
            [keys::ALT].into_iter().chain(shift).collect()
        } else {
            keys::held(modifiers, self.command(cx))
        };
        self.match_held(want);
    }

    fn match_held(&mut self, want: Vec<u16>) {
        for code in [keys::CTRL, keys::WINDOWS, keys::ALT, keys::SHIFT] {
            let (on, now) = (want.contains(&code), self.keys.contains(&code));
            if on != now {
                self.key(code, on);
            }
        }
    }

    /// Chỉ bàn phím Mac mới phải đổi ⌘ thành Ctrl.
    fn command(&self, cx: &App) -> Command {
        if cfg!(target_os = "macos") { self.habits(cx).command } else { Command::Straight }
    }

    /// Như `hold` nhưng không nhả gì: GPUI báo `!` là một phím không kèm Shift, dù Shift đang được giữ.
    fn hold_more(&mut self, modifiers: &Modifiers, cx: &App) {
        if self.switching {
            return;
        }
        for code in keys::held(modifiers, self.command(cx)) {
            if !self.keys.contains(&code) {
                self.key(code, true);
            }
        }
    }

    fn pressed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if is_full_screen(stroke) {
            return window.toggle_fullscreen();
        }
        if self.panel && stroke.key == "escape" {
            self.panel = false;
            return cx.notify();
        }
        self.hold_more(&stroke.modifiers, cx);
        let pasting = self.keys.contains(&keys::CTRL) && stroke.key == "v" || stroke.key == "insert";
        // Thứ sắp dán phải tới nơi trước phím dán.
        if pasting && self.share(true, cx) {
            return cx.notify();
        }
        let Some(code) = keys::code(&stroke.key) else { return };
        if stroke.modifiers.platform {
            // macOS không báo lúc nhả phím khi còn giữ ⌘, nên nhả luôn.
            self.tap(code);
        } else {
            self.key(code, true);
        }
    }

    fn bar(&self, floating: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let state = match (&self.line, &self.waiting) {
            (Some(line), None) => {
                let (word, tint) = grade(line);
                let open = cx.listener(|this, _, _, cx| {
                    this.panel = !this.panel;
                    cx.notify();
                });
                let hint = t!("Latency and speed are at the bottom of the options panel");
                chip("tinh-trang", "", false)
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .child(dot(tint))
                    .child(word)
                    .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
                    .on_click(open)
                    .into_any_element()
            }
            _ => div().into_any_element(),
        };
        div()
            .flex_none()
            .h(tokens::bar())
            .pl(lights(window))
            .pr_3()
            .flex()
            .items_center()
            .gap_3()
            .bg(tokens::side())
            .border_b_1()
            .border_color(tokens::line())
            .text_size(px(13.))
            .when(floating, |d| d.absolute().top_0().left_0().right_0().occlude())
            .child(div().flex_none().child(self.peer.name.clone()))
            .child(state)
            .child(
                div()
                    .id("nam-man-hinh")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .on_click(|event, window, _| {
                        if event.click_count() == 2 {
                            window.titlebar_double_click();
                        }
                    }),
            )
            .children(self.screens(cx))
            .child(
                quiet_icon_button("tuy-chinh", icon::SLIDERS)
                    .when(self.panel, |d| d.bg(tokens::chosen()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.panel = !this.panel;
                        cx.notify();
                    })),
            )
            .child(
                icon_button("toan-man-hinh", icon::EXPAND, t!("Full screen"))
                    .on_click(|_, window, _| window.toggle_fullscreen()),
            )
    }

    /// Nút chọn màn hình, khi máy kia có nhiều hơn một.
    fn screens(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (all, shown) = &self.displays;
        let one = |(i, display): (usize, &Display)| {
            let main = if display.main { t!(" · main") } else { "" };
            let hint = t!("Screen {}: {} × {}{main}", i + 1, display.width, display.height);
            chip(("chon-man-hinh", i), (i + 1).to_string(), i == *shown)
                .flex_none()
                .text_xs()
                .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into())).into())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(cx, |view| view.display = Some(i))))
        };
        let buttons: Vec<_> = all.iter().enumerate().map(one).collect();
        (all.len() > 1).then(|| div().flex_none().flex().gap_1().children(buttons))
    }

    /// Che lên hình khi chưa có gì để xem hoặc hình đang đứng.
    fn cover(&self, cx: &mut Context<Self>) -> Option<Div> {
        let text = self.ended.clone().or_else(|| self.waiting.clone())?;
        let again = self.ended.is_some().then(|| {
            button("noi-lai", t!("Reconnect"), Some(tokens::accent()))
                .on_click(cx.listener(|this, _, _, cx| this.connect(cx)))
        });
        let says = div()
            .max_w(px(440.))
            .p_5()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .rounded(tokens::radius_large())
            .bg(tokens::panel())
            .text_center()
            .child(text)
            .children(again);
        Some(div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().child(says))
    }

    fn screen(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (this, frame) = (cx.entity(), self.frame.clone());
        let picture = canvas(
            |_, _, _| {},
            move |room, (), window, cx| {
                let Some(frame) = frame else { return };
                let drawn = mouse::contain(room, frame.size());
                this.update(cx, |this, _| this.drawn = drawn);
                let direct = this.read(cx).layer.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let clear = this.read(cx).is_clear();
                if let Some(layer) = &direct {
                    layer.place(drawn, window.viewport_size().height, clear);
                }
                if direct.is_none() || !clear {
                    paint(frame, drawn, window);
                }
            },
        );
        let up = |this: &mut Self, e: &MouseUpEvent| {
            let (at, which) = (mouse::spot(e.position, this.drawn), mouse::button(e.button));
            // Nhả ở đây mà bấm ở chỗ khác, như trên thanh công cụ, thì không liên quan tới máy kia.
            if this.buttons.remove(&which) {
                this.send(Input::Button { which, down: false, at });
            }
        };
        let mut screen = div()
            .id("man-hinh-may-nha")
            .size_full()
            .overflow_hidden()
            .bg(black())
            .cursor(mouse::style(self.cursor))
            .child(picture.size_full())
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                this.send(Input::Move(mouse::spot(e.position, this.drawn)));
                let line = if this.peek { tokens::bar() } else { gpui::px(2.) };
                let peek = window.is_fullscreen() && e.position.y < line;
                if peek != this.peek {
                    this.peek = peek;
                    cx.notify();
                }
            }))
            .on_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                if std::mem::take(&mut this.panel) {
                    return cx.notify();
                }
                this.hold_more(&e.modifiers, cx);
                let (at, which) = (mouse::spot(e.position, this.drawn), mouse::button(e.button));
                this.buttons.insert(which);
                this.send(Input::Button { which, down: true, at });
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let habits = this.habits(cx);
                let speed = habits.wheel as f32 / 100. * if habits.flip { -1. } else { 1. };
                if let Some((x, y)) = this.wheel.turn(e.delta.pixel_delta(gpui::px(20.)), speed) {
                    this.send(Input::Wheel { x, y });
                }
            }));
        for button in MouseButton::all() {
            screen = screen
                .on_mouse_up(button, cx.listener(move |this, e, _, _| up(this, e)))
                .on_mouse_up_out(button, cx.listener(move |this, e, _, _| up(this, e)));
        }
        screen
    }
}

#[cfg(target_os = "macos")]
fn paint(frame: Frame, at: Bounds<Pixels>, window: &mut Window) {
    window.paint_surface(at, frame.0);
}

#[cfg(not(target_os = "macos"))]
fn paint(frame: Frame, at: Bounds<Pixels>, window: &mut Window) {
    let _ = window.paint_image(at, at, Corners::default(), frame.0, 0, false);
}

/// Cỡ màn hình đang chứa cửa sổ, tính bằng điểm ảnh thật.
fn mine(window: &Window, cx: &App) -> Option<(u32, u32)> {
    let room = window.display(cx)?.bounds().size;
    let side = |p: Pixels| (f32::from(p) * window.scale_factor()).round() as u32;
    Some((side(room.width), side(room.height)))
}

pub(super) fn weight(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1e6 => format!("{:.0} KB", (b / 1e3).ceil()),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.1} GB", b / 1e9),
    }
}

/// Mac hay để hình chụp ở dạng TIFF; bên kia chỉ nhận PNG.
pub(crate) fn to_png(image: Image) -> Result<Vec<u8>, String> {
    let kind = match image.format {
        ImageFormat::Png => return Ok(image.bytes),
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Tiff => image::ImageFormat::Tiff,
        _ => return Err(t!("This kind of image cannot be copied to the other machine yet.").into()),
    };
    let mut png = std::io::Cursor::new(Vec::new());
    image::load_from_memory_with_format(&image.bytes, kind)
        .and_then(|picture| picture.write_to(&mut png, image::ImageFormat::Png))
        .map_err(|e| t!("Could not read the copied image: {e}"))?;
    Ok(png.into_inner())
}

/// Phím của chính máy này, không gửi sang bên kia.
fn is_ours(stroke: &Keystroke) -> bool {
    let m = &stroke.modifiers;
    m.platform && !m.control && !m.alt && !m.shift && matches!(stroke.key.as_str(), "q" | "h" | "m" | "`")
}

/// ⌃⌘F, như mọi app khác của Mac; ở máy khác là Ctrl+Alt+Enter, vì F11 còn phải gửi sang bên kia.
fn is_full_screen(stroke: &Keystroke) -> bool {
    let m = &stroke.modifiers;
    if cfg!(target_os = "macos") {
        m.platform && m.control && stroke.key == "f"
    } else {
        m.control && m.alt && stroke.key == "enter"
    }
}

impl Focusable for DeskWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DeskWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(not(target_os = "macos"))]
        for old in self.old.drain(..) {
            let _ = window.drop_image(old.0);
        }
        #[cfg(target_os = "macos")]
        self.old.clear();
        self.guard(window, cx);
        let full = window.is_fullscreen();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens::base())
            .text_color(tokens::text())
            .track_focus(&self.focus)
            // Phím đã bị chặn khỏi phím tắt của app, nên phải nhận ở lượt đi xuống.
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if this.whole.load(Relaxed) || !is_ours(&e.keystroke) {
                    this.pressed(e, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|this, e: &KeyUpEvent, _, _| {
                if let Some(code) = keys::code(&e.keystroke.key).filter(|c| this.keys.contains(c)) {
                    this.key(code, false);
                }
            }))
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, _, cx| {
                this.hold(&e.modifiers, cx);
                if std::mem::replace(&mut this.caps, e.capslock.on) != e.capslock.on {
                    this.tap(keys::CAPS);
                }
            }))
            .children((!full).then(|| self.bar(false, window, cx)))
            .child(div().relative().flex_1().min_h_0().child(self.screen(cx)).children(self.cover(cx)))
            .children((full && (self.peek || self.panel)).then(|| self.bar(true, window, cx)))
            .children(self.panel.then(|| self.render_panel(cx)))
            .children(self.render_toast(self.moving, cx))
    }
}
