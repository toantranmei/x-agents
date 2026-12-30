//! Đưa màn hình máy này sang máy kia, và nhận chuột, phím từ đó.
//!
//! Đường chính nằm trọn trong card đồ hoạ: chụp, đổi màu, nén. Máy nào không làm được thì chụp và nén bằng
//! CPU, chậm hơn nhưng vẫn dùng được.

pub mod clip;
mod displays;
mod encode;
mod follow;
mod gpu;
mod hands;
mod modes;
mod mute;
pub(crate) mod person;
mod picture;
mod plain;
mod sound;
pub mod spare;
mod stay;

use displays::Area;
use spare::{Scene, Spare, Step};
use std::cell::Cell;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::Threading::*;
use x_agents_lang::t;
use x_agents_meet::{Desk, Input, Item, Link, Picture};

type Res<T> = Result<T, String>;

/// Màn hình vừa đứng yên thì gửi thêm vài hình nữa cho nét hẳn.
const SETTLE: u32 = 12;

/// Chừng này mà chưa ra hình nào thì cách đang dùng không ổn, phải đổi cách khác.
const PATIENCE: Duration = Duration::from_millis(2500);
/// Màn hình đang ngủ cần chút thời gian mới báo là nó còn đó.
const WAKING: Duration = Duration::from_millis(1500);

fn no_screen() -> &'static str {
    t!("The other machine has no screen turned on. Turn one on, or install the virtual \
 display in X Agents on that machine.")
}
fn no_picture() -> &'static str {
    t!("The other machine sends no picture, perhaps because its screen is off. Trying another way…")
}
fn locked() -> &'static str {
    t!("The other machine is locked or asking for administrator rights. To see it even then, \
 turn on \"Use while locked\" in X Agents on that machine.")
}

pub struct Screen {
    /// Màn hình đang chiếu, để biết chuột phải bấm vào đâu.
    area: Arc<Mutex<Area>>,
    hands: Mutex<Sender<Input>>,
    clip: clip::Clip,
    stay: Arc<stay::Stay>,
}

impl Default for Screen {
    fn default() -> Self {
        let area = Arc::default();
        let (hands, inputs) = channel();
        let place = Arc::clone(&area);
        std::thread::spawn(move || hands::work(&inputs, &place));
        Self { area, hands: Mutex::new(hands), clip: clip::Clip::default(), stay: stay::Stay::new() }
    }
}

/// Một cách chụp và nén.
trait Source {
    /// Hai hình cách nhau ít nhất chừng này.
    const GAP: Duration;
    /// Chờ tối đa `wait`; `true` là có hình mới.
    fn next(&mut self, wait: Duration) -> Result<bool, Stop>;
    /// Nén hình gần nhất. Không ra gì thì thôi, lát nữa có.
    fn encode(&mut self, rate: u32, whole: bool) -> Result<Vec<Picture>, Stop>;
}

enum Stop {
    /// Màn hình đổi cỡ, bị khoá, hay hiện hộp thoại của hệ thống: mở lại là được.
    Again,
    /// Người xem vừa đổi cách xem.
    Asked,
    /// Mở được nhưng mãi không ra hình nào.
    Dark,
    /// Cách này không chạy được trên máy này.
    Failed(String),
}

impl<E: std::fmt::Display> From<E> for Stop {
    fn from(e: E) -> Self {
        Stop::Failed(e.to_string())
    }
}

/// Bên kia thấy hình nhỏ hơn thì nét hơn với cùng số bit; quá cỡ này mắt cũng khó nhận ra.
fn fit(width: u32, height: u32, widest: u32) -> (u32, u32) {
    let (w, h) = if width > widest { (widest, height * widest / width) } else { (width, height) };
    (w & !1, h & !1)
}

/// Có hình trọn vẹn trong đoạn H.264 này không. Loại 5 là hình trọn vẹn, 7 là phần mở đầu của nó.
fn has_unit(bytes: &[u8], kind: u8) -> bool {
    bytes.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 31 == kind)
}

/// Đặt cả chương trình lên trước trong lúc có người điều khiển, xong thì trả lại như cũ.
struct Busy;

impl Busy {
    fn new() -> Self {
        // SAFETY: chỉ nhận cờ và tay nắm của chính tiến trình, luồng này.
        unsafe {
            SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        }
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        // SAFETY: như trên.
        unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
    }
}

impl Desk for Screen {
    fn stream(&self, link: &Link) -> Res<()> {
        let turn = self.stay.enter();
        let _busy = Busy::new();
        hands::wake();
        let over = AtomicBool::new(false);
        let on = || link.is_open() && !over.load(Relaxed);
        std::thread::scope(|all| {
            all.spawn(|| sound::listen(link, &on));
            all.spawn(|| self.clip.watch(link, &on));
            all.spawn(|| {
                while on() {
                    self.stay.hush(link.wants().quiet);
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
            let done = self.show(link);
            over.store(true, Relaxed);
            self.stay.leave(turn, link.wants().lock, link.is_goodbye());
            done
        })
    }

    fn input(&self, input: Input) {
        let _ = self.hands.lock().unwrap_or_else(|e| e.into_inner()).send(input);
    }

    fn paste(&self, text: String) {
        self.clip.paste(&text);
    }

    fn secure(&self) -> Res<()> {
        crate::service::secure()
    }

    fn take_image(&self, png: Vec<u8>) -> Res<()> {
        self.clip.take_image(&png)
    }

    fn take_files(&self, all: &[Item], from: &mut dyn Read) -> Res<()> {
        self.clip.take_files(all, from)
    }

    fn give(&self, id: u32, to: &mut dyn Write) -> Res<()> {
        self.clip.give(id, to)
    }
}

impl Screen {
    fn show(&self, link: &Link) -> Res<()> {
        let mut told = None;
        // Card hỏng ba lần liền thì khỏi thử lại trong lần nối này. Một hai lần thì có thể chỉ vì màn hình đang
        // đổi cỡ hay đổi mặt bàn.
        let (mut cpu, mut strikes) = (false, 0);
        let mut ready = Spare::is_ready();
        let mut said = "";
        let mut say = |what: &'static str| {
            if std::mem::replace(&mut said, what) != what && !what.is_empty() {
                crate::log(&format!("screen: {what}"));
                link.tell(what);
            }
        };
        let start = Instant::now();
        while !spare::has_real() && start.elapsed() < WAKING && link.is_open() {
            std::thread::sleep(Duration::from_millis(100));
        }
        // Từ lúc nào tới giờ không chụp được hình, và lượt vừa rồi có chụp được không.
        let (mut since, lit) = (Instant::now(), Cell::new(false));
        while link.is_open() {
            follow::follow();
            if lit.take() {
                since = Instant::now();
                say("");
            }
            if follow::is_blind() {
                say(locked());
                since = Instant::now();
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            let wants = link.wants();
            let mut spare = self.stay.spare.lock().unwrap_or_else(|e| e.into_inner());
            let scene = Scene {
                real: spare::has_real(),
                dark: since.elapsed() > PATIENCE,
                ready,
                plugged: spare.is_plugged(),
                forced: spare.forced,
                plain: cpu,
            };
            match spare::step(scene) {
                Step::Go => {}
                Step::Plug => {
                    crate::log(&format!(
                        "screen: nothing to capture, turning on the virtual display: {scene:?}"
                    ));
                    if let Err(e) = spare.plug(wants.size, scene.real) {
                        crate::log(&format!("virtual display: {e}"));
                        // Lần nối này thôi không thử nữa.
                        ready = false;
                    }
                    (cpu, strikes, since) = (false, 0, Instant::now());
                }
                Step::Unplug => {
                    crate::log("screen: a real screen is back, turning off the virtual display");
                    spare.unplug();
                    drop(spare);
                    std::thread::sleep(Duration::from_millis(500));
                    (cpu, strikes, since) = (false, 0, Instant::now());
                    continue;
                }
                Step::Plain => {
                    crate::log(&format!(
                        "screen: still no picture, trying to capture with the CPU: {scene:?}"
                    ));
                    cpu = true;
                }
            }
            match (spare.is_plugged(), scene.real) {
                (false, false) => say(no_screen()),
                _ if scene.dark => say(no_picture()),
                _ => {}
            }
            let all = displays::list();
            let first = spare.place(&all).or_else(|| all.iter().position(Area::is_main)).unwrap_or(0);
            drop(spare);
            let which = wants.display.filter(|w| *w < all.len()).unwrap_or(first);
            let Some(&area) = all.get(which) else {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            };
            if self.stay.fit(&area.device, wants.size) {
                // Chờ màn hình đổi xong rồi mới nhìn lại từ đầu.
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }
            *self.area.lock().unwrap_or_else(|e| e.into_inner()) = area;
            if told.as_ref() != Some(&(all.clone(), which)) {
                link.displays(all.iter().map(Area::describe).collect(), which);
                told = Some((all, which));
            }
            let (widest, gap) = (link.widest(), link.gap());
            let start = Instant::now();
            let done = if cpu {
                plain::Plain::open(area, widest).and_then(|mut source| pump(&mut source, link, gap, &lit))
            } else {
                gpu::Gpu::open(area, widest).and_then(|mut source| {
                    crate::log(&format!("screen: {}", source.name()));
                    pump(&mut source, link, gap, &lit)
                })
            };
            match done {
                Ok(()) => return Ok(()),
                Err(Stop::Asked) => {}
                Err(Stop::Again) => std::thread::sleep(Duration::from_millis(100)),
                Err(Stop::Dark) => crate::log("screen: opened but no picture"),
                Err(Stop::Failed(why)) if cpu => {
                    crate::log(&format!("screen: {why}"));
                    return Err(t!("The other machine cannot capture its screen: {why}"));
                }
                Err(Stop::Failed(why)) => {
                    crate::log(&format!("screen: graphics card: {why}"));
                    strikes = if start.elapsed() > Duration::from_secs(5) { 1 } else { strikes + 1 };
                    if strikes >= 3 {
                        crate::log("screen: switching to CPU capture and encoding");
                        cpu = true;
                    } else {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        }
        Ok(())
    }
}

/// `lit` thành `true` ngay khi chụp được hình đầu tiên, dù mạng nghẽn chưa gửi được.
fn pump<S: Source>(source: &mut S, link: &Link, gap: Duration, lit: &Cell<bool>) -> Result<(), Stop> {
    let opened = Instant::now();
    let (mut dirty, mut settle, mut whole) = (true, SETTLE, true);
    let gap = S::GAP.max(gap);
    let mut last: Option<Instant> = None;
    // Nén liền bao nhiêu lần mà không ra gì.
    let mut empty = 0;
    let mut pointer = hands::Pointer::new();
    while link.is_open() {
        let early = last.map_or(Duration::ZERO, |at| gap.saturating_sub(at.elapsed()));
        let wait = match (dirty, link.has_room()) {
            (true, true) => early,
            (true, false) => Duration::from_millis(2),
            (false, _) => Duration::from_millis(20),
        };
        if source.next(wait)? {
            (dirty, settle) = (true, SETTLE);
            lit.set(true);
        }
        if link.has_news() {
            return Err(Stop::Asked);
        }
        if !lit.get() && opened.elapsed() > PATIENCE {
            return Err(Stop::Dark);
        }
        link.cursor(pointer.now());
        if link.wants_whole() {
            (whole, dirty) = (true, true);
        }
        let ready = last.is_none_or(|at| at.elapsed() >= gap);
        if !dirty || !ready || !link.has_room() {
            continue;
        }
        let start = Instant::now();
        last = Some(start);
        // Chưa chụp được gì thì chưa phải lỗi của bộ nén.
        empty += u32::from(lit.get());
        if empty > 90 {
            return Err(Stop::Failed(t!("the encoder produced no picture").into()));
        }
        for mut picture in source.encode(link.rate(), whole)? {
            picture.took = start.elapsed();
            whole &= !picture.whole;
            link.send(&picture);
            empty = 0;
        }
        dirty = settle > 0;
        settle = settle.saturating_sub(1);
    }
    Ok(())
}
