//! Plugin đã cài trên máy này. Việc tải và cài nằm ở `x-agents-update`; ở đây chỉ đọc xem có gì và chạy thế nào.

use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

pub const BROWSER: &str = "browser";
pub const OFFICE: &str = "office";

/// Một bản đã cài, ghi trong `plugins/<mã>.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub version: String,
    /// Chương trình và tham số, đường dẫn tính từ thư mục `plugins`.
    pub exe: String,
    pub args: Vec<String>,
    /// Các thư mục trong kho mà bản này dùng.
    pub parts: Vec<String>,
    /// Chỗ chiếm trên đĩa.
    pub disk: u64,
    /// Bản ngay trước, để quay về nếu bản này không mở được.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Installed>>,
    /// Bản đã thử và không mở được: đừng tự cài lại.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bad: Option<String>,
}

impl Paths {
    pub fn plugins(&self) -> PathBuf {
        self.home.join("plugins")
    }

    pub fn plugin_record(&self, id: &str) -> PathBuf {
        self.plugins().join(format!("{id}.json"))
    }

    /// Dữ liệu của plugin (đăng nhập, lịch sử). Gỡ plugin thì hỏi riêng rồi mới xoá.
    pub fn plugin_data(&self, id: &str) -> PathBuf {
        self.plugins().join("data").join(id)
    }
}

pub fn installed(paths: &Paths, id: &str) -> Option<Installed> {
    serde_json::from_slice(&std::fs::read(paths.plugin_record(id)).ok()?).ok()
}

pub fn record(paths: &Paths, id: &str, what: &Installed) -> std::io::Result<()> {
    std::fs::create_dir_all(paths.plugins())?;
    let body = serde_json::to_vec_pretty(what).map_err(std::io::Error::other)?;
    crate::paths::write_atomic(&paths.plugin_record(id), &body)
}

impl Installed {
    pub fn command(&self, paths: &Paths) -> Command {
        let root = paths.plugins();
        let mut command = Command::new(root.join(&self.exe));
        command.args(self.args.iter().map(|a| root.join(a)));
        command
    }
}

/// Bản mới không mở được thì quay về bản trước. Trả lại bản sẽ dùng, nếu có.
pub fn fall_back(paths: &Paths, id: &str) -> Option<Installed> {
    let now = installed(paths, id)?;
    let mut before = *now.before?;
    before.bad = Some(now.version);
    record(paths, id, &before).ok()?;
    Some(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_version_gives_way_to_the_one_before() {
        let paths = Paths::at(std::env::temp_dir().join(format!("x-agents-plugin-{}", std::process::id())));
        assert!(installed(&paths, "a").is_none() && fall_back(&paths, "a").is_none());
        let one = Installed { version: "1.0.0".into(), exe: "kho/x/a".into(), ..Default::default() };
        let two =
            Installed { version: "1.1.0".into(), before: Some(Box::new(one.clone())), ..Default::default() };
        record(&paths, "a", &two).unwrap();
        let back = fall_back(&paths, "a").unwrap();
        assert_eq!((back.version.as_str(), back.bad.as_deref()), ("1.0.0", Some("1.1.0")));
        assert_eq!(installed(&paths, "a"), Some(back));
        assert!(fall_back(&paths, "a").is_none(), "không còn bản nào để lùi");
        std::fs::remove_dir_all(paths.home).unwrap();
    }
}
