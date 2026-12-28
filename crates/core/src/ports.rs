//! Cổng web đang mở trên máy này, kèm chương trình và thư mục của nó.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub port: u16,
    pub program: String,
    /// Chạy từ bên trong chỗ làm việc được hỏi.
    pub here: bool,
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

/// Cổng của chính người dùng này; thứ chạy từ `place` đứng đầu.
pub fn list(place: &Path) -> Vec<Port> {
    let mut all: BTreeMap<u16, Port> = BTreeMap::new();
    for Open { port, program, cwd, .. } in open_ports(None) {
        let here = cwd.is_some_and(|c| c.starts_with(place));
        let slot = all.entry(port).or_insert_with(|| Port { port, program, here });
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
