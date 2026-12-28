//! Danh sách dự án, lưu ở `projects.json`. Worktree không lưu: git là nguồn đúng duy nhất.

use crate::git;
use crate::paths::{Paths, write_atomic};
use crate::proto::Project;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    id: String,
    name: String,
    path: PathBuf,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    setup: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    projects: Vec<Entry>,
}

pub struct Store {
    paths: Paths,
    saved: Mutex<Saved>,
}

impl Store {
    pub fn open(paths: Paths) -> Result<Self, String> {
        let file = paths.projects();
        let saved = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                // Giữ lại bản hỏng để cứu bằng tay, không ghi đè.
                let aside = file.with_extension("json.hong");
                eprintln!("projects.json is damaged ({e}), moved to {}", aside.display());
                let _ = std::fs::rename(&file, aside);
                Saved::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(t!("Could not read {}: {e}", file.display())),
        };
        Ok(Self { paths, saved: Mutex::new(saved) })
    }

    fn change<T>(&self, f: impl FnOnce(&mut Saved) -> Result<T, String>) -> Result<T, String> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let before = saved.projects.clone();
        let out = f(&mut saved)?;
        if saved.projects != before {
            let bytes = serde_json::to_vec_pretty(&*saved).map_err(|e| e.to_string())?;
            if let Err(e) = write_atomic(&self.paths.projects(), &bytes) {
                saved.projects = before;
                return Err(t!("Could not save the project list: {e}"));
            }
        }
        Ok(out)
    }

    fn entry(&self, id: &str) -> Result<Entry, String> {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        // Cho phép gọi bằng tên ở CLI khi tên không trùng.
        let mut named = saved.projects.iter().filter(|p| p.name == id);
        saved
            .projects
            .iter()
            .find(|p| p.id == id)
            .or_else(|| named.next().filter(|_| named.next().is_none()))
            .cloned()
            .ok_or_else(|| t!("There is no project \"{id}\""))
    }

    pub fn list(&self) -> Vec<Project> {
        let entries = self.saved.lock().unwrap_or_else(|e| e.into_inner()).projects.clone();
        entries.into_iter().map(describe).collect()
    }

    pub fn add(&self, path: &Path) -> Result<Project, String> {
        let real = crate::os::real(path).map_err(|e| t!("Could not open {}: {e}", path.display()))?;
        if !real.is_dir() {
            return Err(t!("{} is not a folder", path.display()));
        }
        // Chọn nhầm worktree phụ hay thư mục con thì vẫn thêm đúng dự án.
        let root = git::main_checkout(&real)?.unwrap_or(real);
        let entry = self.change(|saved| {
            if let Some(old) = saved.projects.iter().find(|p| p.path == root) {
                return Ok(old.clone());
            }
            let name = root.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
            let base = git::slug(&name).to_lowercase();
            let id = (1..)
                .map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") })
                .find(|id| saved.projects.iter().all(|p| p.id != *id))
                .expect("there is always a free id");
            let entry = Entry { id, name, path: root, setup: String::new() };
            saved.projects.push(entry.clone());
            Ok(entry)
        })?;
        Ok(describe(entry))
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        let id = self.entry(id)?.id;
        self.change(|saved| {
            saved.projects.retain(|p| p.id != id);
            Ok(())
        })
    }

    pub fn set_setup(&self, id: &str, setup: &str) -> Result<(), String> {
        let id = self.entry(id)?.id;
        self.change(|saved| {
            for p in saved.projects.iter_mut().filter(|p| p.id == id) {
                p.setup = setup.trim().to_owned();
            }
            Ok(())
        })
    }

    pub fn repo(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.entry(id)?.path)
    }

    /// Nơi đặt worktree mới của dự án.
    pub fn worktree_parent(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.paths.worktrees().join(self.entry(id)?.id))
    }
}

fn describe(entry: Entry) -> Project {
    let (git, worktrees, problem) = if !entry.path.is_dir() {
        (false, Vec::new(), Some(t!("Folder not found").to_owned()))
    } else {
        match git::worktrees(&entry.path) {
            Ok(list) => (true, list, None),
            Err(e) if e.contains("not a git repository") => (false, Vec::new(), None),
            Err(e) => (false, Vec::new(), Some(e)),
        }
    };
    Project { id: entry.id, name: entry.name, path: entry.path, git, worktrees, problem, setup: entry.setup }
}
