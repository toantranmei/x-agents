//! Một file to là của app nào, mất nó thì sao, và nên xoá bằng cách nào.
//!
//! Đoán theo chỗ nó nằm: hệ điều hành và các kho game đều có chỗ riêng cho từng app. Không nhận ra thì coi là đồ của
//! bạn và để bạn quyết, chứ không nói là an toàn.

use crate::os;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use x_agents_lang::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    /// Tải lại hoặc tạo lại được.
    Again,
    /// Đồ của bạn: chỉ bạn biết còn cần hay không.
    Yours,
    /// Một phần của app: phải gỡ app, hoặc xoá từ trong app.
    App,
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub owner: Option<String>,
    pub fate: Fate,
    pub advice: String,
}

/// Tên thật của các app đang cài, theo mã và theo thư mục.
#[derive(Default)]
pub struct Names {
    ids: HashMap<String, String>,
    folders: Vec<(String, String)>,
}

impl Names {
    #[cfg(target_os = "macos")]
    pub fn here(home: &Path) -> Self {
        let roots = [Path::new("/Applications").to_owned(), home.join("Applications")];
        let all = super::apps::bundles(&roots).into_iter().filter_map(|b| super::apps::about(&b));
        Self { ids: all.map(|a| (a.id.to_lowercase(), a.name)).collect(), folders: Vec::new() }
    }

    #[cfg(windows)]
    pub fn here(_: &Path) -> Self {
        let mut out = Self::default();
        for one in os::installed() {
            let Some(folder) = one.folder else { continue };
            let folder = os::slashed(&folder).to_string_lossy().trim_end_matches('/').to_lowercase();
            // "C:/Program Files" thì không phải là của riêng app nào.
            if folder.split('/').count() >= 3 {
                out.folders.push((folder, one.name));
            }
        }
        out
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn here(_: &Path) -> Self {
        Self::default()
    }

    fn by_folder(&self, path: &str) -> Option<&str> {
        let path = path.to_lowercase();
        let holds = |f: &str| path.strip_prefix(f).is_some_and(|rest| rest.starts_with('/'));
        let mine = self.folders.iter().filter(|(f, _)| holds(f));
        mine.max_by_key(|(f, _)| f.len()).map(|(_, name)| name.as_str())
    }

    /// "com.tinyspeck.slackmacgap", "group.com.a.b", "TEAM123456.com.a.b" → tên app.
    fn by_id(&self, id: &str) -> String {
        let id = id.strip_prefix("group.").unwrap_or(id);
        let team = |t: &str| t.len() == 10 && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        let id = id.split_once('.').filter(|(t, _)| team(t)).map_or(id, |(_, rest)| rest);
        let low = id.to_lowercase();
        // "com.a.b.helper" là của "com.a.b".
        let mut at = low.as_str();
        loop {
            if let Some(name) = self.ids.get(at) {
                return name.clone();
            }
            match at.rsplit_once('.') {
                Some((up, _)) if up.matches('.').count() >= 2 => at = up,
                _ => break,
            }
        }
        if id.matches('.').count() >= 1 { super::junk::app_name(id) } else { id.to_owned() }
    }
}

/// Loại của file, theo đuôi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    Video,
    Picture,
    Sound,
    Archive,
    Installer,
    Disk,
    Model,
    Data,
    Other,
}

pub fn sort(path: &Path) -> Sort {
    let end = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match &*end {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "mts" | "braw" => Sort::Video,
        "jpg" | "jpeg" | "png" | "heic" | "tif" | "tiff" | "psd" | "psb" | "raw" | "dng" | "cr2" | "cr3"
        | "nef" | "arw" | "ai" | "gif" | "exr" => Sort::Picture,
        "mp3" | "wav" | "flac" | "aiff" | "m4a" | "aac" | "ogg" => Sort::Sound,
        "zip" | "rar" | "7z" | "gz" | "tgz" | "xz" | "zst" | "bz2" | "tar" => Sort::Archive,
        "dmg" | "pkg" | "exe" | "msi" | "msix" | "iso" | "deb" | "rpm" | "appimage" | "xip" | "ipsw"
        | "apk" => Sort::Installer,
        "vmdk" | "vdi" | "qcow2" | "vhd" | "vhdx" | "utm" | "vmwarevm" | "pvm" | "sparsebundle" => Sort::Disk,
        "gguf" | "ggml" | "safetensors" | "ckpt" | "pt" | "pth" | "onnx" => Sort::Model,
        "db" | "sqlite" | "sqlite3" | "sql" | "csv" | "parquet" | "bak" | "dump" | "mdf" | "pst" => {
            Sort::Data
        }
        _ => Sort::Other,
    }
}

fn title(name: &str) -> String {
    let mut letters = name.trim_start_matches('.').chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// Hãng có nhiều app thì tên hãng chưa đủ: "Google/Chrome" → "Google Chrome".
fn maker(line: &[&str]) -> String {
    const MAKERS: &[&str] =
        &["google", "microsoft", "mozilla", "bravesoftware", "jetbrains", "adobe", "apple"];
    match line {
        [a, b, _, ..] if MAKERS.contains(&&*a.to_lowercase()) => format!("{a} {b}"),
        [a, ..] => (*a).to_owned(),
        [] => String::new(),
    }
}

/// Thư mục ẩn trong nhà của một số công cụ hay gặp.
const HIDDEN: &[(&str, &str)] = &[
    (".ollama", "Ollama"),
    (".lmstudio", "LM Studio"),
    (".cargo", "Rust"),
    (".rustup", "Rust"),
    (".nvm", "Node.js"),
    (".npm", "npm"),
    (".docker", "Docker"),
    (".orbstack", "OrbStack"),
    (".colima", "Colima"),
    (".android", "Android Studio"),
    (".gradle", "Gradle"),
    (".m2", "Maven"),
    (".vscode", "VS Code"),
    (".cursor", "Cursor"),
    (".claude", "Claude Code"),
    (".codex", "Codex"),
    (".x-agents", "X Agents"),
];

/// `locked` là lý do `guard` không cho xoá; `project` là dự án git chứa file.
pub fn tell(path: &Path, locked: Option<&str>, project: Option<&str>, home: &Path, names: &Names) -> Told {
    let app = |owner: String, advice: String| Told { owner: Some(owner), fate: Fate::App, advice };
    let part_of = |owner: String| {
        let advice = t!("part of {owner}; deleting it alone can break the app, uninstall the app instead");
        app(owner, advice)
    };
    let data_of = |owner: String| {
        let advice = t!("data of {owner}; delete it from inside the app, or uninstall the app with its data");
        app(owner, advice)
    };
    let again =
        |owner: Option<String>, advice: &str| Told { owner, fate: Fate::Again, advice: advice.into() };
    let system = |advice: &str| Told {
        owner: Some(if cfg!(windows) { "Windows" } else { t!("System") }.into()),
        fate: Fate::System,
        advice: advice.into(),
    };

    let whole = os::slashed(path).to_string_lossy().into_owned();
    let line: Vec<&str> = whole.split('/').filter(|p| !p.is_empty()).collect();
    let low: Vec<String> = line.iter().map(|p| p.to_lowercase()).collect();
    let low: Vec<&str> = low.iter().map(String::as_str).collect();
    let after = |wanted: &[&str]| {
        let at = low.windows(wanted.len()).position(|w| w == wanted)?;
        line.get(at + wanted.len()..).filter(|rest| rest.len() > 1)
    };
    let mine = path.strip_prefix(home).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
    let mine: Option<Vec<&str>> = mine.as_ref().map(|r| r.split('/').collect());

    // Hai hệ có vài file khổng lồ mà ai cũng thắc mắc.
    match low[..] {
        [_, "hiberfil.sys"] => {
            return system(t!(
                "keeps your open work while the machine hibernates; run `powercfg /h off` as \
                 administrator if you never use hibernation"
            ));
        }
        [_, "pagefile.sys" | "swapfile.sys"] => {
            return system(t!("extra memory for when RAM is full; Windows manages its size"));
        }
        [_, "windows", ..] if cfg!(any(windows, test)) && low[0].ends_with(':') => {
            return system(t!("part of the system, leave it"));
        }
        _ => {}
    }
    if low.last() == Some(&"ext4.vhdx") {
        let docker = low.contains(&"docker");
        return if docker {
            app(
                "Docker".into(),
                t!("everything in Docker lives in this file; clean images and volumes in Docker instead")
                    .into(),
            )
        } else {
            app(
                "WSL".into(),
                t!("a whole Linux system lives in this file; remove it with `wsl --unregister` when you no \
                 longer need it")
                .into(),
            )
        };
    }
    for (store, shop) in [
        (&["steamapps", "common"][..], "Steam"),
        (&["xboxgames"], "Xbox"),
        (&["epic games"], "Epic Games"),
        (&["riot games"], "Riot"),
        (&["gog games"], "GOG"),
    ] {
        if let Some(rest) = after(store) {
            let game = rest[0].to_owned();
            return app(
                game,
                t!("part of a game; uninstall it in the Apps tab or from {shop}, and it can be \
                 downloaded again"),
            );
        }
    }
    if let Some(bundle) = line.iter().find_map(|p| p.strip_suffix(".app")).filter(|_| line.len() > 1) {
        return part_of(bundle.to_owned());
    }
    if let Some(name) = names.by_folder(&whole) {
        return part_of(name.to_owned());
    }
    for root in ["program files", "program files (x86)"] {
        if let Some(rest) = after(&[root]) {
            return part_of(maker(rest));
        }
    }
    if let Some(mine) = &mine {
        let small: Vec<String> = mine.iter().map(|p| p.to_lowercase()).collect();
        let small: Vec<&str> = small.iter().map(String::as_str).collect();
        match small[..] {
            ["library", "caches", _, _, ..] => {
                let owner = Some(names.by_id(mine[2]));
                // Spotify để nhạc đã tải ngay trong kho tạm.
                return match super::junk::precious(path) {
                    Some(why) => Told { owner, fate: Fate::Yours, advice: why.into() },
                    None => again(owner, t!("a cache; the app makes it again")),
                };
            }
            ["library", "logs", _, ..] => return again(None, t!("a log, only useful for finding faults")),
            ["library", "containers", _, _, ..] | ["library", "group containers", _, _, ..] => {
                return data_of(names.by_id(mine[2]));
            }
            ["library", "application support", "mobilesync", ..] => {
                return Told {
                    owner: Some(t!("iPhone backup").into()),
                    fate: Fate::Yours,
                    advice: t!("a backup of a phone or tablet; keep it unless you have a newer one").into(),
                };
            }
            ["library", "application support", _, _, ..] => {
                let name = maker(&mine[2..]);
                return data_of(if name.contains(' ') { name } else { names.by_id(&name) });
            }
            ["library", "developer", "xcode", "deriveddata", ..] => {
                return again(Some("Xcode".into()), t!("a build; Xcode makes it again"));
            }
            ["library", "developer", ..] => return data_of("Xcode".into()),
            ["library", "mobile documents", ..] => return data_of("iCloud Drive".into()),
            ["library", "cloudstorage", _, ..] => {
                return data_of(mine[2].split('-').next().unwrap_or(mine[2]).to_owned());
            }
            ["library", "android", ..] => return data_of("Android Studio".into()),
            ["library", _, _, ..] => return data_of(title(mine[1])),
            ["appdata", "local", "temp", ..] => return again(None, t!("a temporary file")),
            ["appdata", "local", "packages", _, _, ..] => {
                let family = mine[3].split('_').next().unwrap_or(mine[3]);
                return data_of(family.rsplit('.').next().unwrap_or(family).to_owned());
            }
            ["appdata", "local", "programs", _, _, ..] => return part_of(maker(&mine[3..])),
            ["appdata", _, _, _, ..] => return data_of(maker(&mine[2..])),
            [".cache", "huggingface", ..] => {
                return data_of("Hugging Face".into());
            }
            [".cache" | ".local", _, _, ..] => {
                let deep = if small[1] == "share" { 2 } else { 1 };
                return data_of(title(mine[deep]));
            }
            [first, _, ..] if first.starts_with('.') && first != ".trash" => {
                let known = HIDDEN.iter().find(|(n, _)| *n == first);
                return data_of(known.map_or_else(|| title(mine[0]), |(_, name)| (*name).to_owned()));
            }
            _ => {}
        }
    }
    if let Some(project) = project {
        if low.contains(&".git") {
            let advice = t!("the git history of {project}; `git gc` can make it smaller");
            return app(project.to_owned(), advice);
        }
        let advice = t!("inside the project {project}; check that git or another place has it first");
        return Told { owner: Some(project.to_owned()), fate: Fate::Yours, advice };
    }
    if let Some(why) = locked {
        if mine.is_none() {
            // `/Library/Application Support/X`, `C:/ProgramData/X`.
            for root in [&["library", "application support"][..], &["programdata"], &["opt"]] {
                if let Some(rest) = after(root) {
                    let name = maker(rest);
                    return data_of(if name.contains(' ') { name } else { names.by_id(&name) });
                }
            }
            return system(t!("part of the system, leave it"));
        }
        let owner = line.last().map(|n| title(n)).unwrap_or_default();
        return app(owner, why.to_owned());
    }
    let yours = |advice: &str| Told { owner: None, fate: Fate::Yours, advice: advice.into() };
    match sort(path) {
        Sort::Installer => again(
            None,
            t!("an installer or disk image; not needed once installed, and can be downloaded again"),
        ),
        Sort::Model => again(None, t!("an AI model; can be downloaded again unless you trained it yourself")),
        Sort::Disk => yours(t!("the disk of a virtual machine; everything inside goes with it")),
        Sort::Archive => yours(t!("an archive; look inside before you delete it")),
        Sort::Data => yours(t!("data; make sure nothing still uses it")),
        Sort::Video | Sort::Picture | Sort::Sound => {
            yours(t!("your own media; make sure you have another copy"))
        }
        Sort::Other => yours(t!("no known app owns it; open it before you decide")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_big_file_has_an_owner_and_a_way() {
        let mut names = Names::default();
        names.ids.insert("com.tinyspeck.slackmacgap".into(), "Slack".into());
        names.folders.push(("d:/ung dung/obs".into(), "OBS Studio".into()));
        let mac = |p: &str| tell(Path::new(p), None, None, Path::new("/Users/toan"), &names);
        let win = |p: &str| tell(Path::new(p), None, None, Path::new("C:/Users/toan"), &names);
        let who = |t: Told| (t.owner.unwrap_or_default(), t.fate);
        for (told, owner, fate) in [
            (mac("/Applications/Docker.app/Contents/x"), "Docker", Fate::App),
            (mac("/Users/toan/Library/Containers/com.tinyspeck.slackmacgap/Data/a"), "Slack", Fate::App),
            (
                mac("/Users/toan/Library/Group Containers/ABCDE12345.com.tinyspeck.slackmacgap.x/a"),
                "Slack",
                Fate::App,
            ),
            (
                mac("/Users/toan/Library/Application Support/Google/Chrome/Default/a"),
                "Google Chrome",
                Fate::App,
            ),
            (mac("/Users/toan/Library/Caches/com.spotify.client/Data/a"), "Spotify", Fate::Yours),
            (mac("/Users/toan/Library/Caches/com.figma.desktop/Data/a"), "Figma", Fate::Again),
            (mac("/Users/toan/.ollama/models/blobs/a"), "Ollama", Fate::App),
            (mac("/Users/toan/Downloads/a.dmg"), "", Fate::Again),
            (mac("/Users/toan/Movies/a.mov"), "", Fate::Yours),
            (win("C:/hiberfil.sys"), system_name(), Fate::System),
            (win("C:/Windows/System32/a.dll"), system_name(), Fate::System),
            (win("D:/SteamLibrary/steamapps/common/Rust/a.bundle"), "Rust", Fate::App),
            (win("C:/Riot Games/VALORANT/live/a.pak"), "VALORANT", Fate::App),
            (win("D:/Ung dung/OBS/bin/a"), "OBS Studio", Fate::App),
            (win("C:/Program Files/Adobe/Photoshop/a/b"), "Adobe Photoshop", Fate::App),
            (win("C:/Users/toan/AppData/Local/CapCut/User Data/a"), "CapCut", Fate::App),
            (win("C:/Users/toan/AppData/Local/Packages/A.Ubuntu_79r/LocalState/ext4.vhdx"), "WSL", Fate::App),
            (win("C:/Users/toan/Videos/a.mp4"), "", Fate::Yours),
        ] {
            assert_eq!(who(told.clone()), (owner.to_owned(), fate), "{told:?}");
        }
        let git = tell(
            Path::new("/Users/toan/c/web/.git/objects/a.pack"),
            Some("x"),
            Some("web"),
            Path::new("/Users/toan"),
            &names,
        );
        assert_eq!(who(git), ("web".into(), Fate::App));
        let data =
            tell(Path::new("/Users/toan/c/web/a.csv"), None, Some("web"), Path::new("/Users/toan"), &names);
        assert_eq!(who(data), ("web".into(), Fate::Yours));
    }

    fn system_name() -> &'static str {
        if cfg!(windows) { "Windows" } else { "System" }
    }
}
