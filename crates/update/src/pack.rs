//! Phía phát hành: gom các file, nén, làm miếng vá so với những bản trước, rồi ký tờ khai.

use crate::news::{Asset, News, Piece, digest};
use crate::{LATEST, Res, at, fail, patch};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Một bản đã phát hành: tờ khai và các file nén của nó, đã tải về một thư mục.
struct Before {
    news: News,
    dir: PathBuf,
}

pub fn public(key: &[u8; 32]) -> [u8; 32] {
    ed25519_dalek::SigningKey::from_bytes(key).verifying_key().to_bytes()
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Res<()> {
    for entry in fs::read_dir(dir).map_err(at(dir))? {
        let path = entry.map_err(fail)?.path();
        if path.is_dir() {
            walk(root, &path, out)?;
        } else {
            out.push(path.strip_prefix(root).map_err(fail)?.to_owned());
        }
    }
    out.sort();
    Ok(())
}

fn is_program(path: &Path) -> bool {
    // Đi kèm để chép sang máy Linux, không chạy ở máy này.
    if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("x-agents-linux-")) {
        return false;
    }
    #[cfg(unix)]
    if fs::metadata(path)
        .is_ok_and(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0)
    {
        return true;
    }
    path.extension().is_some_and(|e| e == "exe")
}

/// `trees` là hệ máy → thư mục đúng như khi cài. `before` là thư mục của những bản trước, mới nhất đứng đầu.
pub fn pack(
    version: &str,
    notes: String,
    trees: &[(String, PathBuf)],
    before: &[PathBuf],
    out: &Path,
    key: &[u8; 32],
) -> Res<News> {
    fs::create_dir_all(out).map_err(at(out))?;
    let public = public(key);
    let before: Vec<Before> = before
        .iter()
        .map(|dir| {
            let sheet = dir.join(LATEST);
            let news = News::open(&fs::read(&sheet).map_err(at(&sheet))?, &public)?;
            Ok(Before { news, dir: dir.clone() })
        })
        .collect::<Res<_>>()?;
    // Hai hệ máy có thể chung một file, và hai bản có thể chung một miếng vá.
    let mut made: HashMap<String, Asset> = HashMap::new();
    let mut files = BTreeMap::new();
    for (system, root) in trees {
        let mut paths = Vec::new();
        walk(root, root, &mut paths)?;
        let mut pieces = Vec::new();
        for path in paths {
            let full = root.join(&path);
            let bytes = fs::read(&full).map_err(at(&full))?;
            let sha256 = digest(&bytes);
            let mut put = |name: String, make: &dyn Fn() -> Res<Vec<u8>>| -> Res<Asset> {
                if let Some(asset) = made.get(&name) {
                    return Ok(asset.clone());
                }
                let packed = make()?;
                fs::write(out.join(&name), &packed).map_err(fail)?;
                let asset = Asset { name: name.clone(), size: packed.len() as u64 };
                made.insert(name, asset.clone());
                Ok(asset)
            };
            let whole = put(format!("{}.zst", &sha256[..16]), &|| patch::pack(&bytes))?;
            let name = path.to_string_lossy().replace('\\', "/");
            let mut patches = BTreeMap::new();
            for old in &before {
                let same = |p: &&Piece| p.path == name && p.sha256 != sha256;
                let Some(old_piece) = old.news.files.get(system).and_then(|all| all.iter().find(same)) else {
                    continue;
                };
                if patches.contains_key(&old_piece.sha256) {
                    continue;
                }
                let file = old.dir.join(&old_piece.whole.name);
                // Bản cũ thiếu file thì người đang ở bản đó tải nguyên file mới.
                let Ok(packed) = fs::read(&file) else { continue };
                let old_bytes = patch::unpack(&packed, old_piece.size, &old_piece.sha256)?;
                let asset = put(format!("{}-{}.va", &old_piece.sha256[..16], &sha256[..16]), &|| {
                    let made = patch::make(&old_bytes, &bytes)?;
                    // Thử vá ngay tại đây: miếng vá hỏng không được phép ra tới tay ai.
                    patch::apply(&old_bytes, &made, bytes.len() as u64, &sha256)?;
                    Ok(made)
                })?;
                println!(
                    "{}",
                    t!(
                        "  {system} {name}: patch {} KB instead of {} KB",
                        asset.size / 1024,
                        whole.size / 1024
                    )
                );
                patches.insert(old_piece.sha256.clone(), asset);
            }
            pieces.push(Piece {
                path: name,
                sha256,
                size: bytes.len() as u64,
                run: is_program(&full),
                whole,
                patches,
            });
        }
        files.insert(system.clone(), pieces);
    }
    let news = News { version: version.into(), notes, files };
    fs::write(out.join(LATEST), news.sign(key)?).map_err(fail)?;
    Ok(news)
}
