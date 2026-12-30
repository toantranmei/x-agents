//! App nào đang cài, nặng bao nhiêu, để file ở những đâu, và những file còn sót của app đã gỡ.
//!
//! Trên Mac mỗi app có một mã như `com.hang.app`, và hệ thống đặt tên phần lớn thư mục theo mã đó. Khớp theo mã thì
//! chắc; khớp theo tên thì chỉ nhận khi đúng hoàn toàn và không app nào khác trùng tên. Thư mục dùng chung của cả
//! một hãng thì không đụng vào.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub path: PathBuf,
    pub bytes: u64,
    /// Nằm ngoài thư mục của bạn: máy sẽ hỏi mật khẩu.
    pub admin: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// Mã của app, hoặc tên mục trong Registry.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Trống là app đã gỡ, chỉ còn file sót.
    pub path: Option<PathBuf>,
    pub bytes: u64,
    /// Lần cuối mở, giây Unix. 0 là không biết.
    pub used: u64,
    pub open: bool,
    pub pieces: Vec<Piece>,
    /// Điều cần biết trước khi gỡ.
    #[serde(default)]
    pub note: Option<String>,
    /// Trình gỡ của app sẽ hiện cửa sổ và hỏi trên màn hình máy đó.
    #[serde(default)]
    pub asks: bool,
    /// Windows sẽ hỏi quyền quản trị, trừ khi chủ máy đã cho X Agents gỡ mà không hỏi.
    #[serde(default)]
    pub admin: bool,
}

impl App {
    /// Chương trình ở `exe` là của app này.
    pub fn runs(&self, exe: &std::path::Path) -> bool {
        // App từ Microsoft Store chỉ cho biết thư mục, không cho biết file chạy.
        self.path.as_ref().is_some_and(|p| p == exe || (cfg!(windows) && p.is_dir() && exe.starts_with(p)))
    }

    pub fn total(&self) -> u64 {
        self.bytes + self.pieces.iter().map(|p| p.bytes).sum::<u64>()
    }
}

#[cfg(any(target_os = "macos", all(unix, debug_assertions)))]
mod mac {
    use super::*;
    use crate::disk::{junk, scan};
    use std::collections::{BTreeMap, HashSet};
    use std::path::Path;

    /// Đọc từ `Info.plist` của gói.
    pub struct About {
        pub id: String,
        /// Tên người dùng thấy: tên file.
        pub name: String,
        /// Tên ngắn mà app hay dùng để đặt thư mục, như "Code" của Visual Studio Code.
        pub short: String,
        pub version: String,
    }

    pub fn about(bundle: &Path) -> Option<About> {
        let info = plist::Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
        let info = info.as_dictionary()?;
        let text = |key: &str| info.get(key).and_then(|v| v.as_string()).unwrap_or_default().to_owned();
        let id = text("CFBundleIdentifier");
        let name = bundle.file_stem()?.to_string_lossy().into_owned();
        let short = text("CFBundleName");
        let short = if short.is_empty() { name.clone() } else { short };
        (!id.is_empty()).then(|| About { id, name, short, version: text("CFBundleShortVersionString") })
    }

    /// Các chỗ app để file, tính từ `Library`, và có được khớp theo tên không.
    const PLACES: &[(&str, bool)] = &[
        ("Application Support", true),
        ("Caches", true),
        ("Logs", true),
        ("Preferences", false),
        ("Preferences/ByHost", false),
        ("Saved Application State", false),
        ("HTTPStorages", false),
        ("WebKit", false),
        ("Cookies", false),
        ("LaunchAgents", false),
        ("Application Scripts", false),
        ("Containers", false),
        ("Group Containers", false),
    ];
    const SHARED_PLACES: &[(&str, bool)] = &[
        ("Application Support", true),
        ("Caches", true),
        ("Logs", true),
        ("Preferences", false),
        ("LaunchAgents", false),
        ("LaunchDaemons", false),
        ("PrivilegedHelperTools", false),
    ];

    /// Mã nằm trong tên file: "com.a.b.plist" → "com.a.b", "group.com.a.b" và "TEAM123456.com.a.b" → "com.a.b".
    /// Số thứ hai cho biết đây là chỗ dùng chung, chỉ nhận khi khớp đúng hoàn toàn.
    pub fn key(entry: &str) -> (&str, bool) {
        let mut key = entry;
        for end in [".plist", ".savedState", ".binarycookies"] {
            key = key.strip_suffix(end).unwrap_or(key);
        }
        if let Some(rest) = key.strip_prefix("group.") {
            return (rest, true);
        }
        let team = |t: &str| t.len() == 10 && t.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        match key.split_once('.') {
            Some((first, rest)) if team(first) => (rest, true),
            _ => (key, false),
        }
    }

    /// `long` là `short` hoặc một phần của nó, như "com.a.b.helper" với "com.a.b".
    fn within(long: &str, short: &str) -> bool {
        long.len() >= short.len()
            && long.is_char_boundary(short.len())
            && long[..short.len()].eq_ignore_ascii_case(short)
            && matches!(long.as_bytes().get(short.len()), None | Some(b'.'))
    }

    pub struct Roots<'a> {
        pub apps: Vec<PathBuf>,
        /// `~/Library`.
        pub own: &'a Path,
        /// `/Library`.
        pub shared: &'a Path,
        /// Nơi Homebrew ghi sổ các app nó cài.
        pub casks: Vec<PathBuf>,
    }

    /// Các app mà mỗi mục trong sổ Homebrew trỏ tới. Cài xong, Homebrew để lại một liên kết tới app trong
    /// `Applications`, nên app bị gỡ bằng cách khác thì liên kết đó thành đường cụt.
    fn casks(roots: &[PathBuf]) -> Vec<(String, PathBuf, Vec<PathBuf>)> {
        let mut out = Vec::new();
        for (token, dir) in roots.iter().flat_map(|r| list(r)) {
            let versions = list(&dir).into_iter().filter(|(n, p)| !n.starts_with('.') && p.is_dir());
            let inside = versions.flat_map(|(_, p)| std::fs::read_dir(p).into_iter().flatten().flatten());
            let apps = inside.filter(|e| e.path().extension().is_some_and(|x| x == "app"));
            let targets: Vec<PathBuf> = apps.filter_map(|e| std::fs::read_link(e.path()).ok()).collect();
            if !targets.is_empty() {
                out.push((token, dir, targets));
            }
        }
        out
    }

    fn list(dir: &Path) -> Vec<(String, PathBuf)> {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut all: Vec<_> = all
            .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .collect();
        all.sort();
        all
    }

    pub fn bundles(roots: &[PathBuf]) -> Vec<PathBuf> {
        let is_app = |p: &Path| p.extension().is_some_and(|e| e == "app");
        let mut out = Vec::new();
        for root in roots {
            for (_, path) in list(root) {
                if is_app(&path) {
                    out.push(path);
                } else {
                    // Bộ như Adobe để các app trong một thư mục con.
                    out.extend(list(&path).into_iter().map(|(_, p)| p).filter(|p| is_app(p)));
                }
            }
        }
        out
    }

    /// `known` là mã của mọi app trên máy, kể cả app nằm ngoài `Applications`; trống là không biết chắc, nên không
    /// dám nói file nào là của app đã gỡ.
    pub fn find(roots: &Roots, known: &HashSet<String>, now: u64) -> Vec<App> {
        let installed: Vec<(About, PathBuf)> = bundles(&roots.apps)
            .into_iter()
            .filter_map(|p| Some((about(&p)?, p)))
            // Safari là một phần của macOS dù nằm trong Applications.
            .filter(|(a, _)| a.id != "com.apple.Safari" && !crate::disk::is_us(&a.name))
            .collect();
        let owner = |entry: &str, by_name: bool| -> Option<usize> {
            let (key, shared) = key(entry);
            let ids = installed.iter().enumerate().filter(|(_, (a, _))| {
                if shared { key.eq_ignore_ascii_case(&a.id) } else { within(key, &a.id) }
            });
            // "com.google.Chrome.canary" là của Canary chứ không phải của Chrome.
            if let Some((i, _)) = ids.max_by_key(|(_, (a, _))| a.id.len()) {
                return Some(i);
            }
            let mut named = installed.iter().enumerate().filter(|(_, (a, _))| {
                by_name && (entry.eq_ignore_ascii_case(&a.name) || entry.eq_ignore_ascii_case(&a.short))
            });
            let first = named.next()?;
            named.next().is_none().then_some(first.0)
        };
        let mut pieces: Vec<Vec<(PathBuf, bool)>> = vec![Vec::new(); installed.len()];
        let mut stray: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for (base, places, admin) in [(roots.own, PLACES, false), (roots.shared, SHARED_PLACES, true)] {
            for (place, by_name) in places {
                for (entry, path) in list(&base.join(place)) {
                    if let Some(i) = owner(&entry, *by_name) {
                        pieces[i].push((path, admin));
                    } else if !admin && let Some(id) = orphan(&entry, known) {
                        stray.entry(id).or_default().push(path);
                    }
                }
            }
        }
        let mut lost: Vec<(String, PathBuf)> = Vec::new();
        for (token, dir, targets) in casks(&roots.casks) {
            // Sổ có nhiều app thì chỉ đi theo khi nó hoàn toàn thuộc về một app.
            let owner = installed.iter().position(|(_, p)| targets.iter().all(|t| t == p));
            if let Some(i) = owner {
                pieces[i].push((dir, false));
            } else if targets.iter().all(|t| !t.exists()) {
                lost.push((token, dir));
            }
        }
        let paths: Vec<PathBuf> = (installed.iter().map(|(_, p)| p.clone()))
            .chain(pieces.iter().flatten().map(|(p, _)| p.clone()))
            .chain(stray.values().flatten().cloned())
            .chain(lost.iter().map(|(_, p)| p.clone()))
            .collect();
        let sizes: BTreeMap<PathBuf, (u64, u64)> = weigh(paths);
        let size = |p: &Path| sizes.get(p).copied().unwrap_or_default();
        let mut out: Vec<App> = Vec::new();
        for ((a, path), mine) in installed.into_iter().zip(pieces) {
            let pieces =
                mine.into_iter().map(|(p, admin)| Piece { bytes: size(&p).0, path: p, admin }).collect();
            let bytes = size(&path).0;
            out.push(App {
                id: a.id,
                name: a.name,
                version: a.version,
                path: Some(path),
                bytes,
                used: 0,
                open: false,
                pieces,
                note: None,
                asks: false,
                admin: false,
            });
        }
        for (token, path) in lost {
            out.push(App {
                id: format!("brew:{token}"),
                name: token,
                version: String::new(),
                path: None,
                bytes: 0,
                used: 0,
                open: false,
                pieces: vec![Piece { bytes: size(&path).0, path, admin: false }],
                note: Some(t!("Homebrew still thinks this app is installed").into()),
                asks: false,
                admin: false,
            });
        }
        for (id, paths) in stray {
            // Vừa đổi gần đây thì có thể là của một công cụ dòng lệnh vẫn đang dùng.
            if paths.iter().any(|p| size(p).1 + 30 * 86400 > now) {
                continue;
            }
            let pieces =
                paths.into_iter().map(|p| Piece { bytes: size(&p).0, path: p, admin: false }).collect();
            out.push(App {
                name: id.clone(),
                id,
                version: String::new(),
                path: None,
                bytes: 0,
                used: 0,
                open: false,
                pieces,
                note: None,
                asks: false,
                admin: false,
            });
        }
        out
    }

    /// Mã của app đã gỡ, nếu tên đủ rõ và không còn app nào của cùng hãng.
    fn orphan(entry: &str, known: &HashSet<String>) -> Option<String> {
        let (key, shared) = key(entry);
        let parts: Vec<&str> = key.split('.').collect();
        let domain =
            ["com", "org", "net", "io", "dev", "app", "us", "co", "me", "ai", "ru", "de", "jp", "cn", "vn"];
        let strange = known.is_empty() || shared || parts.len() < 3 || !domain.contains(&parts[0]);
        if strange || parts[1].eq_ignore_ascii_case("apple") || key.contains(' ') {
            return None;
        }
        let maker = format!("{}.{}", parts[0], parts[1]);
        (!known.iter().any(|k| within(k, &maker))).then(|| parts[..3].join("."))
    }

    fn weigh(paths: Vec<PathBuf>) -> BTreeMap<PathBuf, (u64, u64)> {
        let work = std::sync::Mutex::new(paths);
        let out = std::sync::Mutex::new(BTreeMap::new());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    loop {
                        let next = scan::lock(&work).pop();
                        let Some(path) = next else { return };
                        let size = junk::measure(&path);
                        scan::lock(&out).insert(path, size);
                    }
                });
            }
        });
        out.into_inner().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(any(target_os = "macos", all(unix, debug_assertions)))]
pub use mac::*;

/// Mọi app và phần sót lại, nặng nhất đứng đầu.
#[cfg(target_os = "macos")]
pub fn all(home: &std::path::Path, now: u64) -> Vec<App> {
    use std::collections::HashSet;
    use std::process::Command;
    let own = home.join("Library");
    let folders = vec![PathBuf::from("/Applications"), home.join("Applications")];
    let casks = ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"].map(PathBuf::from).into();
    let roots = Roots { apps: folders, own: &own, shared: std::path::Path::new("/Library"), casks };
    // Spotlight biết mọi app trên máy, kể cả cái nằm trong Downloads.
    let ask = |args: &[&str]| {
        let out = Command::new("/usr/bin/mdfind").args(args).output().ok().filter(|o| o.status.success());
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    let said = ask(&["kMDItemContentType == 'com.apple.application-bundle'"]);
    let mut known: HashSet<String> =
        said.lines().filter_map(|p| about(std::path::Path::new(p))).map(|a| a.id).collect();
    // Spotlight bị tắt thì danh sách thiếu: thà không báo gì còn hơn báo nhầm.
    if known.len() < 20 {
        known.clear();
    }
    let mut out = find(&roots, &known, now);
    for app in &mut out {
        app.used = app.path.as_deref().map_or(0, crate::os::last_used);
    }
    finish(out)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn all(home: &std::path::Path, now: u64) -> Vec<App> {
    let _ = (home, now);
    // Bản đang phát triển xem thử được một thư mục giả giống máy Mac.
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("X_AGENTS_THU_APP").map(PathBuf::from) {
        let (own, shared) = (root.join("nha/Library"), root.join("Library"));
        let casks = vec![root.join("Caskroom")];
        let roots = Roots { apps: vec![root.join("Applications")], own: &own, shared: &shared, casks };
        return finish(find(&roots, &std::iter::once("com.x.Y".to_owned()).collect(), now));
    }
    // Linux đã có trình quản lý gói lo việc này.
    finish(Vec::new())
}

fn finish(mut all: Vec<App>) -> Vec<App> {
    let open = super::running::list();
    for app in &mut all {
        app.open = open.iter().any(|o| app.runs(&o.path));
    }
    // Sổ của Homebrew nhẹ tênh, nhưng còn nó thì không cài lại app được.
    all.retain(|a| a.path.is_some() || a.note.is_some() || a.total() >= super::MB);
    all.sort_by_key(|a| std::cmp::Reverse(a.total()));
    all
}

/// Windows ghi sẵn danh sách app trong Registry. File sót chỉ nhận khi thư mục trùng đúng tên app.
#[cfg(windows)]
pub fn all(home: &std::path::Path, _: u64) -> Vec<App> {
    use super::junk;
    use crate::os;
    let mut out: Vec<App> = Vec::new();
    for one in os::installed() {
        let folder = one.folder.as_deref().filter(|f| f.is_dir());
        let bytes = if one.bytes > 0 { one.bytes } else { folder.map_or(0, |f| junk::measure(f).0) };
        let mut pieces = Vec::new();
        for root in ["AppData/Local", "AppData/Roaming", "AppData/LocalLow"] {
            let names = [Some(one.name.clone()), one.maker.as_ref().map(|m| format!("{m}/{}", one.name))];
            for path in names.into_iter().flatten().map(|n| os::slashed(&home.join(root).join(n))) {
                let inside = folder.is_some_and(|f| os::slashed(f).starts_with(&path));
                if path.is_dir() && !inside {
                    pieces.push(Piece { bytes: junk::measure(&path).0, path, admin: false });
                }
            }
        }
        if out.iter().any(|a| a.name == one.name && a.version == one.version) || crate::disk::is_us(&one.name)
        {
            continue;
        }
        // Không rõ nằm đâu thì vẫn cần một tên riêng, để chọn app này không kéo theo app khác.
        let asks = !os::uninstall::is_silent(&one);
        let admin = !asks && os::uninstall::needs_admin(&one.key);
        let path = one.icon.or(one.folder).map(|p| os::slashed(&p));
        let path = path.unwrap_or_else(|| PathBuf::from(format!("/x-agents:app-{}", one.key)));
        let steam = one.key.contains("Steam App ");
        out.push(App {
            id: one.key,
            name: one.name,
            version: one.version,
            path: Some(path),
            bytes,
            used: 0,
            open: false,
            pieces,
            note: steam.then(|| {
                t!("Steam closes and reopens; the whole game folder goes, with any mods or saves kept in it")
                    .into()
            }),
            asks,
            admin,
        });
    }
    for one in os::store::list().unwrap_or_default() {
        if crate::disk::is_us(&one.name) {
            continue;
        }
        let data = os::slashed(&home.join("AppData/Local/Packages").join(&one.family));
        let code = one.folder.as_deref().map_or(0, |f| junk::measure(f).0);
        out.push(App {
            path: Some(
                one.folder.map_or_else(
                    || PathBuf::from(format!("/x-agents:app-{}", one.full)),
                    |f| os::slashed(&f),
                ),
            ),
            id: format!("s:{}", one.full),
            name: one.name,
            version: one.version,
            bytes: code + junk::measure(&data).0,
            used: 0,
            open: false,
            pieces: Vec::new(),
            note: Some(
                t!("from the Microsoft Store: Windows deletes the app's data directly, \
             without the Trash")
                .into(),
            ),
            asks: false,
            admin: false,
        });
    }
    finish(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    #[test]
    fn every_piece_goes_to_the_right_app() {
        let dir = std::env::temp_dir().join(format!("x-agents-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (own, shared) = (dir.join("nha/Library"), dir.join("Library"));
        let put = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![1; 1_200_000]).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
                .unwrap();
        };
        let app = |name: &str, id: &str, short: &str| {
            let to = dir.join("Applications").join(format!("{name}.app/Contents"));
            put(to.join("MacOS/x"));
            std::fs::write(to.join("Info.plist"), format!(r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleName</key><string>{short}</string><key>CFBundleShortVersionString</key><string>1.2</string></dict></plist>"#)).unwrap();
        };
        app("Google Chrome", "com.google.Chrome", "Chrome");
        app("Google Chrome Canary", "com.google.Chrome.canary", "Chrome Canary");
        app("Visual Studio Code", "com.microsoft.VSCode", "Code");
        let mine = [
            "Preferences/com.google.Chrome.plist",
            "Preferences/com.google.Chrome.canary.plist",
            "Application Support/Code/a",
            "Caches/com.microsoft.VSCode.ShipIt/a",
            "Group Containers/UBF8T346G9.com.microsoft.VSCode/a",
        ];
        // Của cả hãng, của app khác, của Apple, hoặc không đủ rõ: không thuộc về ai.
        let nobody = [
            "Application Support/Google/a",
            "Application Support/Codex/a",
            "Group Containers/UBF8T346G9.Office/a",
            "Preferences/com.apple.finder.plist",
            "Preferences/com.google.ChromeX.plist",
            "Caches/com.microsoft.Word/a",
        ];
        let gone = ["Caches/com.cu.App/a", "Preferences/com.cu.App.plist"];
        mine.iter().chain(&nobody).chain(&gone).for_each(|p| put(own.join(p)));
        put(shared.join("LaunchDaemons/com.microsoft.VSCode.helper.plist"));
        let cask = |token: &str, app: &str| {
            let to = dir.join("Caskroom").join(token);
            std::fs::create_dir_all(to.join(".metadata/1.2")).unwrap();
            std::fs::create_dir_all(to.join("1.2")).unwrap();
            let link = to.join("1.2").join(app);
            std::os::unix::fs::symlink(dir.join("Applications").join(app), link).unwrap();
        };
        cask("visual-studio-code", "Visual Studio Code.app");
        cask("da-go", "Da Go.app");
        let casks = vec![dir.join("Caskroom")];
        let roots = Roots { apps: vec![dir.join("Applications")], own: &own, shared: &shared, casks };
        let known: HashSet<String> = ["com.google.Chrome", "com.microsoft.VSCode"].map(String::from).into();
        let all = find(&roots, &known, 1_000_000 + 60 * 86400);
        let of = |id: &str| {
            let app = all.iter().find(|a| a.id == id).unwrap_or_else(|| panic!("{id}: {all:#?}"));
            let mut out: Vec<String> = app
                .pieces
                .iter()
                .map(|p| {
                    let own = if p.path.starts_with(&own) { &own } else { &dir };
                    p.path.strip_prefix(if p.admin { &shared } else { own }).unwrap().display().to_string()
                })
                .collect();
            out.sort();
            out
        };
        assert_eq!(of("com.google.Chrome"), ["Preferences/com.google.Chrome.plist"]);
        assert_eq!(of("com.google.Chrome.canary"), ["Preferences/com.google.Chrome.canary.plist"]);
        assert_eq!(
            of("com.microsoft.VSCode"),
            [
                "Application Support/Code",
                "Caches/com.microsoft.VSCode.ShipIt",
                "Caskroom/visual-studio-code",
                "Group Containers/UBF8T346G9.com.microsoft.VSCode",
                "LaunchDaemons/com.microsoft.VSCode.helper.plist"
            ]
        );
        assert_eq!(of("com.cu.App"), ["Caches/com.cu.App", "Preferences/com.cu.App.plist"]);
        assert_eq!(of("brew:da-go"), ["Caskroom/da-go"]);
        assert_eq!(all.len(), 5, "{all:#?}");
        // Không có danh sách đầy đủ, hoặc file còn mới, thì không nói gì là file sót.
        assert_eq!(find(&roots, &HashSet::new(), 1_000_000 + 60 * 86400).len(), 4);
        assert_eq!(find(&roots, &known, 1_000_000 + 86400).len(), 4);
        assert!(Path::new(&dir).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
