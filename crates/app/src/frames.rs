//! Hình của plugin Trình duyệt, lấy thẳng từ nó qua socket trong máy, không vòng qua daemon và không nén.
//!
//! Trang được cắt thành ô vuông. Trang đổi chỗ nào thì chỉ ô đó được đưa lại lên card đồ hoạ: gõ một chữ chỉ tốn một
//! hai ô thay vì cả trang.

use gpui::RenderImage;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use x_agents_core::web::Frames;

/// Cạnh một ô, theo điểm ảnh thật.
pub const TILE: u32 = 512;
const HEAD: usize = 40;
/// Trang lớn hơn mức này là số liệu hỏng, không phải trang thật.
const MOST: u32 = 16384;

pub enum News {
    /// Các ô vừa đổi của trang cỡ này, và số thứ tự để báo nhận.
    Tiles {
        size: (u32, u32),
        tiles: Vec<((u32, u32), Arc<RenderImage>)>,
        seq: u32,
    },
    /// Con trỏ, liên kết đang rê, menu chuột phải, kết quả tìm.
    Said(serde_json::Value),
    End,
}

/// Nửa để báo nhận. Bỏ nó đi thì đường hình đóng lại.
pub struct Line {
    out: Box<dyn Write + Send>,
    closed: Arc<AtomicBool>,
    close: Box<dyn Fn() + Send>,
}

impl Line {
    pub fn seen(&mut self, seq: u32) {
        let _ = self.out.write_all(&seq.to_le_bytes());
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        (self.close)();
    }
}

#[cfg(unix)]
type Socket = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Socket = std::net::TcpStream;

fn connect(place: &str) -> io::Result<Socket> {
    let socket = Socket::connect(place)?;
    #[cfg(windows)]
    socket.set_nodelay(true)?;
    Ok(socket)
}

/// Xem tab `tab`.
pub fn open(frames: &Frames, tab: &str, on: impl Fn(News) + Send + 'static) -> io::Result<Line> {
    let mut socket = connect(&frames.place)?;
    let mut hello = frames.token.clone().into_bytes();
    hello.push(tab.len().min(255) as u8);
    hello.extend_from_slice(&tab.as_bytes()[..tab.len().min(255)]);
    socket.write_all(&hello)?;
    let (out, end) = (socket.try_clone()?, socket.try_clone()?);
    let closed = Arc::new(AtomicBool::new(false));
    let stop = closed.clone();
    std::thread::Builder::new().name("hình trình duyệt".into()).spawn(move || {
        let _ = read(socket, &on);
        if !stop.load(Ordering::Relaxed) {
            on(News::End);
        }
    })?;
    let close = move || drop(end.shutdown(std::net::Shutdown::Both));
    Ok(Line { out: Box::new(out), closed, close: Box::new(close) })
}

fn read(mut from: impl Read, on: &impl Fn(News)) -> io::Result<()> {
    let mut page = Page::default();
    let mut head = [0; HEAD];
    let mut body = Vec::new();
    loop {
        from.read_exact(&mut head)?;
        let n = |i: usize| u32::from_le_bytes(head[4 + i * 4..8 + i * 4].try_into().unwrap_or_default());
        let (kind, seq, size, at, part, bytes) =
            (n(0), n(1), (n(2), n(3)), (n(4), n(5)), (n(6), n(7)), n(8) as usize);
        if head[..4] != *b"XAGH" || size.0 > MOST || size.1 > MOST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if kind == 1 {
            let inside = at.0 + part.0 <= size.0 && at.1 + part.1 <= size.1;
            if !inside || bytes != part.0 as usize * part.1 as usize * 4 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            page.take(size, at, part, &mut from)?;
            on(News::Tiles { size, tiles: page.cut(at, part), seq });
        } else {
            if bytes > 1 << 20 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            body.resize(bytes, 0);
            from.read_exact(&mut body)?;
            if let Ok(said) = serde_json::from_slice(&body) {
                on(News::Said(said));
            }
        }
    }
}

/// Bản đầy đủ của trang, để cắt lại những ô chỉ đổi một phần.
#[derive(Default)]
struct Page {
    size: (u32, u32),
    dots: Vec<u8>,
}

impl Page {
    /// Đọc phần vừa đổi vào đúng chỗ của nó, không qua vùng nhớ trung gian.
    fn take(
        &mut self,
        size: (u32, u32),
        at: (u32, u32),
        part: (u32, u32),
        from: &mut impl Read,
    ) -> io::Result<()> {
        if self.size != size {
            self.size = size;
            self.dots.clear();
            self.dots.resize(size.0 as usize * size.1 as usize * 4, 255);
        }
        let row = size.0 as usize * 4;
        if part.0 == size.0 {
            let start = at.1 as usize * row;
            return from.read_exact(&mut self.dots[start..start + part.1 as usize * row]);
        }
        for y in at.1..at.1 + part.1 {
            let start = y as usize * row + at.0 as usize * 4;
            from.read_exact(&mut self.dots[start..start + part.0 as usize * 4])?;
        }
        Ok(())
    }

    fn cut(&self, at: (u32, u32), part: (u32, u32)) -> Vec<((u32, u32), Arc<RenderImage>)> {
        let span = |from: u32, len: u32| from / TILE..(from + len).div_ceil(TILE);
        let mut tiles = Vec::new();
        for y in span(at.1, part.1) {
            for x in span(at.0, part.0) {
                let (left, top) = (x * TILE, y * TILE);
                let (w, h) = (TILE.min(self.size.0 - left), TILE.min(self.size.1 - top));
                let mut dots = Vec::with_capacity(w as usize * h as usize * 4);
                for line in top..top + h {
                    let start = (line as usize * self.size.0 as usize + left as usize) * 4;
                    dots.extend_from_slice(&self.dots[start..start + w as usize * 4]);
                }
                let image = image::RgbaImage::from_raw(w, h, dots).unwrap_or_default();
                tiles.push(((x, y), Arc::new(RenderImage::new(vec![image::Frame::new(image)]))));
            }
        }
        tiles
    }
}

/// Các ô đang hiện.
#[derive(Default)]
pub struct Shown {
    pub size: (u32, u32),
    pub tiles: HashMap<(u32, u32), Arc<RenderImage>>,
}

impl Shown {
    /// Trả lại những ô cũ, để gỡ khỏi card đồ hoạ.
    pub fn put(
        &mut self,
        size: (u32, u32),
        tiles: Vec<((u32, u32), Arc<RenderImage>)>,
    ) -> Vec<Arc<RenderImage>> {
        let mut old = if self.size == size { Vec::new() } else { self.clear() };
        self.size = size;
        old.extend(tiles.into_iter().filter_map(|(at, tile)| self.tiles.insert(at, tile)));
        old
    }

    pub fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        self.size = (0, 0);
        self.tiles.drain().map(|(_, tile)| tile).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn packet(kind: u32, size: (u32, u32), at: (u32, u32), part: (u32, u32), body: &[u8]) -> Vec<u8> {
        let mut out = b"XAGH".to_vec();
        for n in [kind, 9, size.0, size.1, at.0, at.1, part.0, part.1, body.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend(body);
        out
    }

    #[test]
    fn a_small_change_redraws_only_its_tile() {
        let size = (1000, 600);
        let mut told = packet(1, size, (0, 0), size, &vec![7; 1000 * 600 * 4]);
        told.extend(packet(1, size, (510, 100), (4, 2), &[1; 4 * 2 * 4]));
        told.extend(packet(2, (0, 0), (0, 0), (0, 0), br#"{"cursor":"pointer"}"#));
        let news = Mutex::new(Vec::new());
        assert!(read(&told[..], &|n| news.lock().unwrap().push(n)).is_err(), "hết dữ liệu thì dừng");
        let news = news.into_inner().unwrap();
        let [News::Tiles { tiles: first, .. }, News::Tiles { tiles: second, seq: 9, .. }, News::Said(said)] =
            &news[..]
        else {
            panic!("thiếu tin")
        };
        assert_eq!((first.len(), second.len()), (4, 2), "vùng đổi nằm vắt qua hai ô");
        assert_eq!(said["cursor"], "pointer");
        let right = &second[1].1;
        assert_eq!(right.as_bytes(0).unwrap()[(100 * 488) * 4..][..12], [1, 1, 1, 1, 1, 1, 1, 1, 7, 7, 7, 7]);
        let mut shown = Shown::default();
        assert!(shown.put(size, first.clone()).is_empty());
        assert_eq!(shown.put(size, second.clone()).len(), 2);
        assert_eq!(shown.put((10, 10), Vec::new()).len(), 4, "đổi cỡ thì bỏ hết ô cũ");
    }

    #[test]
    fn a_broken_packet_is_refused() {
        for bad in [
            packet(1, (100, 100), (90, 0), (20, 1), &[0; 80]),
            packet(1, (100, 100), (0, 0), (10, 10), &[0; 80]),
            packet(1, (99_999, 100), (0, 0), (1, 1), &[0; 4]),
        ] {
            assert_eq!(
                read(&bad[..], &|_| panic!("không được nhận")).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
