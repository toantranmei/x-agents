//! Claude thu nhỏ ảnh trước khi vẽ lên terminal. Người dùng bấm vào để xem kỹ, nên phải tìm lại bản gốc: nó nằm trong
//! bản ghi phiên, và nếu là file trong máy thì bản ghi có cả đường dẫn.

use super::Shelf;
use super::shelf::kind;
use base64::Engine;
use image::imageops::FilterType;
use memchr::memmem;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// Hai ảnh lệch nhau trung bình quá mức này thì là hai ảnh khác nhau.
const APART: u32 = 14;
const SIDE: u32 = 12;

/// Bản gốc của ảnh `small` trong phiên `log`.
pub fn find(shelf: &Shelf, log: &Path, small: &Path) -> Option<PathBuf> {
    let small = std::fs::read(small).ok()?;
    let (_, wide, tall) = kind(&small)?;
    let look = sketch(&small)?;
    let mut paths: HashMap<String, String> = HashMap::new();
    let mut best: Option<(u32, u64, Vec<u8>, Option<PathBuf>)> = None;
    let mut consider = |bytes: Vec<u8>, path: Option<PathBuf>| {
        let Some((_, w, h)) = kind(&bytes) else { return };
        // Cùng tỉ lệ, và không nhỏ hơn bản đang có.
        let skew = f64::from(w) * f64::from(tall) / (f64::from(h) * f64::from(wide)).max(1.);
        if !(0.96..1.04).contains(&skew) || w < wide {
            return;
        }
        let Some(far) = sketch(&bytes).map(|s| apart(&s, &look)).filter(|far| *far <= APART) else { return };
        let area = u64::from(w) * u64::from(h);
        if best.as_ref().is_none_or(|(b, a, ..)| (far, u64::MAX - area) < (*b, u64::MAX - *a)) {
            best = Some((far, area, bytes, path));
        }
    };
    let mut file = BufReader::new(std::fs::File::open(log).ok()?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if file.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        // Phần lớn dòng không dính tới ảnh; đọc JSON từng dòng của phiên dài mất cả giây.
        let picture = memmem::find(&line, b"\"base64\"").is_some();
        if !picture && memmem::find(&line, b"\"file_path\"").is_none() {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else { continue };
        for block in value["message"]["content"].as_array().into_iter().flatten() {
            if let (Some(id), Some(path)) = (block["id"].as_str(), block["input"]["file_path"].as_str()) {
                paths.insert(id.to_owned(), path.to_owned());
            }
            let from = block["tool_use_id"].as_str().and_then(|id| paths.get(id)).map(PathBuf::from);
            let inner = block["content"].as_array().into_iter().flatten().chain([block]);
            for data in inner.filter(|b| b["type"] == "image").filter_map(|b| b["source"]["data"].as_str()) {
                if let Ok(bytes) = super::LOOSE.decode(data) {
                    consider(bytes, from.clone());
                }
            }
        }
    }
    let (_, _, bytes, path) = best?;
    // File gốc còn đó và vẫn là ảnh ấy thì mở thẳng nó: có tên, và thường nét hơn bản đã gửi cho Claude.
    let same = |path: &PathBuf| {
        let there = std::fs::read(path).ok().and_then(|b| sketch(&b));
        there.is_some_and(|s| apart(&s, &look) <= APART)
    };
    path.filter(same).or_else(|| shelf.keep(&bytes).map(|k| k.file))
}

/// Bản phác rất nhỏ của ảnh, để so hai ảnh khác cỡ.
fn sketch(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?;
    Some(image.resize_exact(SIDE, SIDE, FilterType::Triangle).into_rgb8().into_raw())
}

fn apart(a: &[u8], b: &[u8]) -> u32 {
    let sum: u32 = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    sum / a.len().max(1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::shelf::png;
    use serde_json::json;

    #[test]
    fn finds_the_picture_claude_shrank() {
        let home = std::env::temp_dir().join(format!("x-agents-goc-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let draw = |side: u32, tint: u8| {
            let px: Vec<u8> =
                (0..side * side).flat_map(|i| [tint, (i / side * 255 / side) as u8, 0]).collect();
            png(side, side, &px, false).unwrap()
        };
        let (red, green, file) = (draw(200, 250), draw(200, 10), home.join("do.png"));
        std::fs::write(&file, &red).unwrap();
        let picture = |b: &[u8]| {
            let data = base64::engine::general_purpose::STANDARD.encode(b);
            json!({ "type": "image", "source": { "type": "base64", "data": data } })
        };
        let say = |content: Value| json!({ "message": { "content": content } }).to_string();
        let log = [
            say(json!([picture(&green)])),
            say(json!([{ "type": "tool_use", "id": "t1", "input": { "file_path": file } }])),
            say(json!([{ "type": "tool_result", "tool_use_id": "t1", "content": [picture(&red)] }])),
        ];
        let to = home.join("phien.jsonl");
        std::fs::write(&to, log.join("\n")).unwrap();
        let shelf = Shelf::new(&home);
        let small = |tint| shelf.keep(&draw(50, tint)).unwrap().file;
        assert_eq!(find(&shelf, &to, &small(250)), Some(file));
        let pasted = find(&shelf, &to, &small(10)).unwrap();
        assert_eq!(std::fs::read(pasted).unwrap(), green);
        assert_eq!(find(&shelf, &to, &small(120)), None);
        std::fs::remove_dir_all(home).unwrap();
    }
}
