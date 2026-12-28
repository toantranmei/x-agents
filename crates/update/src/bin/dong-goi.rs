//! Dùng khi phát hành. Người dùng thường không cần tới.

use std::path::PathBuf;
use x_agents_update::news::{hex, key_of};
use x_agents_update::pack::pack;

const HELP: &str = "\
x-agents-dong-goi khoa <file>      tạo khoá phát hành: khoá riêng vào <file>, khoá công khai in ra
x-agents-dong-goi goi --ban <số> --ra <thư mục> [--ghi-chu <file>] [--cu <thư mục>]... <hệ>=<thư mục>...
x-agents-dong-goi plugin <nhãn bản phát hành> <thư mục>
                                khoá riêng lấy từ biến môi trường X_AGENTS_KHOA
";

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["khoa", file] => make_key(file),
        ["goi", ref rest @ ..] => goi(rest),
        ["plugin", release, out] => plugin(release, out),
        _ => Err(HELP.into()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn make_key(file: &str) -> Result<(), String> {
    use std::io::Write;
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    // Không bao giờ đè lên khoá đang có: mất nó là không ai cập nhật được nữa.
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(file).map_err(|e| format!("{file}: {e}"))?;
    out.write_all(hex(&key).as_bytes()).map_err(|e| e.to_string())?;
    println!("{}", hex(&x_agents_update::pack::public(&key)));
    Ok(())
}

fn own_key() -> Result<[u8; 32], String> {
    let key = std::env::var("X_AGENTS_KHOA").ok().and_then(|k| key_of(k.trim()));
    key.ok_or("Thiếu X_AGENTS_KHOA.".into())
}

/// Danh sách plugin đã ký và phần riêng của từng plugin, để kèm vào bản phát hành.
fn plugin(release: &str, out: &str) -> Result<(), String> {
    for one in x_agents_update::plugin::pack(release, std::path::Path::new(out), &own_key()?)?.plugins {
        println!("plugin {} {}: {} hệ máy", one.id, one.version, one.systems.len());
    }
    Ok(())
}

fn goi(words: &[&str]) -> Result<(), String> {
    let (mut version, mut out, mut notes) = (None, None, String::new());
    let (mut before, mut trees) = (Vec::new(), Vec::new());
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().copied().ok_or(format!("Thiếu giá trị sau {word}"));
        match *word {
            "--ban" => version = Some(value()?),
            "--ra" => out = Some(PathBuf::from(value()?)),
            "--ghi-chu" => {
                let file = value()?;
                notes = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?.trim().to_owned();
            }
            "--cu" => before.push(PathBuf::from(value()?)),
            other => {
                let (system, dir) = other.split_once('=').ok_or(HELP)?;
                trees.push((system.to_owned(), PathBuf::from(dir)));
            }
        }
    }
    let key = own_key()?;
    let (version, out) = (version.ok_or(HELP)?, out.ok_or(HELP)?);
    if trees.is_empty() {
        return Err(HELP.into());
    }
    let news = pack(version, notes, &trees, &before, &out, &key)?;
    for (system, pieces) in &news.files {
        let size: u64 = pieces.iter().map(|p| p.whole.size).sum();
        println!("{system}: {} file, tải lần đầu {} KB", pieces.len(), size / 1024);
    }
    Ok(())
}
