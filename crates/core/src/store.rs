//! Danh sách dự án, lưu ở `projects.json`. Worktree không lưu: git là nguồn đúng duy nhất.

use crate::forges::{Forge, Login};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folders: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    logins: Vec<Login>,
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
        bind(&paths, &saved);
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
            bind(&self.paths, &saved);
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
            let entry =
                Entry { id, name, path: root, setup: String::new(), folders: Vec::new(), logins: Vec::new() };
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

    /// `login` trống là dùng tài khoản chung của máy.
    pub fn set_login(&self, id: &str, forge: Forge, login: Option<&Login>) -> Result<(), String> {
        let id = self.entry(id)?.id;
        self.change(|saved| {
            for p in saved.projects.iter_mut().filter(|p| p.id == id) {
                p.logins.retain(|l| l.forge != forge);
                p.logins.extend(login.cloned());
            }
            Ok(())
        })
    }

    pub fn link(&self, id: &str, folder: &Path) -> Result<(), String> {
        let entry = self.entry(id)?;
        let real = crate::os::real(folder).map_err(|e| t!("Could not open {}: {e}", folder.display()))?;
        if !real.is_dir() {
            return Err(t!("{} is not a folder", folder.display()));
        }
        if real.starts_with(&entry.path) {
            return Err(t!("{} is already inside this project", real.display()));
        }
        self.change(|saved| {
            for p in saved.projects.iter_mut().filter(|p| p.id == entry.id) {
                if !p.folders.contains(&real) {
                    p.folders.push(real.clone());
                }
            }
            Ok(())
        })
    }

    pub fn unlink(&self, id: &str, folder: &Path) -> Result<(), String> {
        let id = self.entry(id)?.id;
        self.change(|saved| {
            saved.projects.iter_mut().filter(|p| p.id == id).for_each(|p| p.folders.retain(|f| f != folder));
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

/// Thư mục ngoài đi kèm dự án đang mở ở `place`. Đọc thẳng từ đĩa: hook của agent cũng gọi mà không qua daemon.
pub fn folders_at(paths: &Paths, place: &Path) -> Vec<PathBuf> {
    let saved = std::fs::read(paths.projects()).ok();
    let saved: Saved = saved.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if saved.projects.iter().all(|p| p.folders.is_empty()) {
        return Vec::new();
    }
    let own = paths.worktrees();
    let within = |p: &&Entry| place.starts_with(&p.path) || place.starts_with(own.join(&p.id));
    // Dự án lồng nhau thì lấy cái sâu nhất.
    let found =
        saved.projects.iter().filter(within).max_by_key(|p| p.path.components().count()).or_else(|| {
            // Worktree tạo bằng tay ở chỗ khác.
            let main = git::main_checkout(place).ok()??;
            saved.projects.iter().find(|p| p.path == main)
        });
    found.map(|p| p.folders.iter().filter(|f| f.is_dir()).cloned().collect()).unwrap_or_default()
}

/// Lời kể cho agent về các thư mục ngoài. Viết bằng tiếng Anh vì đây là lời cho agent, không phải cho người.
pub fn about_folders(folders: &[PathBuf]) -> Option<String> {
    let all: Vec<_> = folders.iter().map(|f| format!("- {}", f.display())).collect();
    (!all.is_empty()).then(|| {
        format!(
            "The user linked these folders to this project as extra context. They live outside the working \
             directory; read them when the task touches them:\n{}",
            all.join("\n")
        )
    })
}

fn bind(paths: &Paths, saved: &Saved) {
    crate::forges::bind(paths, saved.projects.iter().map(|p| (p.path.clone(), p.logins.clone())).collect());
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
    Project {
        id: entry.id,
        name: entry.name,
        path: entry.path,
        git,
        worktrees,
        problem,
        setup: entry.setup,
        folders: entry.folders,
        logins: entry.logins,
    }
}
