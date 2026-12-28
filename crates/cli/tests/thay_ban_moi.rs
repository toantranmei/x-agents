//! Thay bản mới cho daemon trong lúc terminal đang chạy việc.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

struct Home(PathBuf);

impl Home {
    fn run(&self, exe: &str, args: &[&str]) -> String {
        let out =
            Command::new(exe).args(args).env("X_AGENTS_HOME", &self.0).env("SHELL", "/bin/bash").output();
        let out = out.unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let exe = env!("CARGO_BIN_EXE_x-agents");
        let _ = Command::new(exe).args(["stop", "--force"]).env("X_AGENTS_HOME", &self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn terminals_live_through_a_new_version() {
    let dir = std::env::temp_dir().join(format!("x-agents-thay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let home = Home(dir.clone());
    let old = env!("CARGO_BIN_EXE_x-agents");
    // Đóng vai bản mới: khai một dấu khác, còn lại y như cũ.
    let new = dir.join("ban-moi");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --build ] && echo ban-moi && exit\necho \"$*\" >> \"$X_AGENTS_HOME/da-chay\"\nexec '{old}' \"$@\"\n"
    );
    std::fs::write(&new, script).unwrap();
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Một việc in đều, một việc in dồn dập đúng lúc thay, và một shell đang chờ gõ.
    let steady =
        home.run(old, &["run", "for i in $(seq 1 60); do echo deu-$i; sleep 0.05; done; echo xong-deu"]);
    let flood = home.run(old, &["run", "sleep 0.4; seq 1 200000 | tail -n 200000; echo xong-don"]);
    let shell = home.run(old, &["run", "MA=giu-nguyen; read x"]);
    std::thread::sleep(Duration::from_millis(700));

    let start = Instant::now();
    let client_exe = new.to_str().unwrap();
    // Lệnh `upgrade` lấy đường dẫn của chính nó, nên ở đây gọi thẳng.
    let paths = x_agents_core::paths::Paths::at(&dir);
    let client = x_agents_core::client::Client::connect(&paths, |_| {}).unwrap();
    client.call(x_agents_core::proto::Request::Upgrade { exe: client_exe.into() }).unwrap();
    drop(client);
    // Ruột mới trả lời ngay trên socket cũ.
    let sign = dir.join("da-chay");
    while !sign.exists() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(home.run(old, &["ls"]).contains(&shell));
    let ran = std::fs::read_to_string(sign).unwrap();
    assert!(ran.contains("daemon --nhan"), "bản mới chưa hề chạy: {ran}");
    eprintln!("thay xong sau {:?}", start.elapsed());

    let wait = |id: &str, what: &str| {
        let start = Instant::now();
        loop {
            let text = home.run(old, &["text", id, "3000"]);
            if text.contains(what) {
                return text;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "terminal {id} thiếu {what}: {text}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let text = wait(&steady, "\nxong-deu");
    for i in 1..=60 {
        assert!(text.lines().any(|l| l.trim_end() == format!("deu-{i}")), "mất dòng {i}");
    }
    let text = wait(&flood, "\nxong-don");
    // Lịch sử giữ 3000 dòng cuối: phải liền mạch, không thiếu số nào.
    let numbers: Vec<u32> = text.lines().filter_map(|l| l.trim().parse().ok()).collect();
    assert!(numbers.len() > 2000 && numbers.windows(2).all(|w| w[1] == w[0] + 1), "đứt đoạn");
    // Shell cũ vẫn là chính nó: biến đặt từ trước còn nguyên.
    home.run(old, &["send", &shell, "ok"]);
    std::thread::sleep(Duration::from_millis(500));
    assert!(home.run(old, &["ls"]).contains(&shell));
    let log = std::fs::read_to_string(dir.join("daemon.log")).unwrap_or_default();
    assert!(!log.contains("Không"), "{log}");
}
