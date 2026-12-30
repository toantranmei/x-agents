//! Nối tới daemon ở máy khác qua `ssh` có sẵn: dùng đúng khoá, tên máy và cấu hình SSH của bạn,
//! không mở thêm cổng nào.

use crate::client::{Client, Incoming};
use crate::paths::Paths;
use crate::scope::Scope;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    /// Không bao giờ dùng lại, vì bố cục đã lưu nhắc tới số này.
    pub id: u16,
    pub name: String,
    /// `người@máy` hoặc tên trong `~/.ssh/config`.
    pub host: String,
    /// Đi đường UDP khi được, xem `x-agents-link`.
    #[serde(default)]
    pub fast: bool,
}

/// Đứng đầu `host` của máy nối bằng mã ghép thay vì SSH; phần sau là khoá của máy đó.
const PAIRED: &str = "ghep:";

impl Machine {
    pub fn paired(id: u16, name: String, key: &str) -> Self {
        Self { id, name, host: format!("{PAIRED}{key}"), fast: false }
    }

    /// Khoá của máy đã ghép; `None` là máy qua SSH.
    pub fn key(&self) -> Option<&str> {
        self.host.strip_prefix(PAIRED)
    }

    pub fn load(path: &Path) -> Vec<Self> {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

/// Chặn thứ có thể bị `ssh` hiểu thành tuỳ chọn.
fn checked(host: &str) -> Result<&str, String> {
    let host = host.trim();
    if host.is_empty() || host.starts_with('-') || host.contains(char::is_whitespace) {
        return Err(t!("\"{host}\" is not an SSH address. Example: me@home-pc"));
    }
    Ok(host)
}

fn ssh() -> Command {
    // Cho phép thay bằng chương trình khác khi thử nghiệm.
    let mut command = Command::new(std::env::var_os("X_AGENTS_SSH").unwrap_or_else(|| "ssh".into()));
    crate::os::quiet(&mut command);
    // Không hỏi mật khẩu được vì không có chỗ gõ; đứt mạng thì biết trong khoảng 10 giây.
    command.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]);
    command.args(["-o", "ServerAliveInterval=3", "-o", "ServerAliveCountMax=3"]);
    // Không có màn hình lệnh thì ssh tự xếp mình vào loại chép file, và Wi-Fi cho loại đó đi sau cùng.
    command.args(["-o", "IPQoS=none"]);
    command
}

/// Dòng đầu tiên bên kia gửi: hệ máy và bản build của `x-agents` ở đó, rồi tới giao thức.
const CONNECT: &str = r#"exec sh -c 't="$HOME/.x-agents/bin/x-agents"; echo "X_AGENTS $(uname -s) $(uname -m) $("$t" --build 2>/dev/null || echo none)"; [ -x "$t" ] && exec "$t" connect'"#;

/// Chạy một lệnh con của `x-agents` ở máy kia, trả về những gì nó in ra. Bản khác thì coi như không có.
pub fn run(host: &str, command: &str) -> Result<String, String> {
    let script = format!(
        r#"exec sh -c 't="$HOME/.x-agents/bin/x-agents"; [ "$("$t" --build 2>/dev/null)" = {} ] && exec "$t" {command}'"#,
        crate::BUILD
    );
    let out = ssh().args(["-T", "--", checked(host)?, &script]).stdin(Stdio::null()).output();
    let out = out.map_err(|e| t!("Could not run ssh: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(explain(&String::from_utf8_lossy(&out.stderr), host))
}

/// Địa chỉ thật của `host`, sau khi áp cấu hình SSH của người dùng.
pub fn address(host: &str) -> Option<String> {
    let out = ssh().args(["-G", "--", checked(host).ok()?]).stdin(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().find_map(|l| l.strip_prefix("hostname ")).map(|h| h.trim().to_owned())
}

struct Opened {
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    errors: Arc<Mutex<String>>,
    system: String,
    build: String,
}

fn open(host: &str) -> Result<Opened, String> {
    let mut child = ssh()
        .args(["-T", "--", checked(host)?, CONNECT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| t!("Could not run ssh: {e}"))?;
    let errors = Arc::new(Mutex::new(String::new()));
    let (mut stderr, log) = (child.stderr.take().ok_or(t!("Could not read from ssh"))?, errors.clone());
    let reading = std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok(n @ 1..) = stderr.read(&mut buf) {
            let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
            log.push_str(&String::from_utf8_lossy(&buf[..n]));
            // Kết nối sống nhiều ngày, không giữ mãi mọi cảnh báo.
            if log.len() > 8192 {
                let cut = log.char_indices().nth(4096).map_or(0, |(i, _)| i);
                log.drain(..cut);
            }
        }
    });
    let mut reader =
        BufReader::with_capacity(64 * 1024, child.stdout.take().ok_or(t!("Could not read from ssh"))?);
    loop {
        let mut line = Vec::new();
        // Cấu hình shell bên kia có thể in vài dòng trước.
        if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            let _ = child.wait();
            let _ = reading.join();
            return Err(explain(&errors.lock().unwrap_or_else(|e| e.into_inner()), host));
        }
        let line = String::from_utf8_lossy(&line);
        if let Some(rest) = line.trim().strip_prefix("X_AGENTS ") {
            let mut parts = rest.split(' ');
            let system = format!("{} {}", parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let build = parts.next().unwrap_or("none").to_owned();
            return Ok(Opened { child, reader, errors, system, build });
        }
    }
}

/// Lỗi của `ssh` thành lời người dùng làm theo được.
fn explain(errors: &str, host: &str) -> String {
    let last =
        errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(t!("for an unknown reason")).trim();
    if errors.contains("Permission denied") {
        t!("{host} does not accept this machine's SSH key. Run once in a terminal: \
         ssh-copy-id {host}")
    } else if errors.contains("Host key verification failed") {
        t!("Never connected to {host} before. Run once in a terminal: ssh {host}, then type yes")
    } else if errors.contains("Could not resolve") {
        t!("The machine {host} was not found. Check the name, or turn on Tailscale")
    } else if errors.contains("timed out") || errors.contains("No route") || errors.contains("unreachable") {
        t!("{host} does not answer. The machine may be off or asleep")
    } else if errors.contains("refused") {
        t!("SSH is not turned on at {host}. On a Mac: System Settings › General › Sharing \
         › Remote Login")
    } else {
        t!("SSH to {host}: {last}")
    }
}

/// Hệ máy theo cách `uname` gọi.
fn own_system() -> String {
    let system = match std::env::consts::OS {
        "macos" => "Darwin",
        "windows" => "Windows",
        _ => "Linux",
    };
    let chip = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        other => other,
    };
    format!("{system} {chip}")
}

/// File `x-agents` chạy được trên hệ máy `system`.
fn tool_for(system: &str, paths: &Paths) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if system == own_system() {
        return [exe.with_file_name(crate::os::tool_name()), paths.tool()]
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| t!("The x-agents command that ships with the app was not found").into());
    }
    let name = format!("x-agents-{}", system.to_lowercase().replace(' ', "-"));
    // Bản cho hệ máy khác nằm cạnh app (trong gói .app là thư mục Resources).
    let near = [exe.with_file_name(&name), exe.with_file_name("../Resources").join(&name)];
    near.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        t!("That machine runs {system}, and the app has no build for it. Copy the \
             source code there and run: cargo build --release -p x-agents-cli && mkdir -p \
             ~/.x-agents/bin && cp target/release/x-agents ~/.x-agents/bin/")
    })
}

fn install(host: &str, tool: &Path) -> Result<(), String> {
    let mut file = std::fs::File::open(tool).map_err(|e| t!("Could not read {}: {e}", tool.display()))?;
    // Ghi ra tên khác rồi đổi tên: daemon đang chạy bản cũ không bị ảnh hưởng.
    let script = r#"exec sh -c 'd="$HOME/.x-agents/bin"; mkdir -p "$d" && chmod 700 "$HOME/.x-agents" && cat > "$d/x-agents.new" && chmod 755 "$d/x-agents.new" && mv -f "$d/x-agents.new" "$d/x-agents"'"#;
    let mut child = ssh()
        .args(["-T", "-C", "--", checked(host)?, script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| t!("Could not run ssh: {e}"))?;
    let mut to = child.stdin.take().ok_or(t!("Could not write to ssh"))?;
    let copied = std::io::copy(&mut file, &mut to).and_then(|_| to.flush());
    drop(to);
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    if copied.is_err() || !done.status.success() {
        return Err(t!(
            "Could not copy to that machine. {}",
            explain(&String::from_utf8_lossy(&done.stderr), host)
        ));
    }
    Ok(())
}

/// Nối khi app có thể không mở. Máy ghép bằng mã thì nhờ `exe`: phần nền không mang theo thư viện nối đó, vì đa số
/// thời gian không cần tới nó.
pub fn reach(
    paths: &Paths,
    host: &str,
    exe: &Path,
    on_message: impl FnMut(Incoming) + Send + 'static,
) -> Result<Arc<Client>, String> {
    let Some(key) = host.strip_prefix(PAIRED) else {
        let machine = Machine { id: 0, name: host.to_owned(), host: host.to_owned(), fast: false };
        return connect(paths, &machine, on_message);
    };
    let mut command = Command::new(exe);
    crate::os::quiet(&mut command);
    command.args([ERRAND, key]).env("X_AGENTS_HOME", &paths.home);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| t!("Open X Agents once on this machine, so it can reach the other one."))?;
    let (Some(writer), Some(reader), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(t!("Could not reach the other machine").into());
    };
    let errors = Arc::new(Mutex::new(String::new()));
    let log = errors.clone();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = (&mut stderr).take(8192).read_to_end(&mut all);
        *log.lock().unwrap_or_else(|e| e.into_inner()) = String::from_utf8_lossy(&all).into_owned();
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
    });
    let child = Arc::new(Mutex::new(child));
    let own = child.clone();
    let close = move || {
        let mut child = own.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    };
    let reader = BufReader::with_capacity(64 * 1024, reader);
    Client::over(reader, writer, close, Scope { machine: 0 }, on_message).map_err(|e| {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
        std::thread::sleep(Duration::from_millis(50));
        let log = errors.lock().unwrap_or_else(|e| e.into_inner());
        let last = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
        if last.is_empty() { e.to_string() } else { last.trim_start_matches("Error: ").to_owned() }
    })
}

/// Lệnh con của app: nối tới một máy đã ghép và chuyển lời qua đầu vào, đầu ra của nó.
pub const ERRAND: &str = "giao-viec";

/// Nối, tự chép `x-agents` sang nếu bên kia chưa có hoặc khác bản.
pub fn connect(
    paths: &Paths,
    machine: &Machine,
    on_message: impl FnMut(Incoming) + Send + 'static,
) -> Result<Arc<Client>, String> {
    let mut there = open(&machine.host)?;
    if there.build != crate::BUILD {
        let tool = tool_for(&there.system, paths);
        match tool {
            Ok(tool) => {
                let _ = there.child.kill();
                let _ = there.child.wait();
                install(&machine.host, &tool)?;
                there = open(&machine.host)?;
                if there.build == "none" {
                    return Err(t!("Copied x-agents over, but that machine cannot run it").into());
                }
            }
            // Bản khác nhưng vẫn nói cùng giao thức: dùng tạm, app sẽ nhắc là bản cũ.
            Err(_) if there.build != "none" => {}
            Err(e) => return Err(e),
        }
    }
    let writer = there.child.stdin.take().ok_or(t!("Could not write to ssh"))?;
    let child = Mutex::new(there.child);
    let close = move || {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    };
    let scope = Scope { machine: machine.id };
    Client::over(there.reader, writer, close, scope, on_message).map_err(|e| {
        let log = there.errors.lock().unwrap_or_else(|e| e.into_inner());
        if log.trim().is_empty() { e.to_string() } else { explain(&log, &machine.host) }
    })
}

/// Cổng ở máy kia đưa về máy này; đóng khi bị bỏ.
pub struct Forward {
    pub local: u16,
    child: Child,
}

impl Forward {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Giữ nguyên số cổng nếu máy này còn trống: nhiều web tự gọi lại đúng cổng của nó.
pub fn forward(machine: &Machine, port: u16) -> Result<Forward, String> {
    let free = |port| std::net::TcpListener::bind(("127.0.0.1", port)).and_then(|l| l.local_addr());
    let local = free(port).or_else(|_| free(0)).map_err(|e| e.to_string())?.port();
    let mut child = ssh()
        // Bên kia chạy `cat` chờ đầu vào của ta: app tắt kiểu gì thì đầu vào cũng đóng và ssh tự thoát theo.
        .args(["-T", "-o", "ExitOnForwardFailure=yes", "-L"])
        .arg(format!("127.0.0.1:{local}:localhost:{port}"))
        .args(["--", checked(&machine.host)?, "exec cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| t!("Could not run ssh: {e}"))?;
    let start = Instant::now();
    loop {
        if std::net::TcpStream::connect(("127.0.0.1", local)).is_ok() {
            // Không ai đọc nữa thì ssh cũng không cần ghi.
            child.stderr = None;
            return Ok(Forward { local, child });
        }
        if let Ok(Some(_)) = child.try_wait() {
            let mut log = String::new();
            let _ = child.stderr.take().map(|mut e| e.read_to_string(&mut log));
            return Err(explain(&log, &machine.host));
        }
        if start.elapsed() > Duration::from_secs(12) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(t!("{} does not answer", machine.name));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_hosts_never_reach_ssh() {
        for bad in ["", "-oProxyCommand=x", "a b", "  "] {
            assert!(checked(bad).is_err(), "{bad}");
        }
        assert_eq!(checked(" toan@nha ").unwrap(), "toan@nha");
    }

    #[test]
    fn errors_say_what_to_do() {
        assert!(explain("toan@nha: Permission denied (publickey).", "nha").contains("ssh-copy-id nha"));
        assert!(
            explain("ssh: connect to host nha port 22: Connection refused", "nha")
                .contains("SSH is not turned on")
        );
        assert!(explain("lạ\n", "nha").ends_with("lạ"));
    }
}
