//! Hỏi daemon từ một ô, không cần đi qua `Root`.

use base64::Engine;
use futures_util::stream::{FuturesOrdered, StreamExt};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::scope::machine_of_path;
use x_agents_lang::t;

/// Mất kết nối giữa chừng thì câu chỉ để hỏi sẽ chờ nối lại rồi hỏi tiếp: ô đang xem giữ nguyên, không báo lỗi.
/// Việc làm thay đổi thứ gì đó thì báo ngay, vì không biết bên kia đã làm chưa.
pub async fn ask(client: &Arc<Client>, request: Request) -> Result<Reply, String> {
    let again = request.is_look().then(|| request.clone());
    let mut request = request;
    loop {
        let (tx, rx) = async_channel::bounded(1);
        client.call_then(request, move |result| drop(tx.try_send(result)));
        let lost = || Err(t!("Lost the connection to the daemon").into());
        let result = rx.recv().await.unwrap_or_else(|_| lost());
        let Some(same) = again.clone().filter(|_| result.is_err() && client.is_lost()) else { return result };
        let (tx, rx) = async_channel::bounded(1);
        client.when_back(move || {
            let _ = tx.try_send(());
        });
        if rx.recv().await.is_err() {
            return result;
        }
        request = same;
    }
}

pub fn unpack(data: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default()
}

/// Một file đọc trọn, từ máy nào cũng được.
pub struct Whole {
    pub bytes: Vec<u8>,
    pub stamp: u64,
}

/// File ở máy khác vừa xem xong, để mở lại thì chỉ phải hỏi xem đã đổi chưa.
#[derive(Default)]
struct Recent {
    /// Cái mới dùng đứng cuối.
    files: Vec<(std::path::PathBuf, u64, Arc<Vec<u8>>)>,
}

impl Recent {
    const ROOM: usize = 48 * 1024 * 1024;

    fn get(&mut self, path: &std::path::Path) -> Option<(u64, Arc<Vec<u8>>)> {
        let at = self.files.iter().position(|(p, ..)| p == path)?;
        let found = self.files.remove(at);
        self.files.push(found.clone());
        Some((found.1, found.2))
    }

    fn keep(&mut self, path: &std::path::Path, stamp: u64, bytes: &[u8]) {
        self.files.retain(|(p, ..)| p != path);
        // Một file không được đẩy hết những file khác ra.
        if bytes.len() > Self::ROOM / 2 {
            return;
        }
        self.files.push((path.to_owned(), stamp, Arc::new(bytes.to_vec())));
        while self.files.iter().map(|(.., b)| b.len()).sum::<usize>() > Self::ROOM {
            self.files.remove(0);
        }
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent { files: Vec::new() });

fn recent() -> MutexGuard<'static, Recent> {
    RECENT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Miếng nhỏ khi đi xa, để phím đang gõ còn chen vào giữa được.
const PIECE: u64 = 64 * 1024;

/// Xin trước bao nhiêu miếng: đủ để đường truyền không lúc nào rảnh, nhưng chưa tới mức xếp hàng.
/// Xếp hàng thì chữ đang gõ cũng phải chờ theo.
struct Ahead {
    room: usize,
    quickest: Duration,
}

impl Ahead {
    fn new() -> Self {
        Self { room: 3, quickest: Duration::MAX }
    }

    fn came(&mut self, took: Duration) {
        self.quickest = self.quickest.min(took);
        if took < self.quickest * 5 / 4 + Duration::from_millis(20) {
            self.room = (self.room + 1).min(24);
        } else if took > self.quickest * 3 / 2 + Duration::from_millis(60) {
            self.room = (self.room - self.room / 4).max(2);
        }
    }
}

struct Part {
    bytes: Option<Vec<u8>>,
    stamp: u64,
    size: u64,
    took: Duration,
}

async fn read_part(
    client: &Arc<Client>,
    path: &std::path::Path,
    part: (u64, Option<u64>),
    unless: Option<u64>,
) -> Result<Part, String> {
    let begun = Instant::now();
    let request =
        Request::FileRead { path: path.to_owned(), from: part.0, unless, most: part.1, within: None };
    match ask(client, request).await? {
        Reply::File { data, stamp, size } => {
            Ok(Part { bytes: data.map(|d| unpack(&d)), stamp, size, took: begun.elapsed() })
        }
        _ => Err(t!("Unexpected reply from the daemon").into()),
    }
}

/// `Ok(None)` khi file vẫn như lần có dấu `unless`. Dài quá `most` thì báo lỗi.
/// `progress` nhận số byte đã về và cỡ cả file.
pub async fn read_file(
    client: &Arc<Client>,
    path: &std::path::Path,
    unless: Option<u64>,
    most: u64,
    progress: impl FnMut(u64, u64),
) -> Result<Option<Whole>, String> {
    if machine_of_path(path) == 0 {
        return read_whole(client, path, unless, most, progress).await;
    }
    let known = recent().get(path).filter(|_| unless.is_none());
    let read = read_whole(client, path, unless.or(known.as_ref().map(|k| k.0)), most, progress).await?;
    match (read, known) {
        (None, Some((stamp, bytes))) => Ok(Some(Whole { bytes: bytes.to_vec(), stamp })),
        (Some(whole), _) => {
            recent().keep(path, whole.stamp, &whole.bytes);
            Ok(Some(whole))
        }
        (None, None) => Ok(None),
    }
}

async fn read_whole(
    client: &Arc<Client>,
    path: &std::path::Path,
    unless: Option<u64>,
    most: u64,
    mut progress: impl FnMut(u64, u64),
) -> Result<Option<Whole>, String> {
    let piece = (machine_of_path(path) != 0).then_some(PIECE);
    'again: loop {
        let first = read_part(client, path, (0, piece), unless).await?;
        let Part { bytes: Some(mut bytes), stamp, size, took } = first else { return Ok(None) };
        if size > most {
            return Err(t!("The file is {} MB, too large to view here", size / 1024 / 1024));
        }
        progress(bytes.len() as u64, size);
        let step = bytes.len() as u64;
        if step == 0 || step >= size {
            return Ok(Some(Whole { bytes, stamp }));
        }
        bytes.reserve((size - step) as usize);
        let mut ahead = Ahead::new();
        ahead.came(took);
        let (mut next, mut coming) = (step, FuturesOrdered::new());
        while (bytes.len() as u64) < size {
            while next < size && coming.len() < ahead.room {
                coming.push_back(read_part(client, path, (next, Some(step)), None));
                next += step;
            }
            let Some(part) = coming.next().await else { break };
            let part = part?;
            let data = part.bytes.unwrap_or_default();
            // File đổi giữa chừng thì đọc lại từ đầu, kẻo ghép nửa cũ với nửa mới.
            let left = size - bytes.len() as u64;
            if part.stamp != stamp || data.len() as u64 != left.min(step) {
                continue 'again;
            }
            ahead.came(part.took);
            bytes.extend(data);
            progress(bytes.len() as u64, size);
        }
        return Ok(Some(Whole { bytes, stamp }));
    }
}

/// Chừng này lần mỗi giây là đủ để thấy số chạy; vẽ lại theo từng miếng thì phí.
const BEAT: Duration = Duration::from_millis(60);

/// Bọc một việc báo tiến độ để nó không chạy quá dày. Lần cuối thì luôn báo.
pub fn paced(mut tell: impl FnMut(u64, u64)) -> impl FnMut(u64, u64) {
    let mut last: Option<Instant> = None;
    move |got, whole| {
        if got >= whole || last.is_none_or(|t| t.elapsed() >= BEAT) {
            last = Some(Instant::now());
            tell(got, whole);
        }
    }
}

/// Nghỉ giữa hai lần hỏi xem có gì mới. App đang ở sau app khác thì hỏi thưa đi ba lần cho đỡ tốn pin,
/// nhưng vừa quay lại là hỏi ngay ở nhịp kế tiếp.
pub async fn rest(every: Duration, cx: &mut gpui::AsyncApp) {
    for _ in 0..3 {
        cx.background_executor().timer(every).await;
        if cx.update(|cx| cx.active_window().is_some()) {
            return;
        }
    }
}

/// File lớn hơn mức này thì không tải về.
const MOST: u64 = 1024 * 1024 * 1024;

/// Chép một file ở máy khác về `dir` của máy này. `over`: ghi đè bản cũ, không thì thêm số vào tên.
pub async fn bring(
    client: &Arc<Client>,
    path: &std::path::Path,
    dir: &std::path::Path,
    over: bool,
    progress: impl FnMut(u64, u64),
) -> Result<std::path::PathBuf, String> {
    let Some(whole) = read_file(client, path, None, MOST, paced(progress)).await? else {
        return Err(t!("Unexpected reply from the daemon").into());
    };
    // Ảnh lấy từ terminal có tên là dãy mã dài, đặt lại cho dễ tìm trong Downloads.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = match x_agents_core::pictures::is_kept(path) {
        true => format!("picture-{}{}", &name[..8], &name[name.rfind('.').unwrap_or(name.len())..]),
        false => name.into_owned(),
    };
    let name = std::path::Path::new(&name);
    let (stem, end) = (name.file_stem().unwrap_or_default(), name.extension());
    let numbered = |n: u32| {
        let end = end.map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
        dir.join(format!("{} ({n}){end}", stem.to_string_lossy()))
    };
    let mut to = dir.join(name);
    if !over {
        to = std::iter::once(to).chain((1..).map(numbered)).find(|p| !p.exists()).unwrap_or_default();
    }
    let done = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&to, whole.bytes));
    done.map(|()| to).map_err(|e| e.to_string())
}

/// GPUI trên Linux chỉ đưa được chữ ra khay nhớ tạm của hệ thống, nên nhờ công cụ có sẵn của màn hình đang dùng.
#[cfg(target_os = "linux")]
pub fn copy_picture(mime: &'static str, bytes: Vec<u8>) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    std::thread::spawn(move || {
        // Chờ GPUI ghi phần của nó xong đã, kẻo nó đè mất ảnh.
        std::thread::sleep(Duration::from_millis(80));
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let mut run = if wayland { Command::new("wl-copy") } else { Command::new("xclip") };
        match wayland {
            true => run.args(["--type", mime]),
            false => run.args(["-selection", "clipboard", "-t", mime, "-i"]),
        };
        let child = run.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Ok(mut child) = child {
            let _ = child.stdin.take().map(|mut input| input.write_all(&bytes));
            let _ = child.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Ahead, Recent};
    use std::path::Path;
    use std::time::Duration;

    fn after(times: &[u64]) -> usize {
        let mut ahead = Ahead::new();
        times.iter().for_each(|ms| ahead.came(Duration::from_millis(*ms)));
        ahead.room
    }

    #[test]
    fn keeps_what_was_seen_last() {
        let (mut recent, big) = (Recent::default(), vec![0; 20 << 20]);
        ["a", "b"].iter().for_each(|p| recent.keep(Path::new(p), 1, &big));
        assert!(recent.get(Path::new("a")).is_some());
        recent.keep(Path::new("c"), 1, &big);
        assert!(recent.get(Path::new("a")).is_some() && recent.get(Path::new("b")).is_none());
        recent.keep(Path::new("a"), 2, &[1]);
        assert_eq!(recent.get(Path::new("a")).map(|f| f.0), Some(2));
        recent.keep(Path::new("huge"), 1, &vec![0; 30 << 20]);
        assert!(recent.get(Path::new("huge")).is_none() && recent.get(Path::new("c")).is_some());
    }

    #[test]
    fn asks_further_ahead_until_the_line_queues() {
        assert!(after(&[80; 10]) > 10, "a long but free line is filled");
        assert!(after(&[80, 90, 100, 700, 700, 700]) <= 3, "a queue makes it step back");
        assert_eq!(after(&[5000; 200]), 24, "never without a limit");
    }
}
