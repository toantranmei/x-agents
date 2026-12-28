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
const EVERYWHERE: &[Fixed] = &[
    ("npm", ".npm/_cacache", Tools, ""),
    ("npx", ".npm/_npx", Tools, ""),
    ("Cargo, gói đã tải", ".cargo/registry/cache", Tools, ""),
    ("Cargo, mã đã mở gói", ".cargo/registry/src", Tools, ""),
    ("Cargo, kho git", ".cargo/git/checkouts", Tools, ""),
    ("Gradle", ".gradle/caches", Tools, ""),
    ("Bun", ".bun/install/cache", Tools, ""),
    ("Go, thư viện đã tải", "go/pkg/mod", Tools, ""),
    ("NuGet", ".nuget/packages", Tools, ""),
    ("Maven", ".m2/repository", Tools, "có thể có gói bạn tự cài, không tải lại được"),
    ("Dart", ".pub-cache/hosted", Tools, ""),
    ("Model của Ollama", ".ollama/models", Models, "xoá rồi thì phải tải lại"),
    ("Model của LM Studio", ".lmstudio/models", Models, "xoá rồi thì phải tải lại"),
    ("Model Hugging Face", ".cache/huggingface", Models, "xoá rồi thì phải tải lại"),
    ("Model PyTorch", ".cache/torch", Models, "xoá rồi thì phải tải lại"),
    ("Máy ảo Android", ".android/avd", Models, "mất app và dữ liệu trong máy ảo"),
];
const UNIX: &[Fixed] = &[
    ("uv", ".cache/uv", Tools, ""),
    ("Yarn", ".cache/yarn", Tools, ""),
    ("pip", ".cache/pip", Tools, ""),
    ("Puppeteer", ".cache/puppeteer", Tools, ""),
    ("pre-commit", ".cache/pre-commit", Tools, ""),
];
const MAC: &[Fixed] = &[
    ("pnpm", "Library/pnpm/store", Tools, ""),
    ("Xcode, bản build", "Library/Developer/Xcode/DerivedData", Tools, ""),
    ("Xcode, ký hiệu của iPhone", "Library/Developer/Xcode/iOS DeviceSupport", Tools, ""),
    (
        "Xcode, bản lưu trữ",
        "Library/Developer/Xcode/Archives",
        Models,
        "cần để đọc báo lỗi của app đã phát hành",
    ),
    ("Máy ảo iPhone, kho tạm", "Library/Developer/CoreSimulator/Caches", Tools, ""),
    (
        "Docker, ổ ảo",
        "Library/Containers/com.docker.docker/Data/vms",
        Models,
        "!ổ ảo chứa mọi thứ của Docker, tự nhỏ lại sau khi dọn các mục Docker",
    ),
    ("Bản cập nhật iPhone", "Library/iTunes/iPhone Software Updates", Installers, ""),
];
const WINDOWS: &[Fixed] = &[
    ("npm", "AppData/Local/npm-cache", Tools, ""),
    ("pnpm", "AppData/Local/pnpm/store", Tools, ""),
    ("pnpm, kho tạm", "AppData/Local/pnpm-cache", Tools, ""),
    ("Yarn", "AppData/Local/Yarn/Cache", Tools, ""),
    ("pip", "AppData/Local/pip/cache", Tools, ""),
    ("uv", "AppData/Local/uv/cache", Tools, ""),
    ("Go", "AppData/Local/go-build", Tools, ""),
    ("NuGet, kho tạm", "AppData/Local/NuGet/v3-cache", Tools, ""),
    ("Trình duyệt Playwright", "AppData/Local/ms-playwright", Tools, ""),
    ("Kho tạm của card đồ hoạ", "AppData/Local/D3DSCache", Apps, ""),
    ("Bản ghi khi app bị sập", "AppData/Local/CrashDumps", Logs, ""),
    (
        "Docker",
        "AppData/Local/Docker/wsl",
        Models,
        "!ổ ảo chứa mọi thứ của Docker, tự nhỏ lại sau khi dọn các mục Docker",
    ),
];
const LINUX: &[Fixed] = &[("pnpm", ".local/share/pnpm/store", Tools, "")];

/// Thư mục con trong kho tạm chung mà thật ra là của công cụ lập trình.
const TOOLS: &[(&str, &str)] = &[
    ("Homebrew", "Homebrew"),
    ("Yarn", "Yarn"),
    ("pip", "pip"),
    ("go-build", "Go"),
    ("ms-playwright", "Trình duyệt Playwright"),
    ("CocoaPods", "CocoaPods"),
    ("node-gyp", "node-gyp"),
    ("typescript", "TypeScript"),
    ("electron", "Electron"),
    ("deno", "Deno"),
    ("composer", "Composer"),
    ("JetBrains", "JetBrains"),
];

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

fn fixed() -> impl Iterator<Item = &'static Fixed> {
    let own = if cfg!(target_os = "macos") {
        MAC
    } else if cfg!(windows) {
        WINDOWS
    } else {
        LINUX
    };
    let unix = if cfg!(unix) { UNIX } else { &[] };
    own.iter().chain(unix).chain(EVERYWHERE)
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
            out.push(make(*group, (*name).into(), at(rel), node, about));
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
            let tool = TOOLS.iter().find(|(dir, _)| *dir == &*node.name);
            let (group, name) =
                tool.map_or_else(|| (Apps, app_name(&node.name)), |(_, n)| (Tools, (*n).into()));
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
        let mut all = make(Logs, "Nhật ký của các app".into(), path.clone(), node, "");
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
fn precious(path: &Path) -> Option<&'static str> {
    const LIST: &[(&[&str], &str)] = &[
        (
            &["spotify", "tidal", "deezer", "netflix"],
            "có thể mất nhạc, phim đã tải để dùng khi không có mạng",
        ),
        (
            &["telegram", "whatsapp", "signal", "viber", "zalo"],
            "có thể mất ảnh, video đã tải trong cuộc trò chuyện",
        ),
        (&["raycast", "maccy", "pasteapp", "wiheads", "alfred"], "có thể mất lịch sử chép dán"),
        (&["jetbrains", "androidstudio"], "mất Local History (các bản sửa cũ) và phải lập chỉ mục lại"),
        (&["dropbox", "onedrive", "googledrive", "drivefs"], "có thể có file chưa kịp đồng bộ"),
        (&["1password", "bitwarden", "keepass"], "của app giữ mật khẩu"),
    ];
    let text: String =
        path.to_string_lossy().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    LIST.iter().find(|(names, _)| names.iter().any(|n| text.contains(n))).map(|(_, why)| *why)
}

/// Kho tạm và nhật ký dùng chung cả máy. Xoá phải có mật khẩu quản trị.
#[cfg(not(windows))]
fn system(tree: &Tree) -> Vec<Junk> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let places = [("/Library/Caches", "Kho tạm chung của các app"), ("/Library/Logs", "Nhật ký chung")];
    let mut out: Vec<Junk> = Vec::new();
    for (dir, name) in places {
        let Some((id, node)) = tree.find(Path::new(dir)) else { continue };
        let mut all = make(System, name.into(), dir.into(), node, "máy sẽ hỏi mật khẩu");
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
        name: "Nhật ký cũ của macOS".into(),
        path: "/private/var/log".into(),
        bytes: old.iter().map(|(_, b)| b).sum(),
        paths: old.into_iter().map(|(p, _)| p).collect(),
        touched: 0,
        note: Some("máy sẽ hỏi mật khẩu".into()),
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
        ("tam", "File tạm của Windows"),
        ("cap-nhat", "Bản cập nhật Windows đã cài xong"),
        ("bao-loi", "Bản ghi khi máy bị sập"),
        ("nhat-ky", "Nhật ký cài đặt của Windows"),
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
            note: Some("Windows sẽ hỏi quyền quản trị".into()),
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
            name: "Bản Windows trước".into(),
            path: old,
            paths: vec![PathBuf::from(format!("/x-agents:win-{}", os::OLD_WINDOWS))],
            // Phần lớn thư mục này không cho đọc nên số thật có thể lớn hơn.
            bytes: bytes.max(MB),
            touched,
            note: Some("dọn rồi thì không quay lại bản Windows cũ được nữa; có thể mất vài phút".into()),
            kept: None,
            open: None,
        });
    }
    out
}

/// "com.spotify.client" thì khó đọc: lấy phần giữa.
fn app_name(id: &str) -> String {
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
                        kept: is_open(&own).then(|| OPEN.into()),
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

pub const OPEN: &str = "app đang mở, đóng lại rồi quét lại";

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
    let mut all = make(Apps, "File tạm của Windows".into(), dir.to_owned(), node, "");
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
    let about = "bản sao lưu iPhone, iPad; sẽ vào Thùng rác";
    tree.kids(id)
        .map(|(_, n)| {
            make(
                Backups,
                format!("Bản sao lưu {}", n.name.chars().take(8).collect::<String>()),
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
                note: Some("sẽ vào Thùng rác".into()),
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
        name: "Thùng rác".into(),
        path,
        paths,
        bytes,
        touched: 0,
        note: Some("dọn rồi thì không lấy lại được".into()),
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
    let one = scan::Scan::new(path.to_owned());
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
        let scan = scan::Scan::new(home.clone());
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
