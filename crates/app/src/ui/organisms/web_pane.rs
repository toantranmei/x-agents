//! Một trang web. Có plugin Trình duyệt thì mỗi trang là một tab như terminal: hình lấy thẳng từ nó, gõ tiếng Việt ngay
//! trong ô, có menu, tìm, tải file. Chưa có plugin thì khung này xem Chrome mà agent đang lái, qua hình gửi tới.

use super::web_pointer::Pointer;
use crate::ask::ask;
use crate::frames::{self, Line, News, Shown, TILE};
use crate::launcher;
use crate::plugins::{BROWSER, Doing, Plugins};
use crate::root::clean::bytes;
use crate::root::{
    Cancel, Confirm, FindNext, FindPrevious, MenuDown, MenuUp, ScaleDown, ScaleReset, ScaleUp,
};
use crate::ui::atoms::input::Changed;
use crate::ui::atoms::*;
use crate::ui::molecules::{coming_card, find_bar, usage_bar};
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use serde::Deserialize;
use serde_json::json;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::ports::Port;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::web::{
    Action, Aim, Input, Mark, MouseButton as Press, MouseKind, TabMore, WebAsk, WebState, WebTab, Who, marked,
};
use x_agents_lang::t;

/// Việc cần tới menu chung của cửa sổ.
pub enum WebEvent {
    /// Bấm chuột phải trong trang.
    Menu(Menu),
    /// Nút ba chấm.
    More(Point<Pixels>),
    Install,
    /// Đừng mời cài plugin nữa.
    Quiet,
    /// Những chỗ vừa chỉ trên trang, đưa cho agent.
    Tell(String),
    /// Trang ở đây nhưng địa chỉ là `localhost` của máy kia: đưa cổng về rồi mới mở. Trống là mở lại trang cũ.
    Through(Option<String>),
    /// Mở trang này trên máy đang ngồi thay vì máy kia.
    Here(Option<String>),
}

#[derive(Clone, Default)]
pub struct Menu {
    pub at: Point<Pixels>,
    /// Chỗ bấm, theo toạ độ của trang.
    pub spot: (i32, i32),
    pub link: String,
    pub image: String,
    pub text: String,
    pub edit: bool,
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Một trang từng vào.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Seen {
    url: String,
    title: String,
    icon: String,
    /// Lần vào gần nhất, mili giây từ 1970.
    last: u64,
}

impl Seen {
    fn name(&self) -> &str {
        let host = self.url.split("://").last().unwrap_or(&self.url).split('/').next().unwrap_or_default();
        if self.title.is_empty() { host } else { &self.title }
    }
}

/// Hai ngón đang vuốt ngang để lùi hoặc tới.
#[derive(Default)]
struct Swipe {
    /// Đi ngang bao xa: dương là lùi.
    far: f32,
    down: f32,
    /// Trang không cuộn ngang được nữa, nên cú vuốt là để lùi hoặc tới. Trống là đang hỏi.
    free: Option<bool>,
    asked: bool,
}

/// Vuốt quá mức này thì đổi trang.
const SWIPE: f32 = 110.;

struct Find {
    input: Entity<TextInput>,
    count: SharedString,
    _changes: Subscription,
}

/// Câu trang đang hỏi, và ô để trả lời.
struct Answering {
    id: u64,
    focus: FocusHandle,
    /// Đã đưa bàn phím tới thẻ hỏi, để Enter và Esc trả lời được ngay.
    ready: bool,
    first: Entity<TextInput>,
    second: Entity<TextInput>,
}

pub struct WebPane {
    pub focus: FocusHandle,
    client: Arc<Client>,
    /// Trang của khung này; trống là đang xem Chrome của máy.
    page: Option<String>,
    place: PathBuf,
    /// Đã từng thấy trang này đang chạy.
    met: bool,
    /// Lúc xin hình gần nhất, để biết khung nào đang nhận hình từ máy khác.
    pub asked_at: std::time::Instant,
    /// Cho trang trống: server đang chạy ở đây, và những nơi hay vào.
    servers: Vec<Port>,
    /// Trang của dự án khác, cùng máy đó.
    others: Vec<Port>,
    often: Vec<Seen>,
    recent: Vec<Seen>,
    /// Đang mở rộng phần nào của trang trống.
    others_open: bool,
    recent_open: bool,
    greeted: bool,
    line: Option<Line>,
    tiles: Shown,
    _line: Option<Task<()>>,
    cursor: CursorStyle,
    /// Liên kết đang rê chuột tới.
    over: SharedString,
    find: Option<Find>,
    reply: Option<Answering>,
    /// Lời dặn cho chỗ vừa chỉ, và số của chỗ đó.
    noting: Entity<TextInput>,
    noted: u32,
    /// Số lần nối đường hình hỏng liên tiếp.
    tries: u32,
    found: Vec<Seen>,
    chosen: Option<usize>,
    /// File đã xem xong, không hiện nữa.
    put_away: Vec<u64>,
    /// Chỗ bấm gần nhất, để bảng của bộ gõ hiện gần đó.
    clicked: Point<Pixels>,
    /// Chrome ở máy khác thì không ai nhìn cửa sổ của nó, nên chạy ẩn.
    remote: bool,
    /// Đang làm ở máy khác mà trang chạy trên máy này.
    pub through: bool,
    /// Máy có dự án, để hỏi server nào đang chạy ở đó.
    pub there: Option<Arc<Client>>,
    state: WebState,
    frame: Option<Arc<RenderImage>>,
    /// Hình cũ, phải gỡ khỏi bộ nhớ card đồ hoạ.
    old: Vec<Arc<RenderImage>>,
    /// Chỗ hình được vẽ, để đổi toạ độ chuột.
    drawn: Bounds<Pixels>,
    address: Entity<TextInput>,
    typing: bool,
    /// Đã bôi đen địa chỉ từ lúc bấm vào ô; bấm lần nữa thì để người dùng đặt con trỏ.
    picked: bool,
    /// Địa chỉ vừa mở, để còn hiện khi trang hỏng.
    last: String,
    asked: Option<(u32, u32)>,
    /// Cỡ khung vừa đổi, chờ nó đứng yên rồi mới xin hình cỡ mới.
    waiting: Option<(u32, u32)>,
    swipe: Option<Swipe>,
    scrolled: std::time::Instant,
    /// Còn hiện dòng mời cài plugin.
    pub invite: bool,
    /// Còn trang của lần trước chưa mở lại.
    back_to: bool,
    /// Số hình đã nhận, và số thứ tự của hình đang hiện.
    received: u64,
    shown: u64,
    pub visible: bool,
    /// Đang giả lập cỡ màn hình này.
    pub phone: Option<(u32, u32)>,
    error: Option<String>,
    opening: bool,
    held: Option<Press>,
    marked: String,
    last_move: std::time::Instant,
    _changes: Subscription,
    /// Trang xem trước tự tải lại khi file của nó đổi.
    _fresh: Task<()>,
    /// Con trỏ của agent, và nhịp vẽ lại của nó.
    led: std::rc::Rc<std::cell::RefCell<Pointer>>,
    _led: Option<Task<()>>,
    /// Vẽ lại đều khi trang ở máy khác đang tải, để con số chạy.
    _moving: Option<Task<()>>,
    moving_since: std::time::Instant,
}

fn press(button: MouseButton) -> Option<Press> {
    Some(match button {
        MouseButton::Left => Press::Left,
        MouseButton::Middle => Press::Middle,
        MouseButton::Right => Press::Right,
        MouseButton::Navigate(_) => return None,
    })
}

fn bits(m: &Modifiers) -> u8 {
    u8::from(m.alt) | u8::from(m.control) << 1 | u8::from(m.platform) << 2 | u8::from(m.shift) << 3
}

/// Trang không mở được thì Chrome đã tự vẽ trang báo lỗi, không cần nói lại lần nữa.
/// Plugin trình duyệt nói tiếng Anh; những câu người dùng thấy thì dịch ở đây.
fn from_plugin(said: &str) -> &str {
    match said {
        "use your microphone or camera" => t!("use your microphone or camera"),
        "know your location" => t!("know your location"),
        "send notifications" => t!("send notifications"),
        "read your clipboard" => t!("read your clipboard"),
        "open another app" => t!("open another app"),
        "use music devices" => t!("use music devices"),
        "see your screen" => t!("see your screen"),
        "This page keeps crashing" => t!("This page keeps crashing"),
        "the page is waiting for a passkey, a person has to do this" => {
            t!("the page is waiting for a passkey, a person has to do this")
        }
        other => other,
    }
}

fn explain(error: String) -> Option<String> {
    match error.split_once(": net::") {
        Some((_, "ERR_ABORTED")) => Some(t!("This page shows nothing; it may be a download.").into()),
        Some(_) => None,
        None => Some(error),
    }
}

/// JPEG thành hình vẽ được. Chạy ở luồng nền.
fn decode(jpeg: &[u8]) -> Option<Arc<RenderImage>> {
    let mut image = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?.into_rgba8();
    // Card đồ hoạ nhận thứ tự xanh, lục, đỏ.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

thread_local! {
    /// Độ nét của màn hình đang dùng.
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
}

pub fn set_scale(scale: f32) {
    SCALE.set(scale);
}

impl WebPane {
    pub fn new(
        client: Arc<Client>,
        remote: bool,
        page: Option<String>,
        place: PathBuf,
        state: Option<WebState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| TextInput::new(t!("Type an address or search words"), cx).bare());
        let changes = cx.subscribe(&address, |this, input, _: &Changed, cx| {
            let text = input.read(cx).text();
            this.typing = this.url() != text && this.last != text && !this.is_shown(text);
            this.suggest(cx);
        });
        // Đóng tab thì trả lại chỗ trên card đồ hoạ. Lúc này cửa sổ có thể đang vẽ dở, nên chờ nó xong.
        cx.on_release(|this, cx| {
            let old = this.images();
            cx.defer(move |cx| old.into_iter().for_each(|image| cx.drop_image(image, None)));
        })
        .detach();
        let fresh = cx.spawn(async move |this, cx| {
            loop {
                // Sửa ở app khác mà mắt nhìn sang đây là chuyện thường, nên app ở sau cũng không hỏi thưa đi.
                cx.background_executor().timer(Duration::from_millis(1200)).await;
                let looking = this.read_with(cx, |this: &Self, _| {
                    let url = (this.visible && !this.more().asleep).then(|| this.url().to_owned());
                    url.filter(|u| crate::serve::file_of(u).is_some())
                });
                let Ok(looking) = looking else { return };
                if let Some(url) = looking
                    && crate::serve::is_stale(url).await
                    && this.update(cx, |this, cx| this.quietly(Action::Reload, cx)).is_ok()
                {
                    // Đợi nó tải xong đã, kẻo thấy dấu cũ mà tải lại lần nữa.
                    cx.background_executor().timer(Duration::from_millis(1500)).await;
                }
            }
        });
        let asking = client.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(Reply::Web { state }) = ask(&asking, Request::WebStateGet).await {
                let _ = this.update(cx, |this, cx| this.changed(state, cx));
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            client,
            page,
            place,
            met: false,
            asked_at: std::time::Instant::now(),
            servers: Vec::new(),
            others: Vec::new(),
            often: Vec::new(),
            recent: Vec::new(),
            others_open: false,
            recent_open: false,
            greeted: false,
            line: None,
            tiles: Shown::default(),
            _line: None,
            cursor: CursorStyle::Arrow,
            over: SharedString::default(),
            find: None,
            reply: None,
            noting: cx.new(|cx| TextInput::new(t!("What should the agent do here? Enter to save"), cx)),
            noted: 0,
            tries: 0,
            found: Vec::new(),
            chosen: None,
            // File tải từ trước khi mở tab này thì tab khác đã báo rồi.
            put_away: state.iter().flat_map(|s| &s.files).map(|f| f.id).collect(),
            clicked: Point::default(),
            remote,
            through: false,
            there: None,
            state: state.unwrap_or_default(),
            frame: None,
            old: Vec::new(),
            drawn: Bounds::default(),
            address,
            typing: false,
            picked: false,
            last: String::new(),
            asked: None,
            waiting: None,
            swipe: None,
            scrolled: std::time::Instant::now(),
            back_to: false,
            invite: true,
            received: 0,
            shown: 0,
            visible: false,
            phone: None,
            error: None,
            opening: false,
            held: None,
            marked: String::new(),
            last_move: std::time::Instant::now(),
            _changes: changes,
            _fresh: fresh,
            led: Default::default(),
            _led: None,
            _moving: None,
            moving_since: std::time::Instant::now(),
        }
    }

    fn tab(&self) -> Option<&WebTab> {
        match &self.page {
            Some(id) => self.state.tabs.iter().find(|t| t.id == *id),
            None => self.state.tabs.get(self.state.active),
        }
    }

    fn aim(&self) -> Aim {
        Aim { who: Who::Person, tab: self.page.clone(), place: self.place.clone() }
    }

    fn request(&self, action: Action) -> Request {
        Request::Web { action, aim: self.aim() }
    }

    /// Địa chỉ mở được bằng trình duyệt khác. `localhost` của máy khác thì ở đây không mở được.
    pub fn shareable(&self) -> Option<String> {
        let url = self.url();
        let far = self.remote && url.contains("://localhost");
        (url.starts_with("http") && !far).then(|| url.to_owned())
    }

    /// Các trang của Chrome đang xem, đếm từ 1.
    pub fn others(&self) -> Vec<(usize, String)> {
        let name = |t: &WebTab| if t.title.is_empty() { t.url.clone() } else { t.title.clone() };
        self.state.tabs.iter().enumerate().map(|(i, t)| (i + 1, name(t).chars().take(40).collect())).collect()
    }

    /// Việc chặn quảng cáo ở trang này, và số đã chặn.
    pub fn ads(&self) -> (String, u32) {
        self.tab().map(|t| (t.more.ads.clone(), t.more.blocked)).unwrap_or_default()
    }

    pub fn is_hidden(&self) -> bool {
        self.state.hidden
    }

    /// Giả lập cỡ màn hình; trống là theo khung.
    pub fn resize(&mut self, size: Option<(u32, u32)>, cx: &mut Context<Self>) {
        self.phone = size;
        let (width, height) = size.unwrap_or((0, 0));
        self.run(Action::Size { width, height }, cx);
    }

    /// Địa chỉ đang xem; trang trống thì không có gì để hiện.
    fn url(&self) -> &str {
        let url = self.tab().map_or("", |t| t.url.as_str());
        match url {
            "about:blank" => "",
            // Trang báo lỗi của Chrome có địa chỉ riêng, vô nghĩa với người dùng.
            _ if url.starts_with("chrome-error:") => &self.last,
            _ => url,
        }
    }

    /// Là trang của plugin, không phải Chrome của máy.
    pub fn is_own(&self) -> bool {
        self.page.is_some()
    }

    /// Lấy hình thẳng từ plugin: chỉ khi nó chạy trên chính máy này.
    fn is_direct(&self) -> bool {
        !self.remote && self.is_own()
    }

    fn more(&self) -> TabMore {
        self.tab().map(|t| t.more.clone()).unwrap_or_default()
    }

    /// Nối đường hình khi khung đang hiện, bỏ khi khuất.
    fn tend_line(&mut self, cx: &mut Context<Self>) {
        let seen = self.visible && !self.remote && self.tab().is_some();
        let wanted = self.state.frames.clone().filter(|_| seen);
        let Some((frames, page)) = wanted.zip(self.page.clone()) else {
            (self.line, self._line) = (None, None);
            return;
        };
        if self.line.is_some() {
            return;
        }
        let (tx, rx) = async_channel::unbounded();
        match frames::open(&frames, &page, move |news| drop(tx.try_send(news))) {
            Ok(line) => self.line = Some(line),
            Err(e) => {
                // Trình duyệt vừa tắt hay chưa lên hẳn: thử lại chứ đừng báo ngay.
                self.tries += 1;
                if self.tries > 20 {
                    self.error = Some(t!("Could not get the picture: {e}"));
                    return;
                }
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    let _ = this.update(cx, |this, cx| this.tend_line(cx));
                })
                .detach();
                return;
            }
        }
        (self.asked, self.tries) = (None, 0);
        self._line = Some(cx.spawn(async move |this, cx| {
            while let Ok(news) = rx.recv().await {
                if this.update(cx, |this, cx| this.heard(news, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn heard(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Tiles { size, tiles, seq } => {
                self.old.extend(self.tiles.put(size, tiles));
                if let Some(line) = &mut self.line {
                    line.seen(seq);
                }
            }
            News::Said(said) => {
                let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
                if let Some(name) = said["cursor"].as_str() {
                    self.cursor = cursor(name);
                } else if let Some(url) = said["over"].as_str() {
                    self.over = url.to_owned().into();
                } else if let Some(found) = said.get("found") {
                    if let Some(find) = &mut self.find {
                        let of = found["of"].as_u64().unwrap_or(0);
                        find.count = match (found.is_null(), of) {
                            (true, _) => "".into(),
                            (_, 0) => t!("not found").into(),
                            (_, of) => format!("{}/{of}", found["at"].as_u64().unwrap_or(0)).into(),
                        };
                    }
                } else if let Some(menu) = said.get("menu") {
                    let number = |key: &str| menu[key].as_f64().unwrap_or(0.) as i32;
                    let spot = (number("x"), number("y"));
                    let at = self.drawn.origin + point(gpui::px(spot.0 as f32), gpui::px(spot.1 as f32));
                    cx.emit(WebEvent::Menu(Menu {
                        at,
                        spot,
                        link: text(&menu["link"]),
                        image: text(&menu["image"]),
                        text: text(&menu["text"]),
                        edit: menu["edit"] == true,
                    }));
                }
            }
            News::End => {
                (self.line, self._line) = (None, None);
                self.old.extend(self.tiles.clear());
            }
        }
        cx.notify();
    }

    /// Lấy ra mọi hình còn giữ, để gỡ khỏi card đồ hoạ.
    fn images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut all = std::mem::take(&mut self.old);
        all.extend(self.frame.take());
        all.extend(self.tiles.clear());
        all
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        self.chosen = None;
        if !self.typing || !self.is_own() {
            self.found.clear();
            return cx.notify();
        }
        let text = self.address.read(cx).text().trim().to_owned();
        if text.is_empty() {
            self.found.clear();
            return cx.notify();
        }
        let client = self.client.clone();
        let request = self.request(Action::Suggest { text: text.clone() });
        cx.spawn(async move |this, cx| {
            let Ok(Reply::Text { text: found }) = ask(&client, request).await else { return };
            let found: Vec<Seen> = serde_json::from_str(&found).unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                // Gợi ý của chữ cũ tới trễ thì bỏ.
                if this.typing && this.address.read(cx).text().trim() == text {
                    this.found = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn step_found(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.found.len() as isize;
        if len > 0 {
            let at =
                self.chosen.map_or(if by > 0 { 0 } else { len - 1 }, |c| (c as isize + by).rem_euclid(len));
            self.chosen = Some(at as usize);
            cx.notify();
        }
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_own() {
            return;
        }
        if self.find.is_none() {
            let input = cx.new(|cx| TextInput::new(t!("Find in page"), cx).bare());
            let changes = cx.subscribe(&input, |this, _, _: &Changed, cx| this.find_next(false, cx));
            self.find = Some(Find { input, count: "".into(), _changes: changes });
        }
        if let Some(find) = &self.find {
            find.input.clone().update(cx, |i, cx| i.select_all(cx));
            window.focus(&find.input.read(cx).focus.clone(), cx);
        }
        cx.notify();
    }

    fn find_next(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(find) = &self.find {
            let text = find.input.read(cx).text().to_owned();
            self.quietly(Action::Find { text, back }, cx);
        }
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            self.quietly(Action::Find { text: String::new(), back: false }, cx);
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Đưa con trỏ lên thanh địa chỉ, bôi sẵn để gõ đè.
    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picked = true;
        self.address.update(cx, |a, cx| a.select_all(cx));
        window.focus(&self.address.read(cx).focus.clone(), cx);
    }

    pub fn open(&mut self, url: String, cx: &mut Context<Self>) {
        self.last = url.clone();
        self.show_address(&url, cx);
        self.found.clear();
        self.typing = false;
        if self.through && launcher::web_of(&url).is_some() {
            (self.error, self.opening) = (None, true);
            cx.notify();
            return cx.emit(WebEvent::Through(Some(url)));
        }
        self.run(Action::Open { url, new_tab: false, hidden: Some(true) }, cx);
    }

    /// Cổng đã về tới đây: mở trang. Trống là để trình duyệt mở lại trang nó nhớ.
    pub fn go_on(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        if let Some(url) = &url {
            self.last = url.clone();
            self.show_address(url, cx);
        }
        self.run(Action::Open { url: url.unwrap_or_default(), new_tab: false, hidden: Some(true) }, cx);
    }

    /// Đường tới máy kia vừa nối lại. `moved`: cổng ở đây đã đổi số.
    pub fn ready(&mut self, moved: Option<String>, cx: &mut Context<Self>) {
        match moved {
            Some(url) if self.tab().is_some() => self.go_on(Some(url), cx),
            None if !self.more().error.is_empty() => self.quietly(Action::Reload, cx),
            _ => {}
        }
    }

    /// Đường tới trình duyệt bên kia vừa nối lại: xin lại hình.
    pub fn rejoin(&mut self, cx: &mut Context<Self>) {
        (self.asked, self.waiting, self.greeted) = (None, None, false);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(Reply::Web { state }) = ask(&client, Request::WebStateGet).await {
                let _ = this.update(cx, |this, cx| this.changed(state, cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        (self.opening, self.error) = (false, Some(why));
        cx.notify();
    }

    /// Địa chỉ đang mở, hoặc sắp mở.
    pub fn wanted(&self) -> Option<String> {
        let shown = Some(self.url().to_owned()).filter(|u| !u.is_empty() && u != "about:blank");
        shown.or_else(|| Some(self.last.clone()).filter(|l| !l.is_empty()))
    }

    pub fn title(&self) -> String {
        self.tab()
            .map(|t| if t.title.is_empty() { t.url.clone() } else { t.title.clone() })
            .filter(|t| !t.is_empty() && t != "about:blank")
            .or_else(|| self.last.split_once("://").map(|(_, rest)| rest.trim_end_matches('/').to_owned()))
            .unwrap_or_else(|| t!("Browser").into())
    }

    pub fn changed(&mut self, state: WebState, cx: &mut Context<Self>) {
        let before = self.url().to_owned();
        self.state = state;
        self.met |= self.tab().is_some();
        // Đã sang trang khác thì lỗi của trang trước không còn đúng.
        if self.url() != before && !self.opening {
            self.error = None;
        }
        self.back_to &= self.tab().is_none();
        if !self.typing && !self.back_to {
            let url = self.url().to_owned();
            self.show_address(&url, cx);
        }
        if !self.state.running {
            self.old.extend(self.frame.take());
            self.old.extend(self.tiles.clear());
        }
        // Trang đã ngủ thì hình cũ của nó cũng nhả luôn.
        if !self.visible && (!self.state.running || self.more().asleep) {
            let old = self.images();
            cx.defer(move |cx| old.into_iter().for_each(|image| cx.drop_image(image, None)));
        }
        let asking = self.asking().map(|a| (a.id, a.value.clone()));
        if self.reply.as_ref().map(|r| r.id) != asking.as_ref().map(|a| a.0) {
            self.reply = asking.map(|(id, value)| {
                let first = cx.new(|cx| TextInput::new("", cx));
                first.update(cx, |i, cx| i.set(&value, cx));
                Answering {
                    id,
                    focus: cx.focus_handle(),
                    ready: false,
                    first,
                    second: cx.new(|cx| TextInput::new(t!("Password"), cx).hidden()),
                }
            });
        }
        self.tend_line(cx);
        self.greet(cx);
        self.watch_moving(cx);
        self.follow_agent(cx);
        cx.notify();
    }

    /// Agent vừa bắt đầu, vừa trỏ sang chỗ khác, hay vừa thôi lái trang này.
    fn follow_agent(&mut self, cx: &mut Context<Self>) {
        let drive = self.tab().and_then(|t| t.drive.clone());
        let new = self.led.borrow_mut().told(drive.as_ref(), std::time::Instant::now());
        // Báo là có người đang nhìn, để lần sau agent chờ con trỏ bay tới rồi mới bấm. Bạn đang ở app khác thì đừng
        // bắt agent chờ.
        if new.is_some() {
            // Đang nghỉ giữa hai nhịp thưa: bỏ nhịp đó, bay ngay.
            self._led = None;
        }
        if let Some(n) = new.filter(|_| self.visible && cx.active_window().is_some()) {
            self.client.call_then(Request::WebSaw { n }, |_| {});
        }
        if self._led.is_some() || self.led.borrow().beat(std::time::Instant::now()).is_none() {
            return;
        }
        self._led = Some(cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, cx| {
                    let beat = this.led.borrow().beat(std::time::Instant::now());
                    if beat.is_none() {
                        this._led = None;
                    }
                    // Tab đang khuất thì không vẽ. App nằm sau app khác thì có khi vẫn thấy: vẽ thưa đi.
                    if this.visible || beat.is_none() {
                        cx.notify();
                    }
                    let rare = !this.visible || cx.active_window().is_none();
                    let calm = Duration::from_millis(80);
                    beat.map(|b| if rare && b >= calm { calm * 4 } else { b })
                });
                let Ok(Some(wait)) = next else { return };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// Trang xem trước từ máy khác còn đang tải: đã về bao nhiêu trên cả thảy bao nhiêu byte.
    fn moving(&self) -> Option<(u64, u64)> {
        let loading = self.opening || self.tab().is_some_and(|t| t.loading);
        crate::serve::moved(&self.wanted().filter(|_| loading && self.visible)?)
    }

    fn watch_moving(&mut self, cx: &mut Context<Self>) {
        if self._moving.is_some() || self.moving().is_none() {
            return;
        }
        self.moving_since = std::time::Instant::now();
        self._moving = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let going = this.update(cx, |this, cx| {
                    cx.notify();
                    if this.moving().is_none() {
                        this._moving = None;
                    }
                    this._moving.is_some()
                });
                if !going.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// Trang người dùng đang xem, để lần sau mở lại đúng nó. Trang riêng của Chrome thì không nhớ.
    pub fn at_page(&self) -> Option<&str> {
        Some(self.url()).filter(|u| u.contains("://") && !u.starts_with("chrome"))
    }

    /// Lần trước tắt app khi đang xem trang này. Khung hiện ra thì mở lại.
    pub fn remember(&mut self, url: String, cx: &mut Context<Self>) {
        self.show_address(&url, cx);
        self.last = url;
        self.back_to = true;
    }

    pub fn is_opening(&self) -> bool {
        self.opening
    }

    /// File xem trước thì hiện đường dẫn của nó: địa chỉ thật chỉ là một dãy mã.
    fn show_address(&mut self, url: &str, cx: &mut Context<Self>) {
        let file = crate::serve::file_of(url);
        self.address.update(cx, |a, cx| a.set(file.as_deref().unwrap_or(url), cx));
    }

    /// Chữ này là đường dẫn của file đang xem.
    fn is_shown(&self, text: &str) -> bool {
        [self.url(), &self.last].iter().any(|u| crate::serve::file_of(u).is_some_and(|f| f == text))
    }

    fn is_blank(&self) -> bool {
        self.is_own() && self.url().is_empty() && self.last.is_empty()
    }

    /// Trang trống thì hỏi sẵn những gì có thể mở.
    fn greet(&mut self, cx: &mut Context<Self>) {
        if !self.visible || !self.is_blank() || std::mem::replace(&mut self.greeted, true) {
            return;
        }
        let client = self.client.clone();
        let there = self.there.clone().unwrap_or_else(|| client.clone());
        let ports = Request::Ports { place: self.place.clone() };
        cx.spawn(async move |this, cx| {
            if let Ok(Reply::Ports { ports }) = ask(&there, ports).await {
                let _ = this.update(cx, |this, cx| {
                    (this.servers, this.others) = ports.into_iter().partition(|p| p.here);
                    cx.notify();
                });
            }
        })
        .detach();
        let often = self.request(Action::Suggest { text: String::new() });
        let recent = self.request(Action::History { most: 100 });
        cx.spawn(async move |this, cx| {
            let read = |r| match r {
                Ok(Reply::Text { text }) => serde_json::from_str::<Vec<Seen>>(&text).ok(),
                _ => None,
            };
            let often = read(ask(&client, often).await);
            let recent = read(ask(&client, recent).await);
            let _ = this.update(cx, |this, cx| {
                // Trình duyệt còn đang mở lên: hỏi lại khi có tin của nó.
                this.greeted &= often.is_some();
                this.often = often.unwrap_or_default();
                // Bản plugin cũ chưa biết kể lại.
                this.recent = recent.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// Hình mới từ Chrome. Giải nén ở luồng nền, nên hình sau có thể xong trước; khi đó hình trước bị bỏ.
    /// Hình nào cũng phải báo nhận, kể cả hình hỏng, nếu không Chrome sẽ ngừng gửi.
    pub fn receive(&mut self, jpeg: Vec<u8>, cx: &mut Context<Self>) {
        self.received += 1;
        let mine = self.received;
        let decoding = cx.background_spawn(async move { decode(&jpeg) });
        cx.spawn(async move |this, cx| {
            let frame = decoding.await;
            let _ = this.update(cx, |this, cx| {
                this.client.call_then(Request::WebSeen, |_| {});
                if let Some(frame) = frame.filter(|_| mine > this.shown) {
                    this.shown = mine;
                    this.old.extend(this.frame.replace(frame));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.asked = None;
            if !visible {
                // Không ai xem thì không gửi, đỡ tốn mạng và CPU.
                if !self.is_direct() {
                    self.client.call_then(Request::WebUnwatch { tab: self.page.clone() }, |_| {});
                }
            } else if self.tab().is_none() {
                self.wake(cx);
            }
            self.greeted = false;
            self.tend_line(cx);
            self.greet(cx);
            cx.notify();
        }
    }

    /// Việc không có gì để chờ, lỗi cũng không cần nói.
    pub fn quietly(&self, action: Action, _: &mut Context<Self>) {
        self.client.call_then(self.request(action), |_| {});
    }

    /// Khung vừa hiện mà trang chưa có thì mở luôn: trình duyệt nhớ những tab lần trước.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        if self.visible && std::mem::take(&mut self.back_to) && !self.is_own() {
            return self.open(self.last.clone(), cx);
        }
        if self.visible && !self.opening && self.is_own() && self.through {
            self.opening = true;
            return cx.emit(WebEvent::Through(None));
        }
        if self.visible && !self.opening && self.is_own() {
            self.run(Action::Open { url: String::new(), new_tab: false, hidden: Some(true) }, cx);
        }
    }

    pub fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        self.error = None;
        self.opening = matches!(action, Action::Open { .. });
        if self.opening && !self.state.running && !self.is_own() {
            // Chrome chỉ nhận độ nét lúc mở lên, nên phải nói trước là màn hình này nét bao nhiêu.
            let scale = SCALE.get();
            self.ask_size(((1280. * scale) as u32, (800. * scale) as u32), scale);
            self.asked = None;
        }
        let client = self.client.clone();
        let request = self.request(action);
        cx.spawn(async move |this, cx| {
            let result = ask(&client, request).await;
            let _ = this.update(cx, |this, cx| {
                (this.opening, this.error) = (false, result.err().and_then(explain));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Mở bằng Chrome bạn dùng hằng ngày, có sẵn đăng nhập và không bị coi là máy.
    pub fn open_outside(&mut self, url: String, cx: &mut Context<Self>) {
        let opening = cx.background_spawn(async move { launcher::open_chrome(Some(&url)) });
        cx.spawn(async move |this, cx| {
            let result = opening.await;
            let _ = this.update(cx, |this, cx| {
                this.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.chosen.and_then(|i| self.found.get(i)).map(|s| s.url.clone());
        self.found.clear();
        self.chosen = None;
        if picked.is_none() && self.is_shown(self.address.read(cx).text()) {
            window.focus(&self.focus, cx);
            return self.open(self.wanted().unwrap_or_default(), cx);
        }
        let mut url = picked.unwrap_or_else(|| launcher::address(self.address.read(cx).text()));
        if let Some(words) = url.strip_prefix(launcher::SEARCH).filter(|_| !self.is_own()) {
            url = format!("{}{words}", launcher::CALM_SEARCH);
        }
        window.focus(&self.focus, cx);
        self.open(url, cx);
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if self.is_direct() {
            // Cùng một bảng nhớ tạm, nên dán được cả ảnh và chữ có định dạng.
            return self.quietly(Action::Edit { what: "paste".into() }, cx);
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.send(Input::Text { text });
        }
    }

    /// Chép phần đang bôi đen của trang vào clipboard máy này, dù Chrome chạy ở đâu.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if self.is_direct() {
            return self.quietly(Action::Edit { what: "copy".into() }, cx);
        }
        let client = self.client.clone();
        let code = "(() => { const a = document.activeElement; const s = String(getSelection()); \
                    return s || (a && a.value && a.type !== 'password' ? a.value.slice(a.selectionStart, a.selectionEnd) : '') })()";
        let request = self.request(Action::Eval { code: code.into(), seconds: None });
        cx.spawn(async move |_, cx| {
            if let Ok(Reply::Text { text }) = ask(&client, request).await
                && !text.is_empty()
            {
                cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
            }
        })
        .detach();
    }

    fn send(&self, input: Input) {
        self.client.call_then(Request::WebInput { input, tab: self.page.clone() }, |_| {});
    }

    fn at(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let b = self.drawn;
        if b.size.width <= gpui::px(0.) || b.size.height <= gpui::px(0.) {
            return None;
        }
        let (x, y) = ((position.x - b.left()) / b.size.width, (position.y - b.top()) / b.size.height);
        Some((x.clamp(0., 1.), y.clamp(0., 1.)))
    }

    fn mouse(&mut self, kind: MouseKind, position: Point<Pixels>, clicks: usize, m: &Modifiers) {
        let Some((x, y)) = self.at(position) else { return };
        let button = self.held.unwrap_or(Press::None);
        self.send(Input::Mouse { kind, x, y, button, clicks: clicks as u32, modifiers: bits(m) });
    }

    /// Vuốt hai ngón ngang. Trang còn cuộn ngang được thì cú vuốt là của trang.
    fn swiped(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let by = match e.delta {
            ScrollDelta::Pixels(by) => by,
            // Windows báo bàn rê như bánh lăn. Giữ Shift mà lăn thì là cuộn ngang, không phải vuốt.
            ScrollDelta::Lines(_) if cfg!(windows) && !e.modifiers.shift => {
                e.delta.pixel_delta(gpui::px(40.))
            }
            ScrollDelta::Lines(_) => return,
        };
        let idle = std::mem::replace(&mut self.scrolled, std::time::Instant::now()).elapsed();
        if e.touch_phase == TouchPhase::Started || idle > Duration::from_millis(250) {
            self.swipe = Some(Swipe::default());
        }
        let Some((x, y)) = self.at(e.position) else { return };
        let Some(swipe) = &mut self.swipe else { return };
        swipe.far += f32::from(by.x);
        swipe.down += f32::from(by.y).abs();
        if swipe.down > swipe.far.abs() && swipe.down > 12. {
            self.swipe = None;
            return cx.notify();
        }
        let (far, free) = (swipe.far, swipe.free == Some(true));
        let there = if far > 0. { self.more().back } else { self.more().forward };
        // Mac báo lúc nhấc tay; nơi khác thì đủ xa là đi.
        let lifted = e.touch_phase == TouchPhase::Ended;
        if lifted || !cfg!(target_os = "macos") && free && far.abs() > SWIPE {
            self.swipe = None;
            if free && there && far.abs() > SWIPE {
                self.run(if far > 0. { Action::Back } else { Action::Forward }, cx);
            }
            return cx.notify();
        }
        if free {
            return cx.notify();
        }
        let Some(swipe) = self.swipe.as_mut().filter(|s| there && far.abs() > 6. && !s.asked) else { return };
        swipe.asked = true;
        let left = far > 0.;
        let code = format!(
            "(() => {{ let e = document.elementFromPoint(innerWidth * {x}, innerHeight * {y}); \
             for (; e; e = e.parentElement) {{ const s = getComputedStyle(e), root = e === document.scrollingElement; \
             if (s.overscrollBehaviorX !== 'auto') return true; \
             if (e.scrollWidth <= e.clientWidth + 1 || !(root || /auto|scroll/.test(s.overflowX))) continue; \
             if ({left} ? e.scrollLeft > 0 : e.scrollLeft + e.clientWidth < e.scrollWidth - 1) return true }} \
             return false }})()"
        );
        let (client, request) = (self.client.clone(), self.request(Action::Eval { code, seconds: None }));
        cx.spawn(async move |this, cx| {
            let taken =
                !matches!(ask(&client, request).await, Ok(Reply::Text { text }) if text.trim() == "false");
            let _ = this.update(cx, |this, _| {
                if let Some(swipe) = &mut this.swipe {
                    swipe.free = Some(!taken);
                }
            });
        })
        .detach();
    }

    /// Mũi tên hiện dần ở mép khi vuốt.
    fn swipe_mark(&self) -> Option<Div> {
        let far = self.swipe.as_ref().filter(|s| s.free == Some(true)).map(|s| s.far)?;
        let part = (far.abs() / SWIPE).min(1.);
        let mark = div()
            .size(px(36.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if part >= 1. { tokens::accent() } else { tokens::panel() })
            .border_1()
            .border_color(tokens::line())
            .opacity(0.3 + 0.7 * part)
            .child(glyph(
                if far > 0. { icon::BACK } else { icon::CHEVRON },
                if part >= 1. { tokens::side() } else { tokens::text() },
            ));
        let edge = px(4. + 14. * part);
        let bar = div().absolute().top_0().bottom_0().flex().items_center().child(mark);
        Some(if far > 0. { bar.left(edge) } else { bar.right(edge) })
    }

    /// Phím của trình duyệt, không gửi vào trang.
    fn own_key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let main = m.secondary(cx);
        let plain = main && !m.alt && !m.shift;
        let action = match k.key.as_str() {
            "l" if plain => {
                self.focus_address(window, cx);
                return true;
            }
            "f" if plain => {
                self.open_find(window, cx);
                return true;
            }
            "r" if main && !m.alt => Action::Reload,
            "[" if mac && plain => Action::Back,
            "]" if mac && plain => Action::Forward,
            "left" if !mac && m.alt && !m.control => Action::Back,
            "right" if !mac && m.alt && !m.control => Action::Forward,
            "f12" => Action::Inspect { at: None },
            "i" if mac && m.platform && m.alt => Action::Inspect { at: None },
            _ => return false,
        };
        self.run(action, cx);
        true
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if self.is_own() && self.own_key(k, window, cx) {
            return cx.stop_propagation();
        }
        let named = match k.key.as_str() {
            "enter" => "Enter",
            "tab" => "Tab",
            "escape" => "Escape",
            "backspace" => "Backspace",
            "delete" => "Delete",
            "left" => "ArrowLeft",
            "right" => "ArrowRight",
            "up" => "ArrowUp",
            "down" => "ArrowDown",
            "home" => "Home",
            "end" => "End",
            "pageup" => "PageUp",
            "pagedown" => "PageDown",
            _ => "",
        };
        let command = k.modifiers.control || k.modifiers.platform;
        // Chữ thường đi qua bộ gõ, để tiếng Việt ghép đúng rồi mới gửi.
        let key = match (named, command) {
            ("", false) => return,
            ("", true) if k.key.chars().count() == 1 => k.key.clone(),
            ("", true) => return,
            (name, _) => name.to_owned(),
        };
        if !self.marked.is_empty() {
            return;
        }
        cx.stop_propagation();
        for down in [true, false] {
            self.send(Input::Key { down, key: key.clone(), modifiers: bits(&k.modifiers) });
        }
    }

    /// Xin hình đúng cỡ khung, không lớn hơn: đỡ băng thông mà vẫn nét.
    fn fit(&mut self, size: Size<Pixels>, scale: f32, cx: &mut Context<Self>) {
        let want = ((f32::from(size.width) * scale) as u32, (f32::from(size.height) * scale) as u32);
        // Kéo vạch chia thì cỡ đổi liên tục: chỉ xin lại khi lệch đáng kể.
        let direct = self.is_direct();
        if direct && self.line.is_none() {
            return;
        }
        if want.0 < 50 || self.asked == Some(want) {
            self.waiting = None;
            return;
        }
        // Phải đúng từng điểm mới nét. Nhưng hình gửi tới thì mỗi lần đổi cỡ là một lần bắt đầu lại, nên đang kéo
        // vạch chia thì chờ thả tay đã.
        if !direct && self.asked.is_some() {
            if self.waiting.replace(want) != Some(want) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(140)).await;
                    let _ = this.update(cx, |this, _| {
                        if this.waiting == Some(want) {
                            this.waiting = None;
                            this.ask_size(want, scale);
                        }
                    });
                })
                .detach();
            }
            return;
        }
        self.ask_size(want, scale);
    }

    fn ask_size(&mut self, want: (u32, u32), scale: f32) {
        let direct = self.is_direct();
        self.asked = Some(want);
        self.asked_at = std::time::Instant::now();
        let (width, height, tab) = (want.0, want.1, self.page.clone());
        let request = match tab {
            Some(tab) if direct => Request::WebSize { tab, width, height, scale },
            tab => Request::WebWatch { width, height, scale, tab },
        };
        self.client.call_then(request, |_| {});
    }

    // ── Chỉ cho agent ──

    fn mark(&self, args: serde_json::Value, cx: &mut Context<Self>) {
        self.quietly(Action::Do { what: "mark".into(), args }, cx);
    }

    fn point(&mut self, tool: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.mark(json!({ "do": "tool", "tool": tool }), cx);
        window.focus(&self.focus, cx);
    }

    /// Ghi lời dặn đang gõ vào chỗ vừa chỉ.
    fn keep_note(&mut self, cx: &mut Context<Self>) {
        let text = self.noting.read(cx).text().trim().to_owned();
        if self.noted > 0 && !text.is_empty() {
            self.mark(json!({ "do": "note", "n": self.noted, "text": text }), cx);
        }
    }

    /// Những chỗ đã chỉ, kèm lời dặn còn đang gõ dở.
    fn told(&self, cx: &App) -> String {
        let mut marks = self.more().marks;
        let text = self.noting.read(cx).text().trim().to_owned();
        if let Some(last) = marks.iter_mut().find(|m| m.n == self.noted && !text.is_empty()) {
            last.note = text;
        }
        marked(self.url(), &marks)
    }

    fn done_pointing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mark(json!({ "do": "clear" }), cx);
        self.point("", window, cx);
        self.noted = 0;
        self.noting.update(cx, |i, cx| i.set("", cx));
    }

    /// Bảng nhỏ dưới trang khi đang chỉ.
    fn pointing(&self, cx: &mut Context<Self>) -> Option<Div> {
        let more = self.more();
        if more.tool.is_empty() && more.marks.is_empty() {
            return None;
        }
        let drawing = more.tool == "ve";
        let tool = |id: &'static str, name: &'static str, on: bool, args: serde_json::Value| {
            chip(id, name, on).on_click(cx.listener(move |this, _, window, cx| {
                this.mark(args.clone(), cx);
                window.focus(&this.focus, cx);
            }))
        };
        let pick = |t: &str| json!({ "do": "tool", "tool": t });
        let shape = |s: &str| json!({ "do": "shape", "shape": s });
        let many = more.marks.len();
        let row = || div().flex().items_center().gap_1p5();
        let line = |m: &Mark| {
            let n = m.n;
            let said = if m.note.is_empty() { m.label.clone() } else { m.note.clone() };
            row()
                .child(strong(format!("{n}")).text_color(tokens::accent()).flex_none())
                .child(div().flex_1().min_w_0().truncate().child(said))
                .child(quiet_icon_button(format!("bo-chi-{n}"), icon::CLOSE).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if this.noted == n {
                            this.noted = 0;
                            this.noting.update(cx, |i, cx| i.set("", cx));
                        }
                        this.mark(json!({ "do": "drop", "n": n }), cx);
                    },
                )))
        };
        let hint = match (drawing, many) {
            (true, _) => t!("Draw on the page, then press Finish drawing."),
            (_, 0) => t!("Click the part you want to point out. Esc to cancel."),
            _ => "",
        };
        Some(
            div().absolute().bottom(px(12.)).left_0().right_0().flex().justify_center().child(
                div()
                    .w(px(480.))
                    .max_w(relative(0.94))
                    .p_2p5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .map(floating)
                    .key_context("Address")
                    .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                        this.keep_note(cx);
                        window.focus(&this.focus, cx);
                    }))
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| this.point("", window, cx)))
                    .when(!hint.is_empty(), |d| d.child(note(hint).text_xs()))
                    .when(many > 0, |d| {
                        let lines = div().id("cho-chi").max_h(px(130.)).overflow_y_scroll();
                        d.child(lines.children(more.marks.iter().map(line)))
                    })
                    .when(self.noted > 0 && many > 0 && !drawing, |d| d.child(self.noting.clone()))
                    .child(
                        row()
                            .child(tool("chi-chon", t!("Choose"), more.tool == "chon", pick("chon")))
                            .child(tool("chi-ve", t!("Draw"), drawing, pick("ve")))
                            .when(drawing, |d| {
                                d.child(div().w(px(1.)).h(px(16.)).bg(tokens::line()))
                                    .child(tool("ve-but", t!("Pen"), more.shape == "but", shape("but")))
                                    .child(tool(
                                        "ve-khung",
                                        t!("Panes"),
                                        more.shape == "khung",
                                        shape("khung"),
                                    ))
                                    .child(tool(
                                        "ve-ten",
                                        t!("Arrow"),
                                        more.shape == "mui-ten",
                                        shape("mui-ten"),
                                    ))
                                    .child(tool("ve-lui", t!("Undo"), false, json!({ "do": "undo" })))
                            })
                            .child(div().flex_1())
                            .when(drawing, |d| {
                                d.child(
                                    button("ve-xong", t!("Finish drawing"), Some(tokens::accent())).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.mark(json!({ "do": "drawing" }), cx);
                                        }),
                                    ),
                                )
                            })
                            .when(!drawing && many > 0, |d| {
                                d.child(button("chi-chep", t!("Copy"), None).on_click(cx.listener(
                                    |this, _, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(this.told(cx)));
                                        this.done_pointing(window, cx);
                                    },
                                )))
                                .child(
                                    button("chi-gui", t!("Give to the agent"), Some(tokens::accent()))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            let text = this.told(cx);
                                            this.done_pointing(window, cx);
                                            cx.emit(WebEvent::Tell(text));
                                        })),
                                )
                            })
                            .child(
                                quiet_icon_button("thoi-chi", icon::CLOSE).on_click(
                                    cx.listener(|this, _, window, cx| this.done_pointing(window, cx)),
                                ),
                            ),
                    ),
            ),
        )
    }

    /// Cài thẳng từ đây, và cho thấy đã tải tới đâu.
    fn install_button(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(progress) = super::plugins::plugin_progress(BROWSER, cx) {
            return progress;
        }
        let own = cx.global::<Plugins>();
        let size = own.offers.iter().find(|o| o.id == BROWSER).map(|o| own.to_fetch(o)).filter(|b| *b > 0);
        let text = match own.doing.get(BROWSER) {
            Some(Doing::Failed(_)) => t!("Try installing again").to_owned(),
            _ => match size {
                Some(size) => t!("Install the X Agents browser ({})", bytes(size)),
                None => t!("Install the X Agents browser").into(),
            },
        };
        button("cai-plugin", text, Some(tokens::accent()))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(WebEvent::Install)))
            .into_any_element()
    }

    /// Đang xem Chrome qua hình: nói rõ, và mời dùng trình duyệt của x-agents.
    fn invitation(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.is_own() || self.remote || !self.invite || !self.state.running {
            return None;
        }
        let about =
            t!("This is a live picture of Chrome. The X Agents browser is sharper and keeps your sign-ins.");
        Some(
            div()
                .flex_none()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(tokens::line())
                .bg(tokens::panel())
                .child(note(about).text_xs().flex_1().min_w_0())
                .child(div().flex_none().child(self.install_button(cx)))
                .child(quiet_icon_button("thoi-moi", icon::CLOSE).on_click(cx.listener(|this, _, _, cx| {
                    this.invite = false;
                    cx.emit(WebEvent::Quiet);
                    cx.notify();
                }))),
        )
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let tool = |id: &'static str, name, hint: &'static str| icon_button(id, name, hint).size(px(26.));
        let loading = self.opening || self.tab().is_some_and(|t| t.loading);
        let (own, more) = (self.is_own(), self.more());
        // Không có trang để tới thì nút không bấm được, như mọi trình duyệt.
        let way =
            |id: &'static str, name, hint: &'static str, on: bool, to: Action, cx: &mut Context<Self>| {
                match on {
                    true => tool(id, name, hint)
                        .on_click(cx.listener(move |this, _, _, cx| this.run(to.clone(), cx))),
                    false => div()
                        .id(id)
                        .size(px(26.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph(name, tokens::dim().opacity(0.4))),
                }
            };
        div()
            .flex_none()
            .h(px(38.))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(tokens::line())
            .child(way("lui", icon::BACK, t!("Back"), more.back, Action::Back, cx))
            .child(way("toi", icon::CHEVRON, t!("Forward"), more.forward, Action::Forward, cx))
            .child(match loading && own {
                true => tool("dung", icon::CLOSE, t!("Stop loading"))
                    .on_click(cx.listener(|this, _, _, cx| this.quietly(Action::Stop, cx))),
                false => tool("tai-lai", icon::RELOAD, t!("Reload"))
                    .on_click(cx.listener(|this, _, _, cx| this.run(Action::Reload, cx))),
            })
            .child(
                div()
                    .id("dia-chi")
                    .key_context("Address")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !std::mem::replace(&mut this.picked, true) {
                            this.address.update(cx, |a, cx| a.select_all(cx));
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Confirm, window, cx| this.go(window, cx)))
                    .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step_found(1, cx)))
                    .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step_found(-1, cx)))
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                        this.typing = false;
                        this.found.clear();
                        let url = this.url().to_owned();
                        this.show_address(&url, cx);
                        window.focus(&this.focus, cx);
                    }))
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .px_2p5()
                    .flex()
                    .items_center()
                    .rounded(tokens::radius())
                    .bg(tokens::field())
                    .border_1()
                    .border_color(tokens::field_line())
                    .child(div().flex_1().min_w_0().child(self.address.clone()))
                    .when(own && more.zoom > 0. && (more.zoom - 1.).abs() > 0.01, |d| {
                        d.child(
                            chip("co-chu", format!("{:.0}%", more.zoom * 100.), true)
                                .text_xs()
                                .flex_none()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.quietly(Action::Zoom { by: 0 }, cx);
                                })),
                        )
                    })
                    .when(loading && !own, |d| d.child(note(t!("loading…")).text_xs().flex_none())),
            )
            .when(own && (more.led || more.mine), |d| {
                let (mine, busy) = (more.mine, more.agent);
                let hint = match (mine, busy) {
                    (true, _) => t!("You are in control. Click to give this page back to the agent"),
                    (_, true) => t!("The agent is in control. Click to take over; it will stop on this page"),
                    _ => t!("The agent uses this page. Click to take control; it will leave \
                     this page alone"),
                };
                d.child(
                    icon_button("gianh-quyen", icon::HAND, hint)
                        .size(px(26.))
                        .when(mine, |d| d.bg(tokens::chosen()).border_1().border_color(tokens::accent()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mark(json!({ "do": "mine", "on": !mine }), cx);
                        })),
                )
            })
            .when(own && self.url().starts_with("http"), |d| {
                let on = !more.tool.is_empty();
                d.child(
                    icon_button(
                        "chi-agent",
                        icon::POINT,
                        t!("Show the agent: pick a part of the page, add notes, draw"),
                    )
                    .size(px(26.))
                    .when(on, |d| d.bg(tokens::chosen()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.point(if on { "" } else { "chon" }, window, cx);
                    })),
                )
            })
            .child(
                quiet_icon_button("them-nua", icon::MORE)
                    .size(px(26.))
                    .on_click(cx.listener(|_, e: &ClickEvent, _, cx| cx.emit(WebEvent::More(e.position())))),
            )
    }

    /// Câu trang này đang hỏi.
    fn asking(&self) -> Option<&WebAsk> {
        self.state.asks.iter().find(|a| Some(&a.tab) == self.page.as_ref())
    }

    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(reply) = &self.reply else { return };
        let words = |i: &Entity<TextInput>| i.read(cx).text().to_owned();
        let kind = self.asking().map(|a| a.kind.clone()).unwrap_or_default();
        let text = match kind.as_str() {
            "prompt" => Some(words(&reply.first)),
            "mat-khau" => Some(format!("{}\n{}", words(&reply.first), words(&reply.second))),
            _ => None,
        };
        let id = reply.id;
        self.quietly(Action::Answer { id: Some(id), yes, text }, cx);
    }

    fn ask_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (ask, reply) = (self.asking()?, self.reply.as_ref()?);
        let from = if ask.from.is_empty() { self.url() } else { &ask.from };
        let host = from.split("://").last().unwrap_or(from).split('/').next().unwrap_or(from).to_owned();
        let (title, yes, no) = match ask.kind.as_str() {
            "alert" => (t!("{host} says"), t!("Got it"), None),
            "beforeunload" => (t!("Leave this page?").into(), t!("Leave"), Some(t!("Stay"))),
            "quyen" => (t!("{host} wants to {}", from_plugin(&ask.text)), t!("Allow"), Some(t!("Not now"))),
            "chung-chi" => (
                t!("The certificate of {host} cannot be trusted"),
                t!("Open anyway"),
                Some(t!("Back to app")),
            ),
            "mat-khau" => (t!("{host} asks you to sign in"), t!("Sign in"), Some(t!("Never mind"))),
            _ => (t!("{host} asks"), t!("OK"), Some(t!("Cancel"))),
        };
        let body = match ask.kind.as_str() {
            "quyen" => String::new(),
            "beforeunload" => t!("What you just entered may not be saved.").into(),
            _ => ask.text.clone(),
        };
        Some(
            div().absolute().top(px(10.)).left_0().right_0().flex().justify_center().child(
                div()
                    .w(px(400.))
                    .max_w(relative(0.94))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(floating)
                    .key_context("Address")
                    .track_focus(&reply.focus)
                    .on_action(cx.listener(|this, _: &Confirm, window, cx| this.answer(true, window, cx)))
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| this.answer(false, window, cx)))
                    .child(strong(title))
                    .when(!body.is_empty(), |d| {
                        d.child(div().id("noi-dung").max_h(px(220.)).overflow_y_scroll().child(body))
                    })
                    .when(ask.kind == "prompt" || ask.kind == "mat-khau", |d| d.child(reply.first.clone()))
                    .when(ask.kind == "mat-khau", |d| d.child(reply.second.clone()))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .children(no.map(|no| {
                                button("khong", no, None).on_click(
                                    cx.listener(|this, _, window, cx| this.answer(false, window, cx)),
                                )
                            }))
                            .child(
                                button("co", yes, Some(tokens::accent())).on_click(
                                    cx.listener(|this, _, window, cx| this.answer(true, window, cx)),
                                ),
                            ),
                    ),
            ),
        )
    }

    fn suggestions(&self, cx: &mut Context<Self>) -> Option<Div> {
        (!self.found.is_empty()).then(|| {
            let rows: Vec<_> = self
                .found
                .iter()
                .enumerate()
                .map(|(i, Seen { url, title, icon, .. })| {
                    let to = url.clone();
                    div()
                        .id(("goi-y", i))
                        .px_2p5()
                        .py_1()
                        .flex()
                        .gap_2()
                        .rounded(tokens::radius_small())
                        .cursor_pointer()
                        .map(|d| match self.chosen == Some(i) {
                            true => d.bg(tokens::chosen()),
                            false => d.hover(|s| s.bg(tokens::hover())),
                        })
                        .items_center()
                        .child(favicon(icon, 14.))
                        .child(div().flex_none().max_w(relative(0.5)).truncate().child(
                            match title.is_empty() {
                                true => url.clone(),
                                false => title.clone(),
                            },
                        ))
                        .child(note(url.clone()).flex_1().min_w_0().truncate())
                        // Nhấn xuống là đi: đợi nhả chuột thì ô địa chỉ đã mất chọn và bảng này đóng.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.address.update(cx, |a, cx| a.set(&to, cx));
                                this.go(window, cx);
                            }),
                        )
                })
                .collect();
            div().absolute().top(px(2.)).left(px(88.)).right(px(70.)).p_1().map(floating).children(rows)
        })
    }

    fn on_file(id: u64, what: &'static str, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            this.quietly(Action::File { id, what: what.into() }, cx)
        }))
    }

    /// File đang tải và vừa tải xong.
    fn shelf(&self, cx: &mut Context<Self>) -> Option<Div> {
        let files: Vec<_> = self
            .state
            .files
            .iter()
            .filter(|f| !self.put_away.contains(&f.id) && f.state != "huy")
            .rev()
            .take(4)
            .collect();
        (!files.is_empty()).then(|| {
            let rows: Vec<_> = files
                .iter()
                .map(|f| {
                    let going = matches!(f.state.as_str(), "dang-tai" | "dut");
                    let about = match f.state.as_str() {
                        "dang-tai" if f.total > 0 => format!("{} / {}", bytes(f.got), bytes(f.total)),
                        "dang-tai" => bytes(f.got),
                        "dut" => t!("offline, waiting").into(),
                        "xong" => bytes(f.got),
                        _ => t!("download failed").into(),
                    };
                    let id = f.id;
                    let key = |what: &str| SharedString::from(format!("file-{what}-{id}"));
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().max_w(px(260.)).truncate().child(f.name.clone()))
                        .child(note(about).text_xs().flex_none())
                        .when(going && f.total > 0, |d| {
                            let part = f.got as f32 / f.total as f32;
                            d.child(div().w(px(110.)).flex_none().child(usage_bar(
                                part,
                                tokens::accent(),
                                4.,
                            )))
                        })
                        .child(div().flex_1())
                        .when(f.state == "xong", |d| {
                            d.child(
                                chip(key("mo"), t!("Open"), false).on_click(Self::on_file(id, "open", cx)),
                            )
                            .child(
                                chip(key("hien"), t!("Show in folder"), false)
                                    .on_click(Self::on_file(id, "reveal", cx)),
                            )
                        })
                        .when(going, |d| {
                            d.child(
                                chip(key("huy"), t!("Stop"), false).on_click(Self::on_file(id, "cancel", cx)),
                            )
                        })
                        .child(quiet_icon_button(key("cat"), icon::CLOSE).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.put_away.push(id);
                                cx.notify();
                            },
                        )))
                })
                .collect();
            div()
                .flex_none()
                .px_3()
                .py_1()
                .border_t_1()
                .border_color(tokens::line())
                .bg(tokens::base())
                .children(rows)
        })
    }

    fn blank_row(
        key: String,
        icon: &str,
        (name, about): (String, String),
        url: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(key))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .rounded(tokens::radius())
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .child(favicon(icon, 18.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(name))
                    .child(note(about).text_xs().truncate()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.open(url.clone(), cx);
            }))
    }

    fn port_row(p: &Port, cx: &mut Context<Self>) -> Stateful<Div> {
        let at = format!("localhost:{}", p.port);
        let url = format!("http://{at}");
        let words = match p.title.is_empty() {
            true => (at, p.program.clone()),
            false => (p.title.clone(), format!("{at} · {}", p.program)),
        };
        Self::blank_row(format!("may-chu-{}", p.port), "", words, url, cx)
    }

    /// Một nơi hay vào: biểu tượng to, tên ở dưới.
    fn tile(at: usize, seen: &Seen, cx: &mut Context<Self>) -> Stateful<Div> {
        let url = seen.url.clone();
        let (name, whole) = (seen.name().to_owned(), format!("{}\n{}", seen.name(), seen.url));
        div()
            .id(("hay-vao", at))
            .w(px(140.))
            .px_2()
            .py_3()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .rounded(tokens::radius_large())
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .child(favicon(&seen.icon, 28.))
            .child(div().w_full().text_center().text_xs().truncate().child(name))
            .tooltip(move |_, cx| cx.new(|_| Hint(whole.clone().into())).into())
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.open(url.clone(), cx);
            }))
    }

    /// Trang trống: bấm là mở được ngay trang đang chạy ở máy này, nơi hay vào, hoặc trang vừa xem.
    fn blank(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        /// Chưa bấm "xem hết" thì hiện chừng này.
        const FEW: usize = 6;
        let head = |name: String| note(name).text_xs().px_3().pb_1();
        let more = |id: &'static str, text: String| {
            let look = div().id(id).px_3().py_1().text_xs().text_color(tokens::dim()).cursor_pointer();
            look.hover(|s| s.text_color(tokens::text())).child(text)
        };
        let servers: Vec<_> = self.servers.iter().map(|p| Self::port_row(p, cx)).collect();
        let running = (!servers.is_empty()).then(|| {
            let name = crate::root::folder_name(&self.place);
            div().flex().flex_col().child(head(t!("Running in {name}"))).children(servers)
        });
        // Dự án này chưa chạy gì thì những trang khác là thứ đáng xem nhất, khỏi phải bấm mở ra.
        let open = self.others_open || self.servers.is_empty();
        let others = (!self.others.is_empty()).then(|| {
            let rows: Vec<_> = self.others.iter().filter(|_| open).map(|p| Self::port_row(p, cx)).collect();
            let count = self.others.len();
            let title = match self.servers.is_empty() {
                true => head(t!("Running on the same machine").into()).into_any_element(),
                false => more("cong-khac", t!("{count} more running on the same machine"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.others_open = !this.others_open;
                        cx.notify();
                    }))
                    .into_any_element(),
            };
            div().flex().flex_col().child(title).children(rows)
        });
        let tiles: Vec<_> = self.often.iter().enumerate().map(|(i, s)| Self::tile(i, s, cx)).collect();
        let often = (!tiles.is_empty()).then(|| {
            let grid = div().flex().flex_wrap().gap_1().children(tiles);
            div().flex().flex_col().child(head(t!("Frequently visited").into())).child(grid)
        });
        let shown = if self.recent_open { self.recent.len() } else { FEW };
        let rows = self.recent.iter().take(shown).enumerate().map(|(i, s)| {
            let when = launcher::ago(s.last / 1000);
            let bare = s.url.split("://").last().unwrap_or(&s.url).trim_end_matches('/');
            let bare = crate::serve::file_of(&s.url).unwrap_or_else(|| bare.to_owned());
            let words = (s.name().to_owned(), format!("{when} · {bare}"));
            Self::blank_row(format!("vua-xem-{i}"), &s.icon, words, s.url.clone(), cx)
        });
        let rows: Vec<_> = rows.collect();
        let recent = (!rows.is_empty()).then(|| {
            let rest = self.recent.len().saturating_sub(FEW);
            let all = (rest > 0).then(|| {
                let text = if self.recent_open { t!("Show less").into() } else { t!("Show {rest} more") };
                more("xem-het", text).on_click(cx.listener(|this, _, _, cx| {
                    this.recent_open = !this.recent_open;
                    cx.notify();
                }))
            });
            div().flex().flex_col().child(head(t!("History").into())).children(rows).children(all)
        });
        let nothing = running.is_none() && others.is_none() && often.is_none() && recent.is_none();
        div()
            .id("trang-trong")
            .size_full()
            .overflow_y_scroll()
            .bg(tokens::base())
            .flex()
            .justify_center()
            .items_start()
            .child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .px_4()
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(running)
                    .children(others)
                    .children(often)
                    .children(recent)
                    .when(nothing, |d| {
                        d.child(
                            note(t!("Type an address above. Servers you run and pages you visit \
                             show up here."))
                            .px_3(),
                        )
                    }),
            )
    }

    fn screen(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, frame, focus) = (cx.entity(), self.frame.clone(), self.focus.clone());
        let direct = self.is_direct();
        let tiles: Vec<_> = self.tiles.tiles.iter().map(|(at, tile)| (*at, tile.clone())).collect();
        let (page, fixed) = (self.tiles.size, self.more().fixed);
        let picture = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let scale = window.scale_factor();
                let dots = |n: u32| gpui::px(n as f32 / scale);
                let drawn = match (direct, &frame) {
                    (true, _)
                        if fixed
                            && (dots(page.0) > bounds.size.width || dots(page.1) > bounds.size.height) =>
                    {
                        contain(bounds, size(DevicePixels(page.0 as i32), DevicePixels(page.1 as i32)), scale)
                    }
                    // Nhỏ hơn khung là đang xem cỡ điện thoại: để ở giữa.
                    (true, _) if page.0 > 0 => {
                        let size = size(dots(page.0), dots(page.1));
                        let spare = (bounds.size.width - size.width).max(gpui::px(0.)) / 2.;
                        let left = gpui::px((f32::from(bounds.left() + spare) * scale).round() / scale);
                        Bounds::new(point(left, bounds.top()), size)
                    }
                    (_, Some(frame)) => contain(bounds, frame.size(0), scale),
                    _ => bounds,
                };
                this.update(cx, |this, cx| {
                    this.drawn = drawn;
                    this.fit(bounds.size, scale, cx);
                });
                window.handle_input(&focus, ElementInputHandler::new(bounds, this.clone()), cx);
                if direct {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        // Khớp từng điểm ảnh, trừ khi phải thu nhỏ cho vừa khung.
                        let part = drawn.size.width / dots(page.0.max(1));
                        let part = if (part - 1.).abs() < 0.001 { 1. } else { part };
                        for ((x, y), tile) in tiles {
                            let at = drawn.origin + point(dots(x * TILE) * part, dots(y * TILE) * part);
                            let side = tile.size(0);
                            let side =
                                size(dots(side.width.0 as u32) * part, dots(side.height.0 as u32) * part);
                            let place = Bounds::new(at, side);
                            let _ = window.paint_image(place, place, Corners::default(), tile, 0, false);
                        }
                    });
                } else if let Some(frame) = frame {
                    let _ = window.paint_image(drawn, drawn, Corners::default(), frame, 0, false);
                }
            },
        )
        .size_full();
        let (led, owner) = (self.led.clone(), cx.weak_entity());
        let pointer = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let page = owner.read_with(cx, |this, _| this.drawn).unwrap_or(bounds);
                led.borrow().paint(bounds, page, std::time::Instant::now(), window);
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("man-hinh")
            .relative()
            .size_full()
            .overflow_hidden()
            .when(direct, |d| d.cursor(self.cursor))
            .child(picture)
            .child(pointer)
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, _| {
                // Chuột báo cả trăm lần mỗi giây; gửi hết chỉ làm nghẽn đường xa.
                if this.last_move.elapsed() > Duration::from_millis(if this.is_direct() { 7 } else { 16 }) {
                    this.last_move = std::time::Instant::now();
                    this.mouse(MouseKind::Move, e.position, 0, &e.modifiers);
                }
            }))
            .on_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.found.clear();
                this.clicked = e.position;
                // Hai nút bên cạnh chuột.
                match e.button {
                    MouseButton::Navigate(NavigationDirection::Back) => return this.run(Action::Back, cx),
                    MouseButton::Navigate(NavigationDirection::Forward) => {
                        return this.run(Action::Forward, cx);
                    }
                    _ => {}
                }
                this.held = press(e.button);
                this.mouse(MouseKind::Down, e.position, e.click_count, &e.modifiers);
            }))
            .map(|mut d| {
                for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                    let up = |this: &mut Self, e: &MouseUpEvent| {
                        if this.held.is_some() {
                            this.mouse(MouseKind::Up, e.position, e.click_count, &e.modifiers);
                            this.held = None;
                        }
                    };
                    d = d
                        .on_mouse_up(button, cx.listener(move |this, e, _, _| up(this, e)))
                        .on_mouse_up_out(button, cx.listener(move |this, e, _, _| up(this, e)));
                }
                d
            })
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                this.swiped(e, cx);
                let Some((x, y)) = this.at(e.position) else { return };
                let by = e.delta.pixel_delta(gpui::px(40.));
                let (dx, dy) = (-f32::from(by.x), -f32::from(by.y));
                this.send(Input::Wheel { x, y, dx, dy, modifiers: bits(&e.modifiers) });
            }))
    }
}

/// Khung lớn nhất cùng tỉ lệ với hình, nằm giữa.
fn contain(bounds: Bounds<Pixels>, image: Size<DevicePixels>, scale: f32) -> Bounds<Pixels> {
    let (w, h) = (image.width.0.max(1) as f32, image.height.0.max(1) as f32);
    let fit = (f32::from(bounds.size.width) / w).min(f32::from(bounds.size.height) / h);
    // Lệch vài điểm thì vẽ đúng cỡ thật: co giãn chút xíu là nhoè cả trang.
    let fit = if (fit * scale - 1.).abs() < 0.03 { 1. / scale } else { fit };
    let inner = size(gpui::px(w * fit), gpui::px(h * fit));
    // Dính mép trên cho liền với thanh địa chỉ.
    Bounds::new(point(bounds.left() + (bounds.size.width - inner.width) / 2., bounds.top()), inner)
}

impl EntityInputHandler for WebPane {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<u16> = self.marked.encode_utf16().collect();
        let range = range.start.min(units.len())..range.end.min(units.len());
        *actual = Some(range.clone());
        Some(String::from_utf16_lossy(&units[range]))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.marked.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        let text = std::mem::take(&mut self.marked);
        if !text.is_empty() {
            self.send(Input::Text { text });
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        // Đang ghép dở thì chữ này thay cho phần ghép; gửi như phím sẽ thành chữ thừa.
        let composing = !std::mem::take(&mut self.marked).is_empty();
        // Một chữ thì gửi như phím thật: trang nghe `keydown` (trò chơi, phím tắt) mới nhận được.
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && (c.is_ascii_graphic() || c == ' ')
            && !composing
        {
            for down in [true, false] {
                self.send(Input::Key { down, key: text.into(), modifiers: 0 });
            }
        } else if !text.is_empty() {
            self.send(Input::Text { text: text.into() });
        } else if composing {
            self.send(Input::Compose { text: String::new() });
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        // Hiện ngay trong ô của trang, thay vì chờ xong cả chữ.
        self.send(Input::Compose { text: text.into() });
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let near = bounds.contains(&self.clicked);
        Some(Bounds::new(if near { self.clicked } else { bounds.origin }, size(px(1.), px(20.))))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Lỗi mạng của Chromium nói theo cách người dùng hiểu.
fn plain_error(name: &str) -> &'static str {
    match name.trim_start_matches("net::") {
        "ERR_NAME_NOT_RESOLVED" => t!("This address was not found. Check the spelling."),
        "ERR_INTERNET_DISCONNECTED" | "ERR_NETWORK_CHANGED" => t!("This machine is offline."),
        "ERR_CONNECTION_REFUSED" => t!("Nothing is running at this address. Is the server started?"),
        "ERR_CONNECTION_TIMED_OUT" | "ERR_TIMED_OUT" => t!("The page took too long to answer."),
        "ERR_CONNECTION_RESET" | "ERR_CONNECTION_CLOSED" | "ERR_EMPTY_RESPONSE" => {
            t!("The page closed the connection.")
        }
        "ERR_TOO_MANY_REDIRECTS" => t!("The page redirects in circles. Try deleting its cookies."),
        "ERR_BLOCKED_BY_CLIENT" | "ERR_BLOCKED_BY_RESPONSE" => t!("This page was blocked."),
        n if n.starts_with("ERR_CERT") || n.starts_with("ERR_SSL") => {
            t!("There is a problem with the page's security certificate.")
        }
        _ => t!("The page could not be loaded."),
    }
}

/// Biểu tượng của một trang, đọc từ file mà trình duyệt đã tải sẵn.
fn favicon(file: &str, side: f32) -> AnyElement {
    let plain = move || glyph(icon::GLOBE, tokens::dim()).size(px(side)).into_any_element();
    if file.is_empty() {
        return plain();
    }
    img(PathBuf::from(file)).size(px(side)).flex_none().rounded_sm().with_fallback(plain).into_any_element()
}

/// Tên con trỏ của Chromium sang con trỏ của hệ điều hành.
fn cursor(name: &str) -> CursorStyle {
    match name {
        "pointer" | "hand" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
        "crosshair" | "cell" => CursorStyle::Crosshair,
        "grab" | "move" | "all-scroll" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        "e-resize" | "w-resize" | "ew-resize" => CursorStyle::ResizeLeftRight,
        "n-resize" | "s-resize" | "ns-resize" => CursorStyle::ResizeUpDown,
        "ne-resize" | "sw-resize" | "nesw-resize" => CursorStyle::ResizeUpRightDownLeft,
        "nw-resize" | "se-resize" | "nwse-resize" => CursorStyle::ResizeUpLeftDownRight,
        _ => CursorStyle::Arrow,
    }
}

impl EventEmitter<WebEvent> for WebPane {}

impl Render for WebPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        SCALE.set(window.scale_factor());
        self.picked &= self.address.read(cx).focus.is_focused(window);
        for old in self.old.drain(..) {
            let _ = window.drop_image(old);
        }
        // Vừa chỉ thêm một chỗ: mời ghi lời dặn ngay, không phải bấm vào ô.
        let newest = self.more().marks.last().map_or(0, |m| m.n);
        if newest > self.noted {
            self.keep_note(cx);
            self.noted = newest;
            self.noting.update(cx, |i, cx| i.set("", cx));
            if self.focus.is_focused(window) || self.noting.read(cx).focus.is_focused(window) {
                window.focus(&self.noting.read(cx).focus.clone(), cx);
            }
        }
        let blank = self.is_blank();
        let body = if blank {
            self.blank(cx).into_any_element()
        } else if self.state.running && (self.tab().is_some() || !self.is_own()) {
            self.screen(cx).into_any_element()
        } else {
            let have = self.is_own() || self.remote;
            // Trình duyệt bên kia vừa hỏng thì mở ở đây là lối ra dễ nhất.
            let broken = self.remote && self.error.is_some();
            let text = match (self.opening, have) {
                (true, _) => t!("Opening the browser…"),
                (_, true) => t!("The browser is not open."),
                _ => t!("Install the X Agents browser to open web pages right here: sharp, with your \
                 sign-ins kept. Or watch the Chrome on this machine."),
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(note(text).px_6().max_w(px(520.)).text_center())
                // Trang bị đóng từ nơi khác thì tab này cũng sắp đi theo, không cần nút gì.
                .when(!self.opening && !(self.met && self.state.running), |d| {
                    d.when(!have, |d| d.child(self.install_button(cx)))
                        .child(
                            button(
                                "mo-chrome",
                                if have { t!("Open browser") } else { t!("Use Chrome instead") },
                                (have && !broken).then(tokens::accent),
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx))),
                        )
                        .when(self.remote, |d| {
                            d.child(
                                button("mo-o-day", t!("Open on this machine"), broken.then(tokens::accent))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| cx.emit(WebEvent::Here(this.wanted()))),
                                    ),
                            )
                        })
                })
                .into_any_element()
        };
        let kind = self.asking().map(|a| a.kind.clone()).unwrap_or_default();
        if let Some(reply) = self.reply.as_mut().filter(|r| !r.ready) {
            reply.ready = true;
            if self.focus.is_focused(window) {
                let typed = matches!(kind.as_str(), "prompt" | "mat-khau");
                let to = if typed { reply.first.read(cx).focus.clone() } else { reply.focus.clone() };
                window.focus(&to, cx);
            }
        }
        let problem = Some(self.more().error).filter(|e| !e.is_empty() && self.state.running);
        let problem = problem.map(|e| from_plugin(&e).to_owned());
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Web")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if this.focus.is_focused(window) {
                    this.key(e, window, cx);
                }
            }))
            .when(self.is_own(), |d| {
                d.on_action(cx.listener(|this, _: &ScaleUp, _, cx| this.quietly(Action::Zoom { by: 1 }, cx)))
                    .on_action(
                        cx.listener(|this, _: &ScaleDown, _, cx| this.quietly(Action::Zoom { by: -1 }, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &ScaleReset, _, cx| this.quietly(Action::Zoom { by: 0 }, cx)),
                    )
            })
            .child(self.toolbar(cx))
            .children(self.invitation(cx))
            .children(self.error.clone().map(|e| error(e).flex_none().px_3().py_1().text_xs()))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .bg(tokens::side())
                    .child(body)
                    .children(
                        self.moving()
                            .filter(|_| {
                                // Tải lại chớp nhoáng thì đừng nháy thẻ lên.
                                self._moving.is_some()
                                    && self.moving_since.elapsed() > Duration::from_millis(250)
                            })
                            .map(|far| coming_card(Some(far).filter(|f| f.1 > 0))),
                    )
                    .children(problem.map(|why| {
                        div()
                            .absolute()
                            .inset_0()
                            .bg(tokens::base())
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(strong(t!("This page could not be opened")))
                            .child(note(plain_error(&why)))
                            .child(note(why.clone()).text_xs())
                            .child(
                                button("thu-lai", t!("Try again"), Some(tokens::accent()))
                                    .on_click(cx.listener(|this, _, _, cx| this.run(Action::Reload, cx))),
                            )
                    }))
                    .children(self.find.as_ref().map(|find| {
                        find_bar(find.input.clone(), find.count.clone())
                            .key_context("Find")
                            // Trong thanh tìm chung, Enter là "trước" vì terminal tìm từ dưới lên; ở trang web thì xuôi.
                            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_next(false, cx)))
                            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_next(true, cx)))
                            .on_action(
                                cx.listener(|this, _: &Cancel, window, cx| this.close_find(window, cx)),
                            )
                            .child(
                                quiet_icon_button("tim-len", icon::UP)
                                    .on_click(cx.listener(|this, _, _, cx| this.find_next(true, cx))),
                            )
                            .child(
                                quiet_icon_button("tim-xuong", icon::DOWN)
                                    .on_click(cx.listener(|this, _, _, cx| this.find_next(false, cx))),
                            )
                            .child(
                                quiet_icon_button("thoi-tim", icon::CLOSE)
                                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                            )
                    }))
                    .children(self.suggestions(cx))
                    .children(self.pointing(cx).filter(|_| !blank))
                    .children(self.ask_card(cx))
                    .children(self.swipe_mark())
                    .when(!self.over.is_empty() && !blank, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .max_w(relative(0.7))
                                .px_2()
                                .py_0p5()
                                .rounded_tr_md()
                                .bg(tokens::panel())
                                .text_xs()
                                .truncate()
                                .child(self.over.clone()),
                        )
                    }),
            )
            .children(self.shelf(cx))
    }
}
