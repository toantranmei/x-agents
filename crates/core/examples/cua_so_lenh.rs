//! Chỉ cho Windows: mã vẽ ảnh có qua được cửa sổ lệnh không, và terminal có sống qua lần thay bản mới không.

#[cfg(windows)]
fn main() {
    use std::os::windows::io::{AsHandle, BorrowedHandle};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use x_agents_pty::{PtySession, SpawnRequest};

    let home = std::env::temp_dir().join("x-agents-thu-cua-so");
    let _ = std::fs::create_dir_all(&home);
    let file = home.join("anh.txt");
    let kitty = "\x1b_Ga=T,U=1,q=2,f=100,i=7,c=2,r=1,m=0;iVBORw0KGgoAAAANSUhEUgAAACgAAAAUAQMAAADFiO34AAAAIGNIUk0AAHomAACAhAAA+gAAAIDoAAB1MAAA6mAAADqYAAAXcJy6UTwAAAAGUExURf+lAP////naJPcAAAABYktHRAH/Ai3eAAAAB3RJTUUH6gwdBBkclICtjAAAAAxJREFUCNdjYBgYAAAAeAAB2u2iVwAAAABJRU5ErkJggg==\x1b\\";
    let cells = "\u{10eeee}\u{305}\u{305}\u{10eeee}\u{305}\u{30d}";
    let sixel = "\x1bPq#0;2;100;0;0#0~~@@vv@@~~$\x1b\\";
    let iterm = "\x1b]1337;File=inline=1;size=3:YWJj\x07";
    std::fs::write(&file, format!("dau{kitty}\r\n\x1b[38;5;7m{cells}\x1b[m\r\n{sixel}\r\n{iterm}cuoi\r\n"))
        .unwrap();
    let dll = x_agents_core::os::console_host(&home);
    println!("bung ra: {dll:?}");
    for own in [false, true] {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let to = heard.clone();
        let request = SpawnRequest {
            pty_id: 1,
            file: "cmd.exe".into(),
            args: vec!["/d".into(), "/k".into(), "chcp 65001 >nul".into()],
            cwd: Some(home.display().to_string()),
            env: Some(std::env::vars().collect()),
            name: None,
            cols: 100,
            rows: 30,
            active_process_limit: None,
            conpty_dll_path: dll.clone(),
            prefer_system_conpty: !own,
            meta: None,
        };
        let (session, _, io) = PtySession::spawn(
            request,
            Arc::new(move |_, _, bytes| to.lock().unwrap().extend_from_slice(bytes)),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .unwrap();
        session.start_io(io);
        // Bản kèm theo hỏi terminal là loại gì và chờ trả lời rồi mới chạy tiếp.
        std::thread::sleep(Duration::from_millis(200));
        session.write_raw(b"\x1b[?62;4c").unwrap();
        let pause = || std::thread::sleep(Duration::from_millis(1500));
        pause();
        session.write_raw(b"\x1b[1;1R").unwrap();
        session.write_raw(b"type anh.txt\r").unwrap();
        pause();
        let all = String::from_utf8_lossy(&heard.lock().unwrap()).into_owned();
        println!(
            "{}: kitty {} | ô {} | sixel {} | iterm {} | chữ {}",
            if own { "bản kèm theo" } else { "bản của Windows" },
            all.contains("Ga=T,U=1"),
            all.contains('\u{10eeee}'),
            all.contains("Pq#0"),
            all.contains("1337;File="),
            all.contains("cuoi"),
        );
        if !all.contains("Ga=T,U=1") {
            println!("  {all:?}");
        }
        // Đưa cho "bản mới" (vẫn là chương trình này), rồi gõ và đổi cỡ tiếp.
        assert!(session.freeze(Duration::from_secs(2)));
        // SAFETY: tiến trình của chính mình luôn sống lâu hơn lời gọi này.
        let me = unsafe { BorrowedHandle::borrow_raw(-1isize as _) };
        match session.keep(me.as_handle()) {
            Err(e) => println!("  không đưa được: {e}"),
            Ok(kept) => {
                let after = Arc::new(Mutex::new(Vec::new()));
                let to = after.clone();
                let (next, io) = PtySession::adopt(
                    kept,
                    Arc::new(move |_, _, bytes| to.lock().unwrap().extend_from_slice(bytes)),
                    Arc::new(|_| {}),
                    Arc::new(|_, _| {}),
                )
                .unwrap();
                next.start_io(io);
                next.resize(60, 20, None).unwrap();
                next.write_raw(b"mode con\r").unwrap();
                pause();
                let all = String::from_utf8_lossy(&after.lock().unwrap()).into_owned();
                println!("  sau khi đưa sang: đổi cỡ {} | {} byte", all.contains("60"), all.len());
            }
        }
    }
    std::process::exit(0);
}

#[cfg(not(windows))]
fn main() {}
