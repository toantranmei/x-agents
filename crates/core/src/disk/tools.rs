//! Docker và máy ảo iPhone tự giữ sổ sách riêng: xoá file của chúng là hỏng, nên nhờ chính công cụ của chúng dọn.

use super::{Group, Junk};
use crate::os;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x_agents_lang::t;

/// Việc dọn được viết như một đường dẫn, để đi chung đường với file thường.
const MARK: &str = "/x-agents:";

pub fn is_action(path: &Path) -> bool {
    path.to_string_lossy().starts_with(MARK)
}

fn action(name: &str) -> PathBuf {
    PathBuf::from(format!("{MARK}{name}"))
}

fn junk(group: Group, name: String, what: &str, bytes: u64, note: &str) -> Junk {
    let path = action(what);
    let note = (!note.is_empty()).then(|| note.to_owned());
    Junk {
        group,
        name,
        path: path.clone(),
        paths: vec![path],
        bytes,
        touched: 0,
        note,
        kept: None,
        open: None,
    }
}

/// Chạy một lệnh và lấy chữ nó in ra; quá giờ thì thôi, vì Docker đang khởi động có thể treo rất lâu.
fn run(program: &Path, args: &[&str], limit: u64) -> Result<String, String> {
    use std::io::Read;
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    os::quiet(&mut command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.map(|mut p| p.read_to_string(&mut text));
            text
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(code)) => break code,
            _ if start.elapsed().as_secs() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(t!("took too long to answer").into());
            }
            _ => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if code.success() {
        Ok(out)
    } else {
        Err(err.lines().next().unwrap_or(t!("the command failed")).to_owned())
    }
}

fn docker_program(home: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = [".docker/bin", ".orbstack/bin"].map(|d| home.join(d)).into();
    dirs.extend(os::tool_dirs(home));
    // Đường dẫn Windows có dấu `:`, ghép vào `PATH` của máy khác là hỏng cả danh sách.
    dirs.push(PathBuf::from(if cfg!(windows) {
        "C:/Program Files/Docker/Docker/resources/bin"
    } else {
        "/Applications/Docker.app/Contents/Resources/bin"
    }));
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    os::find_program("docker", &std::env::join_paths(dirs).ok()?.to_string_lossy())
}

/// "2.498GB (94%)" thành số byte. Docker đếm theo nghìn.
fn size(text: &str) -> u64 {
    let text = text.split_whitespace().next().unwrap_or_default();
    let at = text.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(text.len());
    let number: f64 = text[..at].parse().unwrap_or(0.);
    let unit = match text[at..].to_lowercase().as_str() {
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        _ => 1.,
    };
    (number * unit) as u64
}

fn docker_rows(said: &str) -> Vec<Junk> {
    let rows = said.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    rows.filter_map(|v| {
        let bytes = size(v["Reclaimable"].as_str()?);
        let (group, name, what, note) = match v["Type"].as_str()? {
            "Build Cache" => (Group::Tools, t!("Docker, build cache"), "docker-build", ""),
            "Images" => (
                Group::Models,
                t!("Docker, unused images"),
                "docker-image",
                t!("must be pulled again if needed"),
            ),
            "Containers" => (
                Group::Models,
                t!("Docker, stopped containers"),
                "docker-container",
                t!("loses the data written inside the containers"),
            ),
            "Local Volumes" => (
                Group::Models,
                t!("Docker, unattached volumes"),
                "docker-volume",
                t!("may hold database data, cannot be recovered"),
            ),
            _ => return None,
        };
        Some(junk(group, name.into(), what, bytes, note))
    })
    .collect()
}

pub fn docker(home: &Path) -> Vec<Junk> {
    let Some(program) = docker_program(home) else { return Vec::new() };
    run(&program, &["system", "df", "--format", "json"], 20).map(|s| docker_rows(&s)).unwrap_or_default()
}

fn brew() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let all = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew", "/home/linuxbrew/.linuxbrew/bin/brew"];
    all.into_iter().map(PathBuf::from).find(|p| p.is_file())
}

/// "Would remove: /opt/homebrew/Cellar/node/22.1.0 (2,100 files, 70.5MB)": cộng những bản cũ. File tải về thì đã có
/// ở mục kho tạm, không đếm hai lần.
fn old_kegs(said: &str) -> u64 {
    let lines = said.lines().filter(|l| l.starts_with("Would remove") && !l.contains("/Caches/"));
    lines
        .filter_map(|l| {
            let inside = l.rsplit_once('(')?.1.trim_end().trim_end_matches(')');
            Some(size(inside.rsplit(", ").next()?))
        })
        .sum()
}

/// Tên các gói nằm sau dòng "Would autoremove 3 unneeded formulae:".
fn orphans(said: &str) -> Vec<&str> {
    let mut lines = said.lines().skip_while(|l| !l.contains("autoremove"));
    let names = lines.next().map(|_| lines).into_iter().flatten().map(str::trim);
    names.filter(|n| !n.is_empty() && !n.contains([' ', ':'])).collect()
}

pub fn homebrew() -> Vec<Junk> {
    let Some(program) = brew() else { return Vec::new() };
    let mut out = Vec::new();
    if let Ok(said) = run(&program, &["cleanup", "-n"], 30) {
        out.push(junk(
            Group::Tools,
            t!("Homebrew, old package versions").into(),
            "brew-old",
            old_kegs(&said),
            "",
        ));
    }
    if let Ok(said) = run(&program, &["autoremove", "-n"], 30) {
        let names = orphans(&said);
        let cellar = program.parent().and_then(Path::parent).unwrap_or(Path::new("/")).join("Cellar");
        let bytes = names.iter().map(|n| super::junk::measure(&cellar.join(n)).0).sum();
        let note = t!("came with a removed package: {}", names.join(", "));
        out.push(junk(
            Group::Tools,
            t!("Homebrew, packages nothing needs anymore").into(),
            "brew-orphan",
            bytes,
            &note,
        ));
    }
    out
}

/// Có Xcode thật thì mới hỏi: máy không có thì `xcrun` bật hộp thoại đòi cài.
fn has_xcode() -> bool {
    cfg!(target_os = "macos")
        && run(Path::new("/usr/bin/xcode-select"), &["-p"], 5).is_ok_and(|p| p.contains(".app/"))
}

fn simctl(args: &[&str], limit: u64) -> Result<String, String> {
    run(Path::new("/usr/bin/xcrun"), &[&["simctl"], args].concat(), limit)
}

fn device_rows(said: &str) -> Vec<Junk> {
    let all: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    let mut lost = 0;
    let mut out = Vec::new();
    for (system, devices) in all["devices"].as_object().into_iter().flatten() {
        // "com.apple.CoreSimulator.SimRuntime.iOS-17-5" → "iOS 17.5".
        let system = system.rsplit('.').next().unwrap_or(system).replacen('-', " ", 1).replace('-', ".");
        for d in devices.as_array().into_iter().flatten() {
            let bytes = d["dataPathSize"].as_u64().unwrap_or(0);
            if d["isAvailable"].as_bool() == Some(false) {
                lost += bytes;
            } else if d["state"] == "Shutdown"
                && let (Some(name), Some(id)) = (d["name"].as_str(), d["udid"].as_str())
            {
                let note = t!("loses the apps and data in the simulators");
                out.push(junk(Group::Models, format!("{name}, {system}"), &format!("sim-{id}"), bytes, note));
            }
        }
    }
    if lost > 0 {
        out.push(junk(
            Group::Tools,
            t!("iPhone simulators of removed iOS versions").into(),
            "sim-lost",
            lost,
            "",
        ));
    }
    out
}

fn runtime_rows(said: &str) -> Vec<Junk> {
    let all: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    let rows = all.as_object().into_iter().flatten().filter_map(|(id, r)| {
        if r["deletable"].as_bool() == Some(false) {
            return None;
        }
        let system = r["platformIdentifier"].as_str().unwrap_or_default();
        let system = match system.rsplit('.').next().unwrap_or_default() {
            "iphonesimulator" => "iOS",
            "watchsimulator" => "watchOS",
            "appletvsimulator" => "tvOS",
            "xrsimulator" => "visionOS",
            _ => "",
        };
        let name = t!("{system} {} simulator runtime", r["version"].as_str()?);
        let note = t!("simulators of this version stop working until you download it again");
        Some(junk(Group::Models, name, &format!("runtime-{id}"), r["sizeBytes"].as_u64()?, note))
    });
    rows.collect()
}

pub fn simulators() -> Vec<Junk> {
    if !has_xcode() {
        return Vec::new();
    }
    let mut out = simctl(&["list", "devices", "-j"], 20).map(|s| device_rows(&s)).unwrap_or_default();
    out.extend(simctl(&["runtime", "list", "-j"], 20).map(|s| runtime_rows(&s)).unwrap_or_default());
    out
}

/// Làm việc dọn ghi trong đường dẫn.
pub fn act(path: &Path, home: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    let what = text.strip_prefix(MARK).ok_or(t!("unknown task"))?;
    if let Some(what) = what.strip_prefix("docker-") {
        let program = docker_program(home).ok_or(t!("Docker was not found"))?;
        let args: &[&str] = match what {
            "build" => &["builder", "prune", "-a", "-f"],
            "image" => &["image", "prune", "-a", "-f"],
            "container" => &["container", "prune", "-f"],
            "volume" => &["volume", "prune", "-a", "-f"],
            _ => return Err(t!("unknown task").into()),
        };
        return run(&program, args, 600).map(drop);
    }
    if let Some(what) = what.strip_prefix("brew-") {
        let word = match what {
            "old" => "cleanup",
            "orphan" => "autoremove",
            _ => return Err(t!("unknown task").into()),
        };
        return run(&brew().ok_or(t!("Homebrew was not found"))?, &[word], 600).map(drop);
    }
    let is_id = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    match (what, what.strip_prefix("sim-"), what.strip_prefix("runtime-")) {
        ("sim-lost", ..) => simctl(&["delete", "unavailable"], 300).map(drop),
        (_, Some(id), _) if is_id(id) => simctl(&["delete", id], 300).map(drop),
        (_, _, Some(id)) if is_id(id) => simctl(&["runtime", "delete", id], 600).map(drop),
        _ => Err(t!("unknown task").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_docker_says() {
        assert_eq!((size("2.498GB (94%)"), size("0B"), size("1.5kB (3%)")), (2_498_000_000, 0, 1500));
        let said = r#"{"Active":"2","Reclaimable":"2.5GB (94%)","Size":"2.6GB","TotalCount":"6","Type":"Images"}
{"Active":"0","Reclaimable":"256.5MB (100%)","Size":"256.5MB","TotalCount":"3","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"158B","Size":"158B","TotalCount":"17","Type":"Build Cache"}"#;
        let rows = docker_rows(said);
        assert_eq!(rows.iter().map(|r| r.bytes).collect::<Vec<_>>(), [2_500_000_000, 256_500_000, 158]);
        // Chỉ bản build tạm là xoá không tiếc.
        assert_eq!(rows.iter().filter(|r| r.note.is_none()).count(), 1);
    }

    #[test]
    fn reads_what_homebrew_says() {
        let said = "Would remove: /opt/homebrew/Cellar/node/22.1.0 (2,100 files, 70.5MB)\n\
            Would remove: /Users/a/Library/Caches/Homebrew/wget--1.24.tar.gz (900MB)\n\
            Would remove: /opt/homebrew/Library/Homebrew/vendor/portable-ruby/4.0.9 (1,707 files, 4.5MB)\n\
            ==> This operation would free approximately 975MB of disk space.\n";
        assert_eq!(old_kegs(said), 75_000_000);
        let said = "==> Would autoremove 2 unneeded formulae:\nlibidn2\npcre2@10\n";
        assert_eq!(orphans(said), ["libidn2", "pcre2@10"]);
        assert!(orphans("").is_empty());
    }

    #[test]
    fn reads_what_simctl_says() {
        let said = r#"{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-17-5":[
          {"name":"iPhone 15","udid":"AB-1","state":"Shutdown","isAvailable":true,"dataPathSize":900},
          {"name":"iPhone 14","udid":"AB-2","state":"Booted","isAvailable":true,"dataPathSize":700}],
          "com.apple.CoreSimulator.SimRuntime.iOS-15-0":[{"name":"iPhone 8","udid":"AB-3","state":"Shutdown","isAvailable":false,"dataPathSize":300}]}}"#;
        let rows = device_rows(said);
        let names: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.bytes)).collect();
        assert_eq!(names, [("iPhone 15, iOS 17.5", 900), ("iPhone simulators of removed iOS versions", 300)]);
        let said = r#"{"E2":{"version":"17.5","platformIdentifier":"com.apple.platform.iphonesimulator","sizeBytes":7000,"deletable":true}}"#;
        assert_eq!(runtime_rows(said)[0].name, "iOS 17.5 simulator runtime");
    }

    #[test]
    fn refuses_strange_orders() {
        let home = Path::new("/");
        for what in ["/x-agents:sim-; rm -rf /", "/x-agents:runtime-", "/x-agents:la", "/etc"] {
            assert!(act(Path::new(what), home).is_err(), "{what}");
        }
    }
}
