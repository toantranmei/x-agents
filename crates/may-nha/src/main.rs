#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    may_nha::run(&words);
}

/// Trên Mac và Linux, chỉ để thử: in mã ra màn hình.
#[cfg(not(windows))]
fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "may-nha".into());
    // Có `X_AGENTS_HOME` thì cho làm việc với phần chạy nền ở đó.
    struct Office(x_agents_core::paths::Paths);
    impl x_agents_meet::Office for Office {
        fn open(&self) -> Result<x_agents_core::os::Stream, String> {
            x_agents_core::os::Stream::connect(self.0.socket()).map_err(|e| e.to_string())
        }
    }
    let office = std::env::var_os("X_AGENTS_HOME").map(|home| {
        std::sync::Arc::new(Office(x_agents_core::paths::Paths::at(home)))
            as std::sync::Arc<dyn x_agents_meet::Office>
    });
    let host = match x_agents_meet::Host::start(
        x_agents_meet::Book::at(dir),
        "Test machine".into(),
        None,
        office,
        || {},
    ) {
        Ok(host) => host,
        Err(e) => return eprintln!("{e}"),
    };
    let mut last = None;
    loop {
        let view = host.view();
        if last.as_ref() != Some(&view) {
            println!("{view:?}");
            last = Some(view);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
