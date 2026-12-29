//! Kết nối tới daemon, dùng chung cho app và CLI.

use crate::os::{self, Stream};
use crate::paths::Paths;
use crate::proto::{self, Call, Event, Frame, Message, Reply, Request, TermId};
use crate::scope::{Scope, strip_term};
use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak, mpsc};
use std::time::{Duration, Instant};
use x_agents_lang::t;

#[allow(clippy::large_enum_variant)] // sự kiện hiếm và không nằm lại lâu, khỏi cần cấp phát riêng
pub enum Incoming {
    Data(TermId, Vec<u8>),
    Event(Event),
    /// Hình JPEG của Chrome.
    Picture(Vec<u8>),
    /// Daemon đã tắt hoặc sập.
    Closed,
}

/// Đọc thêm chừng này byte thì báo cho bên gửi một lần.
const REPORT: u64 = 4 * 1024;

/// Đường từ daemon về. Từ xa thì được nén, kể từ sau lời chào.
enum Input {
    Plain(Box<dyn Read + Send>),
    Packed(Box<BufReader<Unpack>>),
}

/// Giải nén dòng chữ tới dần. Bộ có sẵn của flate2 chờ mạng cả khi còn chữ đã giải mà chưa trả ra, nên có lúc kẹt mãi.
struct Unpack {
    from: Box<dyn Read + Send>,
    state: flate2::Decompress,
    raw: Vec<u8>,
    at: usize,
    end: usize,
    /// Lần trước trả ra đầy chỗ, nên có thể vẫn còn nữa.
    more: bool,
}

impl Read for Unpack {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.at == self.end && !self.more {
                (self.at, self.end) = (0, self.from.read(&mut self.raw)?);
                if self.end == 0 {
                    return Ok(0);
                }
            }
            let (taken, given) = (self.state.total_in(), self.state.total_out());
            let status =
                self.state.decompress(&self.raw[self.at..self.end], buf, flate2::FlushDecompress::None)?;
            self.at += (self.state.total_in() - taken) as usize;
            let given = (self.state.total_out() - given) as usize;
            self.more = given == buf.len();
            if given > 0 || status == flate2::Status::StreamEnd {
                return Ok(given);
            }
        }
    }
}

impl Input {
    fn packed(self) -> Self {
        match self {
            Input::Plain(from) => {
                let state = flate2::Decompress::new(false);
                let raw = vec![0; 32 * 1024];
                let unpack = Unpack { from, state, raw, at: 0, end: 0, more: false };
                Input::Packed(Box::new(BufReader::with_capacity(64 * 1024, unpack)))
            }
            packed => packed,
        }
    }

    /// Số byte đã nén mà bên này đọc được tới giờ.
    fn total(&self) -> u64 {
        match self {
            Input::Plain(_) => 0,
            Input::Packed(from) => from.get_ref().state.total_in(),
        }
    }
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Input::Plain(from) => from.read(buf),
            Input::Packed(from) => from.read(buf),
        }
    }
}

type Answer = Box<dyn FnOnce(Result<Reply, String>) + Send>;

#[derive(Default)]
struct Pending {
    waiting: HashMap<u64, Answer>,
    closed: bool,
}

/// Một lần nối. Đứt thì bỏ, `Client` nhận đường khác.
struct Line {
    writer: Mutex<BufWriter<Box<dyn Write + Send>>>,
    close: Box<dyn Fn() + Send + Sync>,
    pending: Mutex<Pending>,
    next: AtomicU64,
    build: OnceLock<String>,
    release: OnceLock<String>,
}

type Waiter = Box<dyn FnOnce() + Send>;

/// Chỗ để hỏi daemon. Đứt mạng thì vẫn là nó, chỉ thay đường nối bên trong, nên ô nào đang giữ nó
/// cũng dùng tiếp được mà không phải dựng lại.
pub struct Client {
    scope: Scope,
    line: Mutex<Arc<Line>>,
    /// Những ai đang chờ nối lại. `None` là đường này đứt thì thôi, không ai nối lại.
    back: Mutex<Option<Vec<Waiter>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Client {
    /// Nối vào daemon đang chạy. `on_message` chạy trên luồng đọc, đúng thứ tự daemon gửi.
    pub fn connect(
        paths: &Paths,
        on_message: impl FnMut(Incoming) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let stream = Stream::connect(paths.socket())?;
        let reader = BufReader::with_capacity(64 * 1024, stream.try_clone()?);
        let end = stream.try_clone()?;
        // Luồng đọc còn giữ một bản socket; đóng hẳn để cả hai bên biết là xong.
        let close = move || drop(end.shutdown(std::net::Shutdown::Both));
        Self::over(reader, stream, close, Scope::default(), on_message)
    }

    /// Nói chuyện với daemon qua một đường bất kỳ, ví dụ `ssh`.
    pub fn over(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        close: impl Fn() + Send + Sync + 'static,
        scope: Scope,
        mut on_message: impl FnMut(Incoming) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let own = scope.clone();
        let far = !scope.is_local();
        let line = Arc::new(Line {
            writer: Mutex::new(BufWriter::new(Box::new(writer))),
            close: Box::new(close),
            pending: Mutex::default(),
            next: AtomicU64::new(1),
            build: OnceLock::new(),
            release: OnceLock::new(),
        });
        let me = Arc::downgrade(&line);
        let client = Arc::new(Self { scope, line: Mutex::new(line), back: Mutex::new(None) });
        std::thread::Builder::new().name("read daemon".into()).spawn(move || {
            let mut input = Input::Plain(Box::new(reader));
            let (mut told, mut parts) = (0, HashMap::<u32, Vec<u8>>::new());
            while let Ok(Some(frame)) = proto::read_frame(&mut input) {
                let total = input.total();
                if total >= told + REPORT {
                    told = total;
                    if let Some(line) = me.upgrade() {
                        let _ = line.write(&Frame::Seen(total));
                    }
                }
                let frame = match frame {
                    Frame::Part { id, kind, last, body } => {
                        let whole = parts.entry(id).or_default();
                        whole.extend_from_slice(&body);
                        // Bên kia gửi sai thì thà đứt nối còn hơn ăn hết RAM.
                        if whole.len() > proto::MAX_FRAME {
                            break;
                        }
                        if !last {
                            continue;
                        }
                        let whole = parts.remove(&id).unwrap_or_default();
                        if kind == proto::KIND_PICTURE { Frame::Picture(whole) } else { Frame::Json(whole) }
                    }
                    frame => frame,
                };
                match frame {
                    Frame::Data(term, bytes) => on_message(Incoming::Data(own.term(term), bytes)),
                    Frame::Picture(jpeg) => on_message(Incoming::Picture(jpeg)),
                    Frame::Json(body) => match serde_json::from_slice(&body) {
                        Ok(Message::Event { mut event }) => {
                            own.event(&mut event);
                            on_message(Incoming::Event(event));
                        }
                        Ok(Message::Ok { id, mut reply }) => {
                            if far && matches!(reply, Reply::Hello { far: true, .. }) {
                                input = input.packed();
                            }
                            own.reply(&mut reply);
                            settle(&me, id, Ok(reply));
                        }
                        Ok(Message::Err { id, error }) => {
                            let old = error.contains("unknown variant");
                            let why = t!("The background process is still an old version and cannot \
                             do this yet. Please restart it.");
                            settle(&me, id, Err(if old { why.into() } else { error }));
                        }
                        Err(e) => eprintln!("Unexpected message from the daemon: {e}"),
                    },
                    Frame::Seen(_) | Frame::Part { .. } | Frame::Packed => {}
                }
            }
            if let Some(line) = me.upgrade() {
                line.hang_up();
            }
            on_message(Incoming::Closed);
        })?;
        let hello = client.call(Request::Hello { version: proto::VERSION, far }).map_err(io::Error::other)?;
        if let Reply::Hello { build, release, .. } = hello {
            let line = client.line();
            let _ = line.build.set(build);
            let _ = line.release.set(release);
        }
        Ok(client)
    }

    fn line(&self) -> Arc<Line> {
        lock(&self.line).clone()
    }

    /// Đứt thì sẽ có người nối lại, nên câu hỏi nào chờ được thì cứ chờ.
    pub fn keep(&self) {
        lock(&self.back).get_or_insert_default();
    }

    /// Thôi nối lại: ai đang chờ thì biết là không còn gì để chờ.
    pub fn give_up(&self) {
        drop(lock(&self.back).take());
    }

    /// Đường nối đã đứt, và chưa có đường mới.
    pub fn is_lost(&self) -> bool {
        lock(&self.line().pending).closed
    }

    /// Cắt đường đang có, khi nó không trả lời nữa mà cũng chưa chịu báo đứt.
    pub fn cut(&self) {
        let line = self.line();
        line.hang_up();
        (line.close)();
    }

    /// Dùng tiếp đường mà `new` vừa nối được.
    pub fn adopt(&self, new: &Client) {
        *lock(&self.line) = new.line();
        let waiting = lock(&self.back).as_mut().map(std::mem::take).unwrap_or_default();
        waiting.into_iter().for_each(|go| go());
    }

    /// Gọi `then` khi có đường nối. Đang nối thì gọi luôn; không ai nối lại nữa thì bỏ nó đi mà không gọi.
    pub fn when_back(&self, then: impl FnOnce() + Send + 'static) {
        {
            let mut back = lock(&self.back);
            // Hỏi khi đang giữ khoá này, để `adopt` không chen vào giữa.
            if self.is_lost() {
                if let Some(back) = back.as_mut() {
                    back.push(Box::new(then));
                }
                return;
            }
        }
        then();
    }

    /// Daemon có cùng bản build với chương trình này không.
    pub fn is_current(&self) -> bool {
        self.line().build.get().is_some_and(|b| b == crate::BUILD)
    }

    /// Số phiên bản daemon tự báo. Trống là bản 0.1.6 trở về trước.
    pub fn release(&self) -> String {
        self.line().release.get().cloned().unwrap_or_default()
    }

    /// Bảo daemon đổi sang bản ở `exe`, rồi chờ tới khi bản đó trả lời. Terminal vẫn sống.
    pub fn upgrade(&self, paths: &Paths, exe: &Path) -> Result<(), String> {
        let build = crate::handover::build_of(exe)?;
        self.call(Request::Upgrade { exe: exe.to_owned() })?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            let now = Self::connect(paths, |_| {}).ok();
            if now.is_some_and(|c| c.line().build.get() == Some(&build)) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(t!("The background process could not switch to the new version. It keeps running \
         the old one, see daemon.log.")
        .into())
    }

    /// Nối, tự mở daemon nếu chưa có. `daemon_exe` được gọi với tham số `daemon`.
    pub fn connect_or_start(
        paths: &Paths,
        daemon_exe: &Path,
        on_message: impl FnMut(Incoming) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        socket(paths, daemon_exe)?;
        Self::connect(paths, on_message)
    }

    /// Gửi và chờ trả lời. Đừng gọi từ `on_message`: câu trả lời đến trên chính luồng đó.
    pub fn call(&self, request: Request) -> Result<Reply, String> {
        let (tx, rx) = mpsc::channel();
        self.call_then(request, move |result| drop(tx.send(result)));
        rx.recv().unwrap_or_else(|_| Err(t!("Lost the connection to the daemon").into()))
    }

    /// Gửi, nhận trả lời trên luồng đọc.
    pub fn call_then(&self, mut request: Request, then: impl FnOnce(Result<Reply, String>) + Send + 'static) {
        self.scope.outgoing(&mut request);
        let line = self.line();
        let id = line.next.fetch_add(1, Ordering::Relaxed);
        let body = match serde_json::to_vec(&Call { id, request }) {
            Ok(body) => body,
            Err(e) => return then(Err(e.to_string())),
        };
        {
            let mut p = lock(&line.pending);
            if p.closed {
                drop(p);
                return then(Err(t!("Lost the connection to the daemon").into()));
            }
            p.waiting.insert(id, Box::new(then));
        }
        if let Err(e) = line.write(&Frame::Json(body)) {
            line.settle(id, Err(t!("Could not send: {e}")));
        }
    }

    /// Gửi phím vào terminal. Đang đứt thì bỏ: phím tới muộn cả phút sau là nguy hiểm.
    pub fn input(&self, term: TermId, bytes: Vec<u8>) -> io::Result<()> {
        let line = self.line();
        if lock(&line.pending).closed {
            return Err(io::ErrorKind::NotConnected.into());
        }
        line.write(&Frame::Data(strip_term(term), bytes))
    }
}

impl Line {
    fn write(&self, frame: &Frame) -> io::Result<()> {
        let mut writer = lock(&self.writer);
        proto::write_frame(&mut *writer, frame)?;
        writer.flush()
    }

    fn settle(&self, id: u64, result: Result<Reply, String>) {
        let answer = lock(&self.pending).waiting.remove(&id);
        if let Some(answer) = answer {
            answer(result);
        }
    }

    fn hang_up(&self) {
        let waiting = {
            let mut p = lock(&self.pending);
            p.closed = true;
            std::mem::take(&mut p.waiting)
        };
        for answer in waiting.into_values() {
            answer(Err(t!("Lost the connection to the daemon").into()));
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // Không ai còn dùng đường này: ai lỡ còn chờ thì phải được trả lời.
        self.hang_up();
        (self.close)();
    }
}

fn settle(line: &Weak<Line>, id: u64, result: Result<Reply, String>) {
    if let Some(line) = line.upgrade() {
        line.settle(id, result);
    }
}

/// Đường nối thô tới daemon, mở daemon nếu chưa có.
pub fn socket(paths: &Paths, daemon_exe: &Path) -> io::Result<Stream> {
    Stream::connect(paths.socket()).or_else(|_| {
        start_daemon(paths, daemon_exe)?;
        Stream::connect(paths.socket())
    })
}

fn start_daemon(paths: &Paths, exe: &Path) -> io::Result<()> {
    paths.ensure()?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(paths.log())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("daemon")
        .env("X_AGENTS_HOME", &paths.home)
        .current_dir(os::home().unwrap_or_else(|| paths.home.clone()))
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    os::detach(&mut cmd);
    let mut child = cmd.spawn()?;
    let mut born = Instant::now();
    let start = Instant::now();
    loop {
        if Stream::connect(paths.socket()).is_ok() {
            break;
        }
        // Thoát sớm vì daemon khác đang giữ khoá: hoặc nó sắp mở socket, hoặc là bản cũ đang tắt dở.
        // Vậy cứ thử lại cho tới khi một trong hai xong.
        if child.try_wait()?.is_some() && born.elapsed() > Duration::from_millis(300) {
            child = cmd.spawn()?;
            born = Instant::now();
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err(io::Error::other(t!("The daemon could not start, see {}", paths.log().display())));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Đón tiến trình con khi nó tắt, tránh để lại zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Đường không đóng lại: đọc thêm một lần lúc đã hết là kẹt, ở đây là hỏng ngay.
    struct Line(Vec<u8>, usize);

    impl Read for Line {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(self.0.len() - self.1);
            assert!(n > 0, "chờ mạng trong lúc còn chữ chưa trả ra");
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }

    /// Một daemon giả chỉ biết chào.
    fn greeter() -> (Arc<Client>, std::net::TcpStream) {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let near = std::net::TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let (far, _) = door.accept().unwrap();
        let mut talk = far.try_clone().unwrap();
        std::thread::spawn(move || {
            while let Ok(Some(Frame::Json(body))) = proto::read_frame(&mut talk) {
                let call: Call = serde_json::from_slice(&body).unwrap();
                let reply = Reply::Hello {
                    version: proto::VERSION,
                    build: crate::BUILD.into(),
                    release: String::new(),
                    far: false,
                    pid: 0,
                };
                let body = serde_json::to_vec(&Message::Ok { id: call.id, reply }).unwrap();
                proto::write_frame(&mut talk, &Frame::Json(body)).unwrap();
            }
        });
        let end = near.try_clone().unwrap();
        let close = move || drop(end.shutdown(std::net::Shutdown::Both));
        let client = Client::over(near.try_clone().unwrap(), near, close, Scope::default(), |_| {}).unwrap();
        (client, far)
    }

    #[test]
    fn a_client_goes_on_with_a_new_line() {
        let hello = || Request::Hello { version: proto::VERSION, far: false };
        let (client, _far) = greeter();
        client.keep();
        client.call(hello()).unwrap();
        client.cut();
        assert!(client.is_lost());
        assert!(client.call(hello()).is_err());
        assert!(client.input(1, b"rm".to_vec()).is_err());
        let (tx, rx) = mpsc::channel();
        client.when_back(move || tx.send(()).unwrap());
        assert!(rx.try_recv().is_err());
        let (new, _far) = greeter();
        client.adopt(&new);
        drop(new);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        client.call(hello()).unwrap();
        // Không ai nối lại nữa thì người chờ cũng phải biết.
        let (tx, rx) = mpsc::channel::<()>();
        client.cut();
        client.when_back(move || tx.send(()).unwrap());
        client.give_up();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn unpacks_all_that_arrived_before_waiting_for_more() {
        let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        for size in [10, 300_000, 5, 65_536] {
            to.write_all(&vec![b'a'; size]).unwrap();
            to.flush().unwrap();
        }
        let mut input = Input::Plain(Box::new(Line(to.get_ref().clone(), 0))).packed();
        let mut all = vec![0; 300_000 + 65_536 + 15];
        input.read_exact(&mut all).unwrap();
        assert!(all.iter().all(|b| *b == b'a'));
    }
}
