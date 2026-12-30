//! Rác của cả máy: kho tạm của app, kho tải về của công cụ lập trình, nhật ký, Thùng rác, bộ cài cũ.
//!
//! Chỉ kể những chỗ mà chính app coi là tạm. Thứ nào mất là tiếc (model AI, bản sao lưu iPhone…) thì vẫn cho xoá,
//! nhưng không chọn sẵn và nói rõ sẽ mất gì.

use super::running::Open;
use super::scan::{self, Node};
use super::{Group, Junk, MB};
use crate::{git, os};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

const DAY: u64 = 86400;

/// Tra cỡ của một thư mục theo đường dẫn mà không phải dò cả danh sách.
struct Tree<'a> {
    nodes: &'a [Node],
    root: &'a Path,
    start: Vec<u32>,
    kids: Vec<u32>,
}

impl<'a> Tree<'a> {
    fn new(nodes: &'a [Node], root: &'a Path) -> Self {
        let mut start = vec![0u32; nodes.len() + 1];
        nodes.iter().skip(1).for_each(|n| start[n.parent as usize + 1] += 1);
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut next = start.clone();
        let mut kids = vec![0u32; nodes.len().saturating_sub(1)];
        for (id, n) in (0u32..).zip(nodes).skip(1) {
            let at = &mut next[n.parent as usize];
            kids[*at as usize] = id;
            *at += 1;
        }
        Self { nodes, root, start, kids }
    }

    fn kids(&self, id: u32) -> impl Iterator<Item = (u32, &'a Node)> {
        let (from, to) = (self.start[id as usize] as usize, self.start[id as usize + 1] as usize);
        self.kids[from..to].iter().map(|&k| (k, &self.nodes[k as usize]))
    }

    fn find(&self, path: &Path) -> Option<(u32, &'a Node)> {
        let mut at = 0;
        for part in path.strip_prefix(self.root).ok()?.iter() {
            let part = part.to_string_lossy();
            at = self.kids(at).find(|(_, n)| *n.name == *part)?.0;
        }
        Some((at, &self.nodes[at as usize]))
    }
}

/// Một chỗ cố định: tên, đường dẫn từ thư mục nhà, nhóm, và điều cần biết (`""` là cứ dọn).
type Fixed = (&'static str, &'static str, Group, &'static str);

use Group::*;

const BY_HAND: &str = "!";
fn everywhere() -> Vec<Fixed> {
    vec![
        ("npm", ".npm/_cacache", Tools, ""),
        ("npx", ".npm/_npx", Tools, ""),
        (t!("Cargo, downloaded packages"), ".cargo/registry/cache", Tools, ""),
        (t!("Cargo, unpacked sources"), ".cargo/registry/src", Tools, ""),
        (t!("Cargo, git sources"), ".cargo/git/checkouts", Tools, ""),
        ("Gradle", ".gradle/caches", Tools, ""),
        ("Bun", ".bun/install/cache", Tools, ""),
        (t!("Go, downloaded modules"), "go/pkg/mod", Tools, ""),
        ("NuGet", ".nuget/packages", Tools, ""),
        (
            "Maven",
            ".m2/repository",
            Tools,
            t!("may hold packages you installed yourself, which cannot be downloaded again"),
        ),
        ("Dart", ".pub-cache/hosted", Tools, ""),
        (t!("Ollama models"), ".ollama/models", Models, t!("must be downloaded again once deleted")),
        (t!("LM Studio models"), ".lmstudio/models", Models, t!("must be downloaded again once deleted")),
        (
            t!("Hugging Face models"),
            ".cache/huggingface",
            Models,
            t!("must be downloaded again once deleted"),
        ),
        (t!("PyTorch models"), ".cache/torch", Models, t!("must be downloaded again once deleted")),
        (
            t!("Android virtual devices"),
            ".android/avd",
            Models,
            t!("loses the apps and data in the virtual device"),
        ),
    ]
}
const UNIX: &[Fixed] = &[
    ("uv", ".cache/uv", Tools, ""),
    ("Yarn", ".cache/yarn", Tools, ""),
    ("pip", ".cache/pip", Tools, ""),
    ("Puppeteer", ".cache/puppeteer", Tools, ""),
    ("pre-commit", ".cache/pre-commit", Tools, ""),
];
fn mac() -> Vec<Fixed> {
    vec![
        ("pnpm", "Library/pnpm/store", Tools, ""),
        (t!("Xcode, builds"), "Library/Developer/Xcode/DerivedData", Tools, ""),
        (t!("Xcode, iPhone symbols"), "Library/Developer/Xcode/iOS DeviceSupport", Tools, ""),
        (
            t!("Xcode, archives"),
            "Library/Developer/Xcode/Archives",
            Models,
            t!("needed to read crash reports of released apps"),
        ),
        (t!("iPhone simulators, caches"), "Library/Developer/CoreSimulator/Caches", Tools, ""),
        (
            t!("Docker, virtual disk"),
            "Library/Containers/com.docker.docker/Data/vms",
            Models,
            t!("!the virtual disk with everything in Docker; it shrinks after you clean the \
         Docker items"),
        ),
        (t!("iPhone updates"), "Library/iTunes/iPhone Software Updates", Installers, ""),
    ]
}
fn windows() -> Vec<Fixed> {
    vec![
        ("npm", "AppData/Local/npm-cache", Tools, ""),
        ("pnpm", "AppData/Local/pnpm/store", Tools, ""),
        (t!("pnpm, cache"), "AppData/Local/pnpm-cache", Tools, ""),
        ("Yarn", "AppData/Local/Yarn/Cache", Tools, ""),
        ("pip", "AppData/Local/pip/cache", Tools, ""),
        ("uv", "AppData/Local/uv/cache", Tools, ""),
        ("Go", "AppData/Local/go-build", Tools, ""),
        (t!("NuGet, cache"), "AppData/Local/NuGet/v3-cache", Tools, ""),
        (t!("Playwright browsers"), "AppData/Local/ms-playwright", Tools, ""),
        (t!("Graphics card caches"), "AppData/Local/D3DSCache", Apps, ""),
        (t!("App crash dumps"), "AppData/Local/CrashDumps", Logs, ""),
        (
            "Docker",
            "AppData/Local/Docker/wsl",
            Models,
            t!("!the virtual disk with everything in Docker; it shrinks after you clean the \
         Docker items"),
        ),
    ]
}
const LINUX: &[Fixed] = &[("pnpm", ".local/share/pnpm/store", Tools, "")];

/// Thư mục con trong kho tạm chung mà thật ra là của công cụ lập trình.
fn tools() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Homebrew", "Homebrew"),
        ("Yarn", "Yarn"),
        ("pip", "pip"),
        ("go-build", "Go"),
        ("ms-playwright", t!("Playwright browsers")),
        ("CocoaPods", "CocoaPods"),
        ("node-gyp", "node-gyp"),
        ("typescript", "TypeScript"),
        ("electron", "Electron"),
        ("deno", "Deno"),
        ("composer", "Composer"),
        ("JetBrains", "JetBrains"),
    ]
}

/// Tên mà mọi app viết bằng Chromium hay Electron đặt cho kho tạm của mình.
const CHROMIUM: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "ShaderCache",
    "GrShaderCache",
    "GraphiteDawnCache",
    "CachedData",
    "CachedExtensionVSIXs",
    "component_crx_cache",
    "extensions_crx_cache",
];

fn fixed() -> impl Iterator<Item = Fixed> {
    let own = if cfg!(target_os = "macos") {
        mac()
    } else if cfg!(windows) {
        windows()
    } else {
        LINUX.to_vec()
    };
    let unix = if cfg!(unix) { UNIX } else { &[] };
    own.into_iter().chain(unix.iter().copied()).chain(everywhere())
}

fn make(group: Group, name: String, path: PathBuf, node: &Node, about: &str) -> Junk {
    let kept = about.strip_prefix(BY_HAND).map(str::to_owned);
    let note = (kept.is_none() && !about.is_empty()).then(|| about.to_owned());
    let paths = if kept.is_none() { vec![path.clone()] } else { Vec::new() };
    Junk { group, name, path, paths, bytes: node.bytes, touched: node.touched, note, kept, open: None }
}

impl Junk {
    /// Dọn thoải mái: app tự tạo lại, không có gì phải cân nhắc, và không ai đang dùng.
    pub fn is_ready(&self) -> bool {
        let clear = self.note.is_none() && self.kept.is_none() && self.open.is_none();
        self.group.is_safe() && clear && !self.paths.is_empty()
    }
}

/// Nặng nhất đứng đầu trong từng nhóm.
pub fn find(nodes: &[Node], root: &Path, home: &Path, apps: &[Open], now: u64) -> Vec<Junk> {
    let tree = Tree::new(nodes, root);
    let at = |rel: &str| os::slashed(&home.join(rel));
    let mut out: Vec<Junk> = Vec::new();
    for (name, rel, group, about) in fixed() {
        if let Some((_, node)) = tree.find(&at(rel)) {
            out.push(make(group, name.into(), at(rel), node, about));
        }
    }
    let shared = if cfg!(target_os = "macos") { "Library/Caches" } else { ".cache" };
    if cfg!(unix)
        && let Some((id, _)) = tree.find(&at(shared))
    {
        for (_, node) in tree.kids(id) {
            let path = at(shared).join(&*node.name);
            // Kho của hệ thống: macOS không cho đụng, hoặc đụng vào là phải đồng bộ lại từ đầu.
            let system = ["com.apple.", "CloudKit", "FamilyCircle", "GeoServices"];
            if system.iter().any(|s| node.name.starts_with(s))
                || out.iter().any(|j| j.path.starts_with(&path))
            {
                continue;
            }
            let tool = tools().into_iter().find(|(dir, _)| *dir == &*node.name);
            let (group, name) = tool.map_or_else(|| (Apps, app_name(&node.name)), |(_, n)| (Tools, n.into()));
            out.push(make(group, name, path, node, ""));
        }
    }
    if cfg!(target_os = "macos")
        && let Some((id, _)) = tree.find(&at("Library/Containers"))
    {
        for (_, node) in tree.kids(id).filter(|(_, n)| !n.name.starts_with("com.apple.")) {
            let path = at("Library/Containers").join(&*node.name).join("Data/Library/Caches");
            if let Some((_, inner)) = tree.find(&path) {
                out.push(make(Apps, app_name(&node.name), path, inner, ""));
            }
        }
    }
    out.extend(chromium(&tree, home));
    let logs = if cfg!(target_os = "macos") { Some(at("Library/Logs")) } else { None };
    if let Some((path, (id, node))) = logs.and_then(|p| Some((p.clone(), tree.find(&p)?))) {
        let mut all = make(Logs, t!("App logs").into(), path.clone(), node, "");
        // Giữ thư mục mẹ, chỉ bỏ bên trong.
        all.paths = tree.kids(id).map(|(_, n)| path.join(&*n.name)).collect();
        out.push(all);
    }
    if cfg!(windows) {
        out.extend(old_temp(&at("AppData/Local/Temp"), &tree, now));
    }
    for j in out.iter_mut().filter(|j| matches!(j.group, Apps | Tools)) {
        j.note = j.note.take().or_else(|| precious(&j.path).map(str::to_owned));
        if let Some(app) = holder(&j.path, apps) {
            (j.open, j.kept) = (Some(app.name.clone()), None);
        } else if j.kept.is_some() {
            // Có dấu đang mở mà không rõ là app nào, nên không đóng giúp được: chỉ cho xem.
            j.paths.clear();
        }
    }
    out.extend(system(&tree));
    out.extend(backups(&tree, &at("Library/Application Support/MobileSync/Backup")));
    out.extend(installers(&at("Downloads"), now));
    out.extend(trash(home));
    out.retain(|j| j.bytes >= MB);
    out.sort_by_key(|j| (j.group, std::cmp::Reverse(j.bytes)));
    out
}

/// App đang giữ thư mục này.
pub fn holder<'a>(path: &Path, apps: &'a [Open]) -> Option<&'a Open> {
    let names: Vec<String> = path.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    // Hai phần cuối, vì "Google/Chrome" mới là tên đầy đủ; và mã app nằm giữa đường dẫn của app trong hộp cát.
    let last = names.last().cloned().unwrap_or_default();
    let two = names[names.len().saturating_sub(2)..].join(" ");
    let boxed = names.iter().position(|n| n == "Containers").and_then(|i| names.get(i + 1)).cloned();
    let maker =
        (last == "JetBrains").then_some(["idea", "webstorm", "pycharm", "goland", "clion", "rustrover"]);
    apps.iter().find(|a| {
        a.owns(&last)
            || a.owns(&two)
            || boxed.as_deref().is_some_and(|b| a.owns(b))
            || maker.iter().flatten().any(|m| a.name.to_lowercase().starts_with(m))
    })
}

/// Vài app cất thứ đáng tiếc ngay trong kho tạm. Không chọn sẵn, và nói rõ sẽ mất gì.
pub fn precious(path: &Path) -> Option<&'static str> {
    fn list() -> Vec<(&'static [&'static str], &'static str)> {
        vec![
            (
                &["spotify", "tidal", "deezer", "netflix"],
                t!("may lose music and movies downloaded for offline use"),
            ),
            (
                &["telegram", "whatsapp", "signal", "viber", "zalo"],
                t!("may lose photos and videos downloaded in chats"),
            ),
            (&["raycast", "maccy", "pasteapp", "wiheads", "alfred"], t!("may lose the clipboard history")),
            (&["jetbrains", "androidstudio"], t!("loses Local History (older edits) and has to index again")),
            (
                &["dropbox", "onedrive", "googledrive", "drivefs"],
                t!("may hold files that are not synced yet"),
            ),
            (&["1password", "bitwarden", "keepass"], t!("belongs to a password manager")),
        ]
    }
    let text: String =
        path.to_string_lossy().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    list().iter().find(|(names, _)| names.iter().any(|n| text.contains(n))).map(|(_, why)| *why)
}

/// Kho tạm và nhật ký dùng chung cả máy. Xoá phải có mật khẩu quản trị.
#[cfg(not(windows))]
fn system(tree: &Tree) -> Vec<Junk> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let places = [("/Library/Caches", t!("Shared app caches")), ("/Library/Logs", t!("Shared logs"))];
    let mut out: Vec<Junk> = Vec::new();
    for (dir, name) in places {
        let Some((id, node)) = tree.find(Path::new(dir)) else { continue };
        let mut all =
            make(System, name.into(), dir.into(), node, t!("the system will ask for your password"));
        let mine = || tree.kids(id).filter(|(_, n)| !n.name.starts_with("com.apple."));
        all.paths = mine().map(|(_, n)| Path::new(dir).join(&*n.name)).collect();
        all.bytes = mine().map(|(_, n)| n.bytes).sum();
        out.push(all);
    }
    // macOS tự nén nhật ký cũ; bản đang ghi thì không đụng.
    let logs = std::fs::read_dir("/private/var/log").into_iter().flatten().flatten();
    let old = logs.filter(|e| e.path().extension().is_some_and(|x| x == "gz" || x == "bz2"));
    let old: Vec<(PathBuf, u64)> =
        old.filter_map(|e| Some((e.path(), os::weigh_file(&e.metadata().ok()?)))).collect();
    out.push(Junk {
        group: System,
        name: t!("Old macOS logs").into(),
        path: "/private/var/log".into(),
        bytes: old.iter().map(|(_, b)| b).sum(),
        paths: old.into_iter().map(|(p, _)| p).collect(),
        touched: 0,
        note: Some(t!("the system will ask for your password").into()),
        kept: None,
        open: None,
    });
    out.retain(|j| !j.paths.is_empty());
    out
}

#[cfg(windows)]
fn system(tree: &Tree) -> Vec<Junk> {
    let root = os::slashed(Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into())));
    let names = [
        ("tam", t!("Windows temporary files")),
        ("cap-nhat", t!("Installed Windows updates")),
        ("bao-loi", t!("System crash dumps")),
        ("nhat-ky", t!("Windows setup logs")),
    ];
    let of = |(key, name): (&str, &str)| {
        let (_, places) = os::SYSTEM.iter().find(|(k, _)| *k == key)?;
        let bytes = places.iter().map(|p| root.join(p)).map(|p| {
            // Tên thư mục trong cây giữ đúng chữ hoa thường, còn ở đây thì chưa chắc.
            tree.find(&p).map_or_else(|| measure(&p).0, |(_, n)| n.bytes)
        });
        let act = PathBuf::from(format!("/x-agents:win-{key}"));
        Some(Junk {
            group: System,
            name: name.into(),
            path: root.join(places[0]),
            paths: vec![act],
            bytes: bytes.sum(),
            touched: 0,
            note: Some(t!("Windows will ask for administrator rights").into()),
            kept: None,
            open: None,
        })
    };
    let mut out: Vec<Junk> = names.into_iter().filter_map(of).collect();
    let old = os::slashed(&root.parent().unwrap_or(&root).join("Windows.old"));
    if old.is_dir() {
        let (bytes, touched) = tree.find(&old).map_or_else(|| measure(&old), |(_, n)| (n.bytes, n.touched));
        out.push(Junk {
            group: System,
            name: t!("Previous Windows version").into(),
            path: old,
            paths: vec![PathBuf::from(format!("/x-agents:win-{}", os::OLD_WINDOWS))],
            // Phần lớn thư mục này không cho đọc nên số thật có thể lớn hơn.
            bytes: bytes.max(MB),
            touched,
            note: Some(t!("you cannot go back to the old Windows afterwards; may take a few minutes").into()),
            kept: None,
            open: None,
        });
    }
    out
}

/// "com.spotify.client" thì khó đọc: lấy phần giữa.
pub fn app_name(id: &str) -> String {
    let parts: Vec<&str> = id.split('.').collect();
    let known = ["com", "org", "net", "io", "dev", "app", "us", "co", "me", "ai", "md"];
    let name = match parts[..] {
        [first, maker, last, ..] if known.contains(&first) => {
            if matches!(last, "client" | "app" | "desktop" | "mac" | "macos") { maker } else { last }
        }
        [first, last] if known.contains(&first) => last,
        _ => id,
    };
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// Kho tạm nằm lẫn trong dữ liệu của app: Chrome, Slack, VS Code, Cursor, Discord…
fn chromium(tree: &Tree, home: &Path) -> Vec<Junk> {
    let roots: &[&str] = if cfg!(target_os = "macos") {
        &["Library/Application Support"]
    } else if cfg!(windows) {
        &["AppData/Local", "AppData/Roaming"]
    } else {
        &[".config"]
    };
    let mut out: BTreeMap<PathBuf, Junk> = BTreeMap::new();
    for root in roots {
        let root = os::slashed(&home.join(root));
        let Some((id, _)) = tree.find(&root) else { continue };
        let mut open = vec![(id, root.clone(), 0)];
        while let Some((id, path, deep)) = open.pop() {
            let names: Vec<&str> = tree.kids(id).map(|(_, n)| &*n.name).collect();
            // Một cái tên "Cache" chưa nói lên gì. Có đủ bộ của Chromium đứng cạnh mới tin.
            let sure = names.iter().filter(|n| CHROMIUM.contains(n)).count() >= 2;
            for (kid, node) in tree.kids(id) {
                let here = path.join(&*node.name);
                if sure && CHROMIUM.contains(&&*node.name) {
                    let rel = here.strip_prefix(&root).unwrap_or(&here).to_path_buf();
                    let mut line = rel.iter().map(|p| p.to_string_lossy().into_owned());
                    let mut app = line.next().unwrap_or_default();
                    // Hãng đứng trước tên app.
                    if ["Google", "Microsoft", "BraveSoftware", "Mozilla", "Packages"].contains(&app.as_str())
                    {
                        app = format!("{app} {}", line.next().unwrap_or_default());
                    }
                    let own = root.join(app.replacen(' ', "/", usize::from(!root.join(&app).is_dir())));
                    let entry = out.entry(own.clone()).or_insert_with(|| Junk {
                        group: Apps,
                        name: app,
                        path: own.clone(),
                        paths: Vec::new(),
                        bytes: 0,
                        touched: 0,
                        note: None,
                        kept: is_open(&own).then(|| still_open().into()),
                        open: None,
                    });
                    entry.bytes += node.bytes;
                    entry.touched = entry.touched.max(node.touched);
                    entry.paths.push(here);
                } else if deep < 5 && !node.package {
                    open.push((kid, here, deep + 1));
                }
            }
        }
    }
    out.into_values().collect()
}

pub fn still_open() -> &'static str {
    t!("the app is open; close it and scan again")
}

/// App viết bằng Chromium để lại dấu này trong lúc chạy.
pub fn is_open(app: &Path) -> bool {
    let holds = |dir: &Path| {
        if cfg!(windows) {
            return dir.join("lockfile").exists();
        }
        // Liên kết trỏ tới "tên-máy-mã tiến trình". App sập thì dấu còn lại, nên phải hỏi xem còn chạy không.
        let Ok(to) = std::fs::read_link(dir.join("SingletonLock")) else { return false };
        let id = to.to_string_lossy().rsplit('-').next().and_then(|id| id.parse().ok());
        id.is_some_and(os::is_alive)
    };
    holds(app) || std::fs::read_dir(app).into_iter().flatten().flatten().any(|e| holds(&e.path()))
}

/// File tạm cũ hơn hai ngày: cái mới hơn có thể đang được dùng.
fn old_temp(dir: &Path, tree: &Tree, now: u64) -> Option<Junk> {
    let (id, node) = tree.find(dir)?;
    let mut all = make(Apps, t!("Windows temporary files").into(), dir.to_owned(), node, "");
    (all.bytes, all.paths) = (0, Vec::new());
    let sizes: BTreeMap<&str, u64> = tree.kids(id).map(|(_, n)| (&*n.name, n.bytes)).collect();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if git::touched(&meta) + 2 * DAY > now || meta.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        all.bytes += if meta.is_dir() {
            sizes.get(&*name.to_string_lossy()).copied().unwrap_or(0)
        } else {
            os::weigh_file(&meta)
        };
        all.paths.push(dir.join(name));
    }
    Some(all)
}

fn backups(tree: &Tree, dir: &Path) -> Vec<Junk> {
    let Some((id, _)) = tree.find(dir) else { return Vec::new() };
    let about = t!("iPhone and iPad backups; goes to the Trash");
    tree.kids(id)
        .map(|(_, n)| {
            make(
                Backups,
                t!("Backup of {}", n.name.chars().take(8).collect::<String>()),
                dir.join(&*n.name),
                n,
                about,
            )
        })
        .collect()
}

/// Bộ cài đã tải về hơn một tuần, thường là cài xong rồi quên.
fn installers(dir: &Path, now: u64) -> Vec<Junk> {
    let ends: &[&str] = if cfg!(windows) {
        &["msi", "msix", "iso"]
    } else {
        &["dmg", "pkg", "xip", "ipsw", "iso", "deb", "rpm", "appimage"]
    };
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            let name = e.file_name().to_string_lossy().into_owned();
            let small = name.to_lowercase();
            let end = small.rsplit('.').next()?;
            let setup = end == "exe" && (small.contains("setup") || small.contains("install"));
            let touched = git::touched(&meta);
            let old = touched + 7 * DAY < now;
            (old && (ends.contains(&end) || setup)).then(|| Junk {
                group: Installers,
                name,
                path: dir.join(e.file_name()),
                paths: vec![dir.join(e.file_name())],
                bytes: os::weigh_file(&meta),
                touched,
                note: Some(t!("goes to the Trash").into()),
                kept: None,
                open: None,
            })
        })
        .collect()
}

/// Những gì đang nằm trong Thùng rác. Xoá là hết đường lấy lại nên không chọn sẵn.
pub fn trash(home: &Path) -> Option<Junk> {
    let (path, paths, bytes) = os::trash(home)?;
    Some(Junk {
        group: Trash,
        name: t!("Trash").into(),
        path,
        paths,
        bytes,
        touched: 0,
        note: Some(t!("cannot be recovered afterwards").into()),
        kept: None,
        open: None,
    })
}

/// Cỡ của mọi thứ trong một thư mục và lần cuối có file đổi, không đi theo liên kết.
pub fn measure(path: &Path) -> (u64, u64) {
    let Ok(meta) = path.symlink_metadata() else { return (0, 0) };
    if !meta.is_dir() {
        return (os::weigh_file(&meta), git::touched(&meta));
    }
    let one = scan::Scan::new(path.to_owned(), None);
    one.run(2);
    one.look(|nodes, _| (nodes[0].bytes, nodes[0].touched)).unwrap_or_default()
}

#[cfg(unix)]
pub fn weight(path: &Path) -> u64 {
    measure(path).0
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn finds_only_what_apps_call_temporary() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("x-agents-rac-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let home = os::real(&dir).unwrap();
        let put = |rel: &str| {
            let path = home.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![1; 2_000_000]).unwrap();
        };
        for rel in [
            ".cache/org.a.Doc/x",
            ".cache/huggingface/m",
            ".config/Slack/Cache/a",
            ".config/Slack/Code Cache/a",
            ".config/Slack/Local Storage/a",
            // Một mình chữ "Cache" thì chưa đủ để tin.
            ".config/Rieng/Cache/a",
            "Downloads/a.dmg",
            "Downloads/anh.jpg",
        ] {
            put(rel);
        }
        let scan = scan::Scan::new(home.clone(), None);
        assert!(scan.run(2));
        let look = |later: u64| {
            scan.look(|nodes, _| find(nodes, &home, &home, &[], crate::status::now() + later)).unwrap()
        };
        let all = look(30 * DAY);
        let has = |rel: &str| all.iter().any(|j| j.paths.contains(&home.join(rel)));
        assert!(has(".cache/org.a.Doc") && has(".config/Slack/Cache") && has(".config/Slack/Code Cache"));
        assert!(has("Downloads/a.dmg") && !has("Downloads/anh.jpg"));
        assert!(!has(".config/Rieng/Cache") && !has(".config/Slack/Local Storage") && !has(".config/Slack"));
        let model = all.iter().find(|j| j.group == Group::Models).unwrap();
        assert!(model.note.is_some() && !model.group.is_safe());
        assert!(!look(0).iter().any(|j| j.group == Group::Installers), "vừa tải thì chưa kể");
        // App đang mở: chỉ cho xem.
        std::os::unix::fs::symlink(
            format!("may-{}", std::process::id()),
            home.join(".config/Slack/SingletonLock"),
        )
        .unwrap();
        let slack = look(0).into_iter().find(|j| j.name == "Slack").unwrap();
        assert!(slack.paths.is_empty() && slack.kept.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_read_like_names() {
        for (id, name) in [
            ("com.spotify.client", "Spotify"),
            ("com.tinyspeck.slackmacgap", "Slackmacgap"),
            ("com.google.Chrome", "Chrome"),
            ("Firefox", "Firefox"),
            ("us.zoom.xos", "Xos"),
        ] {
            assert_eq!(super::app_name(id), name);
        }
    }
}
