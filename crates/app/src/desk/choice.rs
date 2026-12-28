//! Lựa chọn khi điều khiển từ xa. Thói quen tay (phím, chuột, chép dán) dùng chung cho mọi máy; cách xem (màn hình,
//! độ phân giải, tiếng) thì mỗi máy một kiểu.

use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use x_agents_meet::{Quality, Wants};

/// ⌘ và ⌃ của Mac thành phím gì bên Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Cả hai đều là Ctrl.
    #[default]
    Both,
    /// ⌘ là Ctrl, ⌃ là phím Windows.
    Swapped,
    /// ⌘ là phím Windows, ⌃ là Ctrl.
    Straight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Copying {
    #[default]
    Both,
    /// Chỉ từ máy này sang máy kia.
    There,
    /// Chỉ từ máy kia về máy này.
    Here,
    Off,
}

impl Copying {
    pub fn sends(self) -> bool {
        matches!(self, Self::Both | Self::There)
    }

    pub fn receives(self) -> bool {
        matches!(self, Self::Both | Self::Here)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    pub command: Command,
    /// Toàn màn hình thì ⌘Tab, ⌘Space, ⌃← cũng sang máy kia.
    pub grab: bool,
    /// Phần trăm.
    pub wheel: u32,
    /// Cuộn ngược chiều với Mac.
    pub flip: bool,
    pub copying: Copying,
    /// Khoá máy kia khi thôi xem.
    pub lock: bool,
    /// Tắt loa máy kia trong lúc điều khiển.
    pub quiet: bool,
    /// Đưa hình thẳng lên màn hình, không qua lớp giao diện.
    pub direct: bool,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            command: Command::Both,
            grab: false,
            wheel: 100,
            flip: false,
            copying: Copying::Both,
            lock: false,
            quiet: false,
            direct: false,
        }
    }
}

/// Độ phân giải của máy kia trong lúc xem.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// Gần với màn hình của máy này nhất.
    #[default]
    Mine,
    /// Để nguyên như máy kia.
    Theirs,
    Exact(u32, u32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub display: Option<usize>,
    pub scale: Scale,
    pub quality: Quality,
    pub muted: bool,
}

impl View {
    /// `mine` là cỡ màn hình đang chứa cửa sổ, tính bằng điểm ảnh thật.
    pub fn wants(&self, habits: &Habits, mine: Option<(u32, u32)>) -> Wants {
        Wants {
            display: self.display,
            size: match self.scale {
                Scale::Mine => mine,
                Scale::Theirs => None,
                Scale::Exact(w, h) => Some((w, h)),
            },
            quality: self.quality,
            quiet: habits.quiet,
            lock: habits.lock,
            copies: habits.copying.receives(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub habits: Habits,
    /// Theo khoá của từng máy.
    views: BTreeMap<String, View>,
    #[serde(skip)]
    file: PathBuf,
}

impl Global for Choices {}

impl Choices {
    pub fn load(file: PathBuf) -> Self {
        let read = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut own: Self = read.unwrap_or_default();
        own.habits.wheel = own.habits.wheel.clamp(25, 400);
        Self { file, ..own }
    }

    pub fn view(&self, machine: &str) -> View {
        self.views.get(machine).cloned().unwrap_or_default()
    }

    pub fn view_mut(&mut self, machine: &str) -> &mut View {
        self.views.entry(machine.to_owned()).or_default()
    }

    pub fn forget(&mut self, machine: &str) {
        self.views.remove(machine);
    }

    fn save(&self) {
        let done = serde_json::to_vec_pretty(self).map_err(|e| e.to_string()).and_then(|bytes| {
            let draft = self.file.with_extension("tam");
            std::fs::create_dir_all(self.file.parent().unwrap_or(&self.file)).map_err(|e| e.to_string())?;
            std::fs::write(&draft, bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&draft, &self.file).map_err(|e| e.to_string())
        });
        if let Err(e) = done {
            eprintln!("could not save the remote control choices: {e}");
        }
    }
}

/// Đổi rồi lưu ngay. Mọi cửa sổ đang mở đều biết.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Choices)) {
    let all = cx.global_mut::<Choices>();
    f(all);
    all.save();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_each_machine_on_its_own() {
        let file = std::env::temp_dir().join(format!("x-agents-lua-chon-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut all = Choices::load(file.clone());
        assert_eq!(all.view("a"), View::default());
        all.view_mut("a").scale = Scale::Exact(1920, 1080);
        all.view_mut("a").muted = true;
        all.habits.command = Command::Swapped;
        all.save();
        let again = Choices::load(file.clone());
        assert_eq!((again.view("a"), again.view("b")), (all.view("a"), View::default()));
        assert_eq!(again.habits, all.habits);
        // Bản cũ thiếu mục nào thì mục đó lấy mặc định.
        std::fs::write(&file, r#"{"habits":{"wheel":9000}}"#).unwrap();
        assert_eq!(Choices::load(file.clone()).habits, Habits { wheel: 400, ..Habits::default() });
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn asks_for_the_right_size() {
        let (habits, mine) = (Habits::default(), Some((2560, 1664)));
        let size = |scale| View { scale, ..View::default() }.wants(&habits, mine).size;
        assert_eq!(size(Scale::Mine), mine);
        assert_eq!(size(Scale::Theirs), None);
        assert_eq!(size(Scale::Exact(1280, 720)), Some((1280, 720)));
    }
}
