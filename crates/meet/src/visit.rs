//! Phía máy mang đi: nhập mã để ghép, rồi nối tới máy đã ghép.

use crate::book::{Book, Peer};
use crate::code::{Secret, tidy};
use crate::host::{Ask, Welcome, short};
use crate::{LONGEST, PAIR, PATIENCE, PROBE, Report, Res, fail, outbound, own_runtime, probe};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, EndpointId, TransportAddr};
use std::net::SocketAddr;
use x_agents_lang::t;

fn no_code() -> &'static str {
    t!("No machine is showing this code. Check each letter, whether the code has expired, \
     and that both machines are online.")
}
pub(crate) fn no_peer() -> &'static str {
    t!("The machine was not found. Check that it is on, online, and still lets other \
     machines connect.")
}

fn old() -> &'static str {
    t!("The two machines run different versions of X Agents. Update both and try again.")
}

/// Máy này, khi đi gọi máy khác.
#[derive(Clone)]
pub struct Visitor {
    pub book: Book,
    pub name: String,
    /// Địa chỉ biết sẵn của cửa ghép và cửa chính bên kia; trống thì tự tìm qua Internet.
    pub door: Option<SocketAddr>,
    pub main: Option<SocketAddr>,
}

impl Visitor {
    pub fn new(book: Book, name: String) -> Self {
        // Chỉ để thử trên một máy không có Internet: `X_AGENTS_GAN=<cửa ghép>,<cửa chính>`.
        let near = std::env::var("X_AGENTS_GAN").unwrap_or_default();
        let mut near = near.split(',').map(|at| at.parse().ok());
        Self { book, name, door: near.next().flatten(), main: near.next().flatten() }
    }
}

/// `lost` là câu cho người dùng khi không thấy máy kia; chi tiết kỹ thuật chỉ ra log.
pub(crate) async fn call(
    endpoint: &Endpoint,
    (id, at): (EndpointId, Option<SocketAddr>),
    speaks: &[u8],
    lost: &str,
) -> Res<Connection> {
    let place = EndpointAddr::from_parts(id, at.map(TransportAddr::Ip));
    match tokio::time::timeout(PATIENCE, endpoint.connect(place, speaks)).await {
        Ok(Ok(connection)) => return Ok(connection),
        Ok(Err(e)) => {
            let why = format!("{e:#}");
            eprintln!("connect to another machine: {why}");
            // Tới được máy kia nhưng nó không biết việc này.
            if why.contains("known protocol") {
                return Err(old().into());
            }
        }
        Err(_) => eprintln!("connect to another machine: more than {} seconds", PATIENCE.as_secs()),
    }
    Err(lost.to_owned())
}

/// Ghép bằng mã đang hiện trên máy kia. Chạy lâu vài giây, gọi ở luồng nền.
pub fn pair(visitor: &Visitor, typed: &str) -> Res<Peer> {
    let code = tidy(typed)
        .ok_or(t!("The code has 10 letters and digits; copy it exactly as shown on the other machine."))?;
    let secret = Secret::of(&code);
    own_runtime()?.block_on(async {
        let endpoint = outbound(&visitor.book).await?;
        let connection = call(&endpoint, (secret.door.public(), visitor.door), PAIR, no_code()).await?;
        let talk = async {
            let (mut out, mut from) = connection.open_bi().await.map_err(fail)?;
            let ask = Ask { name: visitor.name.clone(), proof: secret.prove(endpoint.id()) };
            out.write_all(&serde_json::to_vec(&ask).map_err(fail)?).await.map_err(fail)?;
            out.finish().map_err(fail)?;
            let said = from
                .read_to_end(LONGEST)
                .await
                .map_err(|_| t!("The other machine did not accept this code."))?;
            serde_json::from_slice::<Welcome>(&said).map_err(fail)
        };
        let welcome = tokio::time::timeout(PATIENCE, talk)
            .await
            .map_err(|_| t!("The other machine does not answer."))??;
        connection.close(0u32.into(), b"");
        // Khoá phải đúng dạng thì lần sau mới gọi được.
        let id: EndpointId =
            welcome.id.parse().map_err(|_| t!("The other machine sent an unexpected answer."))?;
        let peer = Peer { id: id.to_string(), name: short(&welcome.name), desk: welcome.desk, of: None };
        visitor.book.remember(peer.clone())?;
        Ok(peer)
    })
}

/// Nối tới máy đã ghép và đo. `on_step` nhận từng câu để hiện trong lúc chờ.
pub fn measure(visitor: &Visitor, peer: &Peer, on_step: impl FnMut(String)) -> Res<Report> {
    let id: EndpointId = peer.id.parse().map_err(|_| t!("The saved key is damaged, please pair again."))?;
    own_runtime()?.block_on(async {
        let endpoint = outbound(&visitor.book).await?;
        let start = std::time::Instant::now();
        let connection = call(&endpoint, (id, visitor.main), PROBE, no_peer()).await?;
        let report = probe::run(&connection, &endpoint, start, on_step).await;
        connection.close(0u32.into(), b"");
        report
    })
}
