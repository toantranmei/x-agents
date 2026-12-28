//! Đọc các file cho sẵn vào màn hình terminal và in tốc độ: `cargo run --release --example toc_do_man_hinh -- FILE…`

use std::time::Instant;
use x_agents_core::screen::{Screen, Size};

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("không đọc được file");
        let mut screen = Screen::new(Size::new(120, 40), 5000);
        screen.feed(&bytes[..bytes.len().min(256 * 1024)]);
        let start = Instant::now();
        for part in bytes.chunks(64 * 1024) {
            screen.feed(part);
        }
        let took = start.elapsed().as_secs_f64();
        println!("{:>7.1} MB/s  {path}", bytes.len() as f64 / 1_048_576. / took);
    }
}
