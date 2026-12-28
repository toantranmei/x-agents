//! Phía app: thử đường nhanh trước, không được thì dùng SSH.

use crate::{HEAD, TOKEN, transport, unhex};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, SignatureScheme};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use x_agents_core::client::{Client, Incoming};
use x_agents_core::os::Stream;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{self, Frame};
use x_agents_core::remote::{self, Machine};
use x_agents_core::scope::Scope;
use x_agents_lang::t;

/// Nối tới `machine`. `true` ở kết quả là đang đi đường nhanh.
pub fn connect(
    paths: &Paths,
    machine: &Machine,
    on_message: impl FnMut(Incoming) + Send + 'static,
) -> Result<(Arc<Client>, bool), String> {
    if machine.fast
        && let Some(line) = open(machine)
    {
        let end = line.try_clone().map_err(|e| e.to_string())?;
        let close = move || drop(end.shutdown(std::net::Shutdown::Both));
        let reading = line.try_clone().map_err(|e| e.to_string())?;
        let client = Client::over(reading, line, close, Scope { machine: machine.id }, on_message);
        return client.map(|c| (c, true)).map_err(|e| e.to_string());
    }
    remote::connect(paths, machine, on_message).map(|c| (c, false))
}

/// `None` nghĩa là đường này không dùng được lúc này; SSH sẽ nói rõ vì sao nếu cả nó cũng hỏng.
fn open(machine: &Machine) -> Option<Stream> {
    let said = remote::run(&machine.host, "link").ok()?;
    let line = said.lines().find_map(|l| l.strip_prefix(HEAD))?;
    let mut parts = line.split_whitespace();
    let port: u16 = parts.next()?.parse().ok()?;
    let mark = unhex(parts.next()?)?;
    let token: [u8; TOKEN] = unhex(parts.next()?)?.try_into().ok()?;
    let host = remote::address(&machine.host)?;
    let places: Vec<SocketAddr> = (host.as_str(), port).to_socket_addrs().ok()?.collect();

    let (ours, theirs) = Stream::pair().ok()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("fast link".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
                return;
            };
            runtime.block_on(async {
                let Some((endpoint, connection)) = dial(&places, mark).await else { return };
                let Ok((mut out, from)) = connection.open_bi().await else { return };
                if out.write_all(&token).await.is_err() {
                    return;
                }
                let Some(theirs) = crate::to_async(theirs) else { return };
                let _ = tx.send(());
                carry(theirs, &connection, out, from).await;
                connection.close(0u32.into(), b"");
                endpoint.wait_idle().await;
            });
        })
        .ok()?;
    rx.recv().ok().map(|()| ours)
}

async fn dial(places: &[SocketAddr], mark: Vec<u8>) -> Option<(quinn::Endpoint, quinn::Connection)> {
    let crypto = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(mark)))
        .with_no_client_auth();
    let mut config =
        quinn::ClientConfig::new(Arc::new(quinn::crypto::rustls::QuicClientConfig::try_from(crypto).ok()?));
    config.transport_config(Arc::new(transport()));
    for place in places {
        let any: SocketAddr = if place.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }.parse().ok()?;
        let mut endpoint = quinn::Endpoint::client(any).ok()?;
        endpoint.set_default_client_config(config.clone());
        let Ok(connecting) = endpoint.connect(*place, "x-agents") else { continue };
        // UDP bị chặn thì không ai trả lời: đừng bắt người dùng chờ lâu.
        if let Ok(Ok(connection)) = tokio::time::timeout(Duration::from_secs(3), connecting).await {
            return Some((endpoint, connection));
        }
    }
    None
}

/// Gộp dòng chính và các dòng hình thành một chuỗi khung cho `Client`.
async fn carry(
    local: crate::Async,
    connection: &quinn::Connection,
    mut out: quinn::SendStream,
    mut from: quinn::RecvStream,
) {
    let (mut local_in, mut local_out) = local.into_split();
    let (tx, mut frames) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    let main = tx.clone();
    let lines = async move {
        loop {
            let mut head = [0u8; 5];
            if from.read_exact(&mut head).await.is_err() {
                return;
            }
            let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
            if len > proto::MAX_FRAME {
                return;
            }
            let mut frame = vec![0u8; 5 + len];
            frame[..5].copy_from_slice(&head);
            if from.read_exact(&mut frame[5..]).await.is_err() || main.send(frame).await.is_err() {
                return;
            }
        }
    };
    let pictures = async {
        // Mỗi hình một dòng, nên hình sau có thể tới trước. Dòng được mở theo đúng thứ tự của hình.
        let shown = Arc::new(AtomicU64::new(0));
        let mut count = 0;
        while let Ok(mut stream) = connection.accept_uni().await {
            count += 1;
            let (tx, shown, mine) = (tx.clone(), shown.clone(), count);
            tokio::spawn(async move {
                let Ok(mut jpeg) = stream.read_to_end(proto::MAX_FRAME).await else { return };
                if shown.fetch_max(mine, Relaxed) > mine {
                    // Đã có hình mới hơn. Vẫn đưa một hình trống, để app báo nhận cho đủ số.
                    jpeg.clear();
                }
                let mut body = Vec::with_capacity(jpeg.len() + 5);
                if proto::write_frame(&mut body, &Frame::Picture(jpeg)).is_ok() {
                    let _ = tx.send(body).await;
                }
            });
        }
    };
    let down = async {
        while let Some(frame) = frames.recv().await {
            if local_out.write_all(&frame).await.is_err() {
                return;
            }
        }
    };
    let up = async {
        let mut buf = vec![0u8; 16 * 1024];
        while let Ok(n @ 1..) = local_in.read(&mut buf).await {
            if out.write_all(&buf[..n]).await.is_err() {
                return;
            }
        }
    };
    tokio::select! { () = lines => {}, () = pictures => {}, () = down => {}, () = up => {} }
}

/// `ring` chưa có thuật toán chống máy tính lượng tử, nhưng nhẹ và build được ở mọi nơi. Mã vào cửa thì đi
/// qua SSH nên không phụ thuộc chỗ này.
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Chỉ tin đúng chứng chỉ mà SSH vừa đưa.
#[derive(Debug)]
struct Pinned(Vec<u8>);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if ring::digest::digest(&ring::digest::SHA256, cert).as_ref() == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::General(t!("unknown certificate").into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General(t!("QUIC only uses TLS 1.3").into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let provider = provider();
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            signed,
            &provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}
