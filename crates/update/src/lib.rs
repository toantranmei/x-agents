//! Tự cập nhật từ GitHub Releases.
//!
//! Mỗi bản phát hành có một tờ khai `ban-moi.json` đã ký: liệt kê từng file của từng hệ máy, dấu của nó, và nơi
//! lấy nó. Máy này so tờ khai với những gì đang có, chỉ tải phần khác, mà phần khác cũng chỉ tải miếng vá so với
//! file đang có. Mọi byte đều được đối chiếu với tờ khai trước khi dùng, nên GitHub hay đường truyền có bị ai can
//! thiệp thì cùng lắm là không cập nhật được.

#[cfg(feature = "net")]
mod fetch;
#[cfg(feature = "net")]
pub mod newest;
pub mod news;
#[cfg(feature = "pack")]
pub mod pack;
mod patch;
mod place;
#[cfg(feature = "net")]
pub mod plugin;
mod swap;

#[cfg(feature = "net")]
pub use fetch::{Found, bring, look};
pub use news::{News, Piece, Version, digest};
pub use patch::unpack;
pub use place::Place;

x_agents_lang::watch!();
pub use swap::{Start, fine, install, note_start, put_back};

pub type Res<T> = Result<T, String>;

/// Tờ khai của bản đang cài, nằm cạnh chương trình. Bản tự build thì không có.
pub const SHEET: &str = "ban.json";
/// Tên tờ khai ở nơi phát hành.
pub const LATEST: &str = "ban-moi.json";

/// `chủ/kho` trên GitHub. Trống là chưa phát hành ở đâu.
pub fn address() -> Option<&'static str> {
    Some(include_str!("../noi-phat-hanh").trim()).filter(|a| !a.is_empty())
}

/// Khoá công khai của người phát hành; khoá riêng chỉ nằm ở máy họ và trong GitHub Actions.
pub fn key() -> Option<[u8; 32]> {
    news::key_of(include_str!("../khoa-cong-khai").trim())
}

pub(crate) fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn at<E: std::fmt::Display>(path: &std::path::Path) -> impl Fn(E) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}
