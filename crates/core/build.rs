//! Đóng dấu bản build theo nội dung mã nguồn: cùng mã thì cùng dấu dù build ở máy nào,
//! nhờ vậy app biết daemon ở đây hay ở máy khác có phải bản cũ không.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

fn collect(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push((path.to_string_lossy().replace('\\', "/"), bytes));
        }
    }
}

fn main() {
    let mut files = Vec::new();
    for dir in ["src", "../pty/src", "../cli/src", "../link/src"] {
        println!("cargo:rerun-if-changed={dir}");
        collect(Path::new(dir), &mut files);
    }
    files.sort();
    let mut hash = DefaultHasher::new();
    files.hash(&mut hash);
    println!("cargo:rustc-env=X_AGENTS_BUILD={:016x}", hash.finish());
}
