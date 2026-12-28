//! `x-agents time`: mở terminal mất bao lâu, và thời gian đó nằm ở đâu.

use crate::{Res, connect_with, odd};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use x_agents_core::client::Incoming;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request};
use x_agents_lang::t;
use x_agents_pty::{PtySession, SpawnRequest};

/// Shell bật chế độ dán có khung đúng lúc bắt đầu chờ gõ lệnh.
const AT_PROMPT: &[u8] = b"\x1b[?2004h";
static ROUND: AtomicU32 = AtomicU32::new(0);
const ROUNDS: usize = 3;
/// Đủ lâu cho shell chờ sẵn nạp xong cấu hình, kể cả cấu hình nặng.
const WARM_UP: Duration = Duration::from_secs(4);
const LIMIT: Duration = Duration::from_secs(20);

pub fn run(paths: &Paths) -> Res<()> {
    let client = connect_with(paths, |_| {})?;
    let Reply::Settings { shell, system_shell, .. } = client.call(Request::SettingsGet)? else {
        return Err(odd());
    };
    drop(client);
    let shell = if shell.is_empty() { system_shell } else { shell };
    let name = Path::new(&shell).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
    println!("{}", t!("Shell: {shell}. Median of {ROUNDS} runs, until you can type a command.\n"));
    let line = |label: &str, took: Option<Duration>| match took {
        Some(t) => println!("{:>7} ms  {label}", t.as_millis()),
        None => println!("{}", t!("      ?     {label} (no prompt seen)")),
    };
    let bare: &[&str] = match name.as_str() {
        "zsh" => &["-f", "-i"],
        "bash" => &["--norc", "--noprofile", "-i"],
        "fish" => &["--no-config", "-i"],
        _ => &["-i"],
    };
    line(t!("bare shell, no config loaded"), middle(|| direct(&shell, bare)));
    line(t!("shell with your config"), middle(|| direct(&shell, &["-l"])));
    line(t!("opened in x-agents, nothing prepared yet"), middle(|| through(paths, false)));
    line(t!("opened in x-agents, with a shell ready"), middle(|| through(paths, true)));
    if name == "zsh" {
        println!(
            "{}",
            t!("\nSlowest config files (measured with tracing on, so higher than real; \
             compare them only with each other):")
        );
        for (file, total, at, heaviest) in zsh_files(&shell).into_iter().take(6) {
            println!(
                "{}",
                t!("{:>7} ms  {file}, slowest at line {at} ({} ms)", total.as_millis(), heaviest.as_millis())
            );
        }
    }
    Ok(())
}

fn middle(mut once: impl FnMut() -> Option<Duration>) -> Option<Duration> {
    let mut all = (0..ROUNDS).map(|_| once()).collect::<Option<Vec<_>>>()?;
    all.sort();
    Some(all[ROUNDS / 2])
}

/// Chờ tới khi dấu nhắc hiện ra. Chuỗi báo hiệu có thể bị cắt giữa hai lần nhận.
fn wait_prompt(rx: &Receiver<Vec<u8>>, start: Instant) -> Option<Duration> {
    let mut seen = Vec::new();
    loop {
        seen.extend(rx.recv_timeout(LIMIT.checked_sub(start.elapsed())?).ok()?);
        if seen.windows(AT_PROMPT.len()).any(|w| w == AT_PROMPT) {
            return Some(start.elapsed());
        }
    }
}

fn direct(shell: &str, args: &[&str]) -> Option<Duration> {
    let (tx, rx): (Sender<Vec<u8>>, _) = channel();
    let request = SpawnRequest {
        pty_id: 1,
        file: shell.to_owned(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: Some(std::env::temp_dir().to_str()?.to_owned()),
        env: Some(std::env::vars().collect()),
        name: Some("xterm-256color".into()),
        cols: 100,
        rows: 30,
        #[cfg(unix)]
        pixels: None,
        active_process_limit: None,
        conpty_dll_path: None,
        prefer_system_conpty: false,
        meta: None,
    };
    let start = Instant::now();
    let (session, _, io) = PtySession::spawn(
        request,
        Arc::new(move |_, _, bytes| drop(tx.send(bytes.to_vec()))),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    )
    .ok()?;
    session.start_io(io);
    let took = wait_prompt(&rx, start);
    session.dispose();
    took
}

/// Đi trọn đường của app: xin daemon mở, rồi nhận chữ về.
fn through(paths: &Paths, warm: bool) -> Option<Duration> {
    // Thư mục mới tinh thì chắc chắn chưa có shell nào chờ sẵn ở đó.
    let cwd = std::env::temp_dir().join(format!(
        "x-agents-do-{}-{}",
        std::process::id(),
        ROUND.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&cwd).ok()?;
    let (tx, rx) = channel();
    let client = connect_with(paths, move |m| {
        if let Incoming::Data(_, bytes) = m {
            let _ = tx.send(bytes);
        }
    })
    .ok()?;
    if warm {
        client.call(Request::TermPrepare { cwd: cwd.clone(), cols: 100, rows: 30 }).ok()?;
        std::thread::sleep(WARM_UP);
    }
    let start = Instant::now();
    let open = Request::TermOpen { cwd: cwd.clone(), command: None, cols: 100, rows: 30 };
    let Reply::Term { term } = client.call(open).ok()? else { return None };
    client.call(Request::TermAttach { term: term.id }).ok()?;
    let took = wait_prompt(&rx, start);
    let _ = client.call(Request::TermClose { term: term.id });
    let _ = std::fs::remove_dir_all(cwd);
    took
}

/// Chạy zsh có theo dõi từng lệnh, cộng thời gian theo file. Chỉ giữ tên file, số dòng và thời gian; nội dung lệnh
/// có thể chứa khoá bí mật nên không in ra.
fn zsh_files(shell: &str) -> Vec<(String, Duration, u32, Duration)> {
    let child = Command::new(shell)
        .args(["-x", "-l", "-i", "-c", "exit"])
        .env("PS4", "+@x-agents %D{%s.%6.} %I %x\n")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else { return Vec::new() };
    let Some(err) = child.stderr.take() else { return Vec::new() };
    let (tx, rx) = channel();
    std::thread::spawn(move || drop(tx.send(sum_trace(BufReader::new(err)))));
    let out = rx.recv_timeout(LIMIT);
    let _ = child.kill();
    let _ = child.wait();
    let user = std::env::var("HOME").unwrap_or_default();
    let mut files: Vec<_> = out
        .unwrap_or_default()
        .into_iter()
        .map(|(file, lines)| {
            let total: f64 = lines.values().sum();
            let (at, most) = lines.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default();
            let file = match file.strip_prefix(&user) {
                Some(rest) if !user.is_empty() => format!("~{rest}"),
                _ => file,
            };
            (file, Duration::from_secs_f64(total), at, Duration::from_secs_f64(most))
        })
        .filter(|f| f.1 >= Duration::from_millis(5))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files
}

/// Mỗi dòng tính từ lúc nó bắt đầu tới lúc dòng kế tiếp bắt đầu.
fn sum_trace(trace: impl BufRead) -> HashMap<String, HashMap<u32, f64>> {
    let mut out: HashMap<String, HashMap<u32, f64>> = HashMap::new();
    let mut last: Option<(f64, u32, String)> = None;
    for line in trace.split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line);
        let Some((_, mark)) = line.split_once("+@x-agents ") else { continue };
        let mut parts = mark.splitn(3, ' ');
        let (Some(at), Some(number), Some(file)) = (
            parts.next().and_then(|t| t.parse::<f64>().ok()),
            parts.next().and_then(|n| n.parse().ok()),
            parts.next(),
        ) else {
            continue;
        };
        if let Some((before, number, file)) = last.replace((at, number, file.to_owned())) {
            *out.entry(file).or_default().entry(number).or_default() += (at - before).max(0.);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_time_goes_to_the_line_that_spent_it() {
        let trace = "+@x-agents 10.0 3 /a/.zshrc\nexport KHOA=bi-mat\n+@x-agents 10.5 9 /a/nvm.sh\nnvm\n\
                     +@x-agents 10.6 4 /a/.zshrc\n+@x-agents 10.7 5 /a/.zshrc\n";
        let sums = sum_trace(trace.as_bytes());
        assert!((sums["/a/.zshrc"][&3] - 0.5).abs() < 1e-6);
        assert!((sums["/a/nvm.sh"][&9] - 0.1).abs() < 1e-6);
        assert!(!format!("{sums:?}").contains("bi-mat"));
    }
}
