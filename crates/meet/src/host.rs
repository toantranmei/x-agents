//! Phía máy ở nhà: hiện mã, nhận máy mới, chỉ mở cửa cho máy đã ghép.

use crate::book::{Book, Peer};
use crate::code::{self, Secret};
use crate::desk::{self, Desk};
use crate::work::{self, Office};
use crate::{LONGEST, PAIR, PATIENCE, PORT, PROBE, Res, fail, open, probe, runtime};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use x_agents_lang::t;

/// Mã sống chừng này rồi tự đổi.
const LIFE: Duration = Duration::from_secs(600);
const MOST_WRONG: u32 = 5;

/// Những gì cửa sổ cần hiện.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Đã ra được mạng để máy khác tìm thấy.
    pub online: bool,
    /// `None` khi đang chuẩn bị mã mới.
    pub code: Option<(String, Instant)>,
    pub peers: Vec<Peer>,
    /// Máy đang nối vào.
    pub guest: Option<String>,
    /// Máy đang nối vào đang xem và điều khiển màn hình, không chỉ đo đường.
    pub driven: bool,
    pub error: Option<String>,
}

/// Như `View`, nhưng gửi được sang tiến trình khác.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Seen {
    online: bool,
    /// Mã và số giây còn lại.
    code: Option<(String, u64)>,
    peers: Vec<Peer>,
    guest: Option<String>,
    driven: bool,
    error: Option<String>,
    pub build: String,
}

impl Seen {
    pub fn of(view: View, build: &str) -> Self {
        let left = |until: Instant| until.saturating_duration_since(Instant::now()).as_secs();
        Self {
            online: view.online,
            code: view.code.map(|(code, until)| (code, left(until))),
            peers: view.peers,
            guest: view.guest,
            driven: view.driven,
            error: view.error,
            build: build.to_owned(),
        }
    }

    pub fn view(self) -> View {
        View {
            online: self.online,
            code: self.code.map(|(code, left)| (code, Instant::now() + Duration::from_secs(left))),
            peers: self.peers,
            guest: self.guest,
            driven: self.driven,
            error: self.error,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Ask {
    pub name: String,
    pub proof: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Welcome {
    /// Khoá lâu dài của máy này.
    pub id: String,
    pub name: String,
    /// Cho xem và điều khiển màn hình. Bản cũ không nói thì là máy Windows, có.
    #[serde(default = "crate::book::yes")]
    pub desk: bool,
}

struct Shared {
    book: Book,
    name: String,
    view: Mutex<View>,
    /// Xin mã mới.
    renew: Notify,
    on_change: Box<dyn Fn() + Send + Sync>,
    /// Không có thì chỉ đo được đường nối.
    desk: Option<Arc<dyn Desk>>,
    /// Không có thì chỉ điều khiển được màn hình.
    office: Option<Arc<dyn Office>>,
    /// Những máy đang làm việc với phần chạy nền.
    working: Mutex<Vec<Connection>>,
    /// Mỗi lúc chỉ một máy điều khiển.
    driving: Mutex<Option<Connection>>,
    #[cfg(test)]
    places: Mutex<Places>,
}

/// Chỗ hai cửa đang mở trên máy này, để test nối thẳng vào mà không cần ra Internet.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Places {
    pub pair: Option<std::net::SocketAddr>,
    pub main: Option<std::net::SocketAddr>,
}

impl Shared {
    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn driving(&self) -> MutexGuard<'_, Option<Connection>> {
        self.driving.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn working(&self) -> MutexGuard<'_, Vec<Connection>> {
        self.working.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self, f: impl FnOnce(&mut View)) {
        f(&mut self.view());
        (self.on_change)();
    }
}

/// Bỏ đi là đóng cửa.
pub struct Host {
    shared: Arc<Shared>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Host {
    /// `on_change` được gọi từ luồng khác mỗi khi có gì mới trong `view`.
    pub fn start(
        book: Book,
        name: String,
        desk: Option<Arc<dyn Desk>>,
        office: Option<Arc<dyn Office>>,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Res<Self> {
        // Lấy khoá một lần ở đây: hai cửa cùng tự lấy thì lần chạy đầu sẽ tạo ra hai khoá.
        let key = book.key()?;
        let view = View { peers: book.guests(), ..View::default() };
        let shared = Arc::new(Shared {
            book,
            name,
            view: Mutex::new(view),
            renew: Notify::new(),
            on_change: Box::new(on_change),
            desk,
            office,
            working: Mutex::default(),
            driving: Mutex::new(None),
            #[cfg(test)]
            places: Mutex::default(),
        });
        let runtime = runtime()?;
        for work in [true, false] {
            let (shared, key) = (shared.clone(), key.clone());
            runtime.spawn(async move {
                let done = if work { welcome(&shared, key).await } else { offer(&shared, key).await };
                if let Err(e) = done {
                    shared.change(|v| v.error = Some(e));
                }
            });
        }
        Ok(Self { shared, runtime: Some(runtime) })
    }

    pub fn view(&self) -> View {
        self.shared.view().clone()
    }

    pub fn new_code(&self) {
        self.shared.change(|v| v.code = None);
        self.shared.renew.notify_one();
    }

    /// Máy này không vào được nữa, cho tới khi ghép lại.
    pub fn forget(&self, id: &str) {
        let own = |p: &Peer| p.id == id || p.of.as_deref() == Some(id);
        let ids: Vec<String> = self.shared.book.peers().into_iter().filter(own).map(|p| p.id).collect();
        let result = self.shared.book.forget(id);
        // Đang điều khiển thì ngắt ngay.
        let mut driving = self.shared.driving();
        if driving.as_ref().is_some_and(|c| c.remote_id().to_string() == id) {
            driving.take().inspect(|c| c.close(1u32.into(), b"stranger"));
        }
        drop(driving);
        for line in self.shared.working().iter().filter(|c| ids.contains(&c.remote_id().to_string())) {
            line.close(1u32.into(), b"stranger");
        }
        let peers = self.shared.book.guests();
        self.shared.change(|v| (v.peers, v.error) = (peers, result.err()));
    }

    #[cfg(test)]
    pub(crate) fn places(&self) -> Places {
        self.shared.places.lock().unwrap().clone()
    }
}

#[cfg(test)]
fn near(endpoint: &Endpoint) -> Option<std::net::SocketAddr> {
    let port = |s: &std::net::SocketAddr| std::net::SocketAddr::from(([127, 0, 0, 1], s.port()));
    endpoint.bound_sockets().iter().find(|s| s.is_ipv4()).map(port)
}

/// Cửa chính, mở bằng khoá lâu dài.
async fn welcome(shared: &Arc<Shared>, key: SecretKey) -> Res<()> {
    let endpoint = open(key, &[PROBE, desk::DESK, work::WORK], Some(PORT)).await?;
    #[cfg(test)]
    {
        shared.places.lock().unwrap().main = near(&endpoint);
    }
    let watching = (shared.clone(), endpoint.clone());
    tokio::spawn(async move {
        watching.1.online().await;
        watching.0.change(|v| v.online = true);
    });
    while let Some(incoming) = endpoint.accept().await {
        let (shared, endpoint) = (shared.clone(), endpoint.clone());
        tokio::spawn(async move {
            let Ok(Ok(connection)) = tokio::time::timeout(PATIENCE, incoming).await else { return };
            let id = connection.remote_id();
            // Đọc sổ mỗi lần nối: máy vừa bị bỏ là không vào được nữa.
            if !shared.book.knows(id) {
                return connection.close(1u32.into(), b"stranger");
            }
            if connection.alpn() == work::WORK {
                return labour(&shared, connection).await;
            }
            let id = id.to_string();
            let name = shared.book.peers().into_iter().find(|p| p.id == id).map(|p| p.name);
            let driving = connection.alpn() == desk::DESK;
            shared.change(|v| (v.guest, v.driven) = (name, driving));
            if driving {
                drive(&shared, connection).await;
            } else {
                probe::serve(connection, &endpoint).await;
            }
            // Máy khác có thể vừa vào thay chỗ.
            if shared.driving().is_none() {
                shared.change(|v| (v.guest, v.driven) = (None, false));
            }
        });
    }
    Ok(())
}

/// Khách đã ghép xin cho khoá phụ của chính nó. Khoá phụ thì không xin thêm được khoá nào nữa.
fn trust(shared: &Shared, connection: &Connection) -> work::Trust {
    let (book, of) = (shared.book.clone(), connection.remote_id().to_string());
    Arc::new(move |id: EndpointId| {
        let guest = book.peers().into_iter().find(|p| p.id == of && p.of.is_none());
        let guest =
            guest.ok_or(t!("The other machine removed this one from its list. Please pair again."))?;
        book.remember(Peer { id: id.to_string(), of: Some(of.clone()), ..guest })
    })
}

/// Làm việc thì nhiều máy cùng lúc cũng được, và không chiếm chỗ của người đang điều khiển màn hình.
async fn labour(shared: &Shared, connection: Connection) {
    let Some(office) = shared.office.clone() else { return connection.close(5u32.into(), b"") };
    shared.working().push(connection.clone());
    let trust = trust(shared, &connection);
    work::serve(connection.clone(), office, trust).await;
    shared.working().retain(|c| c.stable_id() != connection.stable_id());
}

async fn drive(shared: &Shared, connection: Connection) {
    let Some(desk) = shared.desk.clone() else { return connection.close(5u32.into(), b"") };
    let me = connection.stable_id();
    if let Some(old) = shared.driving().replace(connection.clone()) {
        old.close(4u32.into(), b"");
    }
    desk::serve(connection, desk).await;
    let mut driving = shared.driving();
    if driving.as_ref().is_some_and(|c| c.stable_id() == me) {
        *driving = None;
    }
}

/// Cửa phụ để ghép máy: mỗi mã một khoá tạm, dùng xong hoặc hết giờ thì thay.
async fn offer(shared: &Arc<Shared>, key: SecretKey) -> Res<()> {
    let own = key.public().to_string();
    loop {
        let code = code::new()?;
        let of = code.clone();
        let secret = tokio::task::spawn_blocking(move || Secret::of(&of)).await.map_err(fail)?;
        let endpoint = open(secret.door.clone(), &[PAIR], None).await?;
        #[cfg(test)]
        {
            shared.places.lock().unwrap().pair = near(&endpoint);
        }
        shared.change(|v| v.code = Some((code::pretty(&code), Instant::now() + LIFE)));
        tokio::select! {
            () = shared.renew.notified() => {}
            () = tokio::time::sleep(LIFE) => {}
            () = greet(shared, &endpoint, &secret, &own) => {}
        }
        shared.change(|v| v.code = None);
        // Đóng chậm một nhịp để lời chào kịp tới máy kia.
        tokio::spawn(async move { endpoint.close().await });
    }
}

/// Trả về khi một máy đã ghép xong, hoặc có người đoán sai quá nhiều.
async fn greet(shared: &Shared, endpoint: &Endpoint, secret: &Secret, own: &str) {
    let mut wrong = 0;
    while let Some(incoming) = endpoint.accept().await {
        let Ok(Ok(connection)) = tokio::time::timeout(PATIENCE, incoming).await else { continue };
        match tokio::time::timeout(PATIENCE, admit(shared, &connection, secret, own)).await {
            Ok(Ok(peer)) => {
                // Máy kia đọc xong thì tự đóng.
                let _ = tokio::time::timeout(Duration::from_secs(5), connection.closed()).await;
                let saved = shared.book.remember(peer);
                let peers = shared.book.guests();
                // Mã này hết dùng được ngay từ lúc máy kia hiện trong danh sách.
                shared.change(|v| (v.peers, v.error, v.code) = (peers, saved.err(), None));
                return;
            }
            Ok(Err(Wrong::Proof)) => {
                connection.close(2u32.into(), b"wrong code");
                wrong += 1;
                if wrong >= MOST_WRONG {
                    return;
                }
            }
            _ => connection.close(0u32.into(), b""),
        }
    }
}

enum Wrong {
    Proof,
    Talk,
}

async fn admit(shared: &Shared, connection: &Connection, secret: &Secret, own: &str) -> Result<Peer, Wrong> {
    let talk = |_| Wrong::Talk;
    let (mut out, mut from) = connection.accept_bi().await.map_err(|_| Wrong::Talk)?;
    let said = from.read_to_end(LONGEST).await.map_err(|_| Wrong::Talk)?;
    let ask: Ask = serde_json::from_slice(&said).map_err(|_| Wrong::Talk)?;
    let guest = connection.remote_id();
    if !secret.check(guest, &ask.proof) {
        return Err(Wrong::Proof);
    }
    let welcome = Welcome { id: own.to_owned(), name: shared.name.clone(), desk: shared.desk.is_some() };
    out.write_all(&serde_json::to_vec(&welcome).map_err(|_| Wrong::Talk)?).await.map_err(talk)?;
    out.finish().map_err(|_| Wrong::Talk)?;
    Ok(Peer { id: guest.to_string(), name: short(&ask.name), desk: false, of: None })
}

/// Tên do máy kia tự khai: chỉ giữ một dòng ngắn.
pub(crate) fn short(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    if name.trim().is_empty() { t!("Unnamed machine").into() } else { name.trim().to_owned() }
}
