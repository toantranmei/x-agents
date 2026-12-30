//! Cửa nhận lời gọi từ công cụ khác trên máy này: `POST http://127.0.0.1:<cổng>/hook/<khoá>`.
//!
//! Chỉ nghe trên chính máy. Muốn dịch vụ trên mạng gọi tới thì người dùng tự nối bằng đường hầm của họ.

use super::engine::{Call, lock};
use crate::paths::Paths;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Cổng quen, để địa chỉ đã đưa cho công cụ khác không đổi sau mỗi lần bật máy.
const PORT: u16 = 47_823;
const MOST: usize = 1024 * 1024;

pub struct Hooks {
    port: Arc<Mutex<Option<u16>>>,
    calls: Mutex<Sender<Call>>,
    keep: std::path::PathBuf,
}

impl Hooks {
    pub fn open(paths: &Paths, calls: Sender<Call>) -> Self {
        Self { port: Arc::default(), calls: Mutex::new(calls), keep: paths.home.join("bots-cong") }
    }

    pub fn address(&self) -> String {
        lock(&self.port).map_or_else(String::new, |p| format!("http://127.0.0.1:{p}/hook/"))
    }

    /// Chỉ mở cửa khi có việc cần tới nó.
    pub fn ensure(&self) -> std::io::Result<()> {
        let mut port = lock(&self.port);
        if port.is_some() {
            return Ok(());
        }
        let last =
            std::fs::read_to_string(&self.keep).ok().and_then(|p| p.trim().parse().ok()).unwrap_or(PORT);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, last))
            .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
        let own = listener.local_addr()?.port();
        std::fs::write(&self.keep, own.to_string())?;
        *port = Some(own);
        let calls = lock(&self.calls).clone();
        std::thread::Builder::new().name("hooks".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let calls = calls.clone();
                std::thread::spawn(move || {
                    let _ = answer(&stream, &calls);
                });
            }
        })?;
        Ok(())
    }
}

fn answer(stream: &TcpStream, calls: &Sender<Call>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut input = BufReader::new(stream.take(MOST as u64 + 64 * 1024));
    let mut head = String::new();
    input.read_line(&mut head)?;
    let mut words = head.split_whitespace();
    let (method, target) =
        (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
    let mut size = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            size = value.trim().parse().unwrap_or(0);
        }
    }
    let path = target.split('?').next().unwrap_or_default();
    let key =
        path.strip_prefix("/hook/").filter(|k| k.len() >= 16 && k.chars().all(|c| c.is_ascii_alphanumeric()));
    let (code, said) = match key {
        _ if size > MOST => ("413 Payload Too Large", "too large\n"),
        Some(key) if matches!(method.as_str(), "POST" | "GET" | "PUT") => {
            let mut body = vec![0; size];
            input.read_exact(&mut body)?;
            let query = target.split_once('?').map(|(_, q)| q.to_owned()).unwrap_or_default();
            let body = String::from_utf8_lossy(&body).into_owned();
            let body = [query, body].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n");
            // Khoá sai hay đúng đều trả lời như nhau: người dò khoá không biết được gì.
            let _ = calls.send(Call::Hook { key: key.to_owned(), body: body.chars().take(20_000).collect() });
            ("202 Accepted", "ok\n")
        }
        _ => ("404 Not Found", "not found\n"),
    };
    let mut out = stream;
    write!(out, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len())
}

pub fn new_key() -> String {
    crate::chat::new_key().replace('-', "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn takes_calls_from_this_machine() {
        let dir = std::env::temp_dir().join(format!("x-agents-hook-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bots-cong"), "0").unwrap();
        let (tx, rx) = channel();
        let hooks = Hooks::open(&Paths::at(&dir), tx);
        hooks.ensure().unwrap();
        let address = hooks.address();
        let port: u16 = address.split(':').nth(2).unwrap().split('/').next().unwrap().parse().unwrap();
        let call = |request: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut said = String::new();
            let _ = stream.read_to_string(&mut said);
            said
        };
        let key = new_key();
        let said = call(&format!("POST /hook/{key}?a=1 HTTP/1.1\r\nContent-Length: 4\r\n\r\nxong"));
        assert!(said.starts_with("HTTP/1.1 202"), "{said}");
        let Call::Hook { key: got, body } = rx.recv().unwrap() else { panic!() };
        assert_eq!((got, body.as_str()), (key.clone(), "a=1\nxong"));
        assert!(call("GET /etc/passwd HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert!(
            call(&format!("POST /hook/{key} HTTP/1.1\r\nContent-Length: 9999999\r\n\r\n"))
                .starts_with("HTTP/1.1 413")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
