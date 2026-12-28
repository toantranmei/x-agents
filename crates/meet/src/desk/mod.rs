//! Xem và điều khiển màn hình của máy đã ghép.
//!
//! Chuột di chuyển đi bằng gói rời, mất thì thôi vì vị trí sau thay vị trí trước. Bấm, cuộn, gõ phím đi theo
//! luồng có thứ tự và mang theo vị trí chuột. Hình đi bằng gói rời có dự phòng; mạng không kịp thì máy nhà
//! **không nén** hình mới chứ không xếp hàng, nên hình tới nơi luôn là hình gần nhất.

pub mod goods;
mod host;
mod pace;
mod parcel;
mod pipe;
#[cfg(test)]
mod tests;
mod visit;
mod wire;

pub(crate) use host::serve;
pub use host::{Desk, Link};
pub use visit::{Moved, Remote, Sight, watch};
pub use wire::{Button, Cursor, Display, Input, Picture, Quality, Wants};

/// Xem và điều khiển màn hình, giữa hai máy đã ghép.
pub(crate) const DESK: &[u8] = b"x-agents/man-hinh/3";
