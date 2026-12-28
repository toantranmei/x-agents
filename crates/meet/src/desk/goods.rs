//! Ảnh và file đi giữa hai máy. Mỗi chuyến một luồng riêng, nên chuột, phím và hình không phải chờ.

use crate::{Res, fail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Một file. `path` tính từ thư mục được chép, ngăn bằng `/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    pub size: u64,
}

/// Thứ vừa được chép bên máy nhà, chưa gửi đi. Máy đi xem muốn thì xin theo `id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: u32,
    /// Là một hình PNG, không phải file.
    pub image: bool,
    pub name: String,
    pub count: usize,
    pub bytes: u64,
}

/// Lời mở đầu của mỗi chuyến.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Errand {
    /// Hình PNG dài chừng này.
    Image(u64),
    Files(Vec<Item>),
    Fetch(u32),
}

pub(crate) const BIGGEST_IMAGE: u64 = 64 * 1024 * 1024;
const MOST_ITEMS: usize = 20_000;
const LONGEST_HEAD: usize = 8 * 1024 * 1024;

pub(crate) fn say(what: &impl Serialize, to: &mut dyn Write) -> Res<()> {
    let body = serde_json::to_vec(what).map_err(fail)?;
    to.write_all(&(body.len() as u32).to_le_bytes()).map_err(fail)?;
    to.write_all(&body).map_err(fail)
}

pub(crate) fn hear<T: DeserializeOwned>(from: &mut dyn Read) -> Res<T> {
    let mut length = [0; 4];
    from.read_exact(&mut length).map_err(fail)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > LONGEST_HEAD {
        return Err(t!("The other machine sent something unexpected.").into());
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).map_err(fail)?;
    serde_json::from_slice(&body).map_err(fail)
}

/// Mọi file bên trong các mục được chép. Bỏ qua lối tắt, kẻo đi vòng tròn hay ra khỏi chỗ được chép.
pub fn list(roots: &[PathBuf]) -> Res<Vec<(PathBuf, Item)>> {
    let mut all = Vec::new();
    let named = |p: &Path| Some(p.file_name()?.to_string_lossy().into_owned());
    let mut todo: Vec<(PathBuf, String)> =
        roots.iter().filter_map(|r| Some((r.clone(), named(r)?))).rev().collect();
    while let Some((real, path)) = todo.pop() {
        let about =
            std::fs::symlink_metadata(&real).map_err(|e| t!("Could not read {}: {e}", real.display()))?;
        if about.is_dir() {
            let inside =
                std::fs::read_dir(&real).map_err(|e| t!("Could not read {}: {e}", real.display()))?;
            for entry in inside.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                todo.push((entry.path(), format!("{path}/{name}")));
            }
        } else if about.is_file() {
            all.push((real, Item { path, size: about.len() }));
        }
        if all.len() + todo.len() > MOST_ITEMS {
            return Err(t!("Too many files. Compress them into one file, then copy.").into());
        }
    }
    Ok(all)
}

/// Gửi danh sách rồi tới nội dung. `on` nhận tổng số byte đã gửi.
pub fn give(all: &[(PathBuf, Item)], to: &mut dyn Write, on: &mut dyn FnMut(u64)) -> Res<()> {
    let names: Vec<&Item> = all.iter().map(|a| &a.1).collect();
    say(&Ok::<_, String>(names), to)?;
    pour(all, to, on)
}

/// Như `give`, cho một thứ đang nằm trong bộ nhớ.
pub fn give_bytes(name: &str, bytes: &[u8], to: &mut dyn Write) -> Res<()> {
    say(&Ok::<_, String>([Item { path: name.to_owned(), size: bytes.len() as u64 }]), to)?;
    to.write_all(bytes).map_err(fail)
}

pub(crate) fn pour(all: &[(PathBuf, Item)], to: &mut dyn Write, on: &mut dyn FnMut(u64)) -> Res<()> {
    let mut done = 0;
    for (real, item) in all {
        let mut file = File::open(real).map_err(|e| t!("Could not open {}: {e}", item.path))?;
        copy(&mut file, to, item.size, &mut done, on).map_err(|e| format!("{}: {e}", item.path))?;
    }
    Ok(())
}

/// Đúng `size` byte, vì bên kia đếm byte để biết file sau bắt đầu ở đâu.
fn copy(
    from: &mut dyn Read,
    to: &mut dyn Write,
    size: u64,
    done: &mut u64,
    on: &mut dyn FnMut(u64),
) -> Res<()> {
    let mut left = size;
    let mut block = vec![0; 64 * 1024];
    while left > 0 {
        let most = block.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = from.read(&mut block[..most]).map_err(fail)?;
        if n == 0 {
            return Err(t!("interrupted").into());
        }
        to.write_all(&block[..n]).map_err(fail)?;
        left -= n as u64;
        *done += n as u64;
        on(*done);
    }
    Ok(())
}

/// Tên do máy kia đưa: chỉ được nằm trong thư mục đích, và Windows phải tạo được.
fn tame(name: &str) -> Option<String> {
    let odd = |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    let name: String = name.chars().map(|c| if odd(c) { '_' } else { c }).collect();
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return None;
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let port = |of: &str| {
        stem.strip_prefix(of).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_numeric()))
    };
    let taken = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT");
    Some(if taken { format!("_{name}") } else { name.to_owned() })
}

/// `anh.png` đã có thì thành `anh (2).png`.
fn unused(into: &Path, name: &str) -> String {
    let (stem, end) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let tries = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{stem} ({n}){end}")));
    tries.into_iter().find(|n| std::fs::symlink_metadata(into.join(n)).is_err()).unwrap_or_default()
}

/// Ghi các file vào `into`, không đè lên gì đang có. Trả về những mục nằm ngay trong `into`.
pub fn land(into: &Path, all: &[Item], from: &mut dyn Read, on: &mut dyn FnMut(u64)) -> Res<Vec<PathBuf>> {
    if all.len() > MOST_ITEMS {
        return Err(t!("Too many files.").into());
    }
    std::fs::create_dir_all(into).map_err(|e| t!("Could not create {}: {e}", into.display()))?;
    let mut tops: Vec<(String, PathBuf)> = Vec::new();
    let mut done = 0;
    for item in all {
        let mut parts = item.path.split('/');
        let odd = || t!("Unexpected file name: {}", item.path);
        let first = parts.next().and_then(tame).ok_or_else(odd)?;
        let top = match tops.iter().find(|t| t.0 == first) {
            // Hai file trùng tên thì mới cần tên khác; cùng thư mục thì vào chung.
            Some((_, top)) if item.path.contains('/') => top.clone(),
            _ => {
                let top = into.join(unused(into, &first));
                tops.push((first, top.clone()));
                top
            }
        };
        let mut place = top;
        for part in parts {
            place.push(tame(part).ok_or_else(odd)?);
        }
        if let Some(dir) = place.parent() {
            std::fs::create_dir_all(dir).map_err(|e| t!("Could not create {}: {e}", dir.display()))?;
        }
        let mut file =
            File::create_new(&place).map_err(|e| t!("Could not write {}: {e}", place.display()))?;
        if let Err(e) = copy(from, &mut file, item.size, &mut done, on) {
            // Nửa file thì đừng để lại, kẻo tưởng là đủ.
            drop(file);
            let _ = std::fs::remove_file(&place);
            return Err(format!("{}: {e}", item.path));
        }
    }
    Ok(tops.into_iter().map(|t| t.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::dir;

    #[test]
    fn a_folder_arrives_whole_and_replaces_nothing() {
        let (from, to) = (dir("hang-di"), dir("hang-den"));
        std::fs::create_dir_all(from.join("bộ/trong")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("bộ/a.txt"), "một").unwrap();
        std::fs::write(from.join("bộ/trong/b.bin"), vec![7; 200_000]).unwrap();
        std::fs::write(from.join("c.txt"), "").unwrap();
        std::fs::write(to.join("c.txt"), "của người khác").unwrap();
        let all = list(&[from.join("bộ"), from.join("c.txt")]).unwrap();
        let mut road = Vec::new();
        let mut last = 0;
        give(&all, &mut road, &mut |n| last = n).unwrap();
        let mut road = &road[..];
        let items = hear::<Res<Vec<Item>>>(&mut road).unwrap().unwrap();
        let tops = land(&to, &items, &mut road, &mut |_| {}).unwrap();
        assert_eq!(tops, [to.join("bộ"), to.join("c (2).txt")]);
        assert_eq!(std::fs::read(to.join("bộ/trong/b.bin")).unwrap().len(), 200_000);
        assert_eq!(std::fs::read_to_string(to.join("c.txt")).unwrap(), "của người khác");
        assert_eq!(last, items.iter().map(|i| i.size).sum::<u64>());

        // Đứt giữa chừng thì không để lại nửa file.
        let cut = [Item { path: "d.txt".into(), size: 10 }];
        assert!(land(&to, &cut, &mut &b"123"[..], &mut |_| {}).is_err());
        assert!(!to.join("d.txt").exists());
        for d in [from, to] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_name_cannot_leave_the_folder() {
        for bad in ["..", ".", "", " ", "..."] {
            assert_eq!(tame(bad), None);
        }
        assert_eq!(tame(r"..\..\a:b").unwrap(), ".._.._a_b");
        assert_eq!(tame("nul.txt").unwrap(), "_nul.txt");
        assert_eq!(tame("com1").unwrap(), "_com1");
        assert_eq!(tame("Báo cáo.docx").unwrap(), "Báo cáo.docx");
        let to = dir("hang-la");
        let sly = [Item { path: "a/../../b".into(), size: 0 }];
        assert!(land(&to, &sly, &mut &[][..], &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(to);
    }
}
