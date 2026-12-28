//! Ghép với máy ở nhà bằng mã, và đo đường nối tới nó.

use super::*;
use x_agents_meet::{Book, Peer, Report, Visitor, why_detour};

/// Phần ghép máy của trang Cài đặt.
pub(crate) struct Meet {
    pub peers: Vec<Peer>,
    /// Đang ghép.
    pub busy: bool,
    /// Vì sao lần ghép vừa rồi hỏng.
    pub error: Option<String>,
    /// Máy đang đo và câu đang hiện. Mỗi lúc chỉ đo một máy, kẻo hai lần đo giành đường của nhau.
    pub step: Option<(String, String)>,
    pub results: HashMap<String, Result<Report, String>>,
}

impl Meet {
    pub fn load(paths: &Paths) -> Self {
        Self { peers: book(paths).peers(), busy: false, error: None, step: None, results: HashMap::new() }
    }
}

pub(crate) fn book(paths: &Paths) -> Book {
    Book::at(paths.home.join("ghep"))
}

/// Tên máy này, để bên kia nhận ra trong danh sách.
fn own_name() -> String {
    if let Some(name) = std::env::var("COMPUTERNAME").ok().filter(|n| cfg!(windows) && !n.is_empty()) {
        return name;
    }
    let tries: &[&[&str]] = &[&["scutil", "--get", "ComputerName"], &["hostname"]];
    let said = tries.iter().find_map(|line| {
        let out = std::process::Command::new(line[0]).args(&line[1..]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    });
    said.filter(|n| !n.is_empty()).unwrap_or_else(|| "Máy không tên".into())
}

impl Root {
    pub(crate) fn meet_pair(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.settings.as_ref().map(|p| p.code.clone()) else { return };
        let typed = input.read(cx).text().to_owned();
        if self.meet.busy || typed.trim().is_empty() {
            return;
        }
        (self.meet.busy, self.meet.error) = (true, None);
        cx.notify();
        let book = book(&self.paths);
        let pairing =
            cx.background_spawn(async move { x_agents_meet::pair(&Visitor::new(book, own_name()), &typed) });
        cx.spawn_in(window, async move |this, cx| {
            let result = pairing.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.meet.busy = false;
                match result {
                    Ok(peer) => {
                        input.update(cx, |i, cx| i.set("", cx));
                        this.meet.peers = book_of(this).peers();
                        this.paired_changed(window, cx);
                        // Ghép xong thì biết luôn đường nối tốt tới đâu, khỏi phải bấm thêm.
                        this.meet_measure(peer, window, cx);
                    }
                    Err(e) => this.meet.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn meet_measure(&mut self, peer: Peer, window: &mut Window, cx: &mut Context<Self>) {
        if self.meet.step.is_some() {
            return;
        }
        self.meet.results.remove(&peer.id);
        self.meet.step = Some((peer.id.clone(), "Đang tìm máy kia…".into()));
        cx.notify();
        let (tx, rx) = async_channel::unbounded();
        let (book, id) = (book(&self.paths), peer.id.clone());
        let measuring = cx.background_spawn(async move {
            let visitor = Visitor::new(book, String::new());
            x_agents_meet::measure(&visitor, &peer, |step| drop(tx.try_send(step)))
        });
        cx.spawn_in(window, async move |this, cx| {
            // Hết câu để hiện nghĩa là đo xong.
            while let Ok(step) = rx.recv().await {
                let of = id.clone();
                let _ = this.update(cx, |this, cx| {
                    this.meet.step = Some((of, step));
                    cx.notify();
                });
            }
            let result = measuring.await;
            let _ = this.update(cx, |this, cx| {
                this.meet.step = None;
                this.meet.results.insert(id, result);
                cx.notify();
            });
        })
        .detach();
    }

    /// Mở màn hình của máy đó trong cửa sổ riêng.
    pub(crate) fn meet_look(&mut self, peer: Peer, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let visitor = move || Visitor::new(book(&paths), String::new());
        if let Err(e) = crate::ui::organisms::desk_window::open(peer, visitor, cx) {
            self.say(e, cx);
        }
    }

    pub(crate) fn meet_forget(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = book(&self.paths).forget(id) {
            self.say(e, cx);
        }
        self.meet.results.remove(id);
        crate::desk::choice::change(cx, |c| c.forget(id));
        self.meet.peers = book_of(self).peers();
        self.paired_changed(window, cx);
        cx.notify();
    }
}

fn book_of(root: &Root) -> Book {
    book(&root.paths)
}

/// Một câu cho người đọc: đi đường nào, trễ bao nhiêu, kéo được hình tới đâu.
pub(crate) fn verdict(report: &Report) -> String {
    let way = if report.direct.is_some() { "Nối thẳng" } else { "Phải qua trạm trung gian" };
    let quiet = report.rows.iter().find_map(|r| r.mouse).map_or(0., |m| m[0]);
    // Đường chịu được mức hình nào mà vẫn đủ 50 hình một giây và gần như không khựng.
    let smooth = report.rows.iter().rev().find(|r| r.mbit > 0 && r.frames >= 50. && r.stalls <= 4);
    let picture = match smooth {
        Some(r) => format!(
            "hình mượt tới {} Mbit/s, bấm → thấy hình {:.0} ms",
            r.mbit,
            r.picture.map_or(0., |p| p[0])
        ),
        None => "mạng chưa đủ để truyền hình mượt".into(),
    };
    let why = match report.direct {
        Some(_) => String::new(),
        None => format!("\n{}", why_detour(&report.away, report.home.as_ref())),
    };
    format!("{way} · chuột đi về {quiet:.0} ms · {picture}{why}")
}

/// Bảng đủ số, để chép gửi đi.
pub(crate) fn table(report: &Report) -> String {
    use std::fmt::Write;
    let mut out = verdict(report);
    let direct = report.direct.map_or("không có".into(), |d| format!("sau {} ms", d.as_millis()));
    let _ = write!(out, "\nNối sau {} ms, đường thẳng {direct}\n", report.connected.as_millis());
    let _ = writeln!(out, "Máy này: {:?}\nMáy kia: {:?}", report.away, report.home);
    out.push_str("Mbit/s | chuột giữa/95%/99% ms | bấm→hình giữa/95%/99% ms | hình/giây | khựng | rớt %\n");
    for r in &report.rows {
        let three = |v: Option<[f64; 3]>| v.map_or("–".into(), |[a, b, c]| format!("{a:.0}/{b:.0}/{c:.0}"));
        let _ = writeln!(
            out,
            "{} | {} | {} | {:.0} | {} | {:.1}",
            r.mbit,
            three(r.mouse),
            three(r.picture),
            r.frames,
            r.stalls,
            r.lost
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{table, verdict};
    use std::time::Duration;
    use x_agents_meet::{Net, Report, Row};

    #[test]
    fn says_what_the_line_can_do() {
        let row = |mbit, frames, stalls| Row {
            mbit,
            mouse: Some([28., 40., 60.]),
            picture: (mbit > 0).then_some([45., 60., 80.]),
            frames,
            stalls,
            lost: 0.4,
        };
        let mut report = Report {
            connected: Duration::from_millis(900),
            direct: Some(Duration::from_millis(1400)),
            rows: vec![row(0, 0., 0), row(10, 60., 0), row(25, 58., 2), row(50, 31., 90)],
            away: Net::default(),
            home: None,
        };
        assert_eq!(
            verdict(&report),
            "Nối thẳng · chuột đi về 28 ms · hình mượt tới 25 Mbit/s, bấm → thấy hình 45 ms"
        );
        assert_eq!(table(&report).lines().count(), 9);
        (report.direct, report.rows) = (None, vec![row(0, 0., 0), row(10, 12., 40)]);
        assert!(verdict(&report).starts_with("Phải qua trạm") && verdict(&report).contains("chưa đủ"));
    }
}
