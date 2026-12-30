//! Làm việc thẳng với phần chạy nền của máy đã ghép: dự án, terminal, git, file. Chỉ có chữ đi qua đường này nên
//! mạng yếu vẫn mượt, và không cần SSH. Cũng đường này đưa cổng web của máy kia về đây.

use crate::book::Book;
use crate::visit::{Visitor, call, no_peer};
use crate::{PATIENCE, Peer, Res, fail, outbound, own_runtime};
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use iroh::{EndpointId, PublicKey};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use x_agents_core::os::{self, Stream};
use x_agents_lang::t;

pub(crate) const WORK: &[u8] = b"x-agents/lam-viec/1";

/// Phần chạy nền của máy này. Mở nó nếu chưa chạy.
pub trait Office: Send + Sync {
    fn open(&self) -> Res<Stream>;
}

/// Byte đầu của mỗi luồng: muốn nói chuyện với ai.
const DAEMON: u8 = 1;
const PORT: u8 = 2;
/// Nhận thêm một khoá phụ của máy đang nối.
const TRUST: u8 = 3;
/// Máy kia trả lời một byte: `YES`, hoặc `NO` rồi tới lý do.
const YES: u8 = 1;
const NO: u8 = 0;

pub(crate) type Trust = Arc<dyn Fn(EndpointId) -> Res<()> + Send + Sync>;

#[cfg(unix)]
type Near = tokio::net::UnixStream;
#[cfg(windows)]
type Near = TcpStream;

fn near(stream: Stream) -> Res<Near> {
    let stream = os::into_std(stream);
    stream.set_nonblocking(true).map_err(fail)?;
    Near::from_std(stream).map_err(fail)
}

/// Đưa mọi byte qua lại cho tới khi một bên thôi.
async fn join<S: tokio::io::AsyncRead + tokio::io::AsyncWrite>(
    near: S,
    mut to: SendStream,
    mut from: RecvStream,
) {
    let (mut reading, mut writing) = tokio::io::split(near);
    let up = async {
        let mut buf = vec![0u8; 32 * 1024];
        while let Ok(n @ 1..) = reading.read(&mut buf).await {
            if to.write_all(&buf[..n]).await.is_err() {
                return;
            }
        }
        let _ = to.finish();
        // Chờ bên kia nhận hết rồi hãy bỏ luồng, không thì mất phần đuôi.
        let _ = to.stopped().await;
    };
    let down = async {
        let mut buf = vec![0u8; 32 * 1024];
        while let Ok(Some(n)) = from.read(&mut buf).await {
            if writing.write_all(&buf[..n]).await.is_err() {
                return;
            }
        }
        let _ = writing.shutdown().await;
    };
    tokio::select! { () = up => {}, () = down => {} }
}

/// Phía máy nhà. Chạy tới khi máy kia ngắt.
pub(crate) async fn serve(connection: Connection, office: Arc<dyn Office>, trust: Trust) {
    while let Ok((to, from)) = connection.accept_bi().await {
        let (office, trust) = (office.clone(), trust.clone());
        tokio::spawn(async move { answer(to, from, office, trust).await });
    }
}

async fn answer(mut to: SendStream, mut from: RecvStream, office: Arc<dyn Office>, trust: Trust) {
    let mut who = [0u8; 1];
    if from.read_exact(&mut who).await.is_err() {
        return;
    }
    let refuse = async |mut to: SendStream, why: String| {
        let _ = to.write_all(&[&[NO], why.as_bytes()].concat()).await;
        let _ = to.finish();
        let _ = to.stopped().await;
    };
    match who[0] {
        DAEMON => {
            // Mở phần chạy nền có thể mất vài giây, đừng giữ luồng chung.
            let opened = tokio::task::spawn_blocking(move || office.open()).await.map_err(fail);
            match opened.and_then(|o| o).and_then(near) {
                Ok(daemon) if to.write_all(&[YES]).await.is_ok() => join(daemon, to, from).await,
                Ok(_) => {}
                Err(why) => refuse(to, why).await,
            }
        }
        PORT => {
            let mut port = [0u8; 2];
            if from.read_exact(&mut port).await.is_err() {
                return;
            }
            let port = u16::from_le_bytes(port);
            // Có máy chủ thử chỉ nghe IPv4, có cái chỉ nghe IPv6.
            let opened = match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
                Ok(stream) => Ok(stream),
                Err(_) => TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await,
            };
            match opened {
                Ok(stream) => {
                    let _ = stream.set_nodelay(true);
                    if to.write_all(&[YES]).await.is_ok() {
                        join(stream, to, from).await;
                    }
                }
                Err(_) => refuse(to, t!("Nothing is running on port {port} of the other machine")).await,
            }
        }
        TRUST => {
            let mut key = [0u8; 32];
            if from.read_exact(&mut key).await.is_err() {
                return;
            }
            match EndpointId::from_bytes(&key).map_err(fail).and_then(|id| trust(id)) {
                Ok(()) => {
                    let _ = to.write_all(&[YES]).await;
                    let _ = to.finish();
                    let _ = to.stopped().await;
                }
                Err(why) => refuse(to, why).await,
            }
        }
        _ => {
            refuse(to, t!("The other machine does not understand this request, update X Agents there").into())
                .await
        }
    }
}

/// Mỗi máy đã ghép dùng chung một đường nối cho mọi việc.
fn lines() -> MutexGuard<'static, HashMap<(PublicKey, PublicKey), Connection>> {
    static LINES: OnceLock<Mutex<HashMap<(PublicKey, PublicKey), Connection>>> = OnceLock::new();
    LINES.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn refused(connection: &Connection) -> Option<String> {
    match connection.close_reason()? {
        ConnectionError::ApplicationClosed(closed) => Some(match u64::from(closed.error_code) {
            1 => t!("The other machine removed this one from its list. Please pair again.").into(),
            5 => t!("The other machine has not turned on remote work.").into(),
            _ => t!("The other machine just disconnected.").into(),
        }),
        _ => None,
    }
}

async fn line(visitor: &Visitor, id: EndpointId) -> Res<Connection> {
    let endpoint = outbound(&visitor.book).await?;
    let key = (endpoint.id(), id);
    if let Some(open) = lines().get(&key).filter(|c| c.close_reason().is_none()) {
        return Ok(open.clone());
    }
    let connection = call(&endpoint, (id, visitor.main), WORK, no_peer()).await?;
    lines().insert(key, connection.clone());
    Ok(connection)
}

async fn ask(visitor: &Visitor, id: EndpointId, what: &[u8]) -> Res<(SendStream, RecvStream)> {
    let connection = line(visitor, id).await?;
    let lost =
        |_| refused(&connection).unwrap_or_else(|| t!("Lost the connection to the other machine").into());
    let talk = async {
        let (mut to, mut from) = connection.open_bi().await.map_err(|e| lost(fail(e)))?;
        to.write_all(what).await.map_err(|e| lost(fail(e)))?;
        let mut said = [0u8; 1];
        from.read_exact(&mut said).await.map_err(|e| lost(fail(e)))?;
        if said[0] == YES {
            return Ok((to, from));
        }
        let why = from.read_to_end(crate::LONGEST).await.unwrap_or_default();
        Err(String::from_utf8_lossy(&why).into_owned())
    };
    let said = tokio::time::timeout(PATIENCE, talk).await;
    said.unwrap_or_else(|_| {
        // Đường cũ có thể đã chết mà chưa ai biết: lần sau mở đường mới.
        connection.close(0u32.into(), b"");
        Err(t!("The other machine does not answer").into())
    })
}

/// Bỏ đường đang có tới máy này: nó im đã lâu, lần hỏi sau phải mở đường mới chứ đừng chờ nó thêm.
pub fn hang_up(peer: &str) {
    if let Ok(id) = id_of(peer) {
        lines().iter().filter(|((_, to), _)| *to == id).for_each(|(_, line)| line.close(0u32.into(), b""));
    }
}

/// Đang nối thẳng tới máy này, hay qua trạm trung gian. `None` khi chưa có đường nào.
pub fn is_direct(peer: &str) -> Option<bool> {
    let id = id_of(peer).ok()?;
    let lines = lines();
    let open = lines.iter().find(|((_, to), line)| *to == id && line.close_reason().is_none())?.1;
    open.paths().iter().find(|p| p.is_selected()).map(|p| p.is_ip())
}

fn id_of(peer: &str) -> Res<EndpointId> {
    peer.parse().map_err(|_| t!("The saved key is damaged, please pair again.").into())
}

/// Đường nói chuyện với phần chạy nền của máy đã ghép. Đứt mạng hẳn thì nó đóng.
/// `behind`: để gửi thứ nặng, nhường mọi luồng khác đi trước.
pub fn office(visitor: &Visitor, peer: &Peer, behind: bool) -> Res<Stream> {
    let id = id_of(&peer.id)?;
    let runtime = own_runtime()?;
    let (to, from) = runtime.block_on(ask(visitor, id, &[DAEMON]))?;
    if behind {
        let _ = to.set_priority(-1);
    }
    let (ours, theirs) = Stream::pair().map_err(fail)?;
    runtime.spawn(async move {
        if let Ok(theirs) = near(theirs) {
            join(theirs, to, from).await;
        }
    });
    Ok(ours)
}

/// Nhờ máy đã ghép nhận thêm khoá mà phần chạy nền của máy này dùng để giao việc.
pub fn introduce(visitor: &Visitor, peer: &Peer) -> Res<()> {
    let id = id_of(&peer.id)?;
    let what = [&[TRUST][..], visitor.book.runner().key()?.public().as_bytes()].concat();
    own_runtime()?.block_on(ask(visitor, id, &what)).map(drop)
}

/// `x-agents-app giao-viec <khoá máy kia>`: phần chạy nền gọi lệnh này rồi nói chuyện với máy kia qua đầu vào và đầu ra
/// của nó. Chạy tới khi một bên thôi.
pub fn by_words(paths: &x_agents_core::paths::Paths, words: &[String]) -> Option<Res<()>> {
    let [word, id] = words else { return None };
    (word == x_agents_core::remote::ERRAND).then(|| carry(paths, id))
}

fn carry(paths: &x_agents_core::paths::Paths, id: &str) -> Res<()> {
    let book = Book::at(paths.home.join("ghep")).runner();
    let peer = Peer { id: id.to_owned(), name: String::new(), desk: false, of: None };
    let stream = os::into_std(office(&Visitor::new(book, String::new()), &peer, true)?);
    let mut to = stream.try_clone().map_err(fail)?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
        // Phần chạy nền đã thôi, hoặc đã tắt: không để lại tiến trình nào.
        std::process::exit(0);
    });
    let mut from = stream;
    let mut out = std::io::stdout().lock();
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = std::io::Read::read(&mut from, &mut buf).map_err(fail)?;
        if n == 0 {
            return Ok(());
        }
        let sent =
            std::io::Write::write_all(&mut out, &buf[..n]).and_then(|()| std::io::Write::flush(&mut out));
        sent.map_err(fail)?;
    }
}

/// Cổng trên máy này dẫn tới một cổng bên máy kia. Bỏ đi là đóng.
pub struct Forward {
    pub local: u16,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Đưa cổng `port` của máy đã ghép về đây, giữ nguyên số nếu còn trống.
pub fn forward(visitor: Visitor, peer: &Peer, port: u16) -> Res<Forward> {
    let id = id_of(&peer.id)?;
    let runtime = own_runtime()?;
    runtime.block_on(async {
        let what = [&[PORT][..], &port.to_le_bytes()].concat();
        // Thử một lần để báo lỗi ngay, thay vì mở ra một trang trắng.
        drop(ask(&visitor, id, &what).await?);
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(fail)?,
        };
        let local = listener.local_addr().map_err(fail)?.port();
        let (visitor, what) = (Arc::new(visitor), Arc::new(what));
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (visitor, what) = (visitor.clone(), what.clone());
                tokio::spawn(async move {
                    let _ = stream.set_nodelay(true);
                    if let Ok((to, from)) = ask(&visitor, id, &what).await {
                        join(stream, to, from).await;
                    }
                });
            }
        });
        Ok(Forward { local, task })
    })
}
