//! Tờ khai của một bản phát hành và chữ ký của nó.

use crate::{Res, fail};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Component, Path};
use x_agents_lang::t;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct News {
    pub version: String,
    /// Có gì mới, viết cho người dùng đọc.
    #[serde(default)]
    pub notes: String,
    /// Hệ máy → mọi file của bản đó.
    pub files: BTreeMap<String, Vec<Piece>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// Tính từ thư mục cài, luôn viết bằng `/`.
    pub path: String,
    pub sha256: String,
    pub size: u64,
    /// Là chương trình chạy được.
    #[serde(default)]
    pub run: bool,
    /// File nén trọn vẹn ở nơi phát hành.
    pub whole: Asset,
    /// Miếng vá từ những bản trước, theo dấu của file cũ.
    #[serde(default)]
    pub patches: BTreeMap<String, Asset>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn key_of(text: &str) -> Option<[u8; 32]> {
    unhex(text)
}

pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Hệ máy này, theo tên trong tờ khai.
pub fn system() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "mac-arm64",
        ("macos", _) => "mac-x64",
        ("windows", _) => "windows-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

/// Dòng đầu là chữ ký của mọi thứ phía sau. Chung một file để không bao giờ lệch nhau.
pub fn seal(what: &impl Serialize, key: &[u8; 32]) -> Res<Vec<u8>> {
    let body = serde_json::to_vec(what).map_err(fail)?;
    let signature = SigningKey::from_bytes(key).sign(&body);
    Ok([hex(&signature.to_bytes()).as_bytes(), b"\n", &body].concat())
}

pub fn unseal<T: for<'a> Deserialize<'a>>(sealed: &[u8], key: &[u8; 32]) -> Res<T> {
    fn bad() -> &'static str {
        t!("The manifest of the new version has a wrong signature.")
    }
    let cut = sealed.iter().position(|b| *b == b'\n').ok_or(bad())?;
    let (seal, body) = (&sealed[..cut], &sealed[cut + 1..]);
    let seal: [u8; 64] = std::str::from_utf8(seal).ok().and_then(unhex).ok_or(bad())?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| bad())?;
    key.verify_strict(body, &Signature::from_bytes(&seal)).map_err(|_| bad())?;
    serde_json::from_slice(body).map_err(fail)
}

impl News {
    pub fn sign(&self, key: &[u8; 32]) -> Res<Vec<u8>> {
        seal(self, key)
    }

    pub fn open(sealed: &[u8], key: &[u8; 32]) -> Res<Self> {
        let news: Self = unseal(sealed, key)?;
        // Đã ký rồi thì vẫn không cho ghi ra ngoài thư mục cài.
        let safe = |p: &Piece| {
            !p.path.is_empty() && Path::new(&p.path).components().all(|c| matches!(c, Component::Normal(_)))
        };
        if !news.files.values().flatten().all(safe) {
            return Err(t!("The manifest has an unexpected path.").into());
        }
        Ok(news)
    }

    pub fn pieces(&self) -> Res<&[Piece]> {
        let own = self.files.get(system()).map(Vec::as_slice);
        own.ok_or_else(|| t!("Version {} is not available for this system yet.", self.version))
    }
}

/// So sánh được như số: 0.10.0 mới hơn 0.9.2; bản thử `0.2.0-thu.1` cũ hơn `0.2.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version([u64; 3], Option<String>);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('v');
        let (main, extra) = text.split_once('-').map_or((text, None), |(m, e)| (m, Some(e.to_owned())));
        let mut parts = main.split('.').map(str::parse);
        let mut next = || parts.next().and_then(Result::ok);
        let numbers = [next()?, next()?, next()?];
        parts.next().is_none().then_some(Self(numbers, extra))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0).then_with(|| match (&self.1, &other.1) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, _) => std::cmp::Ordering::Greater,
            (_, None) => std::cmp::Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        })
    }
}

/// `a` mới hơn `b`. Số viết sai thì coi như không mới hơn.
pub fn is_newer(a: &str, b: &str) -> bool {
    matches!((Version::parse(a), Version::parse(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_not_letters() {
        for (new, old) in [("0.10.0", "0.9.9"), ("v1.0.0", "0.99.0"), ("0.2.0", "0.2.0-thu.1")] {
            assert!(is_newer(new, old) && !is_newer(old, new));
        }
        assert!(!is_newer("0.2.0", "0.2.0") && !is_newer("linh tinh", "0.1.0") && !is_newer("1.0", "0.1.0"));
    }

    #[test]
    fn only_the_publisher_can_speak() {
        let key = [7; 32];
        let public = SigningKey::from_bytes(&key).verifying_key().to_bytes();
        let piece = |path: &str| Piece {
            path: path.into(),
            sha256: digest(b"a"),
            size: 1,
            run: false,
            whole: Asset { name: "a".into(), size: 1 },
            patches: BTreeMap::new(),
        };
        let news = |path: &str| News {
            version: "0.2.0".into(),
            notes: "Nhanh hơn".into(),
            files: [(system().to_owned(), vec![piece(path)])].into(),
        };
        let sealed = news("bin/x-agents").sign(&key).unwrap();
        assert_eq!(News::open(&sealed, &public).unwrap(), news("bin/x-agents"));
        let mut touched = sealed.clone();
        *touched.last_mut().unwrap() ^= 1;
        assert!(News::open(&touched, &public).is_err());
        assert!(News::open(&sealed, &[9; 32]).is_err());
        for bad in ["../ngoai", "/etc/passwd", "a/../../b", ""] {
            assert!(News::open(&news(bad).sign(&key).unwrap(), &public).is_err(), "{bad}");
        }
    }
}
