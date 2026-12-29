//! Cổng web đang mở trên máy này, kèm chương trình và thư mục của nó.

use memchr::memmem;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub port: u16,
    pub program: String,
    /// Chạy từ bên trong chỗ làm việc được hỏi.
    pub here: bool,
    /// Tên trang đang chạy ở đó, nếu biết.
    #[serde(default)]
    pub title: String,
}

/// Cổng mà các tiến trình này đang mở, kèm số của tiến trình.
pub fn of(pids: &[u32]) -> Vec<(u32, u16)> {
    if pids.is_empty() {
        return Vec::new();
    }
    let all = open_ports(Some(pids));
    all.into_iter().filter(|o| pids.contains(&o.pid)).map(|o| (o.pid, o.port)).collect()
}

struct Open {
    pid: u32,
    port: u16,
    program: String,
    cwd: Option<PathBuf>,
}

/// Agent mở cổng cho riêng nó dùng, không phải trang web nào. Claude Code đặt tên file chạy theo số phiên bản.
pub fn is_agent(program: &str) -> bool {
    let name = program.strip_suffix(".exe").unwrap_or(program).to_lowercase();
    let version = name.split('.').count() == 3 && name.split('.').all(|p| p.parse::<u32>().is_ok());
    version
        || name.starts_with("x-agents")
        || ["claude", "codex", "cursor", "cursor-agent", "gemini", "opencode"].contains(&name.as_str())
}

/// Kho dữ liệu, máy ảo, công cụ nền: không phải trang web, và gửi câu hỏi lạ tới thì chúng ghi lỗi hoặc treo.
fn is_not_web(program: &str) -> bool {
    let name = program.strip_suffix(".exe").unwrap_or(program).to_lowercase();
    const NOT: [&str; 14] = [
        "postgres",
        "mysqld",
        "mariadbd",
        "redis-server",
        "mongod",
        "memcached",
        "sshd",
        "adb",
        "qemu",
        "rapportd",
        "controlce",
        "svchost",
        "beam.smp",
        "gpg-agent",
    ];
    NOT.iter().any(|n| name.starts_with(n))
}

/// Cổng này có trả lời như một trang web không, và tên trang. Nối được mà chưa kịp trả lời thì vẫn tính: máy chủ
/// phát triển hay phải dựng trang trước đã.
fn page(port: u16) -> Option<String> {
    const SOON: Duration = Duration::from_millis(400);
    let hosts: [IpAddr; 2] = [Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
    let mut line = hosts.iter().find_map(|h| TcpStream::connect_timeout(&(*h, port).into(), SOON).ok())?;
    let _ = line.set_read_timeout(Some(SOON));
    let ask =
        format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html\r\nConnection: close\r\n\r\n");
    line.write_all(ask.as_bytes()).ok()?;
    let (start, mut got, mut part) = (Instant::now(), Vec::new(), [0; 8192]);
    // Tên trang nằm ở đầu, không cần đọc hết.
    while got.len() < 64 * 1024 && start.elapsed() < SOON * 2 {
        match line.read(&mut part) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&part[..n]),
            Err(e) if got.is_empty() && matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Some(String::new());
            }
            Err(_) => break,
        }
        if memmem::find(&got, b"</title>").is_some() {
            break;
        }
    }
    // Byte 0x15 là máy chủ chỉ nói HTTPS.
    (got.starts_with(b"HTTP/") || got.first() == Some(&0x15)).then(|| title(&String::from_utf8_lossy(&got)))
}

fn title(page: &str) -> String {
    let name =
        page.split_once("<title").and_then(|(_, r)| r.split_once('>')).and_then(|(_, r)| r.split_once('<'));
    let name = name.map_or("", |(name, _)| name);
    let name = name.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"");
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

/// Hỏi mọi cổng cùng lúc, và nhớ câu trả lời một lát: menu mở ra đóng vào liên tục.
fn only_web(open: &mut Vec<Open>) -> BTreeMap<u16, String> {
    const FRESH: Duration = Duration::from_secs(20);
    /// Chương trình nào ở cổng nào, hỏi lúc nào, có phải trang web không.
    type Known = BTreeMap<(u32, u16), (Instant, Option<String>)>;
    static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known().retain(|_, (when, _)| when.elapsed() < FRESH);
    let mut new: Vec<(u32, u16)> = open.iter().map(|o| (o.pid, o.port)).collect();
    new.retain(|key| !known().contains_key(key));
    std::thread::scope(|all| {
        for key in new.into_iter().take(32) {
            all.spawn(move || {
                let web = page(key.1);
                known().insert(key, (Instant::now(), web));
            });
        }
    });
    let known = known();
    open.retain(|o| known.get(&(o.pid, o.port)).is_none_or(|(_, web)| web.is_some()));
    known.iter().filter_map(|((_, port), (_, name))| Some((*port, name.clone()?))).collect()
}

/// Trang web đang chạy của chính người dùng này; thứ chạy từ `place` đứng đầu.
pub fn list(place: &Path) -> Vec<Port> {
    let mut all: BTreeMap<u16, Port> = BTreeMap::new();
    let open = open_ports(None).into_iter().filter(|o| !is_agent(&o.program) && !is_not_web(&o.program));
    let (mut open, far): (Vec<Open>, Vec<Open>) =
        open.partition(|o| o.cwd.as_ref().is_some_and(|c| c.starts_with(place)));
    // Của dự án này đứng trước, vì mỗi lần chỉ hỏi được ngần ấy cổng.
    open.extend(far);
    let names = only_web(&mut open);
    for Open { port, program, cwd, .. } in open {
        let here = cwd.is_some_and(|c| c.starts_with(place));
        let slot = all.entry(port).or_insert_with(|| Port {
            port,
            program,
            here,
            title: names.get(&port).cloned().unwrap_or_default(),
        });
        slot.here |= here;
    }
    let mut all: Vec<Port> = all.into_values().collect();
    all.sort_by_key(|p| (!p.here, p.port));
    all
}

#[cfg(target_os = "linux")]
fn open_ports(only: Option<&[u32]>) -> Vec<Open> {
    let mut sockets = BTreeMap::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in std::fs::read_to_string(file).unwrap_or_default().lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            // 0A là trạng thái đang nghe.
            if let [_, local, _, "0A", _, _, _, _, _, inode, ..] = parts[..]
                && let Some(port) = local.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok())
            {
                sockets.insert(format!("socket:[{inode}]"), port);
            }
        }
    }
    let mut out = Vec::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten().map(|e| e.path()) {
        let pid = process.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<u32>().ok());
        let Some(pid) = pid.filter(|pid| only.is_none_or(|o| o.contains(pid))) else { continue };
        // Tiến trình của người khác thì không đọc được, và ta cũng không cần.
        let Ok(files) = std::fs::read_dir(process.join("fd")) else { continue };
        for file in files.flatten() {
            let target = std::fs::read_link(file.path()).unwrap_or_default();
            if let Some(&port) = target.to_str().and_then(|t| sockets.get(t)) {
                let program = std::fs::read_to_string(process.join("comm")).unwrap_or_default();
                let cwd = std::fs::read_link(process.join("cwd")).ok();
                out.push(Open { pid, port, program: program.trim().into(), cwd });
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn open_ports(only: Option<&[u32]>) -> Vec<Open> {
    let mut lsof = Command::new("lsof");
    lsof.args(["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-Fpcn"]);
    if let Some(only) = only {
        lsof.arg("-p").arg(only.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
    }
    let text = lsof.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    parse_lsof(&text)
        .into_iter()
        .filter_map(|(pid, program, address)| {
            let port = address.rsplit(':').next()?.parse().ok()?;
            Some(Open { pid, port, program, cwd: crate::os::cwd_of(pid) })
        })
        .collect()
}

#[cfg(windows)]
fn open_ports(only: Option<&[u32]>) -> Vec<Open> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let table = |family: u16| {
        let mut room = vec![0u32; 16 * 1024];
        let mut size = (room.len() * 4) as u32;
        // SAFETY: cỡ khai đúng bằng vùng nhớ, canh theo 4 byte như bảng cần.
        let bad = unsafe {
            let to = room.as_mut_ptr().cast();
            GetExtendedTcpTable(to, &mut size, 0, u32::from(family), TCP_TABLE_OWNER_PID_LISTENER, 0)
        };
        if bad == 0 { room } else { vec![0] }
    };
    // Số cổng nằm ở hai byte đầu, theo thứ tự của mạng.
    let port = |raw: u32| u16::from_be(raw as u16);
    let mut found: Vec<(u16, u32)> = Vec::new();
    let old = table(AF_INET);
    let new = table(AF_INET6);
    // SAFETY: phần tử đầu là số dòng, các dòng nằm liền ngay sau, và số dòng bị chặn bởi cỡ vùng nhớ.
    unsafe {
        let most = (old.len() - 1) * 4 / size_of::<MIB_TCPROW_OWNER_PID>();
        let rows = old.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>();
        found.extend((0..(old[0] as usize).min(most)).map(|i| {
            let row = &*rows.add(i);
            (port(row.dwLocalPort), row.dwOwningPid)
        }));
        let most = (new.len() - 1) * 4 / size_of::<MIB_TCP6ROW_OWNER_PID>();
        let rows = new.as_ptr().add(1).cast::<MIB_TCP6ROW_OWNER_PID>();
        found.extend((0..(new[0] as usize).min(most)).map(|i| {
            let row = &*rows.add(i);
            (port(row.dwLocalPort), row.dwOwningPid)
        }));
    }
    // Dịch vụ của Windows thì không mở được để hỏi tên, và ta cũng không cần.
    let own = std::process::id();
    let named = |(port, pid): (u16, u32)| {
        Some(Open { pid, port, program: crate::os::program(pid)?, cwd: crate::os::cwd_of(pid) })
    };
    let wanted = |pid: &u32| *pid != own && only.is_none_or(|o| o.contains(pid));
    found.into_iter().filter(|(_, pid)| wanted(pid)).filter_map(named).collect()
}

/// `lsof -F`: mỗi dòng một trường, chữ đầu là loại; `p` và `c` áp cho mọi `n` theo sau.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_lsof(text: &str) -> Vec<(u32, String, String)> {
    let (mut pid, mut program, mut out) = (0, String::new(), Vec::new());
    for line in text.lines() {
        let Some(kind) = line.chars().next() else { continue };
        let value = &line[kind.len_utf8()..];
        match kind {
            'p' => pid = value.parse().unwrap_or(0),
            'c' => program = value.into(),
            'n' => out.push((pid, program.clone(), value.into())),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn lists_web_pages_and_not_what_agents_open_for_themselves() {
        assert!(is_agent("2.1.358") && is_agent("claude") && is_agent("codex.exe"));
        assert!(!is_agent("node") && !is_agent("python3.12") && !is_agent("1.2"));
        let serve = |answer: &'static [u8]| {
            let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = door.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let (mut line, _) = door.accept().unwrap();
                let _ = line.read(&mut [0; 200]);
                let _ = line.write_all(answer);
            });
            port
        };
        let html = b"HTTP/1.1 200 OK\r\n\r\n<html><title>\n Gi\xe1\xbb\x8f &amp; h\xc3\xa0ng </title>";
        assert_eq!(page(serve(html)).as_deref(), Some("Gi\u{1ecf} & h\u{e0}ng"));
        assert_eq!(page(serve(b"HTTP/1.1 404 Not Found\r\n\r\n")).as_deref(), Some(""));
        assert_eq!(page(serve(b"-ERR unknown command\r\n")), None);
        assert_eq!(page(serve(b"")), None);
    }

    #[test]
    fn sees_a_server_started_here() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let all = list(&std::env::current_dir().unwrap());
        let mine = all.iter().find(|p| p.port == port).unwrap();
        assert!(!mine.program.is_empty());
        assert!(mine.here);
        assert!(!list(Path::new("/khong/co")).iter().any(|p| p.here));
    }

    #[test]
    fn reads_lsof_fields() {
        let text = "p12\ncnode\nf23\nn*:3000\nf24\nn[::1]:3001\np40\ncpython3\nf5\nn127.0.0.1:8000\n";
        let all = parse_lsof(text);
        assert_eq!(all.len(), 3);
        assert_eq!(all[1], (12, "node".into(), "[::1]:3001".into()));
        assert_eq!(all[2].1, "python3");
    }
}
