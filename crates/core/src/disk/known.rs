//! Thư mục nào cài lại hoặc build lại là có. Chỉ nhìn tên thì có ngày xoá nhầm dữ liệu, nên tên nào cũng phải có
//! bằng chứng đi kèm: file cấu hình của công cụ nằm ngay cạnh, hoặc dấu của chính công cụ ở bên trong.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Thư viện tải về: xoá thì phải cài lại.
    Library,
    /// Bản build: xoá thì phải build lại.
    Build,
    Cache,
}

enum Proof {
    /// Cạnh nó có một trong các file này. `*.x` là đuôi file.
    Beside(&'static [&'static str]),
    Inside(&'static [&'static str]),
}
use Kind::*;
use Proof::*;

const NODE: Proof = Beside(&["package.json"]);
const PYTHON: Proof = Beside(&["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt", "tox.ini"]);
const DOTNET: Proof = Beside(&["*.csproj", "*.fsproj", "*.vbproj"]);
const UNITY: Proof = Beside(&["ProjectSettings"]);

/// Tên, loại, bằng chứng, và có phải lục trong đó tìm dữ liệu trước không: tên chung chung thì người ta hay để
/// ké thứ khác vào.
const RULES: &[(&str, Kind, Proof, bool)] = &[
    ("node_modules", Library, NODE, false),
    ("bower_components", Library, Beside(&["bower.json"]), false),
    (".pnpm-store", Library, NODE, false),
    (".yarn", Library, NODE, false),
    (".next", Build, NODE, false),
    (".nuxt", Build, NODE, false),
    (".svelte-kit", Build, NODE, false),
    (".angular", Cache, NODE, false),
    (".expo", Cache, NODE, false),
    (".output", Build, NODE, true),
    (".vite", Cache, NODE, false),
    (".turbo", Cache, NODE, false),
    (".parcel-cache", Cache, NODE, false),
    (".cache", Cache, NODE, true),
    (".nyc_output", Cache, NODE, false),
    ("coverage", Cache, Beside(&["package.json", "pyproject.toml"]), true),
    ("target", Build, Beside(&["Cargo.toml", "pom.xml", "build.sbt"]), false),
    ("target", Build, Inside(&["CACHEDIR.TAG"]), false),
    ("dist", Build, Beside(&["package.json", "pyproject.toml", "setup.py"]), true),
    ("out", Build, Beside(&["package.json", "foundry.toml", "build.gradle", "build.gradle.kts"]), true),
    (
        "build",
        Build,
        Beside(&[
            "package.json",
            "build.gradle",
            "build.gradle.kts",
            "CMakeLists.txt",
            "meson.build",
            "pubspec.yaml",
            "pyproject.toml",
            "setup.py",
        ]),
        true,
    ),
    (
        ".gradle",
        Cache,
        Beside(&["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]),
        false,
    ),
    (".dart_tool", Cache, Beside(&["pubspec.yaml"]), false),
    ("Pods", Library, Beside(&["Podfile"]), false),
    ("vendor", Library, Beside(&["composer.json", "go.mod", "Gemfile"]), true),
    ("_build", Build, Beside(&["mix.exs", "dune-project"]), false),
    ("deps", Library, Beside(&["mix.exs"]), false),
    (".terraform", Cache, Beside(&["*.tf"]), false),
    ("DerivedData", Build, Beside(&["*.xcodeproj", "*.xcworkspace", "Package.swift"]), false),
    (".build", Build, Beside(&["Package.swift"]), false),
    (".zig-cache", Cache, Beside(&["build.zig"]), false),
    ("zig-out", Build, Beside(&["build.zig"]), true),
    (".venv", Library, Inside(&["pyvenv.cfg"]), false),
    ("venv", Library, Inside(&["pyvenv.cfg"]), false),
    ("__pycache__", Cache, Inside(&["*.pyc"]), false),
    (".pytest_cache", Cache, Inside(&["CACHEDIR.TAG"]), false),
    (".mypy_cache", Cache, Inside(&["CACHEDIR.TAG"]), false),
    (".ruff_cache", Cache, Inside(&["CACHEDIR.TAG"]), false),
    (".tox", Cache, PYTHON, false),
    ("Library", Cache, UNITY, false),
    ("Temp", Cache, UNITY, false),
    ("Logs", Cache, UNITY, false),
    ("obj", Build, DOTNET, false),
    ("bin", Build, DOTNET, true),
];

/// Tên có trong bảng không, để khỏi đọc đĩa cho những thư mục chắc chắn không phải.
pub fn is_named(name: &str) -> bool {
    RULES.iter().any(|(n, ..)| *n == name)
}

fn has(dir: &Path, wanted: &[&str]) -> bool {
    wanted.iter().any(|want| match want.strip_prefix('*') {
        None => dir.join(want).exists(),
        Some(end) => {
            let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name());
            names.into_iter().any(|n| n.to_string_lossy().ends_with(end))
        }
    })
}

/// `dir` là thư mục tạo lại được loại nào; không chắc thì `None`.
pub fn kind(dir: &Path) -> Option<Kind> {
    let name = dir.file_name()?.to_str()?;
    let parent = dir.parent()?;
    let rule = RULES.iter().filter(|(n, ..)| *n == name).find(|(_, _, proof, _)| match proof {
        Beside(files) => has(parent, files),
        Inside(files) => has(dir, files),
    })?;
    (!rule.3 || !holds_data(dir)).then_some(rule.1)
}

/// Có thứ trông như dữ liệu hay bí mật của bạn. Thư mục to quá mức xem nổi thì coi như có.
fn holds_data(dir: &Path) -> bool {
    const DATA: &[&str] = &["sqlite", "sqlite3", "db", "db3", "mdb", "duckdb", "kdbx"];
    let (mut open, mut seen) = (vec![dir.to_owned()], 0);
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 50_000 {
                return true;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                open.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let data = path.extension().is_some_and(|e| DATA.iter().any(|d| e.eq_ignore_ascii_case(d)));
            // `.env.example` thì ai cũng có bản khác.
            if data || (name.starts_with(".env") && !name.ends_with("example") && !name.ends_with("sample")) {
                return true;
            }
        }
    }
    false
}

/// `rel` nằm trong (hoặc chính là) một thư mục tạo lại được, tính từ `root`.
pub fn is_inside(root: &Path, rel: &Path) -> bool {
    const FILES: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini", ".eslintcache"];
    const ENDS: &[&str] = &[".pyc", ".pyo", ".tsbuildinfo", ".log"];
    let name = rel.file_name().unwrap_or_default().to_string_lossy();
    if FILES.contains(&&*name) || ENDS.iter().any(|s| name.ends_with(s)) {
        return true;
    }
    let mut at = root.to_owned();
    rel.components().any(|c| {
        at.push(c);
        c.as_os_str().to_str().is_some_and(is_named) && at.is_dir() && kind(&at).is_some()
    })
}
