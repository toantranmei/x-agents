//! Hỏi daemon từ một ô, không cần đi qua `Root`.

use base64::Engine;
use std::sync::Arc;
use x_agents_core::client::Client;
use x_agents_core::proto::{Reply, Request};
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
        let request = Request::FileRead { path: path.to_owned(), from, unless: unless.filter(|_| from == 0) };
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
