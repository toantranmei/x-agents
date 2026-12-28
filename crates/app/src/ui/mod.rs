//! Giao diện, chia theo atomic design. Tầng dưới không bao giờ biết tầng trên:
//!
//! - `tokens`: màu, cỡ, bo góc. Mọi giá trị nhìn thấy được đều lấy từ đây.
//! - `atoms`: mảnh nhỏ nhất (nút, biểu tượng, ô nhập, chữ, huy hiệu).
//! - `molecules`: vài atom ghép lại cho một việc (dòng menu, tab, thẻ worktree).
//! - `organisms`: một vùng hoàn chỉnh, có dữ liệu và thao tác (cột dự án, hàng tab, menu).
//!
//! Khung trang ghép các organism nằm ở `root::Render`.

pub mod atoms;
pub mod molecules;
pub mod organisms;
pub mod pick;
pub mod tokens;

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push((crate_path(&path), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }

    fn crate_path(path: &Path) -> String {
        path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/")
    }

    /// Giữ giao diện một tông: tầng dưới không gọi tầng trên, và nền, viền chỉ lấy các mức có sẵn trong `tokens`.
    #[test]
    fn layers_and_colors_stay_in_order() {
        let mut all = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui"), &mut all);
        let mut wrong = Vec::new();
        for (path, text) in all.iter().filter(|(p, _)| !p.ends_with("ui/mod.rs")) {
            let above: &[&str] = match path {
                p if p.contains("/atoms/") => &["ui::molecules", "ui::organisms", "crate::root"],
                p if p.contains("/molecules/") => &["ui::organisms", "crate::root"],
                _ => &[],
            };
            let mixed = [
                "base",
                "frame",
                "panel",
                "raised",
                "ring",
                "hover",
                "chosen",
                "around",
                "line",
                "soft_line",
            ]
            .map(|t| format!("tokens::{t}().opacity("));
            for (n, line) in text.lines().enumerate() {
                let bad = above.iter().any(|a| line.contains(a))
                    || mixed.iter().any(|m| line.contains(m))
                    || line.contains("border_color(tokens::dim()") && !path.ends_with("load_panel.rs");
                if bad {
                    wrong.push(format!("{path}:{}: {}", n + 1, line.trim()));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
