//! Phía máy nhà: đưa hình và tiếng đi, nhận chuột và phím.

use super::goods::{self, BIGGEST_IMAGE, Errand, Item, Offer};
use super::pace::Pace;
use super::parcel::{self, Recent};
use super::pipe::Pipe;
use super::wire::{Aside, Button, Cursor, Display, Input, LONGEST_TEXT, Picture, Say, Spot, Wants};
use crate::road::WAITING_ROOM;
use crate::{PATIENCE, Res, fail};
use bytes::Bytes;
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use x_agents_lang::t;

/// Màn hình, chuột và phím thật của máy này.
pub trait Desk: Send + Sync + 'static {
    /// Chụp và gửi tới khi `link` đóng. Chạy ở luồng riêng.
    fn stream(&self, link: &Link) -> Res<()>;
    fn input(&self, input: Input);
    /// Chữ vừa được chép bên máy đi xem.
    fn paste(&self, _text: String) {}
    /// Ctrl+Alt+Del. Không làm được thì nói lý do.
    fn secure(&self) -> Res<()> {
        Err(t!("The other machine cannot send Ctrl+Alt+Del.").into())
    }
    /// Hình PNG vừa được chép bên máy đi xem.
    fn take_image(&self, _png: Vec<u8>) -> Res<()> {
        Err(t!("The other machine cannot receive pictures yet.").into())
    }
    /// File vừa được chép bên máy đi xem; nội dung nối nhau trong `from`, theo đúng thứ tự.
    fn take_files(&self, _all: &[Item], _from: &mut dyn Read) -> Res<()> {
        Err(t!("The other machine cannot receive files yet.").into())
    }
    /// Đưa thứ đã mời bằng `Link::offer`, theo cách của `goods::give`.
    fn give(&self, _id: u32, _to: &mut dyn Write) -> Res<()> {
        Err(t!("This is no longer available.").into())
    }
}

/// Chỗ để màn hình đưa hình, tiếng và những chuyện khác ra.
pub struct Link {
    connection: Connection,
    pace: Mutex<Pace>,
    recent: Mutex<Recent>,
    aside: mpsc::UnboundedSender<Aside>,
    cursor: Mutex<Option<Cursor>>,
    /// Tiếng: số thứ tự và gói liền trước.
    sound: Mutex<(u32, Vec<u8>)>,
    wants: Mutex<Wants>,
    /// `wants` vừa đổi.
    news: AtomicBool,
    /// Đang đi vòng qua trạm trung gian.
    detour: AtomicBool,
    /// Đã nói với người xem là tạm tắt tiếng.
    hushed: AtomicBool,
    /// Người xem tự đóng cửa sổ, không phải rớt mạng.
    goodbye: AtomicBool,
    whole: AtomicBool,
    closed: AtomicBool,
    count: AtomicU32,
    /// Cứ một triệu gói thì rơi bao nhiêu, tính gần đây.
    lost: AtomicU32,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    fn new(connection: Connection, aside: mpsc::UnboundedSender<Aside>) -> Self {
        let (trip, detour) = road_of(&connection).unwrap_or((Duration::from_millis(60), false));
        let pace = Pace::new(trip, detour, Instant::now());
        Self {
            connection,
            pace: Mutex::new(pace),
            recent: Mutex::default(),
            aside,
            cursor: Mutex::default(),
            sound: Mutex::default(),
            wants: Mutex::default(),
            news: AtomicBool::new(false),
            detour: AtomicBool::new(detour),
            hushed: AtomicBool::new(false),
            goodbye: AtomicBool::new(false),
            whole: AtomicBool::new(true),
            closed: AtomicBool::new(false),
            count: AtomicU32::new(0),
            lost: AtomicU32::new(0),
        }
    }

    pub fn is_open(&self) -> bool {
        !self.closed.load(Relaxed)
    }

    /// Đường có chỗ cho một hình nữa không. Không có thì đừng nén, chờ rồi lấy hình mới hơn.
    pub fn has_room(&self) -> bool {
        let free = self.connection.datagram_send_buffer_space();
        self.steer(|pace| pace.room(WAITING_ROOM.saturating_sub(free), Instant::now()))
    }

    /// Chỉnh nhịp; cỡ hình đổi theo thì báo cho bên chụp mở lại.
    fn steer<T>(&self, f: impl FnOnce(&mut Pace) -> T) -> T {
        let mut pace = lock(&self.pace);
        let before = pace.size;
        let done = f(&mut pace);
        if pace.size != before {
            self.news.store(true, Relaxed);
        }
        done
    }

    /// Hình gửi đi nên rộng nhất bao nhiêu điểm ảnh, theo ý người xem và sức của đường.
    pub fn widest(&self) -> u32 {
        let size = lock(&self.pace).size;
        self.wants().quality.widest().min(size.widest())
    }

    /// Hai hình nên cách nhau ít nhất chừng này.
    pub fn gap(&self) -> Duration {
        let size = lock(&self.pace).size;
        self.wants().quality.gap().max(size.gap())
    }

    fn lost(&self) -> f64 {
        f64::from(self.lost.load(Relaxed)) / 1e6
    }

    /// Nên nén ở mức bao nhiêu bit mỗi giây. Đã trừ phần dành cho gói dự phòng.
    pub fn rate(&self) -> u32 {
        // Bộ nén chia đều cho 60 hình một giây. Gửi thưa hơn thì mỗi hình được phần nhiều hơn.
        let share = (self.gap().as_secs_f64() * 60.).max(1.);
        let rate = f64::from(lock(&self.pace).rate) * share;
        (rate / (1. + (self.lost() * 2.5).min(0.4))) as u32
    }

    /// Bên kia cần một hình trọn vẹn. Hỏi xong là coi như đã nhận.
    pub fn wants_whole(&self) -> bool {
        self.whole.swap(false, Relaxed)
    }

    /// Người xem muốn xem thế nào.
    pub fn wants(&self) -> Wants {
        lock(&self.wants).clone()
    }

    /// Ý muốn đó vừa đổi. Hỏi xong là coi như đã nhận.
    pub fn has_news(&self) -> bool {
        self.news.swap(false, Relaxed)
    }

    fn want(&self, wants: Wants) {
        lock(&self.pace).limit(wants.quality.most());
        *lock(&self.wants) = wants;
        self.news.store(true, Relaxed);
    }

    /// Người xem tự thôi. `false` là rớt mạng, có thể sắp nối lại.
    pub fn is_goodbye(&self) -> bool {
        self.goodbye.load(Relaxed)
    }

    /// Đi ngay trên luồng đang gọi, khỏi chờ luồng khác thức dậy.
    pub fn send(&self, picture: &Picture) {
        let n = self.count.fetch_add(1, Relaxed);
        let most = self.connection.max_datagram_size().unwrap_or(1100);
        let parts = parcel::cut(n, picture, most, self.lost());
        let bytes = parts.iter().map(Bytes::len).sum();
        lock(&self.pace).sent(n, picture.whole, bytes, Instant::now());
        for part in &parts {
            let _ = self.connection.send_datagram(part.clone());
        }
        lock(&self.recent).keep(n, parts);
    }

    /// Một gói Opus.
    pub fn sound(&self, packet: &[u8]) {
        // Tiếng tốn khoảng 0,25 Mbit/s, kể cả phần dự phòng. Đường hẹp thì để dành cho hình và chuột.
        if lock(&self.pace).rate < 900_000 {
            if !self.hushed.swap(true, Relaxed) {
                self.tell(t!("The network is weak, so sound is off for now."));
            }
            return;
        }
        let mut sound = lock(&self.sound);
        sound.0 = sound.0.wrapping_add(1);
        let _ = self.connection.send_datagram(parcel::sound(sound.0, packet, &sound.1));
        sound.1 = packet.to_vec();
    }

    pub fn cursor(&self, cursor: Cursor) {
        if lock(&self.cursor).replace(cursor) != Some(cursor) {
            let _ = self.aside.send(Aside::Cursor(cursor as u8));
        }
    }

    pub fn displays(&self, all: Vec<Display>, shown: usize) {
        let _ = self.aside.send(Aside::Displays(all, shown));
    }

    /// Chữ vừa được chép bên này.
    pub fn copied(&self, text: String) {
        if text.len() <= LONGEST_TEXT {
            let _ = self.aside.send(Aside::Text(text));
        }
    }

    /// Hình hay file vừa được chép bên này, bên kia muốn thì tự xin.
    pub fn offer(&self, offer: Offer) {
        let _ = self.aside.send(Aside::Offer(offer));
    }

    /// Một câu cho người đang xem.
    pub fn tell(&self, text: impl Into<String>) {
        let _ = self.aside.send(Aside::Told(text.into()));
    }
}

/// Đi về mất bao lâu, và có phải đi vòng qua trạm không.
fn road_of(connection: &Connection) -> Option<(Duration, bool)> {
    connection.paths().iter().find(|p| p.is_selected()).map(|p| (p.rtt(), !p.is_ip()))
}

/// Phím và nút đang bị giữ, để nhả ra khi mất kết nối.
struct Held<'a> {
    desk: &'a dyn Desk,
    keys: HashSet<u16>,
    buttons: HashSet<Button>,
    at: Spot,
}

impl Held<'_> {
    fn feed(&mut self, input: Input) {
        match input {
            Input::Move(at) => self.at = at,
            Input::Button { which, down, at } => {
                self.at = at;
                if down {
                    self.buttons.insert(which)
                } else {
                    self.buttons.remove(&which)
                };
            }
            Input::Key { code, down } => {
                if down {
                    self.keys.insert(code)
                } else {
                    self.keys.remove(&code)
                };
            }
            Input::Wheel { .. } => {}
        }
        self.desk.input(input);
    }

    fn release(&mut self) {
        for code in std::mem::take(&mut self.keys) {
            self.desk.input(Input::Key { code, down: false });
        }
        for which in std::mem::take(&mut self.buttons) {
            self.desk.input(Input::Button { which, down: false, at: self.at });
        }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.release();
    }
}

pub(crate) async fn serve(connection: Connection, desk: Arc<dyn Desk>) {
    let opening = tokio::time::timeout(PATIENCE, connection.accept_bi()).await;
    let Ok(Ok((_, mut from))) = opening else { return };
    let (aside, asides) = mpsc::unbounded_channel();
    let link = Arc::new(Link::new(connection.clone(), aside));
    // Lời đầu tiên nói cách xem, để khỏi chụp một kiểu rồi phải đổi ngay sang kiểu khác.
    let Ok(Ok(first)) = tokio::time::timeout(PATIENCE, Say::read(&mut from)).await else { return };
    if let Say::Want(wants) = first {
        link.want(wants);
        link.news.store(false, Relaxed);
    }
    let telling = tokio::spawn(tell(connection.clone(), asides));
    let carrying = tokio::spawn(carry(connection.clone(), desk.clone()));
    let thread = {
        let (link, desk, connection) = (link.clone(), desk.clone(), connection.clone());
        std::thread::Builder::new().name("man-hinh".into()).spawn(move || {
            if let Err(why) = desk.stream(&link) {
                // Nói lý do cho người đang ngồi ở máy kia.
                let mut end = why.len().min(500);
                while !why.is_char_boundary(end) {
                    end -= 1;
                }
                connection.close(3u32.into(), &why.as_bytes()[..end]);
            }
        })
    };
    if thread.is_ok() {
        tokio::select! {
            _ = listen(&connection, &mut from, &link, &*desk) => {}
            () = count_lost(&link) => {}
        }
    }
    // Luồng thường đứt trước, lời chào tới ngay sau đó.
    let end = tokio::time::timeout(Duration::from_millis(500), connection.closed()).await;
    let bye = matches!(end, Ok(ConnectionError::ApplicationClosed(c)) if u64::from(c.error_code) == 0);
    link.goodbye.store(bye, Relaxed);
    link.closed.store(true, Relaxed);
    telling.abort();
    carrying.abort();
    connection.close(0u32.into(), b"");
}

/// Đếm xem đường đang rơi bao nhiêu gói, để biết nên thêm bao nhiêu gói dự phòng.
async fn count_lost(link: &Link) {
    let (mut sent, mut lost, mut guess) = (0, 0, 0f64);
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if let Some((trip, detour)) = road_of(&link.connection)
            && link.detour.swap(detour, Relaxed) != detour
        {
            link.steer(|pace| pace.reroute(trip, detour, Instant::now()));
        }
        let paths = link.connection.paths();
        let Some(stats) = paths.iter().find(|p| p.is_selected()).map(|p| p.stats()) else { continue };
        let (more, gone) = (stats.sent_packets.saturating_sub(sent), stats.lost_packets.saturating_sub(lost));
        (sent, lost) = (stats.sent_packets, stats.lost_packets);
        if more < 30 {
            continue;
        }
        let now = gone as f64 / more as f64;
        // Tăng nhanh, giảm chậm: thiếu dự phòng thì hình khựng, dư thì chỉ tốn thêm chút băng thông.
        guess += (now - guess) * if now > guess { 0.5 } else { 0.1 };
        link.lost.store((guess.min(1.) * 1e6) as u32, Relaxed);
        if now > 0.1 {
            link.steer(|pace| pace.overload(Instant::now()));
        }
    }
}

/// Mỗi chuyến hình hay file là một luồng, làm ở chỗ riêng vì phải đọc ghi đĩa.
async fn carry(connection: Connection, desk: Arc<dyn Desk>) {
    while let Ok((to, from)) = connection.accept_bi().await {
        let desk = desk.clone();
        let hand = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            // Hình màn hình quan trọng hơn.
            let _ = to.set_priority(-1);
            errand(&*desk, Pipe::new(hand.clone(), to), Pipe::new(hand, from));
        });
    }
}

fn errand(desk: &dyn Desk, mut to: Pipe<SendStream>, mut from: Pipe<RecvStream>) {
    let done = match goods::hear(&mut from) {
        Ok(Errand::Image(size)) if size <= BIGGEST_IMAGE => {
            let mut png = vec![0; size as usize];
            from.read_exact(&mut png).map_err(fail).and_then(|()| desk.take_image(png))
        }
        Ok(Errand::Image(_)) => Err(t!("The picture is too large.").into()),
        Ok(Errand::Files(all)) => desk.take_files(&all, &mut from),
        Ok(Errand::Fetch(id)) => {
            let done = desk.give(id, &mut to);
            match done {
                // Đã gửi dở thì chỉ còn cách cắt ngang, để bên kia không tưởng là đủ.
                Err(_) if to.used => return to.give_up(),
                Err(e) => drop(goods::say(&Err::<Vec<Item>, _>(e), &mut to)),
                Ok(()) => {}
            }
            return to.finish();
        }
        Err(_) => return,
    };
    let _ = goods::say(&done, &mut to);
    to.finish();
}

async fn tell(connection: Connection, mut asides: mpsc::UnboundedReceiver<Aside>) -> Res<()> {
    let mut to = connection.open_uni().await.map_err(fail)?;
    while let Some(aside) = asides.recv().await {
        aside.write(&mut to).await?;
    }
    Ok(())
}

async fn listen(
    connection: &Connection,
    from: &mut iroh::endpoint::RecvStream,
    link: &Link,
    desk: &dyn Desk,
) -> Res<()> {
    let mut held = Held { desk, keys: HashSet::new(), buttons: HashSet::new(), at: (0, 0) };
    let mut newest = 0u32;
    let mut feed = |held: &mut Held, say| match say {
        Say::Input(n, input) => {
            // Vị trí cũ tới trễ thì bỏ, kẻo chuột giật lùi. Còn lại đi theo luồng nên luôn đúng thứ tự.
            let old = newest.wrapping_sub(n) as i32 > 0;
            if !(old && matches!(input, Input::Move(_))) {
                if !old {
                    newest = n;
                }
                held.feed(input);
            }
        }
        Say::Came(n) => {
            let paths = connection.paths();
            if let Some(path) = paths.iter().find(|p| p.is_selected()) {
                link.steer(|pace| pace.came(n, path.rtt(), Instant::now()));
            }
        }
        Say::Seen(n) => lock(&link.pace).seen(n),
        Say::Whole => link.whole.store(true, Relaxed),
        Say::Miss(n, wanted) => {
            for part in lock(&link.recent).find(n, &wanted) {
                let _ = connection.send_datagram(part);
            }
        }
        Say::Want(wants) => link.want(wants),
        Say::Secure => {
            if let Err(why) = desk.secure() {
                link.tell(why);
            }
        }
        Say::Text(text) => desk.paste(text),
        Say::Here => {
            let _ = connection.send_datagram(Bytes::from_static(&[parcel::HERE]));
        }
    };
    // Đọc luồng ở một việc riêng: bị chen ngang giữa một lời là hỏng cả luồng.
    let (tx, mut said) = mpsc::unbounded_channel();
    let reading = async {
        loop {
            let _ = tx.send(Say::read(from).await?);
        }
    };
    let acting = async {
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                biased;
                Some(say) = said.recv() => {
                    heard = Instant::now();
                    feed(&mut held, say);
                }
                packet = connection.read_datagram() => {
                    if let Some(say) = Say::unpack(&packet.map_err(fail)?) {
                        heard = Instant::now();
                        feed(&mut held, say);
                    }
                }
                // Bên kia mỗi giây đều lên tiếng. Im quá lâu thì đừng để phím nào bị giữ mãi.
                () = tokio::time::sleep(Duration::from_secs(3)) => {
                    held.release();
                    // Máy kia tắt ngang hay mất sóng hẳn thì không ai báo. Nó còn sống thì đã tự nối lại rồi.
                    if heard.elapsed() > Duration::from_secs(15) {
                        return Err(t!("silent for too long").into());
                    }
                }
            }
        }
    };
    tokio::select! {
        end = reading => end,
        end = acting => end,
    }
}
