//! Phía máy được nối tới. Chạy nền, chỉ nhận người có đúng mã, tự tắt khi không ai dùng.

use crate::{HEAD, TOKEN, hex, transport};
use ring::rand::SecureRandom;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use x_agents_core::os::{self, Stream};
use x_agents_core::paths::Paths;
use x_agents_core::proto::{self, Frame};
use x_agents_lang::t;

type Res<T> = Result<T, String>;

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Lệnh `x-agents link` mà SSH gọi: mở phần chạy nền, in thông tin nối rồi thoát.
pub fn start(paths: &Paths) -> Res<()> {
    let exe = std::env::current_exe().map_err(fail)?;
    // Có daemon rồi mới có gì để nối tới.
    drop(x_agents_core::client::socket(paths, &exe).map_err(fail)?);
    let mut command = Command::new(exe);
    command
        .arg("link-serve")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(&paths.home);
    // SSH đóng thì phần này vẫn sống.
    os::detach(&mut command);
    let mut child = command.spawn().map_err(fail)?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().ok_or(t!("could not read"))?).read_line(&mut line).map_err(fail)?;
    if line.is_empty() {
        return Err(t!("Could not open a UDP port").into());
    }
    print!("{line}");
    Ok(())
}

/// Phần chạy nền. Trả về khi quá lâu không ai nối.
pub fn serve(paths: &Paths) -> Res<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(fail)?;
    runtime.block_on(async {
        let mut token = [0u8; TOKEN];
        ring::rand::SystemRandom::new().fill(&mut token).map_err(fail)?;
        let made = rcgen::generate_simple_self_signed(vec!["x-agents".to_owned()]).map_err(fail)?;
        let cert = made.cert.der().clone();
        let mark = hex(ring::digest::digest(&ring::digest::SHA256, &cert).as_ref());
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
        let mut config = quinn::ServerConfig::with_single_cert(vec![cert], key).map_err(fail)?;
        config.transport_config(Arc::new(transport()));
        let any = |ip: &str| ip.parse::<std::net::SocketAddr>().map_err(fail);
        let endpoint = quinn::Endpoint::server(config.clone(), any("[::]:0")?)
            .or_else(|_| {
                quinn::Endpoint::server(config, any("0.0.0.0:0").unwrap_or(([0, 0, 0, 0], 0).into()))
            })
            .map_err(fail)?;
        println!("{HEAD} {} {mark} {}", endpoint.local_addr().map_err(fail)?.port(), hex(&token));
        std::io::stdout().flush().map_err(fail)?;

        let open = Arc::new(AtomicUsize::new(0));
        // Lần đầu phải tới ngay. Về sau chờ lâu hơn, phòng khi máy kia ngủ rồi dậy.
        let (mut idle, mut limit) = (Instant::now(), Duration::from_secs(30));
        loop {
            match tokio::time::timeout(Duration::from_secs(5), endpoint.accept()).await {
                Ok(Some(incoming)) => {
                    limit = Duration::from_secs(120);
                    let (paths, open) = (paths.clone(), open.clone());
                    open.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(async move {
                        if let Ok(connection) = incoming.await
                            && let Err(e) = guest(&paths, &connection, &token).await
                        {
                            connection.close(1u32.into(), e.as_bytes());
                        }
                        open.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Ok(None) => return Ok(()),
                Err(_) => {}
            }
            if open.load(Ordering::SeqCst) > 0 {
                idle = Instant::now();
            } else if idle.elapsed() > limit {
                return Ok(());
            }
        }
    })
}

/// Một người đã nối: đưa khung qua lại giữa họ và daemon.
async fn guest(paths: &Paths, connection: &quinn::Connection, token: &[u8; TOKEN]) -> Res<()> {
    let (mut out, mut from) = tokio::time::timeout(Duration::from_secs(5), connection.accept_bi())
        .await
        .map_err(fail)?
        .map_err(fail)?;
    let mut shown = [0u8; TOKEN];
    from.read_exact(&mut shown).await.map_err(fail)?;
    // So hết mọi byte, để thời gian trả lời không hé lộ đúng tới đâu.
    if shown.iter().zip(token).fold(0, |all, (a, b)| all | (a ^ b)) != 0 {
        return Err(t!("wrong token").into());
    }
    let daemon = Stream::connect(paths.socket()).map_err(fail)?;
    let (reading, mut writing) = (daemon.try_clone().map_err(fail)?, daemon.try_clone().map_err(fail)?);
    let (tx, mut frames) = tokio::sync::mpsc::channel::<Frame>(64);
    std::thread::spawn(move || {
        let mut reading = BufReader::with_capacity(64 * 1024, reading);
        while let Ok(Some(frame)) = proto::read_frame(&mut reading) {
            if tx.blocking_send(frame).is_err() {
                return;
            }
        }
    });
    let up = async {
        let mut buf = vec![0u8; 16 * 1024];
        while let Ok(Some(n)) = from.read(&mut buf).await {
            // Phím gõ và lệnh: vài byte vào socket ngay trên máy, không đáng một luồng riêng.
            if writing.write_all(&buf[..n]).is_err() {
                break;
            }
        }
    };
    let down = async {
        while let Some(frame) = frames.recv().await {
            if let Frame::Picture(jpeg) = frame {
                // Mỗi hình một dòng riêng, ưu tiên thấp: hình lớn mất gói cũng không giữ chân chữ.
                let connection = connection.clone();
                tokio::spawn(async move {
                    if let Ok(mut stream) = connection.open_uni().await {
                        let _ = stream.set_priority(-1);
                        if stream.write_all(&jpeg).await.is_ok() {
                            let _ = stream.finish();
                            let _ = stream.stopped().await;
                        }
                    }
                });
                continue;
            }
            let mut body = Vec::new();
            if proto::write_frame(&mut body, &frame).is_err() || out.write_all(&body).await.is_err() {
                break;
            }
        }
    };
    tokio::select! { () = up => {}, () = down => {} }
    let _ = daemon.shutdown(std::net::Shutdown::Both);
    Ok(())
}
