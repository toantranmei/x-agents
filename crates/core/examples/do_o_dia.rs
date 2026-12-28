//! Đo tốc độ quét ổ đĩa: `cargo run --release -p x-agents-core --example do_o_dia -- <thư mục>`

use std::time::{Duration, Instant};
use x_agents_core::disk::Disks;

fn main() {
    let root = std::env::args().nth(1).map(Into::into);
    let disks = Disks::new(std::env::temp_dir().join("x-agents-do"));
    let start = Instant::now();
    disks.scan(root, vec![]).unwrap();
    loop {
        let look = disks.look(None);
        if !look.busy {
            let finds = disks.finds();
            println!(
                "{:.2} giây, {} file, {} byte, {} thư mục không đọc được",
                start.elapsed().as_secs_f64(),
                look.files,
                look.bytes,
                look.refused
            );
            println!("dọn nhẹ {}, file lớn {}, kho {}", finds.light.len(), finds.big.len(), finds.junk.len());
            let at = Instant::now();
            disks.look(look.parts.first().map(|p| p.path.clone()));
            println!("mở một thư mục: {:.1} ms", at.elapsed().as_secs_f64() * 1e3);
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
