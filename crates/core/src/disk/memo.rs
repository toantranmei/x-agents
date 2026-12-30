//! Sổ ghi kết quả quét cả máy, để lần sau mở ra là có số ngay và chỉ phải xem lại chỗ đã đổi.
//!
//! Chỉ có tên thư mục, cỡ và giờ; không có nội dung file nào. Nằm trong `.x-agents`, chỉ chủ máy đọc được.

use super::known::Kind;
use super::scan::{File, Node, Scan};
use super::{Finds, apps::App};
use crate::disk::ProjectUse;
use serde::{Deserialize, Serialize};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

const MARK: &[u8; 8] = b"xa-disk1";
/// Không đời nào nhiều hơn chừng này; số lớn hơn nghĩa là file hỏng.
const MOST: u64 = 20_000_000;

type Io<T> = std::io::Result<T>;

fn put(out: &mut impl Write, mut n: u64) -> Io<()> {
    while n >= 0x80 {
        out.write_all(&[n as u8 | 0x80])?;
        n >>= 7;
    }
    out.write_all(&[n as u8])
}

fn text(out: &mut impl Write, text: &str) -> Io<()> {
    put(out, text.len() as u64)?;
    out.write_all(text.as_bytes())
}

fn bad() -> std::io::Error {
    std::io::Error::other("damaged")
}

fn take(from: &mut impl Read) -> Io<u64> {
    let (mut n, mut one) = (0u64, [0u8]);
    for shift in (0..64).step_by(7) {
        from.read_exact(&mut one)?;
        n |= u64::from(one[0] & 0x7f) << shift;
        if one[0] < 0x80 {
            return Ok(n);
        }
    }
    Err(bad())
}

fn word(from: &mut impl Read) -> Io<String> {
    let len = take(from)?;
    if len > MOST * 10 {
        return Err(bad());
    }
    let mut text = Vec::new();
    from.take(len).read_to_end(&mut text)?;
    if text.len() as u64 != len {
        return Err(bad());
    }
    String::from_utf8(text).map_err(|_| bad())
}

/// Ghi ra file tạm rồi mới đổi tên, nên tắt máy giữa chừng cũng không hỏng bản cũ.
fn write(path: &Path, work: impl FnOnce(&mut dyn Write) -> Io<()>) -> Io<()> {
    let aside = path.with_extension("moi");
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut out = BufWriter::new(open.open(&aside)?);
    work(&mut out)?;
    out.into_inner().map_err(|e| e.into_error())?;
    std::fs::rename(&aside, path)
}

pub fn save(path: &Path, scan: &Scan, finds: &Finds) -> Io<()> {
    write(path, |file| {
        let out = flate2::write::DeflateEncoder::new(file, flate2::Compression::fast());
        let mut out = BufWriter::with_capacity(1 << 16, out);
        out.write_all(MARK)?;
        text(&mut out, &scan.root.to_string_lossy())?;
        put(&mut out, scan.at)?;
        put(&mut out, scan.sum().refused as u64)?;
        text(&mut out, &serde_json::to_string(finds)?)?;
        let done = scan.look(|nodes, big| {
            put(&mut out, nodes.len() as u64)?;
            for (i, n) in nodes.iter().enumerate() {
                let kind = match n.kind {
                    None => 0,
                    Some(Kind::Library) => 1,
                    Some(Kind::Build) => 2,
                    Some(Kind::Cache) => 3,
                };
                let flags =
                    kind | u64::from(n.package) << 2 | u64::from(n.repo) << 3 | u64::from(n.inside) << 4;
                put(&mut out, flags)?;
                put(&mut out, i as u64 - u64::from(n.parent))?;
                text(&mut out, &n.name)?;
                for one in [n.bytes, n.files.into(), n.touched, n.own, n.stamp] {
                    put(&mut out, one)?;
                }
            }
            put(&mut out, big.len() as u64)?;
            for f in big {
                put(&mut out, f.dir.into())?;
                text(&mut out, &f.name)?;
                put(&mut out, f.bytes)?;
                put(&mut out, f.touched)?;
            }
            Ok(())
        });
        done.unwrap_or_else(|| Err(bad()))?;
        out.into_inner().map_err(|e| e.into_error())?.finish()?.flush()
    })
}

pub struct Memo {
    pub root: String,
    pub at: u64,
    pub refused: usize,
    pub finds: Finds,
    pub nodes: Vec<Node>,
    pub big: Vec<File>,
}

/// File không có, hỏng, hay của bản khác thì coi như chưa quét lần nào.
pub fn load(path: &Path) -> Option<Memo> {
    let read = || -> Io<Memo> {
        let file = BufReader::new(std::fs::File::open(path)?);
        let from = &mut BufReader::with_capacity(1 << 16, flate2::bufread::DeflateDecoder::new(file));
        let mut mark = [0; 8];
        from.read_exact(&mut mark)?;
        if mark != *MARK {
            return Err(bad());
        }
        let (root, at, refused) = (word(from)?, take(from)?, take(from)? as usize);
        let finds = serde_json::from_str(&word(from)?)?;
        let count = take(from)?;
        if count == 0 || count > MOST {
            return Err(bad());
        }
        let mut nodes = Vec::with_capacity(count as usize);
        for i in 0..count {
            let flags = take(from)?;
            let up = take(from)?;
            // Con luôn đứng sau cha.
            if up > i || (up == 0) != (i == 0) {
                return Err(bad());
            }
            let kind = match flags & 3 {
                0 => None,
                1 => Some(Kind::Library),
                2 => Some(Kind::Build),
                _ => Some(Kind::Cache),
            };
            nodes.push(Node {
                parent: (i - up) as u32,
                name: word(from)?.into(),
                bytes: take(from)?,
                files: take(from)? as u32,
                touched: take(from)?,
                own: take(from)?,
                stamp: take(from)?,
                kind,
                package: flags & 4 != 0,
                repo: flags & 8 != 0,
                inside: flags & 16 != 0,
            });
        }
        let mut big = Vec::new();
        for _ in 0..take(from)?.min(MOST) {
            let (dir, name) = (take(from)? as u32, word(from)?.into());
            if u64::from(dir) >= count {
                return Err(bad());
            }
            big.push(File { dir, name, bytes: take(from)?, touched: take(from)? });
        }
        Ok(Memo { root, at, refused, finds, nodes, big })
    };
    read().ok()
}

/// Danh sách app và dự án của lần tính trước.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub apps: Option<Vec<App>>,
    pub projects: Option<Vec<ProjectUse>>,
}

impl Kept {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }

    pub fn change(path: &Path, work: impl FnOnce(&mut Self)) {
        let mut kept = Self::load(path);
        work(&mut kept);
        let _ = write(path, |out| Ok(serde_json::to_writer(out, &kept)?));
    }
}
