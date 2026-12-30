//! Khoá của máy này và sổ những máy đã ghép.

use crate::Res;
use iroh::{EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    /// Khoá công khai, viết dạng chữ.
    pub id: String,
    pub name: String,
    /// Máy đó cho xem màn hình, không chỉ dự án và terminal.
    #[serde(default = "yes")]
    pub desk: bool,
    /// Khoá phụ của máy này: phần chạy nền của nó dùng để giao việc khi app không mở.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

pub(crate) fn yes() -> bool {
    true
}

#[derive(Clone, Debug)]
pub struct Book {
    dir: PathBuf,
}

impl Book {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn list(&self) -> PathBuf {
        self.dir.join("may-da-ghep.json")
    }

    pub fn peers(&self) -> Vec<Peer> {
        std::fs::read(self.list()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Những máy để hiện ra; khoá phụ thì đi theo máy của nó.
    pub fn guests(&self) -> Vec<Peer> {
        self.peers().into_iter().filter(|p| p.of.is_none()).collect()
    }

    /// Khoá riêng cho phần chạy nền. Dùng chung khoá với app thì hai bên giành nhau một chỗ ở trạm trung gian.
    pub fn runner(&self) -> Self {
        Self { dir: self.dir.join("giao-viec") }
    }

    /// Ghép lại một máy cũ thì chỉ đổi tên nó.
    pub(crate) fn remember(&self, peer: Peer) -> Res<()> {
        let mut all = self.peers();
        all.retain(|p| p.id != peer.id);
        all.push(peer);
        self.save(&all)
    }

    pub fn forget(&self, id: &str) -> Res<()> {
        let mut all = self.peers();
        all.retain(|p| p.id != id && p.of.as_deref() != Some(id));
        self.save(&all)
    }

    pub(crate) fn knows(&self, id: EndpointId) -> bool {
        let id = id.to_string();
        self.peers().iter().any(|p| p.id == id)
    }

    fn save(&self, all: &[Peer]) -> Res<()> {
        let bytes = serde_json::to_vec_pretty(all).map_err(crate::fail)?;
        self.write(&self.list(), &bytes)
    }

    /// Khoá riêng của máy này; lần đầu thì tạo.
    pub(crate) fn key(&self) -> Res<SecretKey> {
        let file = self.dir.join("khoa-rieng");
        match std::fs::read(&file) {
            Ok(bytes) => {
                let bytes: [u8; 32] =
                    bytes.try_into().map_err(|_| t!("The key file {} is damaged", file.display()))?;
                return Ok(SecretKey::from_bytes(&bytes));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            // Có khoá mà chưa đọc được thì đừng tạo cái mới đè lên: mọi máy đã ghép sẽ mất.
            Err(e) => return Err(t!("Could not read {}: {e}", file.display())),
        }
        let key = SecretKey::generate();
        self.write(&file, &key.to_bytes())?;
        Ok(key)
    }

    /// Ghi ra file tạm rồi đổi tên, để mất điện giữa chừng không làm mất sổ.
    fn write(&self, file: &Path, bytes: &[u8]) -> Res<()> {
        let fail = |e: std::io::Error| t!("Could not write {}: {e}", file.display());
        std::fs::create_dir_all(&self.dir).map_err(fail)?;
        let draft = file.with_extension("tam");
        let mut options = std::fs::File::options();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&draft).map_err(fail)?;
        std::io::Write::write_all(&mut out, bytes).and_then(|()| out.sync_all()).map_err(fail)?;
        drop(out);
        std::fs::rename(&draft, file).map_err(fail)
    }
}
