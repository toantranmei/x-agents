use super::*;
use std::time::Instant;

pub(crate) fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("x-agents-meet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn codes_forgive_how_people_type() {
    assert_eq!(tidy(" 7kx4p-9qtm2\n").as_deref(), Some("7KX4P9QTM2"));
    assert_eq!(tidy("OIL00 00000").as_deref(), Some("0110000000"));
    for bad in ["", "7KX4P", "7KX4P-9QTM2A", "7KX4P-9QTMU", "7KX4P-9QTMé"] {
        assert_eq!(tidy(bad), None, "{bad}");
    }
    let code = code::new().unwrap();
    assert_eq!(tidy(&code::pretty(&code)), Some(code));
}

/// Hai máy trong một test, nối qua 127.0.0.1.
#[test]
fn pairs_measures_and_forgets() {
    let (home, away) = (dir("nha"), dir("mang-di"));
    let host = Host::start(Book::at(&home), "PC ở nhà".into(), None, None, || {}).unwrap();
    let wait = |what: &str, done: &dyn Fn(&View) -> bool| {
        let start = Instant::now();
        while !done(&host.view()) {
            assert!(start.elapsed() < Duration::from_secs(20), "chờ {what}: {:?}", host.view());
            std::thread::sleep(Duration::from_millis(20));
        }
        host.view()
    };
    let code = wait("mã", &|v| v.code.is_some()).code.unwrap().0;
    let mut me = Visitor::new(Book::at(&away), "MacBook\n của Toàn".into());

    // Biết cửa nhưng không biết mã thì không vào được.
    let secret = code::Secret::of(&tidy(&code).unwrap());
    let other = code::Secret::of("0000000000");
    let id = iroh::SecretKey::generate().public();
    assert!(secret.check(id, &secret.prove(id)));
    assert!(!secret.check(id, &other.prove(id)));
    assert!(!secret.check(iroh::SecretKey::generate().public(), &secret.prove(id)));

    me.door = host.places().pair;
    let peer = pair(&me, &code.to_lowercase()).unwrap();
    assert_eq!(peer.name, "PC ở nhà");
    let view = wait("máy mới trong danh sách", &|v| v.peers.len() == 1);
    assert_eq!(view.peers[0].name, "MacBook của Toàn");
    // Mã đã dùng thì đổi ngay.
    assert_ne!(wait("mã mới", &|v| v.code.is_some()).code.unwrap().0, code);

    me.main = host.places().main;
    let mut steps = Vec::new();
    let report = measure(&me, &peer, |s| steps.push(s)).unwrap();
    assert!(report.direct.is_some() && steps.len() == 5, "{report:?} {steps:?}");
    assert_eq!(report.rows.len(), 4);
    // Máy kia nói được mạng của nó trông ra sao.
    assert!(report.home.as_ref().is_some_and(|h| !h.places.is_empty()));
    assert!(report.rows.iter().all(|r| r.mouse.is_some_and(|m| m[0] < 50.)), "{report:?}");
    assert!(report.rows[1].picture.is_some() && report.rows[0].picture.is_none());

    // Bỏ khỏi danh sách là hết vào được, dù vẫn giữ khoá.
    host.forget(&view.peers[0].id);
    let why = measure(&me, &peer, |_| {}).unwrap_err();
    assert!(why.contains("pair again"), "{why}");
    drop(host);
    for d in [home, away] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Phần chạy nền giả: nhận gì đáp lại đúng thứ đó.
struct Echo;

impl Office for Echo {
    fn open(&self) -> Res<x_agents_core::os::Stream> {
        use std::io::{Read, Write};
        let (ours, theirs) = x_agents_core::os::Stream::pair().map_err(fail)?;
        std::thread::spawn(move || {
            let mut theirs = theirs;
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = theirs.read(&mut buf) {
                let _ = theirs.write_all(&buf[..n]);
            }
        });
        Ok(ours)
    }
}

#[test]
fn works_with_the_other_machine_and_its_ports() {
    use std::io::{Read, Write};
    let (home, away) = (dir("lam-nha"), dir("lam-di"));
    let host =
        Host::start(Book::at(&home), "PC".into(), None, Some(std::sync::Arc::new(Echo)), || {}).unwrap();
    let start = Instant::now();
    while host.view().code.is_none() || host.places().main.is_none() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut me = Visitor::new(Book::at(&away), "Mac".into());
    (me.door, me.main) = (host.places().pair, host.places().main);
    let peer = pair(&me, &host.view().code.unwrap().0).unwrap();

    let mut line = office(&me, &peer, false).unwrap();
    let body: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
    let (mut sending, sent) = (line.try_clone().unwrap(), body.clone());
    std::thread::spawn(move || sending.write_all(&sent).unwrap());
    let mut back = vec![0; body.len()];
    line.read_exact(&mut back).unwrap();
    assert!(back == body);

    // Cổng web bên kia hiện ra bên này.
    let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = web.local_addr().unwrap().port();
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = web.accept() {
            let _ = stream.write_all(b"xin chao");
        }
    });
    let open = forward(me.clone(), &peer, port).unwrap();
    assert_ne!(open.local, port);
    let mut said = String::new();
    std::net::TcpStream::connect(("127.0.0.1", open.local)).unwrap().read_to_string(&mut said).unwrap();
    assert_eq!(said, "xin chao");
    assert!(forward(me.clone(), &peer, 1).err().unwrap().contains("Nothing is running"));

    // Phần chạy nền có khoá riêng: chưa giới thiệu thì là người lạ, giới thiệu rồi thì vào được mà không hiện thành
    // một máy nữa.
    let runner = Visitor { book: me.book.runner(), ..me.clone() };
    assert!(office(&runner, &peer, true).is_err());
    introduce(&me, &peer).unwrap();
    let mut errand = office(&runner, &peer, true).unwrap();
    errand.write_all(b"viec").unwrap();
    let mut back = [0; 4];
    errand.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"viec");
    assert_eq!(host.view().peers.len(), 1);
    // Khoá phụ không tự nhân lên được.
    assert!(introduce(&runner, &peer).is_err());

    // Bị bỏ khỏi danh sách thì đang làm cũng phải dừng ngay.
    host.forget(&host.view().peers[0].id);
    let start = Instant::now();
    assert!(matches!(line.read(&mut [0; 8]), Ok(0) | Err(_)) && start.elapsed() < Duration::from_secs(3));
    assert!(office(&me, &peer, false).is_err() && office(&runner, &peer, false).is_err());
    let _ = (std::fs::remove_dir_all(home), std::fs::remove_dir_all(away));
}
