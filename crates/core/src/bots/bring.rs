//! Đưa bot từ OpenClaw, Hermes hoặc một thư mục có `SOUL.md` sang đây.
//!
//! Chỉ đọc thư mục cũ, không sửa gì ở đó. File nào trông như có mã bí mật thì để lại và nói rõ.

use super::engine::Res;
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use x_agents_lang::t;

/// Một file ghi chú lớn hơn thế không phải do người hay bot viết tay.
const LARGEST: u64 = 512 * 1024;
const MOST_FILES: usize = 400;

/// Bot tìm thấy ở app khác trên máy này.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Old {
    pub app: String,
    pub name: String,
    pub folder: PathBuf,
}

/// Mang gì sang, để lại gì. Mỗi dòng: thứ đó, rồi nó về đâu hoặc vì sao ở lại.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub name: String,
    pub comes: Vec<(String, String)>,
    pub stays: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Load {
    pub plan: Plan,
    pub files: BTreeMap<String, String>,
    pub routines: Vec<Routine>,
}

pub fn find(user: &Path) -> Vec<Old> {
    let mut out = Vec::new();
    let mut add = |app: &str, name: String, folder: PathBuf| {
        out.push(Old { app: app.into(), name, folder });
    };
    // Cùng một app qua ba lần đổi tên; cái đầu tiên có mặt là cái đang dùng.
    let claw = [".openclaw", ".clawdbot", ".moltbot"].map(|n| user.join(n)).into_iter().find(|p| p.is_dir());
    if let Some(root) = claw {
        let mut ids = folders(&root.join("agents"));
        if ids.is_empty() {
            ids.push("main".into());
        }
        for id in ids {
            let mut places = vec![root.join(format!("workspace-{id}")), root.join("workspace").join(&id)];
            if id == "main" {
                places.insert(0, root.join("workspace"));
            }
            if let Some(place) = places.into_iter().find(|p| p.is_dir()) {
                add("OpenClaw", named(&place).unwrap_or_else(|| spoken(&id)), place);
            }
        }
    }
    let hermes = user.join(".hermes");
    let is_one = |p: &Path| p.join("SOUL.md").is_file() || p.join("config.yaml").is_file();
    if is_one(&hermes) {
        add("Hermes", "Hermes".into(), hermes.clone());
    }
    for id in folders(&hermes.join("profiles")) {
        let place = hermes.join("profiles").join(&id);
        if is_one(&place) {
            add("Hermes", spoken(&id), place);
        }
    }
    out
}

fn folders(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir());
    let mut all: Vec<String> = all.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.retain(|n| !n.starts_with('.'));
    all.sort();
    all
}

/// `research-desk` → `Research desk`.
fn spoken(id: &str) -> String {
    let words = id.replace(['-', '_'], " ");
    let mut letters = words.trim().chars();
    letters.next().map_or_else(|| id.to_owned(), |c| c.to_uppercase().collect::<String>() + letters.as_str())
}

/// Tên trong `IDENTITY.md`: `- **Name:** Molty`.
fn named(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join("IDENTITY.md")).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim_start_matches([' ', '-', '*', '\t']);
        let (key, name) = line.split_once(':')?;
        let name = name.trim_matches([' ', '*', '\t', '_']);
        let plain = key.trim_matches(['*', ' ']).eq_ignore_ascii_case("name");
        (plain && !name.is_empty() && !name.starts_with('(') && name.chars().count() <= 60)
            .then(|| name.to_owned())
    })
}

/// Có dòng nào trông như mã bí mật không.
fn is_secret(text: &str) -> bool {
    const HEADS: [&str; 12] = [
        "sk-",
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xapp-",
        "AKIA",
        "AIza",
        "glpat-",
        "eyJhbGci",
    ];
    if text.contains("PRIVATE KEY-----") {
        return true;
    }
    let long = |w: &str| w.len() >= 20 && w.chars().any(|c| c.is_ascii_digit());
    text.split(|c: char| c.is_whitespace() || "\"'`=,;()<>|".contains(c))
        .any(|w| long(w) && HEADS.iter().any(|h| w.starts_with(h)))
}

pub(super) fn load(folder: &Path) -> Res<Load> {
    let mut out = Load::default();
    out.plan.name = named(folder).unwrap_or_else(|| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        spoken(name.trim_start_matches('.'))
    });
    let read = |name: &str, out: &mut Load| -> Option<String> {
        let file = folder.join(name);
        let size = file.metadata().ok().filter(|m| m.is_file())?.len();
        if size > LARGEST {
            out.plan.stays.push((name.into(), t!("Too large to be notes").into()));
            return None;
        }
        let text = std::fs::read_to_string(&file).ok().filter(|t| !t.trim().is_empty())?;
        if is_secret(&text) {
            let why = t!("Looks like it holds a key or token. Take that out, then bring it over again.");
            out.plan.stays.push((name.into(), why.into()));
            return None;
        }
        Some(text)
    };
    let mut soul = Vec::new();
    for name in ["SOUL.md", "IDENTITY.md"] {
        if let Some(text) = read(name, &mut out) {
            soul.push(text.trim().to_owned());
            out.plan.comes.push((name.into(), "SOUL.md".into()));
        }
    }
    let mut memory = Vec::new();
    for name in ["MEMORY.md", "memories/MEMORY.md", "USER.md", "memories/USER.md"] {
        if let Some(text) = read(name, &mut out) {
            memory.push(text.trim().to_owned());
            out.plan.comes.push((name.into(), "MEMORY.md".into()));
        }
    }
    // Cách làm việc viết cho app cũ: nhắc tới lệnh không có ở đây, nên chỉ để tham khảo.
    for name in ["AGENTS.md", "TOOLS.md", "HEARTBEAT.md"] {
        if let Some(text) = read(name, &mut out) {
            let to = format!("memory/from-the-old-app/{name}");
            out.plan.comes.push((name.into(), to.clone()));
            out.files.insert(to, text);
        }
    }
    let mut topics = 0;
    for name in walk(folder, "memory") {
        if name.ends_with(".md")
            && let Some(text) = read(&name, &mut out)
        {
            out.files.insert(name, text);
            topics += 1;
        }
    }
    if topics > 0 {
        out.plan.comes.push((t!("{topics} files in memory/"), "memory/".into()));
    }
    let mut skills = std::collections::BTreeSet::new();
    for name in walk(folder, "skills") {
        // Kỹ năng có thể nằm trong ngăn: `skills/viec/ten/SKILL.md`.
        let Some(at) = name.find("/SKILL.md") else { continue };
        let own = &name[..at];
        let short = own.rsplit('/').next().unwrap_or(own).to_owned();
        for file in walk(folder, own) {
            if let Some(text) = read(&file, &mut out) {
                let inside = file.trim_start_matches(own).trim_start_matches('/');
                out.files.insert(format!("skills/{short}/{inside}"), text);
                skills.insert(short.clone());
            }
        }
    }
    if !skills.is_empty() {
        let names = skills.into_iter().collect::<Vec<_>>().join(", ");
        out.plan.comes.push((t!("Skills: {names}"), "skills/".into()));
    }
    if soul.is_empty() && memory.is_empty() && out.files.is_empty() {
        return Err(t!("There is no SOUL.md, MEMORY.md or skills in {}", folder.display()));
    }
    if !soul.is_empty() {
        out.files.insert("SOUL.md".into(), soul.join("\n\n") + "\n");
    }
    if !memory.is_empty() {
        out.files.insert("MEMORY.md".into(), memory.join("\n\n") + "\n");
    }
    schedules(folder, &mut out);
    out.plan.stays.push((
        t!("Keys, sign-ins, chat apps and old chats").into(),
        t!("Never read. Connect Telegram again in the bot's settings.").into(),
    ));
    Ok(out)
}

/// Mọi file dưới `folder/inside`, đường dẫn tính từ `folder`, dấu `/`.
fn walk(folder: &Path, inside: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut left = vec![inside.to_owned()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(folder.join(&dir)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Lối tắt có thể trỏ ra ngoài thư mục của bot.
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') || name == "node_modules" || kind.is_symlink() {
                continue;
            }
            let path = format!("{dir}/{name}");
            if kind.is_dir() {
                left.push(path);
            } else if out.len() < MOST_FILES {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Lịch của app cũ nằm ở `cron/jobs.json`, trong thư mục của bot hoặc một hai tầng phía trên.
fn schedules(folder: &Path, out: &mut Load) {
    let file = folder.ancestors().take(3).map(|p| p.join("cron/jobs.json")).find(|f| f.is_file());
    let Some(all) = file.and_then(|f| serde_json::from_slice::<Value>(&std::fs::read(f).ok()?).ok()) else {
        return;
    };
    let jobs = all["jobs"].as_array().or(all.as_array()).cloned().unwrap_or_default();
    let own = folder.file_name().unwrap_or_default().to_string_lossy();
    let own = own.strip_prefix("workspace-").unwrap_or(if own == "workspace" { "main" } else { &own });
    for job in jobs {
        // Sổ lịch của OpenClaw chung cho mọi agent.
        if job["agentId"].as_str().is_some_and(|id| id != own) {
            continue;
        }
        let text = [&job["payload"]["message"], &job["payload"]["text"], &job["prompt"], &job["message"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or_default();
        let name = job["name"].as_str().filter(|n| !n.trim().is_empty());
        let name = name.map_or_else(|| text.chars().take(50).collect(), str::to_owned);
        if text.trim().is_empty() || is_secret(text) {
            out.plan
                .stays
                .push((t!("Schedule: {name}"), t!("There is nothing here X Agents can run").into()));
            continue;
        }
        match trigger(&job["schedule"]) {
            Some(cron) => {
                out.plan.comes.push((t!("Schedule: {name}"), t!("An automation, switched off").into()));
                out.routines.push(Routine {
                    name,
                    job: Job::Ask(text.to_owned()),
                    triggers: vec![Trigger::Cron(cron)],
                    no_overlap: true,
                    ..Routine::default()
                });
            }
            None => out
                .plan
                .stays
                .push((t!("Schedule: {name}"), t!("Its time cannot be written as a schedule here").into())),
        }
    }
}

fn trigger(schedule: &Value) -> Option<String> {
    let cron = schedule.as_str().or(schedule["expr"].as_str()).or(schedule["cron"].as_str());
    if let Some(cron) = cron {
        return when::Cron::read(cron).map(|_| cron.to_owned());
    }
    let minutes = schedule["everyMs"].as_u64().map(|ms| ms / 60_000).or(schedule["minutes"].as_u64())?;
    match minutes {
        1..=59 if 60 % minutes == 0 => Some(format!("*/{minutes} * * * *")),
        60 => Some("0 * * * *".into()),
        m if m % 60 == 0 && m < 1440 && 24 % (m / 60) == 0 => Some(format!("0 */{} * * *", m / 60)),
        1440 => Some("0 9 * * *".into()),
        10080 => Some("0 9 * * 1".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brings_notes_and_schedules_but_no_keys() {
        let user = std::env::temp_dir().join(format!("x-agents-bring-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&user);
        let put = |name: &str, text: &str| {
            let file = user.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let root = ".openclaw/workspace";
        put(&format!("{root}/IDENTITY.md"), "# Tôi\n- **Name:** Mực\n");
        put(&format!("{root}/SOUL.md"), "Nói ngắn.\n");
        put(&format!("{root}/USER.md"), "Chủ thích trà.\n");
        put(&format!("{root}/TOOLS.md"), "token: ghp_0123456789abcdefghij0123456789\n");
        put(&format!("{root}/memory/2026-01-02.md"), "Đã chọn xanh.\n");
        put(&format!("{root}/skills/doc/xem/SKILL.md"), "---\nname: xem\n---\n");
        put(&format!("{root}/.env"), "KEY=1\n");
        put(".openclaw/agents/main/agent/auth.json", "{}");
        put(
            ".openclaw/cron/jobs.json",
            r#"{"jobs":[{"name":"Sáng","agentId":"main","enabled":true,"schedule":{"kind":"cron","expr":"0 8 * * *"},
            "payload":{"kind":"agentTurn","message":"Tóm tắt thư"}},
            {"name":"Của người khác","agentId":"khac","schedule":{"expr":"0 1 * * *"},"payload":{"message":"x"}},
            {"name":"Lẻ","schedule":{"kind":"every","everyMs":420000},"payload":{"message":"x"}}]}"#,
        );
        put(".hermes/SOUL.md", "h");
        let found = find(&user);
        let names: Vec<_> = found.iter().map(|o| (o.app.as_str(), o.name.as_str())).collect();
        assert_eq!(names, [("OpenClaw", "Mực"), ("Hermes", "Hermes")]);
        let load = load(&found[0].folder).unwrap();
        assert!(load.files["SOUL.md"].starts_with("Nói ngắn.") && load.files["MEMORY.md"].contains("trà"));
        assert!(load.files.contains_key("skills/xem/SKILL.md"));
        assert!(load.files.contains_key("memory/2026-01-02.md"));
        let all = format!("{:?} {:?}", load.files, load.plan);
        assert!(!all.contains("ghp_") && !all.contains("KEY=1"), "{all}");
        assert!(load.plan.stays.iter().any(|(w, _)| w == "TOOLS.md"));
        assert_eq!(load.routines.len(), 1);
        assert!(!load.routines[0].on);
        std::fs::remove_dir_all(user).unwrap();
    }
}
