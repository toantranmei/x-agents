//! Màn hình của máy ở nhà, phần không dính tới giao diện: giải nén hình, đổi phím và chuột.

pub mod choice;
pub mod grab;
pub mod keys;
pub mod layer;
pub mod mouse;
pub mod speaker;
mod units;

#[cfg(target_os = "macos")]
#[path = "decode_mac.rs"]
pub mod decode;
#[cfg(not(target_os = "macos"))]
#[path = "decode_cpu.rs"]
pub mod decode;
