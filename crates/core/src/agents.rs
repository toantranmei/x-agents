//! Các agent mở được từ menu tab mới: lệnh chạy, model, mức suy nghĩ.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Claude,
    Codex,
    Cursor,
}

pub const KINDS: [Kind; 3] = [Kind::Claude, Kind::Codex, Kind::Cursor];

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Giá trị truyền cho lệnh.
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Claude => "Claude",
            Kind::Codex => "Codex",
            Kind::Cursor => "Cursor",
        }
    }

    /// Tên trong giao thức và dòng lệnh.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Codex => "codex",
            Kind::Cursor => "cursor",
        }
    }

    pub fn default_command(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Codex => "codex",
            Kind::Cursor => "cursor-agent",
        }
    }

    /// Mức suy nghĩ khi không chọn model cụ thể.
    fn efforts(self) -> Vec<String> {
        let all: &[&str] = match self {
            Kind::Claude => &["low", "medium", "high", "xhigh", "max"],
            Kind::Codex => &["low", "medium", "high", "xhigh"],
            Kind::Cursor => &[],
        };
        all.iter().map(|e| (*e).to_owned()).collect()
    }

    pub fn models(self) -> Vec<Model> {
        let known = |list: &[(&str, &str)]| {
            list.iter()
                .map(|(id, label)| Model {
                    id: (*id).into(),
                    label: (*label).into(),
                    efforts: self.efforts(),
                })
                .collect()
        };
        match self {
            // Tên ngắn luôn trỏ tới bản mới nhất mà tài khoản dùng được.
            Kind::Claude => {
                known(&[("opus", "Opus"), ("fable", "Fable"), ("sonnet", "Sonnet"), ("haiku", "Haiku")])
            }
            // Codex tự ghi danh sách model của tài khoản ra file này.
            Kind::Codex => std::env::var_os("CODEX_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".codex")))
                .and_then(|dir| std::fs::read(dir.join("models_cache.json")).ok())
                .and_then(|bytes| codex_models(&bytes))
                .unwrap_or_else(|| {
                    known(&[
                        ("gpt-6.2-sol", "GPT-6.2-Sol"),
                        ("gpt-6.2-astra", "GPT-6.2-Astra"),
                        ("gpt-6.1-terra", "GPT-6.1-Terra"),
                        ("gpt-6-luna", "GPT-6-Luna"),
                    ])
                }),
            Kind::Cursor => Vec::new(),
        }
    }

    pub fn efforts_for(self, model: Option<&Model>) -> Vec<String> {
        model.map_or_else(|| self.efforts(), |m| m.efforts.clone())
    }

    /// Lệnh đầy đủ để chạy trong shell của người dùng.
    pub fn launch(self, command: &str, model: Option<&str>, effort: Option<&str>, prompt: &str) -> String {
        let mut out = command.trim().to_owned();
        if let Some(model) = model {
            out += &format!(" --model {}", quote(model));
        }
        if let Some(effort) = effort {
            out += &match self {
                Kind::Claude => format!(" --effort {}", quote(effort)),
                Kind::Codex => format!(" -c model_reasoning_effort={}", quote(effort)),
                Kind::Cursor => String::new(),
            };
        }
        let prompt = prompt.trim();
        if !prompt.is_empty() {
            // `--` để lời nhắc bắt đầu bằng dấu gạch không bị hiểu thành tuỳ chọn.
            out += &format!(" -- {}", quote(prompt));
        }
        out
    }
}

/// Thêm vào lệnh mở agent những thư mục ngoài mà nó được đọc và sửa.
pub fn with_folders(kind: Kind, line: &str, folders: &[std::path::PathBuf]) -> String {
    // Cursor chưa có lựa chọn này.
    if kind == Kind::Cursor {
        return line.into();
    }
    let (head, tail) = match line.find(" -- ") {
        Some(at) => line.split_at(at),
        None => (line, ""),
    };
    let mut out = head.trim_end().to_owned();
    for folder in folders {
        let folder = quote(&folder.display().to_string());
        // Lệnh mở lại phiên cũ đã mang theo từ lần trước.
        if !out.contains(&format!("--add-dir {folder}")) {
            out += &format!(" --add-dir {folder}");
        }
    }
    out + tail
}

fn quote(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
    if !s.is_empty() && s.chars().all(plain) { s.into() } else { format!("'{}'", s.replace('\'', r"'\''")) }
}

fn codex_models(bytes: &[u8]) -> Option<Vec<Model>> {
    #[derive(Deserialize)]
    struct Cache {
        models: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        slug: String,
        display_name: Option<String>,
        visibility: Option<String>,
        #[serde(default)]
        supported_reasoning_levels: Vec<Level>,
    }
    #[derive(Deserialize)]
    struct Level {
        effort: String,
    }
    let cache: Cache = serde_json::from_slice(bytes).ok()?;
    let models: Vec<Model> = cache
        .models
        .into_iter()
        .filter(|m| m.visibility.as_deref().is_none_or(|v| v == "list"))
        .map(|m| Model {
            label: m.display_name.unwrap_or_else(|| m.slug.clone()),
            id: m.slug,
            efforts: m.supported_reasoning_levels.into_iter().map(|l| l.effort).collect(),
        })
        .collect();
    (!models.is_empty()).then_some(models)
}

/// Lệnh chạy của từng agent; để trống là ẩn khỏi menu. Lưu trong `agents.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commands {
    pub claude: String,
    pub codex: String,
    pub cursor: String,
}

impl Default for Commands {
    fn default() -> Self {
        let own = |k: Kind| k.default_command().to_owned();
        Self { claude: own(Kind::Claude), codex: own(Kind::Codex), cursor: own(Kind::Cursor) }
    }
}

impl Commands {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn get(&self, kind: Kind) -> &str {
        match kind {
            Kind::Claude => self.claude.trim(),
            Kind::Codex => self.codex.trim(),
            Kind::Cursor => self.cursor.trim(),
        }
    }

    pub fn shown(&self) -> impl Iterator<Item = Kind> + '_ {
        KINDS.into_iter().filter(|&k| !self.get(k).is_empty())
    }

    /// Agent đang chạy trong một terminal, đoán từ lệnh đã mở nó.
    pub fn of(&self, launched: &str) -> Option<Kind> {
        self.shown().find(|&k| {
            launched
                .strip_prefix(self.get(k))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_safe_commands() {
        let l = |k: Kind, m, e, p| k.launch(k.default_command(), m, e, p);
        assert_eq!(l(Kind::Claude, None, None, " "), "claude");
        assert_eq!(
            l(Kind::Claude, Some("opus"), Some("high"), "sửa lỗi; rm -rf 'x'"),
            r"claude --model opus --effort high -- 'sửa lỗi; rm -rf '\''x'\'''"
        );
        assert_eq!(
            l(Kind::Codex, Some("gpt-6-luna"), Some("low"), ""),
            "codex --model gpt-6-luna -c model_reasoning_effort=low"
        );
        assert_eq!(Kind::Claude.launch("claude-p", None, None, ""), "claude-p");
    }

    #[test]
    fn adds_outside_folders_before_the_task() {
        let folders = ["/a/tai lieu".into(), "/b".into()];
        let with = |kind, line: &str| with_folders(kind, line, &folders);
        assert_eq!(
            with(Kind::Claude, "claude --model opus -- 'sửa -- lỗi'"),
            "claude --model opus --add-dir '/a/tai lieu' --add-dir /b -- 'sửa -- lỗi'"
        );
        // Mở lại phiên cũ bằng lệnh đã có sẵn thì không thêm lần hai.
        let once = with(Kind::Codex, "codex resume x");
        assert_eq!(once, "codex resume x --add-dir '/a/tai lieu' --add-dir /b");
        assert_eq!(with(Kind::Codex, &once), once);
        assert_eq!(with(Kind::Cursor, "cursor-agent"), "cursor-agent");
    }

    #[test]
    fn recognises_agents_by_whole_words() {
        let c = Commands { claude: "claude-p".into(), codex: String::new(), ..Commands::default() };
        assert_eq!(c.of("claude-p --model opus"), Some(Kind::Claude));
        assert_eq!(c.of("claude-pro"), None);
        assert_eq!(c.of("npm run dev"), None);
        assert_eq!(c.shown().collect::<Vec<_>>(), [Kind::Claude, Kind::Cursor]);
    }

    #[test]
    fn reads_codex_model_cache() {
        let json = br#"{"models":[{"slug":"a","display_name":"A","visibility":"list","supported_reasoning_levels":[{"effort":"low","description":""}]},{"slug":"b","visibility":"hide"}]}"#;
        let models = codex_models(json).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].efforts, ["low"]);
        assert!(codex_models(b"{}").is_none());
    }
}
