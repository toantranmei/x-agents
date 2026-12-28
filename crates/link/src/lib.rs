//! Đường nối nhanh giữa hai máy, chạy trên QUIC (UDP), cho mạng yếu hoặc hay đổi mạng.
//!
//! Vẫn vào bằng SSH: SSH đưa cho hai bên một chứng chỉ và một mã dùng riêng cho lần này. Sau đó dữ liệu
//! đi qua UDP, nên mất gói không làm mọi thứ đứng chờ, hình trình duyệt không chặn phím gõ, và đổi từ
//! wifi sang 4G không đứt. UDP bị chặn thì tự quay về SSH.

mod client;
mod server;

pub use client::connect;
pub use server::{serve, start};

use std::time::Duration;

x_agents_lang::watch!();

/// Dòng máy kia in ra qua SSH: cổng, dấu chứng chỉ, mã vào cửa.
const HEAD: &str = "LINK";
const TOKEN: usize = 32;

#[cfg(unix)]
type Async = tokio::net::UnixStream;
#[cfg(windows)]
type Async = tokio::net::TcpStream;

fn to_async(stream: x_agents_core::os::Stream) -> Option<Async> {
    let stream = x_agents_core::os::into_std(stream);
    stream.set_nonblocking(true).ok()?;
    Async::from_std(stream).ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    text.len().is_multiple_of(2).then_some(())?;
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn transport() -> quinn::TransportConfig {
    let mut config = quinn::TransportConfig::default();
    config.keep_alive_interval(Some(Duration::from_secs(3)));
    config.max_idle_timeout(Some(quinn::IdleTimeout::try_from(Duration::from_secs(15)).expect("valid")));
    // Mất gói do sóng yếu không có nghĩa là đường tắc: BBR không giảm tốc vì chuyện đó.
    config.congestion_controller_factory(std::sync::Arc::new(quinn::congestion::BbrConfig::default()));
    config
}
