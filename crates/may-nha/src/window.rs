//! Vẽ bằng thẳng Win32: một cửa sổ vài dòng chữ không đáng kéo theo cả bộ giao diện.

use crate::desk::{self, clip};
use crate::office::Office;
use crate::pipe::{self, Ask};
use crate::place::{self, TITLE, alarm, wide};
use crate::service;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use x_agents_lang::t;
use x_agents_meet::Seen;
use x_agents_meet::{Book, Host, View};

const WIDTH: i32 = 460;
const HEIGHT: i32 = 640;
/// Có gì mới từ phần chạy nền.
const CHANGED: u32 = WM_APP + 1;
/// Người dùng vừa trả lời hộp hỏi quyền quản trị.
const ANSWERED: u32 = WM_APP + 2;

/// Cùng bộ màu riêng của app.
mod color {
    pub const BASE: u32 = 0x1b211e;
    pub const PANEL: u32 = 0x28312c;
    pub const RAISED: u32 = 0x37433d;
    pub const LINE: u32 = 0x35403a;
    pub const TEXT: u32 = 0xd4c6a2;
    pub const DIM: u32 = 0xb0ad99;
    pub const ACCENT: u32 = 0xe0b357;
    pub const SIDE: u32 = 0x141916;
    pub const GOOD: u32 = 0x8bc487;
    pub const CALLING: u32 = 0xf0964e;
    pub const DANGER: u32 = 0xee795f;
}

#[derive(Clone, Debug, PartialEq)]
enum Deed {
    Copy,
    Renew,
    Forget(String),
    /// Bật dịch vụ, hoặc cập nhật nó.
    TurnOn,
    TurnOff,
    AddSpare,
    DropSpare,
}

/// Ai đang giữ cửa cho máy khác vào.
enum Keeper {
    /// Chính cửa sổ này.
    Window(Host),
    /// Dịch vụ; cửa sổ chỉ hỏi chuyện nó. Đóng cửa sổ thì nó vẫn chạy.
    Service(Arc<Watch>),
    /// Không khởi động được.
    Nobody(String),
}

/// Câu trả lời gần nhất của dịch vụ, được hỏi lại mỗi giây ở luồng khác.
#[derive(Default)]
struct Watch {
    seen: Mutex<Option<Result<Seen, String>>>,
    over: AtomicBool,
}

impl Watch {
    fn start() -> Arc<Self> {
        let watch = Arc::new(Self::default());
        let own = watch.clone();
        std::thread::spawn(move || {
            while !own.over.load(Relaxed) {
                own.note(pipe::ask(&Ask::Look));
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        watch
    }

    fn note(&self, answer: Result<Seen, String>) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
        tell(CHANGED);
    }

    fn say(self: &Arc<Self>, ask: Ask) {
        let own = self.clone();
        std::thread::spawn(move || own.note(pipe::ask(&ask)));
    }

    fn seen(&self) -> Option<Result<Seen, String>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Keeper {
    fn new() -> Self {
        if service::exists() {
            return Self::Service(Watch::start());
        }
        let desk = Arc::new(desk::Screen::default());
        let started = Host::start(
            Book::at(place::folder()),
            place::computer(),
            Some(desk),
            Some(Arc::new(Office)),
            || tell(CHANGED),
        );
        started.map_or_else(Self::Nobody, Self::Window)
    }

    fn view(&self) -> View {
        match self {
            Self::Window(host) => host.view(),
            Self::Service(watch) => match watch.seen() {
                Some(Ok(seen)) => seen.view(),
                Some(Err(e)) => View { error: Some(e), ..View::default() },
                None => View::default(),
            },
            Self::Nobody(e) => View { error: Some(e.clone()), ..View::default() },
        }
    }

    fn renew(&self) {
        match self {
            Self::Window(host) => host.new_code(),
            Self::Service(watch) => watch.say(Ask::Renew),
            Self::Nobody(_) => {}
        }
    }

    fn forget(&self, id: &str) {
        match self {
            Self::Window(host) => host.forget(id),
            Self::Service(watch) => watch.say(Ask::Forget(id.to_owned())),
            Self::Nobody(_) => {}
        }
    }

    /// Dịch vụ đang chạy bản khác với cửa sổ này.
    fn is_old(&self) -> bool {
        let Self::Service(watch) = self else { return false };
        matches!(watch.seen(), Some(Ok(seen)) if seen.build != place::build())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
    }
}

fn tell(what: u32) {
    // SAFETY: cửa sổ đã đóng thì lời nhắn chỉ bị bỏ qua.
    unsafe { PostMessageW(WINDOW.load(Relaxed) as HWND, what, 0, 0) };
}

struct App {
    keeper: Keeper,
    name: String,
    /// Đang chờ trả lời hộp hỏi quyền; `Err` là lần vừa rồi không được.
    asking: Option<Result<(), String>>,
    /// Nút của lần vẽ gần nhất.
    buttons: Vec<(RECT, Deed)>,
    hover: Option<Deed>,
    copied: Option<Instant>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ANSWER: Mutex<Option<Result<(), String>>> = Mutex::new(None);

pub fn run() {
    place::speak_up_on_crash(true);
    // SAFETY: mọi con trỏ truyền vào đều trỏ tới dữ liệu sống qua lời gọi; cửa sổ chỉ dùng ở luồng này.
    unsafe {
        let title = wide(TITLE);
        let class = wide("x-agents-may-nha");
        // Mở lần hai thì đưa cửa sổ đang có lên trước.
        CreateMutexW(null(), 0, wide("x-agents-may-nha-dang-chay").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let old = FindWindowW(class.as_ptr(), null());
            if !old.is_null() {
                ShowWindow(old, SW_RESTORE);
                SetForegroundWindow(old);
                return;
            }
        }
        let instance = GetModuleHandleW(null());
        let kind = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(handle),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, 1 as _),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&kind);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let dpi = GetDpiForSystem().max(96);
        let mut area = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
        AdjustWindowRectExForDpi(&mut area, style, 0, 0, dpi);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return alarm(t!("Could not open the window."));
        }
        WINDOW.store(window as isize, Relaxed);
        let dark: i32 = 1;
        // 20 là thanh tiêu đề tối; Windows cũ không biết thì bỏ qua.
        DwmSetWindowAttribute(window, 20, (&raw const dark).cast(), 4);

        let keeper = Keeper::new();
        let app = App {
            keeper,
            name: place::computer(),
            asking: None,
            buttons: Vec::new(),
            hover: None,
            copied: None,
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        crate::stay_awake();
        // Đồng hồ đếm ngược của mã.
        SetTimer(window, 1, 1000, None);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);

        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        APP.with(|a| drop(a.borrow_mut().take()));
    }
}

fn scale(size: i32, dpi: u32) -> i32 {
    size * dpi as i32 / 96
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let spot = || POINT { x: i32::from(l as i16), y: i32::from((l >> 16) as i16) };
    // SAFETY: `window` do hệ thống đưa, còn sống trong lúc xử lý tin này.
    unsafe {
        match message {
            CHANGED | WM_TIMER => {
                InvalidateRect(window, null(), 0);
                0
            }
            ANSWERED => {
                let answer = ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
                with(|app| {
                    if matches!(answer, Some(Ok(()))) {
                        app.keeper = Keeper::new();
                    }
                    app.asking = answer.filter(Result::is_err);
                });
                InvalidateRect(window, null(), 0);
                0
            }
            WM_PAINT => {
                paint(window);
                0
            }
            WM_ERASEBKGND => 1,
            WM_MOUSEMOVE => {
                let over = deed_at(spot());
                let changed = with(|app| std::mem::replace(&mut app.hover, over.clone()) != over);
                if changed == Some(true) {
                    InvalidateRect(window, null(), 0);
                }
                0
            }
            WM_SETCURSOR if (l & 0xffff) as u32 == HTCLIENT => {
                let hand = with(|app| app.hover.is_some()) == Some(true);
                SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
                1
            }
            WM_LBUTTONUP => {
                if let Some(deed) = deed_at(spot()) {
                    act(window, deed);
                }
                0
            }
            WM_KEYDOWN if w == usize::from(b'C') && GetKeyState(i32::from(VK_CONTROL)) < 0 => {
                act(window, Deed::Copy);
                0
            }
            WM_DPICHANGED => {
                let to = &*(l as *const RECT);
                let (width, height) = (to.right - to.left, to.bottom - to.top);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), to.left, to.top, width, height, flags);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    // Hộp thoại mở giữa chừng có thể gọi ngược vào đây; khi đó bỏ qua, lát nữa sẽ vẽ lại.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn deed_at(at: POINT) -> Option<Deed> {
    let inside = |r: &RECT| at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom;
    with(|app| app.buttons.iter().find(|(r, _)| inside(r)).map(|(_, d)| d.clone())).flatten()
}

fn act(window: HWND, deed: Deed) {
    let code = with(|app| match &deed {
        Deed::Copy => app.keeper.view().code.map(|(code, _)| code),
        Deed::Renew => {
            app.copied = None;
            app.keeper.renew();
            None
        }
        Deed::Forget(id) => {
            app.keeper.forget(id);
            None
        }
        Deed::TurnOn | Deed::TurnOff | Deed::AddSpare | Deed::DropSpare => {
            if !matches!(app.asking, Some(Ok(()))) {
                app.asking = Some(Ok(()));
                let what = match deed {
                    Deed::TurnOn => service::TURN_ON,
                    Deed::AddSpare => service::ADD_SPARE,
                    Deed::DropSpare => service::DROP_SPARE,
                    _ => service::TURN_OFF,
                };
                std::thread::spawn(move || {
                    let answer = service::as_admin(what);
                    *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
                    tell(ANSWERED);
                });
            }
            None
        }
    });
    if let Some(Some(code)) = code
        && clip::write(window, &code)
    {
        with(|app| app.copied = Some(Instant::now()));
    }
    // SAFETY: cửa sổ của chính luồng này.
    unsafe { InvalidateRect(window, null(), 0) };
}

/// Bút vẽ cho một lượt: toạ độ theo bản thiết kế, tự nhân theo độ phóng của màn hình.
struct Pen {
    dc: HDC,
    dpi: u32,
}

#[derive(Clone, Copy)]
struct Look {
    size: i32,
    bold: bool,
    mono: bool,
    color: u32,
    align: u32,
}

const PLAIN: Look = Look { size: 15, bold: false, mono: false, color: color::TEXT, align: DT_LEFT };
const SMALL: Look = Look { size: 13, color: color::DIM, ..PLAIN };

/// Windows ghi màu theo thứ tự xanh dương, lục, đỏ.
fn bgr(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16
}

impl Pen {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        let s = |v| scale(v, self.dpi);
        RECT { left: s(x), top: s(y), right: s(x + w), bottom: s(y + h) }
    }

    fn fill(&self, at: RECT, fill: u32, edge: u32, round: i32) {
        // SAFETY: mọi thứ tạo ra đều được trả lại và xoá trước khi ra khỏi hàm.
        unsafe {
            let (brush, pen) = (CreateSolidBrush(bgr(fill)), CreatePen(PS_SOLID, 1, bgr(edge)));
            let old = (SelectObject(self.dc, brush), SelectObject(self.dc, pen));
            let round = scale(round, self.dpi);
            RoundRect(self.dc, at.left, at.top, at.right, at.bottom, round, round);
            SelectObject(self.dc, old.0);
            SelectObject(self.dc, old.1);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }

    fn text(&self, text: &str, mut at: RECT, look: Look) {
        let font = wide(if look.mono { "Consolas" } else { "Segoe UI" });
        let text: Vec<u16> = text.encode_utf16().collect();
        // Chữ canh giữa dòng thì không xuống dòng được, nên đoạn dài phải canh từ trên.
        let how =
            if look.align & DT_WORDBREAK != 0 { 0 } else { DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS };
        // SAFETY: như trên.
        unsafe {
            let weight = if look.bold { 600 } else { 400 };
            let height = -scale(look.size, self.dpi);
            let made = CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                u32::from(CLEARTYPE_QUALITY),
                0,
                font.as_ptr(),
            );
            let old = SelectObject(self.dc, made);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, bgr(look.color));
            DrawTextW(self.dc, text.as_ptr(), text.len() as i32, &mut at, look.align | how | DT_NOPREFIX);
            SelectObject(self.dc, old);
            DeleteObject(made);
        }
    }
}

fn paint(window: HWND) {
    // SAFETY: vẽ vào một ảnh trong bộ nhớ rồi mới đưa lên, nên không nhấp nháy; mọi thứ tạo ra đều được xoá.
    unsafe {
        let mut job = std::mem::zeroed();
        let screen = BeginPaint(window, &mut job);
        let mut all = std::mem::zeroed();
        GetClientRect(window, &mut all);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, all.right, all.bottom);
        let old = SelectObject(dc, bitmap);
        let back = CreateSolidBrush(bgr(color::BASE));
        FillRect(dc, &all, back);
        DeleteObject(back);
        with(|app| draw(&Pen { dc, dpi: GetDpiForWindow(window).max(96) }, app));
        BitBlt(screen, 0, 0, all.right, all.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(window, &job);
    }
}

fn draw(pen: &Pen, app: &mut App) {
    const EDGE: i32 = 24;
    const INNER: i32 = WIDTH - 2 * EDGE;
    let view = app.keeper.view();
    let mut buttons = Vec::new();
    let hover = app.hover.clone();
    let mut button = |at: RECT, label: &str, deed: Deed, main: bool| {
        let lit = hover.as_ref() == Some(&deed);
        let (fill, edge, ink) = match (main, lit) {
            (true, false) => (color::ACCENT, color::ACCENT, color::SIDE),
            (true, true) => (0xeac374, 0xeac374, color::SIDE),
            (false, false) => (color::PANEL, 0x55605a, color::TEXT),
            (false, true) => (color::RAISED, 0x55605a, color::TEXT),
        };
        pen.fill(at, fill, edge, 10);
        pen.text(label, at, Look { color: ink, align: DT_CENTER, ..PLAIN });
        buttons.push((at, deed));
    };

    pen.text(&app.name, pen.rect(EDGE, 18, INNER, 28), Look { size: 19, bold: true, ..PLAIN });
    let (tint, state) = state(&view);
    pen.fill(pen.rect(EDGE + 1, 57, 9, 9), tint, tint, 9);
    pen.text(&state, pen.rect(EDGE + 18, 50, INNER - 18, 23), Look { size: 14, ..SMALL });

    pen.fill(pen.rect(EDGE, 88, INNER, 176), color::PANEL, color::LINE, 14);
    pen.text(t!("Pairing code"), pen.rect(EDGE + 18, 98, 200, 24), SMALL);
    let code = pen.rect(EDGE, 126, INNER, 58);
    match &view.code {
        Some((text, until)) => {
            pen.text(text, code, Look { size: 40, bold: true, mono: true, align: DT_CENTER, ..PLAIN });
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            let left = t!("{}:{:02} left", left / 60, left % 60);
            pen.text(&left, pen.rect(EDGE + 18, 98, INNER - 36, 24), Look { align: DT_RIGHT, ..SMALL });
        }
        None => pen.text(
            t!("creating a code…"),
            code,
            Look { size: 16, color: color::DIM, align: DT_CENTER, ..PLAIN },
        ),
    }
    let copied = app.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(3));
    let half = (INNER - 36 - 10) / 2;
    if view.code.is_some() {
        button(
            pen.rect(EDGE + 18, 208, half, 38),
            if copied { t!("Copied") } else { t!("Copy this code") },
            Deed::Copy,
            true,
        );
        button(pen.rect(EDGE + 28 + half, 208, half, 38), t!("New code"), Deed::Renew, false);
    }
    let how = t!("On the other machine: open X Agents › Settings › Remote machines, enter this \
         code and choose Pair. Each code works once.");
    pen.text(how, pen.rect(EDGE, 276, INNER, 40), Look { align: DT_LEFT | DT_WORDBREAK, ..SMALL });

    pen.text(
        t!("Machines that can view and control this one"),
        pen.rect(EDGE, 326, INNER, 24),
        Look { bold: true, ..PLAIN },
    );
    if view.peers.is_empty() {
        pen.text(t!("No machines yet."), pen.rect(EDGE, 352, INNER, 24), SMALL);
    }
    // Ghép nhiều hơn thì hiện những máy mới nhất.
    for (i, peer) in view.peers.iter().rev().take(3).enumerate() {
        let y = 354 + 36 * i as i32;
        let here = view.guest.as_ref() == Some(&peer.name);
        let name = if here {
            format!("{} · {}", peer.name, if view.driven { t!("in control") } else { t!("connected") })
        } else {
            peer.name.clone()
        };
        let color = if here { color::GOOD } else { color::TEXT };
        pen.text(&name, pen.rect(EDGE, y, INNER - 70, 30), Look { color, ..PLAIN });
        button(
            pen.rect(EDGE + INNER - 58, y + 1, 58, 28),
            t!("Remove"),
            Deed::Forget(peer.id.clone()),
            false,
        );
    }

    let on = matches!(app.keeper, Keeper::Service(_));
    pen.fill(pen.rect(EDGE, 470, INNER, 1), color::LINE, color::LINE, 0);
    pen.text(t!("Use while locked"), pen.rect(EDGE, 482, INNER, 24), Look { bold: true, ..PLAIN });
    let (about, tint) = match &app.asking {
        Some(Ok(())) => (t!("Waiting for you to answer the Windows permission prompt…"), color::CALLING),
        Some(Err(e)) => (e.as_str(), color::DANGER),
        None if app.keeper.is_old() => {
            (t!("The service runs an older version than this window."), color::CALLING)
        }
        None if on => (t!("On. Works after you close this window or restart the machine."), color::DIM),
        None => (
            t!("Reaches the lock screen and works after a restart. Opens the Windows \
             firewall for X Agents only."),
            color::DIM,
        ),
    };
    let about_at = pen.rect(EDGE, 508, INNER - 116, 40);
    pen.text(about, about_at, Look { color: tint, align: DT_LEFT | DT_WORDBREAK, ..SMALL });
    let place = pen.rect(EDGE + INNER - 100, 506, 100, 34);
    if app.keeper.is_old() {
        button(place, t!("Update"), Deed::TurnOn, true);
    } else if on {
        button(place, t!("Off"), Deed::TurnOff, false);
    } else {
        button(place, t!("On"), Deed::TurnOn, true);
    }
    if on {
        let spare = desk::spare::is_installed(&service::spare_folder());
        pen.text(t!("When the screen is off"), pen.rect(EDGE, 560, INNER, 24), Look { bold: true, ..PLAIN });
        let about = if spare {
            t!("The virtual display is installed. It turns on only when someone is in \
             control and the real screen is off.")
        } else {
            t!("Install the virtual display to keep a picture when the screen is off or \
             unplugged.")
        };
        let at = pen.rect(EDGE, 586, INNER - 116, 40);
        pen.text(about, at, Look { align: DT_LEFT | DT_WORDBREAK, ..SMALL });
        let at = pen.rect(EDGE + INNER - 100, 584, 100, 34);
        if spare {
            button(at, t!("Uninstall"), Deed::DropSpare, false);
        } else {
            button(at, t!("Install"), Deed::AddSpare, true);
        }
    } else {
        let keep = t!("Until you turn this on, keep this window open (it can be minimized).");
        pen.text(keep, pen.rect(EDGE, 562, INNER, 22), SMALL);
    }
    app.buttons = buttons;
}

fn state(view: &View) -> (u32, String) {
    if let Some(e) = view.error.as_deref() {
        return (color::DANGER, e.to_owned());
    }
    match (&view.guest, view.online) {
        (Some(name), _) => (
            color::GOOD,
            t!(
                "{name} is {}",
                if view.driven { t!("controlling this machine") } else { t!("measuring the connection") }
            ),
        ),
        (None, true) => (color::GOOD, t!("Ready for connections").into()),
        (None, false) => (color::CALLING, t!("Going online…").into()),
    }
}
