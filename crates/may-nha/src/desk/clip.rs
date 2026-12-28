//! Chép bên này, dán bên kia: chữ, hình và file.

use super::Res;
use super::person::as_user;
use super::picture;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Shell::DragQueryFileW;
use x_agents_lang::t;
use x_agents_meet::{Item, Link, Offer, goods};

const DIB: u32 = 8;
const TEXT: u32 = 13;
const FILES: u32 = 15;

/// Đóng lại khi xong, kể cả khi ra giữa chừng: mở mà quên đóng thì cả máy không chép dán được.
struct Open;

impl Open {
    fn new(window: HWND) -> Option<Self> {
        // Chương trình khác đang mở thì chờ một chút.
        for _ in 0..8 {
            // SAFETY: mở được thì `drop` đóng.
            if unsafe { OpenClipboard(window) } != 0 {
                return Some(Self);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: đang mở.
        unsafe { CloseClipboard() };
    }
}

fn format(name: &str) -> u32 {
    // SAFETY: tên sống qua lời gọi.
    unsafe { RegisterClipboardFormatW(crate::place::wide(name).as_ptr()) }
}

/// Đặt các dạng của cùng một thứ vào clipboard.
fn put(window: HWND, all: &[(u32, &[u8])]) -> bool {
    let Some(_open) = Open::new(window) else { return false };
    // SAFETY: mỗi vùng nhớ đủ chỗ cho phần của nó; giao cho clipboard xong thì nó thuộc về hệ thống.
    unsafe {
        EmptyClipboard();
        all.iter().all(|(format, bytes)| {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            let place = GlobalLock(memory).cast::<u8>();
            if place.is_null() {
                return false;
            }
            place.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            GlobalUnlock(memory);
            !SetClipboardData(*format, memory).is_null()
        })
    }
}

/// Chuỗi của Windows, từng byte.
fn letters(text: &str) -> Vec<u8> {
    crate::place::wide(text).into_iter().flat_map(u16::to_le_bytes).collect()
}

pub fn write(window: HWND, text: &str) -> bool {
    put(window, &[(TEXT, &letters(text))])
}

/// Thứ đang nằm trong clipboard, chưa đổi dạng.
enum Found {
    Text(String),
    Png(Vec<u8>),
    Dib(Vec<u8>),
    Files(Vec<PathBuf>),
}

/// Đọc nguyên một dạng. Chỉ gọi khi clipboard đang mở.
unsafe fn take(format: u32) -> Option<Vec<u8>> {
    // SAFETY: vùng nhớ thuộc về hệ thống, chỉ đọc trong lúc clipboard còn mở và không quá cỡ của nó.
    unsafe {
        if IsClipboardFormatAvailable(format) == 0 {
            return None;
        }
        let memory = GetClipboardData(format);
        if memory.is_null() {
            return None;
        }
        let place = GlobalLock(memory).cast::<u8>();
        if place.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(place, GlobalSize(memory)).to_vec();
        GlobalUnlock(memory);
        Some(bytes)
    }
}

fn read() -> Option<Found> {
    let _open = Open::new(null_mut())?;
    // SAFETY: clipboard đang mở; `DragQueryFileW` ghi không quá cỡ đã khai.
    unsafe {
        // Trình giữ mật khẩu đặt dấu này để xin đừng ai chép lại.
        if IsClipboardFormatAvailable(format("ExcludeClipboardContentFromMonitorProcessing")) != 0 {
            return None;
        }
        // Bảng tính chép ra cả chữ lẫn hình; chữ mới là thứ người ta cần.
        if let Some(bytes) = take(TEXT) {
            let text: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .take_while(|c| *c != 0)
                .collect();
            return Some(Found::Text(String::from_utf16_lossy(&text)));
        }
        if IsClipboardFormatAvailable(FILES) != 0 {
            let drop = GetClipboardData(FILES);
            let count = if drop.is_null() { 0 } else { DragQueryFileW(drop, u32::MAX, null_mut(), 0) };
            let name = |i| {
                let mut room = vec![0u16; DragQueryFileW(drop, i, null_mut(), 0) as usize + 1];
                let long = DragQueryFileW(drop, i, room.as_mut_ptr(), room.len() as u32) as usize;
                PathBuf::from(String::from_utf16_lossy(&room[..long]))
            };
            return (count > 0).then(|| Found::Files((0..count).map(name).collect()));
        }
        let png = take(format("PNG")).filter(|b| b.starts_with(b"\x89PNG"));
        png.map(Found::Png).or_else(|| take(DIB).map(Found::Dib))
    }
}

/// Thứ đang mời máy kia lấy.
enum Kept {
    Image(Vec<u8>),
    Files(Vec<(PathBuf, Item)>),
}

#[derive(Default)]
pub struct Clip {
    /// Chữ vừa nhận từ máy kia, để không gửi ngược lại.
    given: Mutex<String>,
    seen: AtomicU32,
    /// Giữ trong lúc chính x-agents đang đặt gì đó vào clipboard.
    busy: Mutex<()>,
    kept: Mutex<Option<(u32, Kept)>>,
    count: AtomicU32,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

fn count() -> u32 {
    // SAFETY: chỉ hỏi một con số.
    unsafe { GetClipboardSequenceNumber() }
}

/// Thư mục mới cho mỗi lần nhận. Những lần cũ hơn một ngày thì dọn.
fn landing(home: &Path) -> Res<PathBuf> {
    let day = Duration::from_secs(24 * 3600);
    for old in std::fs::read_dir(home).into_iter().flatten().flatten() {
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
        if age.is_some_and(|age| age > day) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let place = home.join(now.as_millis().to_string());
    std::fs::create_dir_all(&place).map_err(|e| t!("Could not create {}: {e}", place.display()))?;
    Ok(place)
}

impl Clip {
    fn put(&self, all: &[(u32, &[u8])]) -> Res<()> {
        let _busy = lock(&self.busy);
        let done = put(null_mut(), all);
        self.seen.store(count(), Relaxed);
        if done { Ok(()) } else { Err(t!("A program on the other machine is holding the clipboard.").into()) }
    }

    pub fn paste(&self, text: &str) {
        text.clone_into(&mut lock(&self.given));
        if let Err(e) = self.put(&[(TEXT, &letters(text))]) {
            crate::log(&format!("clipboard: {e}"));
        }
    }

    pub fn take_image(&self, png: &[u8]) -> Res<()> {
        let dib = picture::to_dib(png)?;
        self.put(&[(format("PNG"), png), (DIB, &dib)])
    }

    pub fn take_files(&self, all: &[Item], from: &mut dyn Read) -> Res<()> {
        let tops = as_user(|home| goods::land(&landing(&home)?, all, from, &mut |_| {}))?;
        // Đầu 20 byte: chỗ bắt đầu danh sách, một điểm không dùng, và dấu cho biết chữ rộng hai byte.
        let mut body: Vec<u8> = [20u32, 0, 0, 0, 1].into_iter().flat_map(u32::to_le_bytes).collect();
        tops.iter().for_each(|top| body.extend(letters(&top.to_string_lossy())));
        body.extend([0, 0]);
        self.put(&[(FILES, &body)])
    }

    pub fn give(&self, id: u32, to: &mut dyn Write) -> Res<()> {
        let kept = lock(&self.kept);
        match kept.as_ref().filter(|k| k.0 == id) {
            None => Err(t!("This was already replaced on the clipboard.").into()),
            Some((_, Kept::Image(png))) => {
                let png = png.clone();
                drop(kept);
                goods::give_bytes("hinh.png", &png, to)
            }
            Some((_, Kept::Files(all))) => {
                let all = all.clone();
                drop(kept);
                as_user(|_| goods::give(&all, to, &mut |_| {}))
            }
        }
    }

    fn offer(&self, link: &Link, kept: Kept) {
        let id = self.count.fetch_add(1, Relaxed) + 1;
        let offer = match &kept {
            Kept::Image(png) => {
                Offer { id, image: true, name: t!("picture").into(), count: 1, bytes: png.len() as u64 }
            }
            Kept::Files(all) => {
                let first = all.first().and_then(|a| a.1.path.split('/').next()).unwrap_or_default();
                let bytes = all.iter().map(|a| a.1.size).sum();
                Offer { id, image: false, name: first.to_owned(), count: all.len(), bytes }
            }
        };
        *lock(&self.kept) = Some((id, kept));
        link.offer(offer);
    }

    /// Ngó clipboard đều đều tới khi `on` tắt. Đọc một con số nên không tốn gì.
    pub fn watch(&self, link: &Link, on: &dyn Fn() -> bool) {
        // Thứ đã nằm đó từ trước thì không gửi: người dùng chưa hề chép nó cho máy kia.
        self.seen.store(count(), Relaxed);
        while on() {
            std::thread::sleep(Duration::from_millis(150));
            let busy = lock(&self.busy);
            let now = count();
            if self.seen.swap(now, Relaxed) == now || !link.wants().copies {
                continue;
            }
            let found = read();
            drop(busy);
            match found {
                Some(Found::Text(text)) if !text.is_empty() && *lock(&self.given) != text => {
                    link.copied(text);
                }
                Some(Found::Png(png)) => self.offer(link, Kept::Image(png)),
                Some(Found::Dib(dib)) => {
                    if let Some(png) = picture::to_png(&dib) {
                        self.offer(link, Kept::Image(png));
                    }
                }
                Some(Found::Files(roots)) => match as_user(|_| goods::list(&roots)) {
                    Ok(all) if !all.is_empty() => self.offer(link, Kept::Files(all)),
                    Ok(_) => {}
                    Err(e) => link.tell(e),
                },
                _ => {}
            }
        }
    }
}
