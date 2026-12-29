//! Đo: phần nhận ảnh làm chậm chữ thường bao nhiêu.
use std::time::Instant;
use x_agents_core::pictures::{Album, Shelf};
use x_agents_core::screen::{Screen, Size};

fn main() {
    let mut text = Vec::new();
    for i in 0..400_000u32 {
        text.extend_from_slice(
            format!("\x1b[3{}mdòng {i}\x1b[m crates/core/src/daemon.rs: let x = {};\r\n", i % 8, i * 7)
                .as_bytes(),
        );
    }
    let mb = text.len() as f64 / 1e6;
    for round in 0..3 {
        let mut screen = Screen::new(Size::new(120, 40), 5000);
        let start = Instant::now();
        text.chunks(32 * 1024).for_each(|c| drop(screen.feed(c)));
        let plain = mb / start.elapsed().as_secs_f64();
        let mut screen = Screen::new(Size::new(120, 40), 5000);
        let mut album = Album::new(Shelf::new(&std::env::temp_dir()), Vec::new());
        let start = Instant::now();
        for c in text.chunks(32 * 1024) {
            drop(album.take(c, &mut screen));
        }
        println!(
            "lần {round}: chỉ chữ {plain:.0} MB/s, có nhận ảnh {:.0} MB/s",
            mb / start.elapsed().as_secs_f64()
        );
    }
}
