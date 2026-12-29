//! Cho trình duyệt xem file của một dự án, ở máy này hay máy khác: một máy chủ web nhỏ, chỉ nghe trong máy này.
//!
//! Trang HTML hiếm khi đứng một mình, nó gọi CSS, ảnh, mã ở cạnh nó, nên phải có địa chỉ thật thì mới hiện đúng.
//! Địa chỉ có một đoạn bí mật: trang web lạ không đoán được thì không đọc được file.

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, mpsc};
use std::time::Duration;
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::scope::machine_of_path;

/// Nhớ qua lần mở app sau, để tab xem trước đang mở vẫn còn đúng địa chỉ.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Shelf {
    port: u16,
    secret: String,
    /// Những thư mục được xem. Số thứ tự nằm trong địa chỉ.
    roots: Vec<PathBuf>,
}

struct Server {
    shelf: Shelf,
    file: PathBuf,
    /// Đường hỏi file ở từng máy.
    lines: HashMap<u16, Arc<Client>>,
    running: bool,
    /// Mỗi trang đang xem được dựng từ những file nào, và dấu của chúng lúc đó.
    used: HashMap<String, Used>,
    /// Trang ở máy khác: đã về bao nhiêu trên cả thảy bao nhiêu byte, từ lúc bắt đầu mở.
    moved: HashMap<String, (u64, u64)>,
}

/// File, thư mục gốc của nó, và dấu.
type Used = Vec<((PathBuf, PathBuf), u64)>;

/// Nhiều hơn thì quên cái cũ nhất, nhưng giữ số của những cái còn lại.
const MOST_ROOTS: usize = 200;
/// Mỗi lần xin chừng này: đủ nhanh mà không bắt phím đang gõ chờ.
const PIECE: u64 = 384 * 1024;

fn server() -> MutexGuard<'static, Server> {
    static SERVER: OnceLock<Mutex<Server>> = OnceLock::new();
    let empty = || Server {
        shelf: Shelf::default(),
        file: PathBuf::new(),
        lines: HashMap::new(),
        used: HashMap::new(),
        moved: HashMap::new(),
        running: false,
    };
    SERVER.get_or_init(|| Mutex::new(empty())).lock().unwrap_or_else(|e| e.into_inner())
}

/// Gọi một lần lúc mở app. Lần trước có xem trang nào thì mở lại cửa, vì tab của nó sẽ tự tải lại.
pub fn start(home: &Path) {
    let mut server = server();
    server.file = home.join("preview.json");
    let kept = std::fs::read(&server.file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(shelf) = kept {
        server.shelf = shelf;
        if let Err(why) = run(&mut server) {
            eprintln!("preview: {why}");
        }
    }
}

/// Máy này vừa nối được: từ giờ hỏi file của nó qua đây.
pub fn reach(machine: u16, client: Arc<Client>) {
    server().lines.insert(machine, client);
}

/// Địa chỉ này là của máy chủ ở đây, không phải của dự án nào.
pub fn is_own(port: u16) -> bool {
    let server = server();
    server.running && server.shelf.port == port
}

/// Địa chỉ để xem `file`. `place`: chỗ làm việc chứa nó; file nằm ngoài thì chỉ mở thư mục của file.
pub fn address(file: &Path, place: Option<&Path>) -> Result<String, String> {
    let beside = file.parent().ok_or("no folder")?;
    let root = place.filter(|p| file.starts_with(p)).unwrap_or(beside).to_owned();
    let inside = file.strip_prefix(&root).map_err(|e| e.to_string())?;
    let path: Vec<String> = inside.components().map(|c| escape(&c.as_os_str().to_string_lossy())).collect();
    let mut server = server();
    run(&mut server)?;
    let known = server.shelf.roots.iter().position(|r| *r == root);
    let at = known.unwrap_or_else(|| {
        server.shelf.roots.push(root);
        // Bỏ nội dung chứ không bỏ chỗ, để số của những cái sau không đổi.
        let len = server.shelf.roots.len();
        if len > MOST_ROOTS {
            server.shelf.roots[len - 1 - MOST_ROOTS] = PathBuf::new();
        }
        keep(&server);
        len - 1
    });
    let Shelf { port, secret, .. } = &server.shelf;
    Ok(format!("http://127.0.0.1:{port}/{secret}/{at}/{}", path.join("/")))
}

/// Trang xem trước này là file nào, viết như người dùng quen đọc.
pub fn file_of(url: &str) -> Option<String> {
    let server = server();
    let path = url.strip_prefix(&format!("http://127.0.0.1:{}", server.shelf.port))?;
    let (root, rest) = split(&server.shelf, path)?;
    Some(x_agents_core::scope::plain(&root.join(unescape(rest)?)).display().to_string())
}

fn keep(server: &Server) {
    let write = || -> std::io::Result<()> {
        let body = serde_json::to_vec(&server.shelf)?;
        let next = server.file.with_extension("tmp");
        let mut open = std::fs::OpenOptions::new();
        open.create(true).truncate(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        open.open(&next)?.write_all(&body)?;
        std::fs::rename(&next, &server.file)
    };
    if let Err(why) = write() {
        eprintln!("preview: {why}");
    }
}

fn secret() -> String {
    use std::hash::{BuildHasher, RandomState};
    // Khoá của mỗi bộ băm lấy từ nguồn ngẫu nhiên của hệ điều hành.
    (0..2).map(|n| format!("{:016x}", RandomState::new().hash_one(n))).collect()
}

fn run(server: &mut Server) -> Result<(), String> {
    if server.running {
        return Ok(());
    }
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, server.shelf.port))
        .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|e| e.to_string())?;
    server.shelf.port = door.local_addr().map_err(|e| e.to_string())?.port();
    if server.shelf.secret.is_empty() {
        server.shelf.secret = secret();
    }
    keep(server);
    let listen = move || {
        for stream in door.incoming().flatten() {
            let _ = std::thread::Builder::new().name("preview".into()).spawn(move || talk(stream));
        }
    };
    std::thread::Builder::new().name("preview door".into()).spawn(listen).map_err(|e| e.to_string())?;
    server.running = true;
    Ok(())
}

fn escape(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn unescape(text: &str) -> Option<String> {
    let (mut out, bytes, mut at) = (Vec::new(), text.as_bytes(), 0);
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let two = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            out.push(u8::from_str_radix(two, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[derive(Default)]
struct Asked {
    path: String,
    host: String,
    from: String,
    range: String,
    known: String,
    head: bool,
}

fn listen(from: &mut impl BufRead) -> Option<Asked> {
    let mut line = String::new();
    // Dài hơn thì không phải trình duyệt đang xem trang.
    let mut from = from.take(32 * 1024);
    from.read_line(&mut line).ok().filter(|n| *n > 0)?;
    let mut words = line.split_whitespace();
    let method = words.next()?;
    if !matches!(method, "GET" | "HEAD") {
        return None;
    }
    let mut asked = Asked { head: method == "HEAD", path: words.next()?.to_owned(), ..Asked::default() };
    loop {
        line.clear();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let Some((name, value)) = line.trim_end().split_once(':') else {
            return line.trim_end().is_empty().then_some(asked);
        };
        let value = value.trim().to_owned();
        match name.to_ascii_lowercase().as_str() {
            "host" => asked.host = value,
            "referer" => asked.from = value,
            "range" => asked.range = value,
            "if-none-match" => asked.known = value,
            _ => {}
        }
    }
}

/// Thư mục gốc và phần còn lại của địa chỉ; `None` khi không có đoạn bí mật.
fn split<'a>(shelf: &Shelf, path: &'a str) -> Option<(PathBuf, &'a str)> {
    let path = path.split(['?', '#']).next()?.strip_prefix('/')?;
    let (secret, rest) = path.split_once('/')?;
    if shelf.secret.is_empty() || secret != shelf.secret {
        return None;
    }
    let (at, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let root = shelf.roots.get(at.parse::<usize>().ok()?)?;
    (!root.as_os_str().is_empty()).then(|| (root.clone(), rest))
}

/// File nào, và gốc của nó. File ẩn (`.env`, `.git`) thì trang web không có việc gì phải đọc.
fn find(shelf: &Shelf, asked: &Asked) -> Option<(PathBuf, PathBuf)> {
    if asked.host != format!("127.0.0.1:{}", shelf.port) {
        return None;
    }
    let bare = asked.path.split(['?', '#']).next()?;
    let (root, rest) = split(shelf, &asked.path).or_else(|| {
        // Trang viết `/style.css`: tính từ gốc của trang đang gọi.
        let from = asked.from.strip_prefix(&format!("http://{}", asked.host))?;
        Some((split(shelf, from)?.0, bare.trim_start_matches('/')))
    })?;
    let mut inside = PathBuf::from(unescape(rest)?);
    if rest.is_empty() || rest.ends_with('/') {
        inside.push("index.html");
    }
    let plain = |c: Component| match c {
        Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
        _ => false,
    };
    // Dấu `\` và `:` là đường dẫn của Windows, lọt qua là ra ngoài gốc.
    let safe = inside.components().all(plain) && !inside.to_string_lossy().contains(['\\', ':', '\0']);
    safe.then(|| (root.join(inside), root))
}

pub fn kind(path: &Path) -> &'static str {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    match end.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        _ => "text/plain; charset=utf-8",
    }
}

/// `bytes=a-b` thành chỗ bắt đầu và chỗ hết.
fn part(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(from), Ok(to)) => (from, to.saturating_add(1).min(size)),
        (Ok(from), Err(_)) => (from, size),
        (Err(_), Ok(last)) => (size.saturating_sub(last), size),
        _ => return None,
    };
    (from < to).then_some((from, to))
}

struct Piece {
    bytes: Option<Vec<u8>>,
    stamp: u64,
    size: u64,
}

/// Trang mà yêu cầu này phục vụ: chính nó nếu là HTML, không thì trang đang gọi nó.
fn page_of(asked: &Asked, file: &Path) -> Option<String> {
    match kind(file).split(';').next()? {
        "text/html" => Some(bare(&asked.path).to_owned()),
        // Ảnh và phông hiếm khi đổi, hỏi thêm chỉ tốn mạng.
        "text/css" | "text/javascript" | "application/json" | "image/svg+xml" => {
            asked.from.strip_prefix(&format!("http://{}", asked.host)).map(|p| bare(p).to_owned())
        }
        _ => None,
    }
}

/// Trang ở máy khác đã về bao nhiêu trên cả thảy bao nhiêu byte. Trang ở máy này thì không có gì phải chờ.
pub fn moved(url: &str) -> Option<(u64, u64)> {
    let server = server();
    let page = url.strip_prefix(&format!("http://127.0.0.1:{}", server.shelf.port))?;
    let (root, _) = split(&server.shelf, page)?;
    (machine_of_path(&root) != 0).then(|| server.moved.get(bare(page)).copied().unwrap_or_default())
}

/// Đếm cho trang đang xin file này. `whole` là phần vừa biết sẽ phải tải, `got` là phần vừa gửi đi.
fn count(asked: &Asked, got: u64, whole: u64) {
    let itself = bare(&asked.path);
    let page = asked.from.strip_prefix(&format!("http://{}", asked.host)).map_or(itself, bare);
    let own = page == itself || matches!(kind(Path::new(itself)), "text/html; charset=utf-8");
    let mut server = server();
    if server.moved.len() > 60 {
        server.moved.clear();
    }
    let sum = server.moved.entry(if own { itself } else { page }.to_owned()).or_default();
    if own && whole > 0 {
        *sum = (0, 0);
    }
    (sum.0, sum.1) = (sum.0 + got, sum.1 + whole);
}

/// Địa chỉ không có phần sau `?` và `#`.
fn bare(path: &str) -> &str {
    path.split(['?', '#']).next().unwrap_or(path)
}

fn note(asked: &Asked, at: &(PathBuf, PathBuf), stamp: u64) {
    let Some(page) = page_of(asked, &at.0) else { return };
    let whole = bare(&asked.path) == page;
    let mut server = server();
    if server.used.len() > 60 && !server.used.contains_key(&page) {
        server.used.clear();
    }
    let used = server.used.entry(page).or_default();
    if whole {
        // Trang vừa tải lại từ đầu: những file cũ có thể không còn dùng nữa.
        used.clear();
    }
    used.retain(|(known, _)| known != at);
    if used.len() < 40 {
        used.push((at.clone(), stamp));
    }
}

/// File nào làm nên trang xem trước này vừa đổi chưa.
pub async fn is_stale(url: String) -> bool {
    let asking: Vec<_> = {
        let mut server = server();
        let page = url.strip_prefix(&format!("http://127.0.0.1:{}", server.shelf.port));
        // App vừa mở lại mà trình duyệt vẫn giữ trang cũ thì chưa biết trang dùng những file nào.
        // Tải lại đúng một lần là biết.
        if let Some(page) = page.map(bare).filter(|p| !server.used.contains_key(*p)) {
            let page = page.to_owned();
            server.used.insert(page, Used::default());
            return true;
        }
        let ask = |((file, root), stamp): &((PathBuf, PathBuf), u64)| {
            let line = server.lines.get(&machine_of_path(file)).filter(|l| !l.is_lost())?;
            let (tx, rx) = async_channel::bounded(1);
            let request = Request::FileRead {
                path: file.clone(),
                from: 0,
                unless: Some(*stamp),
                most: Some(1),
                within: Some(root.clone()),
            };
            line.call_then(request, move |r| {
                let _ = tx.try_send(matches!(r, Ok(Reply::File { data: Some(_), .. })));
            });
            Some(rx)
        };
        let used = page.and_then(|page| server.used.get(bare(page)));
        used.into_iter().flatten().filter_map(ask).collect()
    };
    let mut stale = false;
    for rx in asking {
        stale |= rx.recv().await.unwrap_or(false);
    }
    stale
}

type Awaited = mpsc::Receiver<Result<Reply, String>>;

fn read(
    line: &Client,
    at: &(PathBuf, PathBuf),
    from: u64,
    most: u64,
    unless: Option<u64>,
) -> Result<Piece, String> {
    take(begin(line, at, from, most, unless))
}

fn begin(line: &Client, at: &(PathBuf, PathBuf), from: u64, most: u64, unless: Option<u64>) -> Awaited {
    let request =
        Request::FileRead { path: at.0.clone(), from, unless, most: Some(most), within: Some(at.1.clone()) };
    let (tx, rx) = mpsc::channel();
    line.call_then(request, move |r| drop(tx.send(r)));
    rx
}

fn take(rx: Awaited) -> Result<Piece, String> {
    // Mạng nghẽn thì trang chờ, nhưng đừng giữ luồng này mãi.
    match rx.recv_timeout(Duration::from_secs(60)).map_err(|e| e.to_string())?? {
        Reply::File { data, stamp, size } => {
            let open = |d: String| base64::engine::general_purpose::STANDARD.decode(d).unwrap_or_default();
            Ok(Piece { bytes: data.map(open), stamp, size })
        }
        _ => Err("unexpected reply".into()),
    }
}

fn talk(stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_nodelay(true);
    let Ok(copy) = stream.try_clone() else { return };
    let (mut from, mut to) = (BufReader::new(copy), stream);
    // Trang nào cũng xin vài chục file: dùng lại một đường.
    while let Some(asked) = listen(&mut from) {
        if answer(&asked, &mut to).is_err() {
            return;
        }
    }
}

fn refuse(to: &mut impl Write, status: &str, why: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
        why.len()
    );
    to.write_all(head.as_bytes())?;
    to.write_all(why.as_bytes())
}

fn answer(asked: &Asked, to: &mut impl Write) -> std::io::Result<()> {
    let (found, line) = {
        let server = server();
        let found = find(&server.shelf, asked);
        let line = found.as_ref().and_then(|(f, _)| server.lines.get(&machine_of_path(f)).cloned());
        (found, line)
    };
    let Some(at) = found else { return refuse(to, "404 Not Found", "Not found") };
    let Some(line) = line else {
        return refuse(
            to,
            "503 Service Unavailable",
            "That machine is not connected. Reload once it is back.",
        );
    };
    let known = asked.known.trim_matches('"').parse().ok();
    let wanted = asked.range.strip_prefix("bytes=").and_then(|r| r.split('-').next()?.parse().ok());
    let first = match read(&line, &at, wanted.unwrap_or(0), PIECE, known) {
        Ok(first) => first,
        Err(why) if line.is_lost() => return refuse(to, "503 Service Unavailable", &why),
        Err(why) => return refuse(to, "404 Not Found", &why),
    };
    note(asked, &at, first.stamp);
    let common = format!(
        "ETag: \"{}\"\r\nCache-Control: no-cache\r\nReferrer-Policy: same-origin\r\nX-Content-Type-Options: nosniff\r\n",
        first.stamp
    );
    let Some(mut bytes) = first.bytes else {
        return to.write_all(format!("HTTP/1.1 304 Not Modified\r\n{common}\r\n").as_bytes());
    };
    let some = part(&asked.range, first.size);
    let (start, end) = some.unwrap_or((0, first.size));
    let status = match some {
        Some(_) => format!("206 Partial Content\r\nContent-Range: bytes {start}-{}/{}", end - 1, first.size),
        None => "200 OK".into(),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{common}\r\n",
        kind(&at.0),
        end - start
    );
    to.write_all(head.as_bytes())?;
    if asked.head {
        return Ok(());
    }
    let mut now = start;
    if wanted.unwrap_or(0) != start {
        bytes.clear();
    }
    count(asked, 0, end - start);
    // Vừa gửi miếng này vừa xin sẵn miếng sau, để đường truyền không có lúc nào rảnh.
    let mut ahead: Option<Awaited> = None;
    while now < end {
        if bytes.is_empty() {
            let coming = ahead.take().unwrap_or_else(|| begin(&line, &at, now, PIECE, None));
            let after = now + PIECE;
            ahead = (after < end).then(|| begin(&line, &at, after, PIECE, None));
            let next = take(coming).map_err(std::io::Error::other)?;
            // File đổi giữa chừng thì cắt ngang: trình duyệt biết là chưa đủ, hơn là nhận nửa nọ nửa kia.
            bytes = next
                .bytes
                .filter(|b| next.stamp == first.stamp && !b.is_empty())
                .ok_or_else(|| std::io::Error::other("the file changed"))?;
            if (bytes.len() as u64) != PIECE {
                ahead = None;
            }
        }
        bytes.truncate((end - now).min(PIECE * 4) as usize);
        to.write_all(&bytes)?;
        now += bytes.len() as u64;
        count(asked, bytes.len() as u64, 0);
        bytes.clear();
    }
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf() -> Shelf {
        Shelf { port: 5000, secret: "abc".into(), roots: vec!["/du an".into(), PathBuf::new()] }
    }

    fn ask(path: &str, from: &str) -> Option<String> {
        let asked =
            Asked { path: path.into(), host: "127.0.0.1:5000".into(), from: from.into(), ..Asked::default() };
        find(&shelf(), &asked).map(|(file, _)| file.to_string_lossy().replace('\\', "/"))
    }

    #[test]
    fn finds_the_file_a_page_asks_for() {
        assert_eq!(ask("/abc/0/b%C3%A1o/a%20b.html?x=1", "").as_deref(), Some("/du an/báo/a b.html"));
        assert_eq!(ask("/abc/0/", "").as_deref(), Some("/du an/index.html"));
        let page = "http://127.0.0.1:5000/abc/0/web/index.html";
        assert_eq!(ask("/style.css?v=2", page).as_deref(), Some("/du an/style.css"));
    }

    #[test]
    fn keeps_everything_else_out() {
        for path in [
            "/",
            "/x/0/a",
            "/abc/1/a",
            "/abc/7/a",
            "/abc/0/../a",
            "/abc/0/%2e%2e/a",
            "/abc/0/.env",
            "/abc/0/.git/config",
            "/abc/0/a%5C..%5Cb",
            "/abc/0/C:/a",
            "/abc/0//etc/passwd",
            "/abc/0/%2Fetc/passwd",
        ] {
            assert_eq!(ask(path, ""), None, "{path}");
        }
        // Trang lạ không có đoạn bí mật, và tên miền trỏ về máy này cũng không được.
        assert_eq!(ask("/style.css", "https://evil.test/abc/0/"), None);
        let asked = Asked { path: "/abc/0/a".into(), host: "evil.test:5000".into(), ..Asked::default() };
        assert!(find(&shelf(), &asked).is_none());
    }

    #[test]
    fn knows_which_page_a_file_belongs_to() {
        let of = |path: &str| {
            let asked = Asked {
                path: path.into(),
                host: "127.0.0.1:5000".into(),
                from: "http://127.0.0.1:5000/abc/0/web/a.html?x=1".into(),
                ..Asked::default()
            };
            page_of(&asked, Path::new(bare(path)))
        };
        assert_eq!(of("/abc/0/web/a.html?x=1").as_deref(), Some("/abc/0/web/a.html"));
        assert_eq!(of("/abc/0/web/s.css").as_deref(), Some("/abc/0/web/a.html"));
        assert_eq!(of("/abc/0/web/p.png"), None);
    }

    #[test]
    fn reads_a_part_of_a_film() {
        assert_eq!(part("bytes=0-", 10), Some((0, 10)));
        assert_eq!(part("bytes=2-4", 10), Some((2, 5)));
        assert_eq!(part("bytes=-3", 10), Some((7, 10)));
        assert_eq!(part("bytes=10-", 10), None);
        assert_eq!(part("", 10), None);
    }
}
