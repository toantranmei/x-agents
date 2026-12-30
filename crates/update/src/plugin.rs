//! Tìm, tải, cài và gỡ plugin.
//!
//! Danh sách plugin có hai nguồn: một bản nằm sẵn trong app, và một bản đã ký ở GitHub Releases, cái nào mới hơn thì
//! dùng. Mỗi plugin gồm vài phần, mỗi phần nằm một thư mục trong `plugins/kho` đặt tên theo dấu của nó: cập nhật chỉ
//! tải phần đã đổi, và bản cũ còn nguyên cho tới khi bản mới chạy được.

use crate::fetch::{agent, base, get, save};
use crate::news::{digest, is_newer, seal, system, unseal};
use crate::{Res, at, fail, key, patch};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};
use x_agents_core::paths::Paths;
use x_agents_core::plugin::record;
pub use x_agents_core::plugin::{BROWSER, Installed, OFFICE, installed};
use x_agents_lang::t;

/// Tên danh sách ở nơi phát hành.
pub const SHELF: &str = "plugins.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    /// Nhãn của bản phát hành chứa các file kèm theo.
    #[serde(default)]
    pub release: String,
    pub plugins: Vec<Offer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub version: String,
    /// Bản x-agents cũ nhất dùng được.
    pub needs: String,
    pub systems: BTreeMap<String, Build>,
    #[serde(skip)]
    release: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub parts: Vec<Part>,
    /// `{0}` là thư mục của phần đầu tiên.
    pub exe: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub kind: Kind,
    /// Địa chỉ `https`, tên file trong bản phát hành, hoặc `own:<thư mục>` là nằm sẵn trong app.
    pub from: String,
    /// Trống trong danh sách của mã nguồn với file mà chính dự án dựng ra: lúc phát hành mới biết.
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Zip,
    /// Nhiều file chữ trong một khối JSON nén.
    Files,
}

type Files = BTreeMap<String, String>;

/// Phần của mình đi kèm app, để cài được ngay cả khi chưa có bản phát hành nào.
const OWN: &[(&str, &str, &str)] = &[
    ("trinh-duyet", "package.json", include_str!("../../../plugins/trinh-duyet/package.json")),
    ("trinh-duyet", "main.js", include_str!("../../../plugins/trinh-duyet/main.js")),
    ("trinh-duyet", "cong.js", include_str!("../../../plugins/trinh-duyet/cong.js")),
    ("trinh-duyet", "trang.js", include_str!("../../../plugins/trinh-duyet/trang.js")),
    ("trinh-duyet", "hinh.js", include_str!("../../../plugins/trinh-duyet/hinh.js")),
    ("trinh-duyet", "hoi.js", include_str!("../../../plugins/trinh-duyet/hoi.js")),
    ("trinh-duyet", "nho.js", include_str!("../../../plugins/trinh-duyet/nho.js")),
    ("trinh-duyet", "tha.js", include_str!("../../../plugins/trinh-duyet/tha.js")),
    ("trinh-duyet", "chi.js", include_str!("../../../plugins/trinh-duyet/chi.js")),
    ("trinh-duyet", "mang.js", include_str!("../../../plugins/trinh-duyet/mang.js")),
    ("trinh-duyet", "chan.js", include_str!("../../../plugins/trinh-duyet/chan.js")),
];

pub fn own_files(folder: &str) -> Files {
    OWN.iter()
        .filter(|(f, ..)| *f == folder)
        .map(|(_, name, body)| ((*name).into(), (*body).into()))
        .collect()
}

/// Danh sách nằm trong app. Thứ chưa có dấu thì bỏ: không kiểm được file tải về thì không cài.
pub fn built_in() -> Shelf {
    let mut shelf = written();
    for plugin in &mut shelf.plugins {
        plugin.systems.retain(|_, b| b.parts.iter().all(|p| p.sha256.len() == 64));
    }
    shelf
}

fn written() -> Shelf {
    let mut shelf: Shelf =
        serde_json::from_str(include_str!("../../../plugins/plugins.json")).expect("valid plugins.json");
    for part in shelf.plugins.iter_mut().flat_map(|p| p.systems.values_mut()).flat_map(|b| &mut b.parts) {
        if let Some(folder) = part.from.strip_prefix("own:") {
            let body = serde_json::to_vec(&own_files(folder)).unwrap_or_default();
            (part.sha256, part.size) = (digest(&body), body.len() as u64);
        }
    }
    shelf
}

impl Shelf {
    pub fn sign(&self, key: &[u8; 32]) -> Res<Vec<u8>> {
        seal(self, key)
    }

    fn open(sealed: &[u8], key: &[u8; 32]) -> Res<Self> {
        let mut shelf: Self = unseal(sealed, key)?;
        for plugin in &mut shelf.plugins {
            plugin.release.clone_from(&shelf.release);
        }
        Ok(shelf)
    }
}

/// Mọi plugin cài được, bản mới nhất. `app` là số phiên bản của app; `ask` là có hỏi GitHub không.
pub fn offers(app: &str, ask: bool) -> Vec<Offer> {
    let mut all = built_in().plugins;
    let far = || -> Res<Shelf> {
        let key = key().ok_or(t!("There is no release key."))?;
        let url = format!("{}/latest/download/{SHELF}", base()?);
        let sealed = get(&agent(), &url, 1 << 20, |_| {})?.ok_or(t!("There is no list yet."))?;
        Shelf::open(&sealed, &key)
    };
    if ask && let Ok(far) = far() {
        for offer in far.plugins.into_iter().filter(|o| !is_newer(&o.needs, app)) {
            match all.iter_mut().find(|o| o.id == offer.id) {
                Some(old) if is_newer(&offer.version, &old.version) => *old = offer,
                Some(_) => {}
                None => all.push(offer),
            }
        }
    }
    all.retain(|o| o.systems.contains_key(system()));
    all
}

impl Offer {
    fn build(&self) -> Res<&Build> {
        self.systems.get(system()).ok_or_else(|| t!("{} is not available for this system yet.", self.name))
    }

    /// Còn phải tải bao nhiêu, khi đã trừ những phần có sẵn.
    pub fn to_fetch(&self, paths: &Paths) -> u64 {
        let parts = self.build().map(|b| b.parts.as_slice()).unwrap_or_default();
        let missing = parts.iter().filter(|p| !p.from.starts_with("own:") && !folder(paths, p).is_dir());
        missing.map(|p| p.size).sum()
    }

    /// Đáng thay bản đang cài không. Phần của mình đổi mà quên tăng số thì vẫn nhận ra qua dấu.
    pub fn is_fresher_than(&self, now: &Installed) -> bool {
        if now.bad.as_deref() == Some(&self.version) {
            return false;
        }
        let same = || self.build().is_ok_and(|b| b.parts.iter().map(name).eq(now.parts.iter().cloned()));
        is_newer(&self.version, &now.version) || (self.version == now.version && !same())
    }
}

fn name(part: &Part) -> String {
    part.sha256.chars().take(20).collect()
}

fn folder(paths: &Paths, part: &Part) -> PathBuf {
    paths.plugins().join("kho").join(name(part))
}

/// Tải những phần còn thiếu rồi mới đổi sang bản này. `on` nhận số byte đã tải và tổng số byte.
pub fn install(paths: &Paths, offer: &Offer, mut on: impl FnMut(u64, u64)) -> Res<Installed> {
    let build = offer.build()?;
    let kho = paths.plugins().join("kho");
    paths.ensure().map_err(fail)?;
    fs::create_dir_all(&kho).map_err(at(&kho))?;
    let total = offer.to_fetch(paths);
    let mut before = 0;
    on(0, total);
    for part in &build.parts {
        let to = folder(paths, part);
        if to.is_dir() {
            continue;
        }
        let making = kho.join(format!("{}.dang-lam", name(part)));
        let _ = fs::remove_dir_all(&making);
        fs::create_dir_all(&making).map_err(at(&making))?;
        if let Some(own) = part.from.strip_prefix("own:") {
            write_files(&own_files(own), &making)?;
        } else {
            let url = if part.from.starts_with("https://") {
                part.from.clone()
            } else {
                format!("{}/download/{}/{}", base()?, offer.release, part.from)
            };
            let file = kho.join(format!("{}.dang-tai", name(part)));
            save(&url, &file, part.size, &part.sha256, |got| on(before + got, total))?;
            before += part.size;
            match part.kind {
                Kind::Zip => unzip(&file, &making)?,
                Kind::Files => {
                    let packed = fs::read(&file).map_err(at(&file))?;
                    let body = patch::open(&packed, 8 << 20)?;
                    write_files(&serde_json::from_slice(&body).map_err(fail)?, &making)?;
                }
            }
            let _ = fs::remove_file(&file);
        }
        fs::rename(&making, &to).map_err(at(&to))?;
    }
    let fill = |text: &str| {
        build.parts.iter().enumerate().fold(text.to_owned(), |t, (i, part)| {
            t.replace(&format!("{{{i}}}"), &format!("kho/{}", name(part)))
        })
    };
    let old = installed(paths, &offer.id);
    let parts: Vec<String> = build.parts.iter().map(name).collect();
    let now = Installed {
        version: offer.version.clone(),
        exe: fill(&build.exe),
        args: build.args.iter().map(|a| fill(a)).collect(),
        disk: parts.iter().map(|p| weigh(&kho.join(p))).sum(),
        parts,
        // Chỉ giữ một bản cũ.
        before: old.filter(|o| o.version != offer.version).map(|o| Box::new(Installed { before: None, ..o })),
        bad: None,
    };
    record(paths, &offer.id, &now).map_err(fail)?;
    sweep(paths);
    Ok(now)
}

/// Gỡ plugin. `data` là xoá luôn đăng nhập và lịch sử của nó.
pub fn remove(paths: &Paths, id: &str, data: bool) -> Res<()> {
    let file = paths.plugin_record(id);
    fs::remove_file(&file).map_err(at(&file))?;
    sweep(paths);
    if data {
        let dir = paths.plugin_data(id);
        if dir.is_dir() {
            fs::remove_dir_all(&dir).map_err(at(&dir))?;
        }
    }
    Ok(())
}

/// Bỏ những phần không bản nào còn dùng. File đang tải dở thì để lại, lần sau tải tiếp.
fn sweep(paths: &Paths) {
    let mut used = HashSet::new();
    for file in fs::read_dir(paths.plugins()).into_iter().flatten().flatten() {
        let id = file.file_name().to_string_lossy().strip_suffix(".json").map(str::to_owned);
        let mut now = id.and_then(|id| installed(paths, &id));
        while let Some(one) = now {
            used.extend(one.parts);
            now = one.before.map(|b| *b);
        }
    }
    for dir in fs::read_dir(paths.plugins().join("kho")).into_iter().flatten().flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        if !used.contains(&name) && !name.ends_with(".dang-tai") {
            let _ = fs::remove_dir_all(dir.path());
        }
    }
}

fn weigh(dir: &Path) -> u64 {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => weigh(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    })
    .sum()
}

/// Tên file phải nằm gọn trong thư mục đích.
fn inside(name: &str) -> bool {
    !name.is_empty() && Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

fn write_files(files: &Files, to: &Path) -> Res<()> {
    for (name, body) in files {
        if !inside(name) {
            return Err(t!("The plugin has an unexpected path: {name}"));
        }
        fs::write(to.join(name), body).map_err(at(&to.join(name)))?;
    }
    Ok(())
}

fn unzip(file: &Path, to: &Path) -> Res<()> {
    let from = std::io::BufReader::new(fs::File::open(file).map_err(at(file))?);
    let mut zip = zip::ZipArchive::new(from).map_err(fail)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(fail)?;
        let name = entry.enclosed_name().ok_or(t!("The package has an unexpected path."))?;
        let path = to.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(at(&path))?;
            continue;
        }
        if let Some(up) = path.parent() {
            fs::create_dir_all(up).map_err(at(up))?;
        }
        // App trên Mac có nhiều đường tắt bên trong; thiếu chúng thì nó không chạy.
        #[cfg(unix)]
        if entry.is_symlink() {
            let mut link = String::new();
            entry.read_to_string(&mut link).map_err(fail)?;
            // Đường tắt không được dẫn ra ngoài thư mục.
            let depth = name.components().count() as i32 - 1;
            let mut level = depth;
            let safe = Path::new(&link).components().all(|c| {
                level += match c {
                    std::path::Component::Normal(_) => 1,
                    std::path::Component::ParentDir => -1,
                    std::path::Component::CurDir => 0,
                    _ => i32::MIN / 2,
                };
                level >= 0
            });
            if !safe {
                return Err(t!("The package has a link that leads outside.").into());
            }
            std::os::unix::fs::symlink(&link, &path).map_err(at(&path))?;
            continue;
        }
        let mut out = fs::File::create(&path).map_err(at(&path))?;
        std::io::copy(&mut entry, &mut out).map_err(at(&path))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode & 0o755 | 0o600));
        }
    }
    Ok(())
}

#[cfg(feature = "pack")]
const MOST_PACKAGE: u64 = 400 << 20;

/// Phía phát hành: thay phần `own:` bằng file kèm bản phát hành rồi ký cả danh sách.
#[cfg(feature = "pack")]
pub fn pack(release: &str, out: &Path, key: &[u8; 32]) -> Res<Shelf> {
    let mut shelf = written();
    shelf.release = release.into();
    for plugin in &mut shelf.plugins {
        for part in plugin.systems.values_mut().flat_map(|b| &mut b.parts) {
            // File đã đưa lên từ trước, ở bản phát hành riêng của plugin: tải về để ghi dấu.
            if part.sha256.is_empty() {
                let body = get(&agent(), &part.from, MOST_PACKAGE, |_| {})?
                    .ok_or_else(|| t!("There is no file at {}", part.from))?;
                (part.sha256, part.size) = (digest(&body), body.len() as u64);
                continue;
            }
            let Some(folder) = part.from.strip_prefix("own:") else { continue };
            let packed = patch::pack(&serde_json::to_vec(&own_files(folder)).map_err(fail)?)?;
            let file = format!("{folder}-{}.goi", plugin.version);
            fs::write(out.join(&file), &packed).map_err(fail)?;
            (part.sha256, part.size, part.from) = (digest(&packed), packed.len() as u64, file);
        }
    }
    fs::write(out.join(SHELF), shelf.sign(key)?).map_err(fail)?;
    Ok(shelf)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;

    fn home(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("x-agents-goi-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Paths::at(dir)
    }

    fn offer(version: &str) -> Offer {
        let part = |from: &str| Part {
            kind: Kind::Files,
            from: from.into(),
            sha256: digest(version.as_bytes()),
            size: 1,
        };
        Offer {
            id: "thu".into(),
            name: "Try".into(),
            summary: String::new(),
            version: version.into(),
            needs: "0.1.0".into(),
            systems: [(
                system().to_owned(),
                Build { parts: vec![part("own:trinh-duyet")], exe: "{0}/a".into(), args: vec!["{0}".into()] },
            )]
            .into(),
            release: String::new(),
        }
    }

    #[test]
    fn installing_keeps_one_old_version_and_drops_the_rest() {
        let paths = home("cai");
        let count = || fs::read_dir(paths.plugins().join("kho")).unwrap().count();
        for (version, kept) in [("1.0.0", 1), ("1.1.0", 2), ("1.2.0", 2)] {
            let now = install(&paths, &offer(version), |_, _| {}).unwrap();
            assert_eq!((now.version.as_str(), count()), (version, kept));
            assert!(paths.plugins().join(&now.args[0]).join("main.js").is_file());
        }
        let now = installed(&paths, "thu").unwrap();
        assert_eq!(now.before.as_ref().unwrap().version, "1.1.0");
        assert!(offer("1.3.0").is_fresher_than(&now) && !offer("1.2.0").is_fresher_than(&now));
        let bad = Installed { bad: Some("1.3.0".into()), ..now };
        assert!(
            !offer("1.3.0").is_fresher_than(&bad),
            "a version that failed before is not installed again automatically"
        );
        fs::create_dir_all(paths.plugin_data("thu")).unwrap();
        remove(&paths, "thu", false).unwrap();
        assert!(count() == 0 && paths.plugin_data("thu").is_dir());
        fs::remove_dir_all(paths.home).unwrap();
    }

    #[test]
    fn a_zip_cannot_write_outside() {
        let paths = home("zip");
        fs::create_dir_all(&paths.home).unwrap();
        let make = |link: &str| {
            let file = paths.home.join("a.zip");
            let mut zip = zip::ZipWriter::new(fs::File::create(&file).unwrap());
            let plain = zip::write::SimpleFileOptions::default();
            zip.start_file("A.app/chay", plain.unix_permissions(0o755)).unwrap();
            zip.write_all(b"#!").unwrap();
            zip.add_symlink("A.app/tat", link, plain).unwrap();
            zip.finish().unwrap();
            let to = paths.home.join("ra");
            let _ = fs::remove_dir_all(&to);
            fs::create_dir_all(&to).unwrap();
            unzip(&file, &to).map(|()| to)
        };
        let to = make("chay").unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(to.join("A.app/tat")).unwrap().permissions().mode() & 0o777, 0o755);
        for bad in ["/etc", "../../etc", "a/../../../x"] {
            assert!(make(bad).is_err(), "{bad}");
        }
        fs::remove_dir_all(paths.home).unwrap();
    }

    #[test]
    fn the_list_in_the_app_covers_every_system() {
        let shelf = built_in();
        let browser = shelf.plugins.iter().find(|p| p.id == BROWSER).unwrap();
        for system in ["mac-arm64", "windows-x64", "linux-x64"] {
            let parts = &browser.systems[system].parts;
            assert!(parts.iter().all(|p| p.sha256.len() == 64 && p.size > 1000), "{system}");
        }
        // Plugin mà CI mới dựng ra thì trong mã nguồn chưa có dấu: không được chào cài.
        assert!(written().plugins.iter().any(|p| p.id == OFFICE && !p.systems.is_empty()));
        assert!(shelf.plugins.iter().any(|p| p.id == OFFICE && p.systems.is_empty()));
        let key = [7; 32];
        let public = ed25519_dalek::SigningKey::from_bytes(&key).verifying_key().to_bytes();
        let sealed = shelf.sign(&key).unwrap();
        assert!(Shelf::open(&sealed, &public).is_ok() && Shelf::open(&sealed, &[9; 32]).is_err());
    }
}
