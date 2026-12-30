//! Ảnh trong terminal đã giải nén, dùng chung cho mọi ô. Thiếu ảnh thì xin phần chạy nền, hỏng thì tự xin lại.

use crate::ask::{paced, read_file};
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_core::client::Client;

/// Ảnh đã giải nén chiếm quá mức này thì bỏ những ảnh lâu chưa hiện.
const ROOM: usize = 192 * 1024 * 1024;
const MOST: u64 = 128 * 1024 * 1024;
/// Tự thử lại chừng này lần rồi mới để người dùng bấm.
const TRIES: u32 = 4;

pub enum Look {
    Ready(Arc<RenderImage>),
    /// Đã về bao nhiêu trên cả thảy bao nhiêu byte.
    Loading(Option<(u64, u64)>),
    Failed,
}

#[derive(Default)]
struct Entry {
    image: Option<Arc<RenderImage>>,
    /// Cỡ xin lần này. Đổi cỡ chữ thì xin lại, trong lúc chờ vẫn hiện bản cũ.
    size: (u32, u32),
    busy: bool,
    tries: u32,
    used: Option<Instant>,
    far: Option<(u64, u64)>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.image.as_ref().map_or(0, |i| (i.size(0).width.0 * i.size(0).height.0) as usize * 4)
    }
}

thread_local! {
    static ALL: RefCell<HashMap<PathBuf, Entry>> = RefCell::default();
    /// Bản gốc, và bản nhỏ của nó đang vẽ trong terminal.
    static SMALL: RefCell<HashMap<PathBuf, PathBuf>> = RefCell::default();
}

/// `whole` là bản gốc của `small`.
pub fn is_whole_of(whole: &Path, small: &Path) {
    SMALL.with_borrow_mut(|all| all.insert(whole.to_owned(), small.to_owned()));
}

/// Bản đang có sẵn của ảnh này, để hiện ngay trong lúc bản đủ còn đang tải.
pub fn glimpse(file: &Path) -> Option<Arc<RenderImage>> {
    let small = SMALL.with_borrow(|all| all.get(file).cloned());
    ALL.with_borrow(|all| {
        let known = |f: &Path| all.get(f).and_then(|e| e.image.clone());
        known(file).or_else(|| small.and_then(|f| known(&f)))
    })
}

/// Rộng nhất của ảnh trong một câu trả lời, theo điểm ảnh thật: cột chữ của chat không rộng hơn mức này.
const IN_TEXT: u32 = 1400;

/// Ảnh `file` để đặt giữa bài: giữ nguyên tỉ lệ, chỉ thu nhỏ khi quá to.
pub fn in_text(file: &Path, client: &Arc<Client>, cx: &mut App) -> Look {
    get(file, (IN_TEXT, 0), client, cx)
}

/// Ảnh `file` để vẽ rộng `size` điểm ảnh thật. Gọi lúc đang vẽ; có ảnh rồi thì mọi cửa sổ tự vẽ lại.
pub fn get(file: &Path, size: (u32, u32), client: &Arc<Client>, cx: &mut App) -> Look {
    let (look, ask) = ALL.with_borrow_mut(|all| {
        let entry = all.entry(file.to_owned()).or_default();
        entry.used = Some(Instant::now());
        let close = |a: u32, b: u32| a.abs_diff(b) <= 1;
        let fits = close(entry.size.0, size.0) && close(entry.size.1, size.1);
        let ask = !entry.busy && entry.tries < TRIES && (entry.image.is_none() || !fits);
        if ask {
            (entry.busy, entry.size) = (true, size);
        }
        let look = match &entry.image {
            Some(image) => Look::Ready(image.clone()),
            None if entry.tries >= TRIES => Look::Failed,
            None => Look::Loading(entry.far),
        };
        (look, ask)
    });
    if ask {
        fetch(file.to_owned(), size, client.clone(), cx);
    }
    look
}

/// Người dùng bấm vào ảnh hỏng: thử lại từ đầu.
pub fn again(file: &Path, cx: &mut App) {
    ALL.with_borrow_mut(|all| {
        if let Some(entry) = all.get_mut(file).filter(|e| e.image.is_none()) {
            entry.tries = 0;
        }
    });
    cx.refresh_windows();
}

pub fn is_broken(file: &Path) -> bool {
    ALL.with_borrow(|all| all.get(file).is_some_and(|e| e.image.is_none() && e.tries >= TRIES))
}

fn fetch(file: PathBuf, size: (u32, u32), client: Arc<Client>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let tell = paced(|got, whole| {
            let first = ALL.with_borrow_mut(|all| {
                all.get_mut(&file).filter(|e| e.image.is_none()).map(|e| e.far = Some((got, whole)))
            });
            if first.is_some() && got < whole {
                cx.update(|cx| cx.refresh_windows());
            }
        });
        let read = read_file(&client, &file, None, MOST, tell).await;
        let image = match read {
            Ok(Some(whole)) => {
                let (svg, of) = (cx.update(|cx| cx.svg_renderer()), file.clone());
                cx.background_spawn(async move { decode_kind(&of, whole.bytes, size, svg) }).await
            }
            _ => None,
        };
        let failed = image.is_none();
        let old = ALL.with_borrow_mut(|all| {
            let entry = all.entry(file).or_default();
            entry.far = None;
            entry.tries = if failed { entry.tries + 1 } else { 0 };
            if failed {
                return Vec::new();
            }
            entry.busy = false;
            let mut old: Vec<_> = std::mem::replace(&mut entry.image, image).into_iter().collect();
            old.extend(make_room(all));
            old
        });
        cx.update(|cx| {
            old.into_iter().for_each(|image| cx.drop_image(image, None));
            cx.refresh_windows();
        });
        if failed {
            // Vừa nối lại máy, hoặc file còn đang ghi: chờ một chút rồi hỏi lại.
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            ALL.with_borrow_mut(|all| {
                all.values_mut().filter(|e| e.image.is_none()).for_each(|e| e.busy = false)
            });
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

fn make_room(all: &mut HashMap<PathBuf, Entry>) -> Vec<Arc<RenderImage>> {
    let mut total: usize = all.values().map(Entry::bytes).sum();
    if total <= ROOM {
        return Vec::new();
    }
    let mut order: Vec<_> = all.iter().map(|(file, e)| (e.used, file.clone())).collect();
    order.sort();
    let mut gone = Vec::new();
    for (used, file) in order {
        // Ảnh vừa vẽ là ảnh đang nhìn thấy, bỏ nó thì lại phải xin ngay.
        if total <= ROOM || used.is_some_and(|u| u.elapsed() < Duration::from_secs(5)) {
            break;
        }
        if let Some(entry) = all.remove(&file) {
            total -= entry.bytes();
            gone.extend(entry.image);
        }
    }
    gone
}

/// Hai loại mà bộ giải nén chung không đọc được thì đi đường riêng.
fn decode_kind(file: &Path, bytes: Vec<u8>, size: (u32, u32), svg: SvgRenderer) -> Option<Arc<RenderImage>> {
    let end = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    match end.as_str() {
        "svg" => Arc::new(Image::from_bytes(ImageFormat::Svg, bytes)).to_image_data(svg).ok(),
        "avif" => decode(&x_agents_view::avif(&bytes).ok()?, size),
        _ => decode(&bytes, size),
    }
}

/// Giải nén, và thu nhỏ về cỡ sẽ vẽ: vừa nét vừa đỡ tốn bộ nhớ.
fn decode(bytes: &[u8], (width, height): (u32, u32)) -> Option<Arc<RenderImage>> {
    let mut image = image::load_from_memory(bytes).ok()?;
    if width > 0 && height > 0 && (image.width() > width + 1 || image.height() > height + 1) {
        image = image.resize_exact(width, height, image::imageops::FilterType::Triangle);
    }
    // Chỉ cho biết chiều rộng: chiều cao theo tỉ lệ của ảnh.
    if height == 0 && width > 0 && image.width() > width {
        let tall = u64::from(image.height()) * u64::from(width) / u64::from(image.width());
        image = image.resize_exact(width, (tall as u32).max(1), image::imageops::FilterType::Triangle);
    }
    let mut image = image.into_rgba8();
    // Card đồ hoạ nhận thứ tự xanh, lục, đỏ.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}
