use super::goods::{self, Item, Offer};
use super::wire::Say;
use super::*;
use crate::tests::dir;
use crate::{Book, Host, Res, Visitor, pair};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn every_word_survives_the_trip() {
    let button = Input::Button { which: Button::Forward, down: true, at: (1, 65535) };
    let all = [
        Say::Input(7, Input::Move((300, 2))),
        Say::Input(u32::MAX, button),
        Say::Input(9, Input::Wheel { x: -120, y: 30000 }),
        Say::Input(1, Input::Key { code: 0x5b, down: false }),
        Say::Seen(70000),
        Say::Whole,
        Say::Here,
        Say::Came(3),
        Say::Want(Wants { size: Some((1440, 900)), lock: true, ..Wants::default() }),
        Say::Secure,
        Say::Miss(9, vec![0, 65535, 7]),
        Say::Text("chào".into()),
    ];
    for say in all {
        let bytes = say.pack();
        assert_eq!(Say::unpack(&bytes[..bytes.len() - 1]), None);
        assert_eq!(Say::unpack(&bytes), Some(say));
    }
    assert_eq!(Say::unpack(&[99]), None);
}

/// Màn hình giả: hình nào cũng ghi số lần đã chụp.
#[derive(Default)]
struct Fake {
    heard: Mutex<Vec<Input>>,
    shots: AtomicU32,
    /// Lúc chụp từng hình.
    at: Mutex<Vec<Instant>>,
    wants: Mutex<Vec<Wants>>,
    /// Thư mục nhận file, và file để mời.
    home: Mutex<PathBuf>,
    image: Mutex<Vec<u8>>,
    left: Mutex<Option<bool>>,
}

impl Desk for Fake {
    fn stream(&self, link: &Link) -> Res<()> {
        link.cursor(Cursor::Text);
        self.wants.lock().unwrap().push(link.wants());
        link.offer(Offer { id: 5, image: false, name: "gói".into(), count: 1, bytes: 3 });
        while link.is_open() {
            std::thread::sleep(Duration::from_millis(5));
            if link.has_news() {
                self.wants.lock().unwrap().push(link.wants());
            }
            if link.has_room() {
                let shot = self.shots.fetch_add(1, Relaxed);
                self.at.lock().unwrap().push(Instant::now());
                let mut bytes = vec![0; 20_000];
                bytes[..4].copy_from_slice(&shot.to_le_bytes());
                let whole = link.wants_whole();
                link.send(&Picture { whole, bytes: bytes.into(), took: Duration::ZERO });
            }
        }
        *self.left.lock().unwrap() = Some(link.is_goodbye());
        Ok(())
    }

    fn take_image(&self, png: Vec<u8>) -> Res<()> {
        *self.image.lock().unwrap() = png;
        Ok(())
    }

    fn take_files(&self, all: &[Item], from: &mut dyn Read) -> Res<()> {
        goods::land(&self.home.lock().unwrap().join("den"), all, from, &mut |_| {}).map(drop)
    }

    fn give(&self, id: u32, to: &mut dyn Write) -> Res<()> {
        if id != 5 {
            return Err("hết rồi".into());
        }
        goods::give(&goods::list(&[self.home.lock().unwrap().join("den")])?, to, &mut |_| {})
    }

    fn input(&self, input: Input) {
        self.heard.lock().unwrap().push(input);
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "chờ {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn shows_the_screen_and_moves_the_mouse() {
    let (home, away) = (dir("man-nha"), dir("man-di"));
    let desk = Arc::new(Fake::default());
    *desk.home.lock().unwrap() = home.clone();
    let host = Host::start(Book::at(&home), "PC".into(), Some(desk.clone()), None, || {}).unwrap();
    until("mã", || host.view().code.is_some());
    let mut me = Visitor::new(Book::at(&away), "Mac".into());
    me.door = host.places().pair;
    let peer = pair(&me, &host.view().code.unwrap().0).unwrap();
    me.main = host.places().main;

    let (wholes, shown, cursor) = <(Arc<AtomicU32>, Arc<Mutex<Vec<u32>>>, Arc<Mutex<Cursor>>)>::default();
    let ended = Arc::new(Mutex::new(None));
    let late = Arc::new(Mutex::new(Vec::new()));
    let (moved, offered) = <(Arc<Mutex<Vec<Result<Moved, String>>>>, Arc<Mutex<Option<Offer>>>)>::default();
    let remote = {
        let (wholes, shown, cursor, ended) = (wholes.clone(), shown.clone(), cursor.clone(), ended.clone());
        let (late, desk) = (late.clone(), desk.clone());
        let (moved, offered) = (moved.clone(), offered.clone());
        let wants = Wants { copies: true, ..Wants::default() };
        watch(me, &peer, wants, move |sight| {
            match sight {
                Sight::Picture(p) => {
                    wholes.fetch_add(p.whole.into(), Relaxed);
                    let mut shown = shown.lock().unwrap();
                    let shot = u32::from_le_bytes(p.bytes[..4].try_into().unwrap());
                    late.lock().unwrap().push(desk.at.lock().unwrap()[shot as usize].elapsed());
                    shown.push(shot);
                    // Giả vờ hỏng một lần.
                    return shown.len() != 10;
                }
                Sight::Cursor(c) => *cursor.lock().unwrap() = c,
                Sight::Moved(done) => moved.lock().unwrap().push(done),
                Sight::Offered(offer) => *offered.lock().unwrap() = Some(offer),
                Sight::Ended(why) => *ended.lock().unwrap() = Some(why),
                _ => {}
            }
            true
        })
        .unwrap()
    };
    until("picture", || shown.lock().unwrap().len() > 60);
    // Đủ từng hình, đúng thứ tự: thiếu một hình là H.264 hỏng.
    assert!(shown.lock().unwrap().windows(2).all(|w| w[1] == w[0] + 1));
    until("hình trọn vẹn thứ hai", || wholes.load(Relaxed) == 2);
    // Đường truyền tự nó không được giữ hình lại.
    let mut late = std::mem::take(&mut *late.lock().unwrap());
    late.sort();
    eprintln!("chụp → tới nơi: giữa {:?}, chậm nhất {:?}", late[late.len() / 2], late[late.len() - 1]);
    assert!(late[late.len() / 2] < Duration::from_millis(15), "{late:?}");
    assert_eq!(*cursor.lock().unwrap(), Cursor::Text);
    assert!(host.view().driven);

    // Cách xem tới nơi trước hình đầu tiên, và đổi được giữa chừng.
    assert!(desk.wants.lock().unwrap()[0].copies);
    remote.want(Wants { quality: Quality::Saver, ..Wants::default() });
    until("cách xem mới", || desk.wants.lock().unwrap().last().unwrap().quality == Quality::Saver);

    // Hình và file đi, rồi về, trong lúc màn hình vẫn chạy.
    remote.send_image(vec![9; 300_000]);
    until("hình đi", || moved.lock().unwrap().len() == 1);
    assert_eq!(desk.image.lock().unwrap().len(), 300_000);
    std::fs::write(away.join("thu.txt"), "xin chào").unwrap();
    remote.send_files(vec![away.join("thu.txt")]);
    until("file đi", || moved.lock().unwrap().len() == 2);
    let offer = offered.lock().unwrap().clone().unwrap();
    remote.fetch(offer.clone(), away.join("ve"));
    until("file về", || moved.lock().unwrap().len() == 3);
    assert_eq!(std::fs::read_to_string(away.join("ve/den/thu.txt")).unwrap(), "xin chào");
    remote.fetch(Offer { id: 6, ..offer }, away.join("ve"));
    until("lời từ chối", || moved.lock().unwrap().len() == 4);
    assert!(matches!(&moved.lock().unwrap()[..], [Ok(_), Ok(_), Ok(_), Err(e)] if e == "hết rồi"));

    for i in 0..50 {
        remote.send(Input::Move((i, i)));
    }
    let click = |down| Input::Button { which: Button::Left, down, at: (50, 50) };
    remote.send(click(true));
    remote.send(Input::Key { code: 0x10, down: true });
    let last = || desk.heard.lock().unwrap().last().copied();
    until("phím", || last() == Some(Input::Key { code: 0x10, down: true }));
    {
        let heard = desk.heard.lock().unwrap();
        let at = heard.iter().position(|i| *i == click(true)).unwrap();
        // Chuột không bao giờ giật lùi, và sau cú bấm thì không còn vị trí cũ nào chen vào.
        let moves: Vec<_> =
            heard.iter().filter_map(|i| if let Input::Move((x, _)) = i { Some(*x) } else { None }).collect();
        assert!(moves.windows(2).all(|w| w[1] >= w[0]), "{moves:?}");
        assert!(heard[at..].iter().all(|i| !matches!(i, Input::Move(_))));
    }
    // Dừng tay: vị trí cuối phải tới nơi.
    remote.send(Input::Move((777, 9)));
    until("vị trí cuối", || last() == Some(Input::Move((777, 9))));

    // Đóng cửa sổ giữa lúc đang giữ: máy nhà tự nhả phím và nút.
    drop(remote);
    until("nhả", || {
        let heard = desk.heard.lock().unwrap();
        heard.contains(&Input::Key { code: 0x10, down: false })
            && heard.contains(&Input::Button { which: Button::Left, down: false, at: (777, 9) })
    });
    until("rảnh", || !host.view().driven && host.view().guest.is_none());
    assert!(ended.lock().unwrap().is_none());
    until("lời chào", || *desk.left.lock().unwrap() == Some(true));
    drop(host);
    for d in [home, away] {
        let _ = std::fs::remove_dir_all(d);
    }
}
