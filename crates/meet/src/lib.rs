//! Ghép hai máy bằng một mã ngắn, rồi nối thẳng với nhau qua Internet.
//!
//! Mỗi máy có một khoá riêng, nằm yên trong thư mục của x-agents. Ghép xong, hai bên nhớ khoá công khai của nhau
//! và từ đó chỉ nhận đúng máy đã ghép. Mã ghép chỉ dùng một lần, sống mười phút.

mod book;
mod code;
#[cfg(unix)]
pub mod control;
mod desk;
mod host;
mod net;
mod probe;
mod road;
mod visit;
pub mod voice;
mod work;

pub use book::{Book, Peer};
pub use code::tidy;
pub use desk::goods::{self, Item, Offer};
pub use desk::{
    Button, Cursor, Desk, Display, Input, Link, Moved, Picture, Quality, Remote, Sight, Wants, watch,
};
pub use host::{Host, Seen, View};
pub use net::{Net, PORT, why_detour};
pub use probe::{Report, Row};
pub use visit::{Visitor, measure, pair};
pub use work::{Forward, Office, by_words, forward, hang_up, introduce, is_direct, office};

use iroh::endpoint::presets;
use iroh::{Endpoint, SecretKey};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use x_agents_lang::t;

x_agents_lang::watch!();

/// Ghép máy: chỉ chạy trên khoá tạm sinh ra từ mã.
const PAIR: &[u8] = b"x-agents/ghep/1";
/// Đo đường nối, giữa hai máy đã ghép.
const PROBE: &[u8] = b"x-agents/do/1";

/// Lời thoại dài hơn mức này thì không phải của x-agents.
const LONGEST: usize = 4096;
const PATIENCE: Duration = Duration::from_secs(30);

type Res<T> = Result<T, String>;

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Tên máy này, để bên kia nhận ra trong danh sách.
pub fn own_name() -> String {
    if let Some(name) = std::env::var("COMPUTERNAME").ok().filter(|n| cfg!(windows) && !n.is_empty()) {
        return name;
    }
    let tries: &[&[&str]] = &[&["scutil", "--get", "ComputerName"], &["hostname"]];
    let said = tries.iter().find_map(|line| {
        let out = std::process::Command::new(line[0]).args(&line[1..]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    });
    said.filter(|n| !n.is_empty()).unwrap_or_else(|| t!("Unnamed machine").into())
}

async fn open(key: SecretKey, speaks: &[&[u8]], port: Option<u16>) -> Res<Endpoint> {
    let speaks = speaks.iter().map(|s| s.to_vec()).collect();
    let mut making = Endpoint::builder(presets::N0).secret_key(key).alpns(speaks);
    making = making.transport_config(road::config());
    // Chỉ để thử: mở cửa ở đúng cổng này.
    let forced = std::env::var("X_AGENTS_CONG").ok().and_then(|p| p.parse::<u16>().ok());
    // Cổng đang bận (hai bản x-agents cùng chạy) thì lấy cổng nào cũng được.
    let is_free = |at: SocketAddr| std::net::UdpSocket::bind(at).is_ok();
    if let Some(port) = forced.or(port) {
        let v4 = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
        if forced.is_some() || is_free(v4) {
            making = making.bind_addr(v4).map_err(fail)?;
        }
        let v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
        if forced.is_none() && is_free(v6) {
            making = making.bind_addr(v6).map_err(fail)?;
        }
    }
    making.bind().await.map_err(|e| t!("Could not open the network: {e}"))
}

fn runtime() -> Res<tokio::runtime::Runtime> {
    precise_timers();
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(fail)
}

/// Dùng chung cho mọi lần gọi máy khác, sống tới hết chương trình.
fn own_runtime() -> Res<&'static tokio::runtime::Runtime> {
    static OWN: std::sync::OnceLock<Res<tokio::runtime::Runtime>> = std::sync::OnceLock::new();
    OWN.get_or_init(runtime).as_ref().map_err(Clone::clone)
}

/// Cửa để đi gọi máy khác. Mỗi khoá chỉ được mở một cửa: mở hai thì trạm trung gian không biết đưa lời nhắn vào
/// cửa nào. Chỉ gọi trong `own_runtime`.
async fn outbound(book: &Book) -> Res<Endpoint> {
    use tokio::sync::Mutex;
    static DOORS: std::sync::OnceLock<Mutex<Vec<Endpoint>>> = std::sync::OnceLock::new();
    let key = book.key()?;
    let mut doors = DOORS.get_or_init(Mutex::default).lock().await;
    if let Some(door) = doors.iter().find(|d| d.id() == key.public() && !d.is_closed()) {
        return Ok(door.clone());
    }
    let door = open(key, &[], None).await?;
    doors.push(door.clone());
    Ok(door)
}

/// Đồng hồ của Windows mặc định chỉ nhích mỗi 15,6 ms, quá thô để gửi 60 hình một giây.
fn precise_timers() {
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(ms: u32) -> u32;
        }
        // SAFETY: hàm của hệ thống, chỉ nhận một số.
        unsafe { timeBeginPeriod(1) };
    }
}

#[cfg(test)]
mod tests;
