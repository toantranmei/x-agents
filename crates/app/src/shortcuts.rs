//! Phím tắt đổi được. Mỗi việc có phím mặc định cho Mac và cho máy khác; người dùng đổi thì lưu vào `keys.json`.

use crate::root::*;
use gpui::{Action, App, KeyBinding, Keystroke, OperatingSystem};
use std::collections::BTreeMap;
use std::sync::RwLock;

pub struct Shortcut {
    /// Tên lưu trong file.
    pub id: &'static str,
    pub label: &'static str,
    mac: &'static str,
    other: &'static str,
    pub action: fn() -> Box<dyn Action>,
}

macro_rules! shortcuts {
    ($($action:ident, $id:literal, $label:literal, $mac:literal, $other:literal;)*) => {
        pub const ALL: &[Shortcut] = &[$(Shortcut {
            id: $id,
            label: $label,
            mac: $mac,
            other: $other,
            action: || Box::new($action),
        }),*];
    };
}

shortcuts! {
    Jump, "nhay", "Nhảy nhanh", "cmd-j", "ctrl-shift-j";
    NewTab, "tab-moi", "Tab mới", "cmd-t", "ctrl-shift-t";
    NewAgent, "agent-moi", "Mở agent", "cmd-alt-t", "ctrl-shift-a";
    NewWorktree, "worktree-moi", "Worktree mới", "cmd-n", "ctrl-shift-n";
    AddProject, "them-du-an", "Thêm dự án", "cmd-o", "ctrl-shift-o";
    CloseTerminal, "dong", "Đóng ô đang chọn", "cmd-w", "ctrl-shift-w";
    ReopenTab, "mo-lai", "Mở lại tab vừa đóng", "cmd-shift-t", "ctrl-alt-shift-t";
    RenameTab, "doi-ten", "Đổi tên tab", "f2", "f2";
    SplitRight, "chia-phai", "Chia sang phải", "cmd-d", "ctrl-shift-d";
    SplitDown, "chia-duoi", "Chia xuống dưới", "cmd-shift-d", "ctrl-shift-e";
    ZoomPane, "phong-o", "Phóng to ô đang chọn", "cmd-shift-enter", "ctrl-shift-enter";
    EvenPanes, "chia-deu", "Chia đều các ô và khung", "", "";
    TabLeft, "dua-tab-trai", "Đưa tab sang trái", "", "";
    TabRight, "dua-tab-phai", "Đưa tab sang phải", "", "";
    NextTab, "tab-sau", "Tab sau", "cmd-shift-]", "ctrl-pagedown";
    PreviousTab, "tab-truoc", "Tab trước", "cmd-shift-[", "ctrl-pageup";
    RecentTab, "tab-vua-dung", "Tab vừa dùng (giữ phím để chọn)", "ctrl-tab", "ctrl-tab";
    RecentTabBack, "tab-vua-dung-nguoc", "Tab vừa dùng, đi ngược", "ctrl-shift-tab", "ctrl-shift-tab";
    PopOut, "tach-cua-so", "Đưa tab ra cửa sổ mới", "", "";
    ShowPast, "phien-cu", "Phiên cũ của agent", "cmd-shift-y", "ctrl-alt-y";
    PlaceBack, "lui", "Về chỗ vừa xem", "cmd-alt-left", "ctrl-alt-left";
    PlaceForward, "tien", "Tới lại chỗ vừa rời", "cmd-alt-right", "ctrl-alt-right";
    NextPlace, "cho-sau", "Worktree sau", "cmd-alt-down", "ctrl-alt-down";
    PreviousPlace, "cho-truoc", "Worktree trước", "cmd-alt-up", "ctrl-alt-up";
    ToggleTree, "cay", "Cây thư mục", "cmd-shift-e", "ctrl-alt-e";
    ShowChanges, "thay-doi", "Thay đổi và commit", "cmd-shift-g", "ctrl-shift-g";
    FindInFiles, "tim-ca-du-an", "Tìm chữ trong cả dự án", "cmd-shift-f", "ctrl-alt-f";
    ShowHistory, "lich-su", "Lịch sử commit", "cmd-shift-h", "ctrl-alt-h";
    SwitchBranch, "doi-nhanh", "Đổi nhánh", "", "";
    PinTab, "ghim-tab", "Ghim hoặc bỏ ghim tab", "", "";
    ShowWeb, "web", "Trình duyệt", "cmd-shift-b", "ctrl-alt-b";
    CleanUp, "don", "Xem và dọn ổ đĩa", "", "";
    FindText, "tim", "Tìm trong terminal hoặc file", "cmd-f", "ctrl-shift-f";
    ClearTerminal, "xoa-man", "Xoá màn hình terminal", "cmd-k", "ctrl-shift-k";
    ToggleSidebar, "cot-trai", "Ẩn hoặc hiện cột dự án", "cmd-b", "ctrl-shift-b";
    NewWindow, "cua-so-moi", "Đưa worktree sang cửa sổ mới", "cmd-shift-n", "ctrl-alt-n";
    ScaleUp, "phong-giao-dien", "Phóng to giao diện", "cmd-alt-=", "ctrl-alt-=";
    ScaleDown, "thu-giao-dien", "Thu nhỏ giao diện", "cmd-alt--", "ctrl-alt--";
    ScaleReset, "giao-dien-goc", "Giao diện cỡ gốc", "cmd-alt-0", "ctrl-alt-0";
    OpenSettings, "cai-dat", "Cài đặt", "cmd-,", "ctrl-,";
}

/// Phím người dùng đã đổi: tên việc → phím. Chữ trống là bỏ phím.
static CHANGED: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

pub fn changed() -> BTreeMap<String, String> {
    CHANGED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_changed(map: BTreeMap<String, String>) {
    *CHANGED.write().unwrap_or_else(|e| e.into_inner()) = map;
}

impl Shortcut {
    pub fn default_keys(&self) -> &'static str {
        if cfg!(target_os = "macos") { self.mac } else { self.other }
    }

    pub fn keys(&self) -> String {
        // File sửa tay sai thì coi như không có.
        let own = changed().remove(self.id).filter(|k| k.is_empty() || parses(k));
        own.unwrap_or_else(|| self.default_keys().into())
    }
}

fn parses(keys: &str) -> bool {
    !keys.contains(char::is_whitespace) && Keystroke::parse_with_os(keys, os()).is_ok()
}

fn os() -> OperatingSystem {
    if cfg!(target_os = "macos") { OperatingSystem::Mac } else { OperatingSystem::Linux }
}

pub fn find(id: &str) -> Option<&'static Shortcut> {
    ALL.iter().find(|s| s.id == id)
}

pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let all = ALL.iter().map(|s| (s, s.keys())).filter(|(_, keys)| !keys.is_empty());
    all.filter_map(|(s, keys)| KeyBinding::load(&keys, (s.action)(), None, false, None, cx).ok()).collect()
}

/// Phím vừa bấm, viết lại để lưu. Lỗi là câu giải thích vì sao không dùng được.
pub fn record(id: &str, stroke: &Keystroke) -> Result<String, String> {
    let m = &stroke.modifiers;
    let function = stroke.key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
    if !(m.control || m.alt || m.platform || function) {
        return Err("Cần kèm ⌘, Ctrl hoặc Alt, để không trùng với chữ bạn gõ.".into());
    }
    // Ctrl kèm một chữ là lệnh của chương trình trong terminal, như Ctrl+C.
    if m.control && !m.alt && !m.platform && !m.shift && stroke.key.chars().count() == 1 && stroke.key != ","
    {
        return Err("Ctrl kèm một chữ là phím của chương trình trong terminal.".into());
    }
    let keys = stroke.unparse(os());
    match ALL.iter().find(|s| s.id != id && s.keys() == keys) {
        Some(other) => Err(format!("{} đang dùng cho \"{}\".", show(&keys), other.label)),
        None if !parses(&keys) => Err("Không dùng được phím này.".into()),
        None => Ok(keys),
    }
}

/// `cmd-shift-t` → `⇧⌘T` trên Mac, `Ctrl+Shift+T` ở nơi khác.
pub fn show(keys: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut rest = keys;
    let mut mods = Vec::new();
    while let Some((head, tail)) = rest.split_once('-').filter(|(h, t)| !h.is_empty() && !t.is_empty()) {
        mods.push(head);
        rest = tail;
    }
    let key = match rest {
        "enter" if mac => "↩".into(),
        "down" => "↓".into(),
        "up" => "↑".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "pagedown" => "PageDown".into(),
        "pageup" => "PageUp".into(),
        key if key.chars().count() == 1 || key.starts_with('f') => key.to_uppercase(),
        key => key[..1].to_uppercase() + &key[1..],
    };
    if mac {
        // Thứ tự Apple dùng: ⌃⌥⇧⌘.
        let order = [("ctrl", "⌃"), ("alt", "⌥"), ("shift", "⇧"), ("cmd", "⌘")];
        let signs: String = order.iter().filter(|(m, _)| mods.contains(m)).map(|(_, s)| *s).collect();
        return signs + &key;
    }
    let order = [("super", "Super"), ("ctrl", "Ctrl"), ("alt", "Alt"), ("shift", "Shift")];
    let names = order.iter().filter(|(m, _)| mods.contains(m)).map(|(_, s)| *s);
    names.chain([key.as_str()]).collect::<Vec<_>>().join("+")
}

/// Phím đang dùng cho một việc, viết để đọc.
pub fn hint(id: &str) -> Option<String> {
    find(id).map(Shortcut::keys).filter(|k| !k.is_empty()).map(|k| show(&k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_unique() {
        for keys in [|s: &Shortcut| s.mac, |s: &Shortcut| s.other] {
            let mut all: Vec<_> = ALL.iter().map(keys).filter(|k| !k.is_empty()).collect();
            for keys in &all {
                assert!(Keystroke::parse_with_os(keys, OperatingSystem::Mac).is_ok(), "{keys}");
            }
            let count = all.len();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), count);
        }
    }

    #[test]
    fn records_only_usable_keys() {
        let stroke = |s: &str| Keystroke::parse_with_os(s, OperatingSystem::Linux).unwrap();
        assert!(record("nhay", &stroke("j")).is_err());
        assert!(record("nhay", &stroke("ctrl-c")).is_err());
        assert_eq!(record("nhay", &stroke("ctrl-alt-j")).unwrap(), "ctrl-alt-j");
        assert_eq!(record("doi-ten", &stroke("f2")).unwrap(), "f2");
        assert!(record("nhay", &stroke("f2")).unwrap_err().contains("Đổi tên tab"));
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(show("ctrl-shift-t"), "Ctrl+Shift+T");
            assert_eq!(show("ctrl--"), "Ctrl+-");
            assert_eq!(show("ctrl-alt-down"), "Ctrl+Alt+↓");
        }
    }
}
