//! Hỏi daemon từ một ô, không cần đi qua `Root`.

use base64::Engine;
use std::sync::Arc;
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request};
use x_agents_core::scope::machine_of_path;
use x_agents_lang::t;

pub async fn ask(client: &Arc<Client>, request: Request) -> Result<Reply, String> {
    let (tx, rx) = async_channel::bounded(1);
    client.call_then(request, move |result| drop(tx.try_send(result)));
    rx.recv().await.unwrap_or_else(|_| Err(t!("Lost the connection to the daemon").into()))
}

pub fn unpack(data: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default()
}

/// Một file đọc trọn, từ máy nào cũng được.
pub struct Whole {
    pub bytes: Vec<u8>,
    pub stamp: u64,
}

/// `Ok(None)` khi file vẫn như lần có dấu `unless`. Dài quá `most` thì báo lỗi.
pub async fn read_file(
    client: &Arc<Client>,
    path: &std::path::Path,
    unless: Option<u64>,
    most: u64,
    mut progress: impl FnMut(u64, u64),
) -> Result<Option<Whole>, String> {
    let mut bytes = Vec::new();
    loop {
        let from = bytes.len() as u64;
        // Miếng nhỏ khi đi xa, để phím đang gõ còn chen vào giữa được.
        let piece = (machine_of_path(path) != 0).then_some(192 * 1024);
        let unless = unless.filter(|_| from == 0);
        let request = Request::FileRead { path: path.to_owned(), from, unless, most: piece };
        let Reply::File { data, stamp, size } = ask(client, request).await? else {
            return Err(t!("Unexpected reply from the daemon").into());
        };
        let Some(data) = data else { return Ok(None) };
        if size > most {
            return Err(t!("The file is {} MB, too large to view here", size / 1024 / 1024));
        }
        let part = unpack(&data);
        let end = part.is_empty();
        bytes.extend(part);
        progress(bytes.len() as u64, size);
        if end || bytes.len() as u64 >= size {
            return Ok(Some(Whole { bytes, stamp }));
        }
    }
}

/// Nghỉ giữa hai lần hỏi xem có gì mới. App đang ở sau app khác thì hỏi thưa đi ba lần cho đỡ tốn pin,
/// nhưng vừa quay lại là hỏi ngay ở nhịp kế tiếp.
pub async fn rest(every: std::time::Duration, cx: &mut gpui::AsyncApp) {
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
) -> Result<std::path::PathBuf, String> {
    let Some(whole) = read_file(client, path, None, MOST, |_, _| {}).await? else {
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
        std::thread::sleep(std::time::Duration::from_millis(80));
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
