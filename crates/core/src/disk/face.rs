//! Hình của một app trên Mac, lấy từ chính gói của nó.

use std::path::Path;

/// Ảnh PNG cỡ vừa. `None` khi app để hình ở dạng khác.
pub fn face(bundle: &Path) -> Option<Vec<u8>> {
    let info = plist::Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
    let name =
        info.as_dictionary()?.get("CFBundleIconFile")?.as_string()?.trim_end_matches(".icns").to_owned();
    // Tên lấy từ file của người khác: không cho đi ra ngoài gói.
    if name.contains(['/', '\\']) {
        return None;
    }
    pick(&std::fs::read(bundle.join("Contents/Resources").join(name + ".icns")).ok()?)
}

/// File icns là một dãy ảnh, mỗi ảnh có mã 4 chữ và độ dài đứng trước. Lấy ảnh PNG nhỏ nhất mà vẫn đủ nét.
fn pick(icns: &[u8]) -> Option<Vec<u8>> {
    const GOOD: [&[u8]; 6] = [b"ic12", b"ic07", b"ic13", b"ic08", b"ic14", b"ic09"];
    let mut rest = icns.strip_prefix(b"icns")?.get(4..)?;
    let mut best: Option<(usize, &[u8])> = None;
    while rest.len() > 8 {
        let long = u32::from_be_bytes(rest[4..8].try_into().ok()?) as usize;
        let body = rest.get(8..long)?;
        let rank = GOOD.iter().position(|g| *g == &rest[..4]);
        if let Some(rank) = rank.filter(|r| best.is_none_or(|(b, _)| *r < b))
            && body.starts_with(b"\x89PNG")
        {
            best = Some((rank, body));
        }
        rest = &rest[long..];
    }
    best.map(|(_, body)| body.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_smallest_sharp_picture() {
        let own = include_bytes!("../../../app/bieu-tuong/x-agents.icns");
        let png = pick(own).unwrap();
        // Bề ngang nằm ở byte 16 của PNG.
        assert_eq!(png[16..20], 64u32.to_be_bytes());
        for cut in [0, 5, 9, 200, own.len() - 1] {
            pick(&own[..cut]);
        }
        assert!(pick(b"icns\0\0\0\x10ic07\0\0\0\0").is_none());
    }
}
