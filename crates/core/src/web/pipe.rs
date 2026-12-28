//! Nói chuyện với Chrome qua ống (`--remote-debugging-pipe`): không mở cổng mạng nào,
//! nên chương trình khác trên máy không chen vào điều khiển được.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, OwnedHandle as OwnedFd};
#[cfg(unix)]
use std::os::{
    fd::{AsRawFd, FromRawFd, OwnedFd},
    unix::process::CommandExt,
};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use x_agents_lang::t;

type Answer = mpsc::Sender<Result<Value, String>>;

pub(super) fn silent() -> &'static str {
    t!("The browser does not answer")
}

pub struct Pipe {
    out: Mutex<Box<dyn Write + Send>>,
    waiting: Arc<Mutex<Option<HashMap<u64, Answer>>>>,
    next: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(unix)]
fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: `fds` đủ chỗ cho hai số; thành công thì cả hai là của ta.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        for fd in fds {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

#[cfg(windows)]
fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let (from, to) = std::io::pipe()?;
    Ok((from.into(), to.into()))
}

/// Nối hai đầu ống vào Chrome: nó đọc ở số 3 và viết ở số 4.
#[cfg(unix)]
fn wire(command: &mut Command, their_in: &OwnedFd, their_out: &OwnedFd) {
    let (a, b) = (their_in.as_raw_fd(), their_out.as_raw_fd());
    // SAFETY: chỉ gọi hàm an toàn giữa fork và exec.
    unsafe {
        command.pre_exec(move || {
            // Dời lên cao trước, phòng khi chính chúng đang là 3 hoặc 4.
            let (a, b) = (libc::fcntl(a, libc::F_DUPFD, 10), libc::fcntl(b, libc::F_DUPFD, 10));
            if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(a);
            libc::close(b);
            libc::setsid();
            Ok(())
        });
    }
}

/// Windows không có số 3 và 4: Chrome nhận thẳng số của tay nắm.
#[cfg(windows)]
fn wire(command: &mut Command, their_in: &OwnedFd, their_out: &OwnedFd) {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let share = |end: &OwnedFd| {
        let raw = end.as_raw_handle();
        // SAFETY: tay nắm còn mở; chỉ cho phép tiến trình con thừa hưởng nó.
        unsafe { SetHandleInformation(raw.cast(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        raw as usize
    };
    command.arg(format!("--remote-debugging-io-pipes={},{}", share(their_in), share(their_out)));
}

impl Pipe {
    /// Mở Chrome. `on_event` nhận (phiên, tên, dữ liệu) trên luồng đọc; `on_end` khi Chrome đã tắt.
    pub fn start(
        mut command: Command,
        on_event: impl Fn(Option<&str>, &str, &Value) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<(Child, Arc<Self>)> {
        let (their_in, our_out) = pipe()?;
        let (our_in, their_out) = pipe()?;
        wire(&mut command, &their_in, &their_out);
        let child = command.spawn()?;
        drop((their_in, their_out));
        let (from, to) = (std::fs::File::from(our_in), std::fs::File::from(our_out));
        Ok((child, Self::over(Box::new(from), Box::new(to), on_event, on_end)?))
    }

    /// Mở plugin Trình duyệt. Trên Windows, chương trình viết bằng Node không nhận được ống thừa hưởng, nên nó nối
    /// ngược về đây qua cổng trong máy, kèm một mã chỉ nó biết.
    #[cfg(windows)]
    pub fn start_own(
        mut command: Command,
        on_event: impl Fn(Option<&str>, &str, &Value) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<(Child, Arc<Self>)> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let secret: String = crate::os::secret()?.iter().map(|b| format!("{b:02x}")).collect();
        command.env("X_AGENTS_WEB_CONG", format!("{} {secret}", listener.local_addr()?.port()));
        let mut child = command.spawn()?;
        listener.set_nonblocking(true)?;
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(20) && matches!(child.try_wait(), Ok(None)) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(15));
                continue;
            };
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(Duration::from_millis(500)))?;
            let mut told = vec![0; secret.len()];
            if stream.read_exact(&mut told).is_ok() && told == secret.as_bytes() {
                stream.set_read_timeout(None)?;
                stream.set_nodelay(true)?;
                let to = stream.try_clone()?;
                return Ok((child, Self::over(Box::new(stream), Box::new(to), on_event, on_end)?));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(std::io::Error::other(t!("the browser does not answer")))
    }

    #[cfg(unix)]
    pub fn start_own(
        command: Command,
        on_event: impl Fn(Option<&str>, &str, &Value) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<(Child, Arc<Self>)> {
        Self::start(command, on_event, on_end)
    }

    fn over(
        from: Box<dyn Read + Send>,
        to: Box<dyn Write + Send>,
        on_event: impl Fn(Option<&str>, &str, &Value) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Arc<Self>> {
        let this = Arc::new(Self {
            out: Mutex::new(to),
            waiting: Arc::new(Mutex::new(Some(HashMap::new()))),
            next: AtomicU64::new(1),
        });
        let waiting = this.waiting.clone();
        std::thread::Builder::new().name("read chrome".into()).spawn(move || {
            let mut input = BufReader::with_capacity(256 * 1024, from);
            let mut body = Vec::new();
            loop {
                body.clear();
                if !matches!(input.read_until(0, &mut body), Ok(1..)) {
                    break;
                }
                body.pop();
                let Ok(message) = serde_json::from_slice::<Value>(&body) else { continue };
                if let Some(id) = message["id"].as_u64() {
                    let answer = lock(&waiting).as_mut().and_then(|w| w.remove(&id));
                    if let Some(answer) = answer {
                        let result = match message.get("error") {
                            Some(e) => Err(e["message"]
                                .as_str()
                                .unwrap_or(t!("Chrome reported an error"))
                                .to_owned()),
                            None => Ok(message["result"].clone()),
                        };
                        let _ = answer.send(result);
                    }
                } else if let Some(method) = message["method"].as_str() {
                    on_event(message["sessionId"].as_str(), method, &message["params"]);
                }
            }
            // Bỏ hết người chờ: họ thấy kênh đóng và biết là Chrome đã tắt.
            lock(&waiting).take();
            on_end();
        })?;
        Ok(this)
    }

    fn write(&self, session: Option<&str>, method: &str, params: Value, id: u64) -> Result<(), String> {
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let mut body = message.to_string().into_bytes();
        body.push(0);
        lock(&self.out).write_all(&body).map_err(|_| t!("Chrome was closed").into())
    }

    /// Gửi rồi thôi. Dùng được cả trong `on_event`.
    pub fn send(&self, session: Option<&str>, method: &str, params: Value) {
        let _ = self.write(session, method, params, self.next.fetch_add(1, Ordering::Relaxed));
    }

    /// Gửi và chờ. Không gọi từ `on_event`: câu trả lời đến trên chính luồng đó.
    pub fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        self.call_for(session, method, params, 30)
    }

    pub fn call_for(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        seconds: u64,
    ) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        lock(&self.waiting).as_mut().ok_or(t!("Chrome was closed"))?.insert(id, tx);
        self.write(session, method, params, id)?;
        match rx.recv_timeout(Duration::from_secs(seconds)) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(t!("Chrome was closed").into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(waiting) = lock(&self.waiting).as_mut() {
                    waiting.remove(&id);
                }
                Err(format!("{} {method}", silent()))
            }
        }
    }
}
