//! Phía máy đi xem: nhận hình, gửi chuột và phím, tự nối lại khi rớt mạng.

use super::DESK;
use super::goods::{self, BIGGEST_IMAGE, Errand, Item, Offer};
use super::parcel::{self, Ear, Gather, Want};
use super::pipe::Pipe;
use super::wire::{Aside, Cursor, Display, Input, LONGEST_TEXT, Picture, Say, Wants};
use crate::visit::{Visitor, call, no_peer};
use crate::{Peer, Res, fail, outbound, own_runtime};
use iroh::EndpointId;
use iroh::endpoint::{Connection, ConnectionError, SendStream};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use x_agents_lang::t;

/// Chuyện xảy ra bên máy nhà.
pub enum Sight {
    /// Đang nối, hoặc đang nối lại vì lý do này.
    Joining(Option<String>),
    /// Trả về `false` nếu không giải nén được, để xin lại hình trọn vẹn.
    Picture(Picture),
    /// Một gói Opus; `None` là gói mất hẳn.
    Sound(Option<Vec<u8>>),
    Cursor(Cursor),
    /// Các màn hình của máy nhà, và đang chiếu cái thứ mấy.
    Displays(Vec<Display>, usize),
    /// Chữ vừa được chép bên máy nhà.
    Copied(String),
    /// Hình hay file vừa được chép bên máy nhà. Muốn lấy thì gọi `Remote::fetch`.
    Offered(Offer),
    /// Một câu máy nhà muốn nói.
    Told(String),
    /// Một chuyến hình hay file đã đi được chừng này byte, trên tổng số.
    Moving(u64, u64),
    Moved(Result<Moved, String>),
    /// Mỗi giây một lần: đi về, đi thẳng hay qua trạm, số bit nhận trong giây vừa rồi.
    Line {
        trip: Duration,
        direct: bool,
        bits: u64,
    },
    /// Thôi hẳn, nối lại cũng vô ích.
    Ended(String),
}

/// Chuyến vừa xong.
pub enum Moved {
    /// Hình đã nằm trong clipboard bên kia.
    ImageSent,
    /// Từng này file đã nằm trong clipboard bên kia.
    FilesSent(usize),
    /// Hình PNG lấy về.
    Image(Vec<u8>),
    /// File lấy về, đã nằm trên đĩa.
    Files(Vec<PathBuf>),
}

enum Trip {
    Image(Vec<u8>),
    Files(Vec<PathBuf>),
    /// Lấy về, vào thư mục này nếu là file.
    Fetch(Offer, PathBuf),
}

enum Wish {
    Input(Input),
    Want(Wants),
    Text(String),
    Secure,
    Trip(Trip),
}

/// Bỏ đi là ngắt.
pub struct Remote {
    say: mpsc::UnboundedSender<Wish>,
}

impl Remote {
    pub fn send(&self, input: Input) {
        let _ = self.say.send(Wish::Input(input));
    }

    /// Đổi cách xem. Rớt mạng rồi nối lại thì cách này vẫn được giữ.
    pub fn want(&self, wants: Wants) {
        let _ = self.say.send(Wish::Want(wants));
    }

    /// Ctrl+Alt+Del.
    pub fn secure(&self) {
        let _ = self.say.send(Wish::Secure);
    }

    /// Đưa hình PNG vào clipboard bên kia. Xong thì có `Sight::Moved`.
    pub fn send_image(&self, png: Vec<u8>) {
        let _ = self.say.send(Wish::Trip(Trip::Image(png)));
    }

    /// Đưa file sang và đặt vào clipboard bên kia.
    pub fn send_files(&self, all: Vec<PathBuf>) {
        let _ = self.say.send(Wish::Trip(Trip::Files(all)));
    }

    /// Lấy thứ vừa được chép bên kia về.
    pub fn fetch(&self, offer: Offer, into: PathBuf) {
        let _ = self.say.send(Wish::Trip(Trip::Fetch(offer, into)));
    }

    /// Đưa chữ sang clipboard bên kia. Tới nơi trước mọi phím gửi sau nó.
    pub fn copy(&self, text: String) {
        if text.len() <= LONGEST_TEXT {
            let _ = self.say.send(Wish::Text(text));
        }
    }
}

type On = Arc<dyn Fn(Sight) -> bool + Send + Sync>;

/// Mở màn hình của máy đã ghép. `on` được gọi từ luồng khác.
pub fn watch(
    visitor: Visitor,
    peer: &Peer,
    wants: Wants,
    on: impl Fn(Sight) -> bool + Send + Sync + 'static,
) -> Res<Remote> {
    let id: EndpointId = peer.id.parse().map_err(|_| t!("The saved key is damaged, please pair again."))?;
    let (say, mut inputs) = mpsc::unbounded_channel();
    let on: On = Arc::new(on);
    let work = move || {
        let done = own_runtime().and_then(|r| r.block_on(keep(&visitor, id, wants, &mut inputs, &on)));
        if let Err(why) = done {
            on(Sight::Ended(why));
        }
    };
    std::thread::Builder::new().name("xem-man-hinh".into()).spawn(work).map_err(fail)?;
    Ok(Remote { say })
}

enum End {
    /// Người dùng đóng cửa sổ.
    Closed,
    Lost(String),
    /// Máy kia từ chối.
    Refused(String),
}

async fn keep(
    visitor: &Visitor,
    id: EndpointId,
    mut wants: Wants,
    inputs: &mut mpsc::UnboundedReceiver<Wish>,
    on: &On,
) -> Res<()> {
    let endpoint = outbound(&visitor.book).await?;
    let (mut tries, mut joined) = (0u32, false);
    let mut why = None;
    loop {
        on(Sight::Joining(why.take()));
        let calling = call(&endpoint, (id, visitor.main), DESK, no_peer());
        let connection = tokio::select! {
            connection = calling => connection,
            () = drained(inputs, &mut wants) => break Ok(()),
        };
        let end = match connection {
            Ok(connection) => {
                joined = true;
                let start = Instant::now();
                let end = look(&connection, &mut wants, inputs, on).await;
                // Số 0 là chào tạm biệt; số khác thì máy nhà còn chờ nối lại.
                let bye = if matches!(end, End::Closed) { 0u32 } else { 6 };
                connection.close(bye.into(), b"");
                if start.elapsed() > Duration::from_secs(10) {
                    tries = 0;
                }
                end
            }
            Err(e) => End::Lost(e),
        };
        match end {
            End::Closed => break Ok(()),
            End::Refused(why) => break Err(why),
            End::Lost(e) => why = Some(e),
        }
        tries += 1;
        // Đã vào được một lần thì cứ kiên nhẫn: người dùng có thể đang đi qua chỗ mất sóng.
        if !joined && tries > 5 {
            break Err(why.unwrap_or_default());
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(500 * u64::from(tries.min(10)))) => {}
            () = drained(inputs, &mut wants) => break Ok(()),
        }
    }
}

/// Xong khi cửa sổ đóng. Gõ trong lúc chưa nối được thì bỏ, không dồn lại.
async fn drained(inputs: &mut mpsc::UnboundedReceiver<Wish>, wants: &mut Wants) {
    while let Some(wish) = inputs.recv().await {
        if let Wish::Want(new) = wish {
            *wants = new;
        }
    }
}

fn why(connection: &Connection) -> Option<End> {
    match connection.close_reason()? {
        ConnectionError::ApplicationClosed(closed) => Some(match u64::from(closed.error_code) {
            1 => End::Refused(
                t!("The other machine removed this one from its list. Please pair again.").into(),
            ),
            3 => End::Refused(String::from_utf8_lossy(&closed.reason).into_owned()),
            4 => End::Refused(t!("Another window just opened this machine's screen.").into()),
            5 => End::Refused(
                t!("The other machine cannot share its screen yet. Update x-agents there.").into(),
            ),
            _ => End::Lost(t!("The other machine just disconnected.").into()),
        }),
        other => {
            eprintln!("screen: {other}");
            Some(End::Lost(t!("Connection lost.").into()))
        }
    }
}

async fn look(
    connection: &Connection,
    wants: &mut Wants,
    inputs: &mut mpsc::UnboundedReceiver<Wish>,
    on: &On,
) -> End {
    let lost = || why(connection).unwrap_or(End::Lost(t!("Connection lost.").into()));
    let Ok((mut to, _from)) = connection.open_bi().await else { return lost() };
    // Luồng chỉ hiện ra bên kia khi có gì đó được gửi.
    if to.write_all(&Say::Want(wants.clone()).pack()).await.is_err() {
        return lost();
    }
    let (reply, mut replies) = mpsc::unbounded_channel::<Say>();

    // Giải nén mất vài mili giây, nên ở luồng riêng: chuột và phím không phải chờ nó.
    let (pictures, waiting) = std::sync::mpsc::channel();
    let (show, seen) = (on.clone(), reply.clone());
    std::thread::spawn(move || {
        for (n, picture) in waiting {
            let fine = show(Sight::Picture(picture));
            let _ = seen.send(Say::Seen(n));
            if !fine {
                let _ = seen.send(Say::Whole);
            }
        }
    });
    let hinting = {
        let (connection, on) = (connection.clone(), on.clone());
        tokio::spawn(async move {
            let Ok(mut from) = connection.accept_uni().await else { return };
            while let Ok(aside) = Aside::read(&mut from).await {
                on(match aside {
                    Aside::Cursor(c) => Sight::Cursor(Cursor::from_byte(c)),
                    Aside::Displays(all, shown) => Sight::Displays(all, shown),
                    Aside::Text(text) => Sight::Copied(text),
                    Aside::Offer(offer) => Sight::Offered(offer),
                    Aside::Told(text) => Sight::Told(text),
                });
            }
        })
    };
    let end = tokio::select! {
        end = talk(connection, &mut to, wants, inputs, &mut replies, on) => end.unwrap_or_else(lost),
        end = hear(connection, &pictures, &reply, on) => end.unwrap_or_else(lost),
    };
    hinting.abort();
    end
}

/// Gửi chuột, phím và lời đáp. `None` là đường đã đóng.
async fn talk(
    connection: &Connection,
    to: &mut SendStream,
    wants: &mut Wants,
    inputs: &mut mpsc::UnboundedReceiver<Wish>,
    replies: &mut mpsc::UnboundedReceiver<Say>,
    on: &On,
) -> Option<End> {
    let mut n = 0u32;
    // Vị trí cuối cùng, chưa chắc đã tới nơi vì đi bằng gói rời.
    let mut last = None;
    let mut pulse = tokio::time::interval(Duration::from_secs(1));
    let mut waiting = None;
    loop {
        let still = async {
            match last {
                Some(_) => tokio::time::sleep(Duration::from_millis(40)).await,
                None => std::future::pending().await,
            }
        };
        let say = tokio::select! {
            biased;
            wish = async { match waiting.take() { Some(wish) => Some(wish), None => inputs.recv().await } } => {
                match wish {
                    None => return Some(End::Closed),
                    Some(Wish::Want(new)) => {
                        wants.clone_from(&new);
                        Say::Want(new)
                    }
                    Some(Wish::Secure) => Say::Secure,
                    Some(Wish::Trip(trip)) => {
                        tokio::spawn(travel(connection.clone(), trip, on.clone()));
                        continue;
                    }
                    Some(Wish::Text(text)) => Say::Text(text),
                    Some(Wish::Input(mut input)) => {
                        // Nhiều vị trí đang chờ thì chỉ vị trí cuối là đáng gửi.
                        while let Input::Move(_) = input {
                            match inputs.try_recv() {
                                Ok(Wish::Input(next @ Input::Move(_))) => input = next,
                                Ok(other) => {
                                    waiting = Some(other);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        n = n.wrapping_add(1);
                        let say = Say::Input(n, input);
                        if let Input::Move(_) = input {
                            last = Some(say.clone());
                            if connection.send_datagram(say.pack().into()).is_ok() {
                                continue;
                            }
                        }
                        last = None;
                        say
                    }
                }
            }
            Some(say) = replies.recv() => say,
            // Chuột đã dừng: gửi lại vị trí cuối bằng đường chắc chắn.
            () = still => last.take().unwrap_or(Say::Here),
            _ = pulse.tick() => Say::Here,
        };
        // Xin lại mảnh thiếu thì cần nhanh hơn cần chắc: chưa thấy thì lát nữa tự xin tiếp.
        if matches!(say, Say::Miss(..)) && connection.send_datagram(say.pack().into()).is_ok() {
            continue;
        }
        to.write_all(&say.pack()).await.ok()?;
    }
}

/// Một chuyến hình hay file, trên luồng riêng của nó.
async fn travel(connection: Connection, trip: Trip, on: On) {
    let Ok((to, from)) = connection.open_bi().await else {
        on(Sight::Moved(Err(t!("Connection lost.").into())));
        return;
    };
    let _ = to.set_priority(-1);
    let hand = tokio::runtime::Handle::current();
    let work = move || {
        let (mut to, mut from) = (Pipe::new(hand.clone(), to), Pipe::new(hand, from));
        // Báo vài chục lần mỗi chuyến là đủ.
        let mut told = Instant::now();
        let mut step = |done: u64, all: u64| {
            if told.elapsed() > Duration::from_millis(100) {
                told = Instant::now();
                on(Sight::Moving(done, all));
            }
        };
        let done = carry(trip, &mut to, &mut from, &mut step);
        on(Sight::Moved(done));
    };
    let _ = tokio::task::spawn_blocking(work).await;
}

fn carry(
    trip: Trip,
    to: &mut Pipe<SendStream>,
    from: &mut dyn Read,
    step: &mut dyn FnMut(u64, u64),
) -> Res<Moved> {
    match trip {
        Trip::Image(png) => {
            if png.len() as u64 > BIGGEST_IMAGE {
                return Err(t!("The picture is too large.").into());
            }
            goods::say(&Errand::Image(png.len() as u64), to)?;
            let mut done = 0;
            for part in png.chunks(64 * 1024) {
                to.write_all(part).map_err(fail)?;
                done += part.len();
                step(done as u64, png.len() as u64);
            }
            goods::hear::<Res<()>>(from)??;
            Ok(Moved::ImageSent)
        }
        Trip::Files(roots) => {
            let all = goods::list(&roots)?;
            let total = all.iter().map(|a| a.1.size).sum();
            goods::say(&Errand::Files(all.iter().map(|a| a.1.clone()).collect()), to)?;
            let sent = goods::pour(&all, to, &mut |done| step(done, total));
            if let Err(e) = sent {
                to.give_up();
                // Máy kia biết rõ hơn vì sao nó thôi nhận.
                return Err(goods::hear::<Res<()>>(from).ok().and_then(Res::err).unwrap_or(e));
            }
            goods::hear::<Res<()>>(from)??;
            Ok(Moved::FilesSent(roots.len()))
        }
        Trip::Fetch(offer, into) => {
            goods::say(&Errand::Fetch(offer.id), to)?;
            to.finish();
            let all: Vec<Item> = goods::hear::<Res<Vec<Item>>>(from)??;
            let total = all.iter().map(|i| i.size).sum();
            if offer.image {
                if total > BIGGEST_IMAGE {
                    return Err(t!("The picture is too large.").into());
                }
                let mut png = vec![0; total as usize];
                from.read_exact(&mut png).map_err(fail)?;
                return Ok(Moved::Image(png));
            }
            goods::land(&into, &all, from, &mut |done| step(done, total)).map(Moved::Files)
        }
    }
}

/// Nhận hình và tiếng. `None` là đường đã đóng.
async fn hear(
    connection: &Connection,
    pictures: &std::sync::mpsc::Sender<(u32, Picture)>,
    reply: &mpsc::UnboundedSender<Say>,
    on: &On,
) -> Option<End> {
    let (mut gather, mut ear) = (Gather::new(), Ear::default());
    let trip = || {
        let paths = connection.paths();
        let found = paths.iter().find(|p| p.is_selected()).map(|p| (p.rtt(), p.is_ip()));
        found.unwrap_or((Duration::from_millis(100), true))
    };
    let mut check = tokio::time::interval(Duration::from_millis(4));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Mạng đứt thì không ai báo; tự biết bằng cách nghe tiếng đáp mỗi giây.
    let mut heard = Instant::now();
    let mut bits = 0;
    loop {
        tokio::select! {
            biased;
            packet = connection.read_datagram() => {
                let packet = packet.ok()?;
                // Gói nào cũng là dấu hiệu còn sống; đường chậm thì lời đáp có thể kẹt sau hình.
                heard = Instant::now();
                match packet.first() {
                    Some(&parcel::HERE) => {
                        let (trip, direct) = trip();
                        on(Sight::Line { trip, direct, bits: std::mem::take(&mut bits) });
                    }
                    Some(&parcel::SOUND) => {
                        for packet in ear.take(&packet) {
                            on(Sight::Sound(packet));
                        }
                    }
                    Some(&parcel::PART) => {
                        bits += packet.len() as u64 * 8;
                        for (n, picture) in gather.take(&packet, Instant::now()) {
                            let _ = reply.send(Say::Came(n));
                            let _ = pictures.send((n, picture));
                        }
                    }
                    _ => {}
                }
            }
            _ = check.tick() => {
                for want in gather.wants(Instant::now(), trip().0) {
                    let _ = reply.send(match want {
                        Want::Parts(n, parts) => Say::Miss(n, parts),
                        Want::Whole => Say::Whole,
                    });
                }
                // Đi vòng qua trạm có lúc bị trạm giữ lại vài giây; nối lại chỉ làm chậm thêm.
                let (trip, direct) = trip();
                let patience = if direct { 4 } else { 12 };
                if heard.elapsed() > Duration::from_secs(patience) + trip * 4 {
                    return Some(End::Lost(t!("Connection lost.").into()));
                }
            }
        }
    }
}
