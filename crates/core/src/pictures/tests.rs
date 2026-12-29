use super::marks::{Mark, read, strip};
use super::*;
use crate::screen::Size;

fn setup(name: &str) -> (PathBuf, Album, Screen) {
    let home = std::env::temp_dir().join(format!("x-agents-album-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let mut screen = Screen::new(Size::new(20, 8), 50);
    screen.cell = (10, 20);
    (home.clone(), Album::new(Shelf::new(&home), Vec::new()), screen)
}

fn picture(w: u32, h: u32) -> Vec<u8> {
    png(w, h, &vec![200; (w * h * 3) as usize], false).unwrap()
}

fn code(bytes: &[u8]) -> String {
    LOOSE.encode(bytes)
}

/// Chép chữ ra để dùng được cả khi chữ gửi vào đã hết hạn.
fn take(album: &mut Album, text: impl AsRef<[u8]>, screen: &mut Screen) -> Taken<'static> {
    let Taken { text, effects, fresh } = album.take(text.as_ref(), screen);
    Taken { text: text.into_owned().into(), effects, fresh }
}

fn reply(taken: &Taken) -> String {
    String::from_utf8_lossy(&taken.effects.reply).replace('\x1b', "^")
}

fn mark(screen: &Screen, line: i32, col: usize) -> Option<Mark> {
    read(&screen.term().grid()[Line(line)][Column(col)])
}

/// Cách Claude Code gửi: ảnh một lần, làm nhiều phần, rồi in ô đánh dấu.
#[test]
fn keeps_what_claude_sends_once() {
    let (home, mut album, mut screen) = setup("claude");
    let data = code(&picture(40, 40));
    let (a, b) = data.split_at(16);
    let sent = format!("\x1b_Ga=T,U=1,q=1,f=100,i=77,c=4,r=2,m=1;{a}\x1b\\\x1b_Gm=0;{b}\x1b\\");
    let cells =
        "\x1b[38;5;77m\u{10eeee}\u{305}\u{305}\u{10eeee}\u{10eeee}\u{10eeee}\r\n\u{10eeee}\u{30d}\u{10eeee}";
    let taken = take(&mut album, sent, &mut screen);
    assert_eq!(reply(&taken), "");
    let [shown] = &taken.fresh[..] else { panic!("{:?}", taken.fresh) };
    assert_eq!((shown.id, shown.cols, shown.rows, shown.width), (77, 4, 2, 40));
    assert!(shown.file.is_file() && taken.text.is_empty());
    take(&mut album, cells, &mut screen);
    let first = mark(&screen, 0, 0).unwrap();
    assert_eq!(first.after(None), (77, 0, 0));
    assert_eq!(mark(&screen, 0, 1).unwrap().after(Some((first, 0, 0))), (77, 0, 1));
    assert_eq!(mark(&screen, 1, 0).unwrap().after(None), (77, 1, 0));
    // Claude bỏ dữ liệu khi ảnh trôi đi, nhưng cuộn lại phải còn thấy.
    take(&mut album, b"\x1b_Ga=d,d=I,i=77\x1b\\", &mut screen);
    assert_eq!(album.seen(&screen).len(), 1);
    // Mở lại app: màn hình dựng lại từ chữ, ảnh đi theo.
    let mut again = Screen::new(screen.size(), 50);
    again.feed(&screen.snapshot());
    assert_eq!(mark(&again, 0, 0), Some(first));
    assert_eq!(Album::new(Shelf::new(&home), album.all()).seen(&again).len(), 1);
    assert_eq!(screen.text(9), "");
    assert_eq!(strip("a\u{10eeee}\u{305}\u{305}b"), "ab");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn reads_files_and_says_so_when_it_cannot() {
    let (home, mut album, mut screen) = setup("file");
    std::fs::create_dir_all(&home).unwrap();
    let file = home.join("ảnh.png");
    std::fs::write(&file, picture(10, 20)).unwrap();
    let ask = |path: &Path, rest: &str| {
        let path = code(path.to_str().unwrap().as_bytes());
        format!("\x1b_Gi=5,{rest},t=f;{path}\x1b\\")
    };
    let ok = take(&mut album, ask(&file, "a=T,U=1,f=100,c=1,r=1"), &mut screen);
    assert_eq!(reply(&ok), "^_Gi=5;OK^\\");
    let gone = take(&mut album, ask(&home.join("x.png"), "a=T,U=1,q=1,f=100"), &mut screen);
    assert_eq!(reply(&gone), "^_Gi=5;ENOENT:cannot read the file^\\");
    assert!(gone.fresh.is_empty());
    let hidden = take(&mut album, ask(Path::new("/proc/self/environ"), "a=q,f=100"), &mut screen);
    assert!(cfg!(windows) || reply(&hidden).contains("EPERM"));
    // Câu dò của Claude: một điểm ảnh thô nằm trong file.
    let raw = home.join("tho");
    std::fs::write(&raw, [1, 2, 3, 4]).unwrap();
    assert_eq!(reply(&take(&mut album, ask(&raw, "s=1,v=1,a=q,f=32"), &mut screen)), "^_Gi=5;OK^\\");
    assert_eq!(
        reply(&take(&mut album, b"\x1b_Gi=9,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\", &mut screen)),
        "^_Gi=9;OK^\\"
    );
    assert_eq!(reply(&take(&mut album, b"\x1b[16t\x1b[14t", &mut screen)), "^[6;20;10t^[4;160;200t");
    std::fs::remove_dir_all(home).unwrap();
}

/// Ảnh đặt thẳng tại con trỏ thành những ô đánh dấu, và con trỏ ở đúng chỗ giao thức nói.
#[test]
fn seats_pictures_at_the_cursor() {
    let (home, mut album, mut screen) = setup("seat");
    let cursor = |s: &Screen| (s.term().grid().cursor.point.line.0, s.term().grid().cursor.point.column.0);
    let data = code(&picture(30, 60));
    take(&mut album, b"\x1b[31mab", &mut screen);
    let taken = take(&mut album, format!("\x1b_Ga=T,f=100,i=3;{data}\x1b\\x"), &mut screen);
    let seat = taken.fresh[0].id;
    assert_eq!((taken.fresh[0].cols, taken.fresh[0].rows), (3, 3));
    assert_eq!(mark(&screen, 0, 2).unwrap().after(None), (seat, 0, 0));
    assert_eq!(mark(&screen, 2, 4).unwrap().after(None), (seat, 2, 2));
    // Chữ đi tiếp ngay sau ảnh, vẫn màu đỏ.
    assert_eq!(cursor(&screen), (2, 6));
    let cell = &screen.term().grid()[Line(2)][Column(5)];
    assert_eq!((cell.c, format!("{:?}", cell.fg)), ('x', "Named(Red)".into()));
    // App nhận chữ đã đổi cũng dựng ra y như vậy.
    let mut app = Screen::new(screen.size(), 50);
    app.feed(b"\x1b[31mab");
    app.feed(&taken.text);
    assert_eq!(app.snapshot(), screen.snapshot());
    // Xoá theo số ảnh thì ô trống lại, con trỏ không nhúc nhích.
    take(&mut album, b"\x1b_Ga=d,d=i,i=3\x1b\\", &mut screen);
    assert_eq!((mark(&screen, 0, 2), cursor(&screen)), (None, (2, 6)));
    // Giữ nguyên con trỏ, và ảnh sát đáy thì cuộn khi được phép.
    take(&mut album, b"\x1b_Ga=p,i=3,p=1,C=1,c=2\x1b\\", &mut screen);
    assert_eq!(cursor(&screen), (2, 6));
    take(&mut album, b"\x1b[H\x1b_Ga=p,i=3,p=1,C=1,c=2\x1b\\", &mut screen);
    assert_eq!((mark(&screen, 2, 6), mark(&screen, 0, 0).is_some()), (None, true));
    take(&mut album, format!("\x1b[8;1H\x1b]1337;File=inline=1;height=3:{data}\x07"), &mut screen);
    assert_eq!(mark(&screen, 5, 0).unwrap().after(None).1, 0);
    assert_eq!(cursor(&screen).0, 7);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn takes_sixel_and_pictures_wider_than_the_screen() {
    let (home, mut album, mut screen) = setup("sixel");
    let sixel = take(&mut album, b"\x1bPq#1;2;100;0;0!25~-!25~\x1b\\", &mut screen);
    assert_eq!(
        (sixel.fresh[0].width, sixel.fresh[0].height, sixel.fresh[0].cols, sixel.fresh[0].rows),
        (25, 12, 3, 1)
    );
    let wide = code(&picture(400, 100));
    let taken = take(&mut album, format!("\x1b_Ga=T,f=100;{wide}\x1b\\"), &mut screen);
    assert_eq!((taken.fresh[0].cols, taken.fresh[0].rows, reply(&taken)), (20, 3, String::new()));
    let bad = take(&mut album, b"\x1b_Ga=T,f=100,i=1;QUJD\x1b\\\x1b_Ga=p,i=99\x1b\\", &mut screen);
    assert_eq!(reply(&bad), "^_Gi=1;EBADPNG:not a picture^\\^_Gi=99;ENOENT:no such picture^\\");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn every_mark_takes_exactly_one_cell() {
    let mut screen = Screen::new(Size::new(20, 2), 0);
    for n in 0..usize::from(MOST) {
        screen.feed(format!("\r{MARK}{}{}", diacritic(n), diacritic(n)).as_bytes());
        assert_eq!(screen.term().grid().cursor.point.column.0, 1, "{n}");
        assert_eq!(mark(&screen, 0, 0).unwrap().after(None), (0, n as u16, n as u16));
    }
}
