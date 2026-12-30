//! Phần chỉ plugin Trình duyệt mới có: tab riêng của agent, câu hỏi của trang, file đang tải, hình đi thẳng tới app.

use super::*;
use std::collections::HashMap;

/// Trang đang cần người trả lời.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebAsk {
    pub id: u64,
    /// `alert`, `confirm`, `prompt`, `beforeunload`, `quyen`, `chung-chi`, `mat-khau`.
    pub kind: String,
    pub from: String,
    pub text: String,
    /// Chữ có sẵn trong ô của `prompt`.
    pub value: String,
    /// Của tab nào.
    pub tab: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebFile {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub got: u64,
    pub total: u64,
    /// `dang-tai`, `dut`, `xong`, `huy`, `hong`.
    pub state: String,
}

/// Một chỗ bạn chỉ trên trang cho agent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub n: u32,
    pub label: String,
    /// Selector, component, file nguồn, HTML…
    pub text: String,
    /// Hình chụp, nằm ở máy chạy trình duyệt.
    pub shot: String,
    pub note: String,
}

/// Những chỗ đã chỉ, viết thành chữ để đưa cho agent.
pub fn marked(url: &str, marks: &[Mark]) -> String {
    let one = |m: &Mark| {
        let note = if m.note.is_empty() { &m.label } else { &m.note };
        let mut lines = vec![format!("{}. {note}", m.n)];
        if !m.note.is_empty() {
            lines.push(format!("   element: {}", m.label));
        }
        lines.extend(m.text.lines().map(|l| format!("   {l}")));
        if !m.shot.is_empty() {
            lines.push(format!("   picture: {}", m.shot));
        }
        lines.join("\n")
    };
    format!("On {url}:\n{}\n", marks.iter().map(one).collect::<Vec<_>>().join("\n"))
}

/// Phần thêm của một tab.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabMore {
    pub icon: String,
    pub back: bool,
    pub forward: bool,
    pub zoom: f32,
    pub audible: bool,
    /// Đã nhả bộ nhớ; bấm vào thì tải lại.
    pub asleep: bool,
    pub stuck: bool,
    /// Agent đang điều khiển.
    pub agent: bool,
    /// Thư mục làm việc nó thuộc về; trống là chưa rõ.
    pub place: PathBuf,
    /// Tab đã mở ra nó.
    pub opener: String,
    /// Mở ở phía sau: đừng chuyển sang nó.
    pub quiet: bool,
    pub muted: bool,
    /// Cửa sổ do trang mở ra: giữ cỡ của nó, không co giãn theo khung.
    pub fixed: bool,
    /// Chặn quảng cáo ở trang này: `on`, `site` (trang được miễn), `off` (tắt hẳn), trống là không áp dụng.
    pub ads: String,
    /// Số quảng cáo và khung theo dõi đã chặn.
    pub blocked: u32,
    /// Đang chỉ cho agent: `chon`, `ve`, hoặc trống.
    pub tool: String,
    /// Nét vẽ: `but`, `khung`, `mui-ten`.
    pub shape: String,
    pub marks: Vec<Mark>,
    /// Người dùng đã giành quyền lái: agent phải chờ.
    pub mine: bool,
    /// Do agent mở.
    pub bot: bool,
    /// Agent có dùng trang này trong một giờ qua.
    pub led: bool,
    /// Vì sao trang không mở được.
    pub error: String,
}

/// Chỗ app nối vào để nhận hình.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frames {
    pub place: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Own {
    pub frames: Frames,
    pub asks: Vec<WebAsk>,
    pub files: Vec<WebFile>,
    /// Tab agent đang làm việc, để nó không đổi trang bạn đang xem.
    /// Trang nó mở ra thì nó theo sang, đóng trang đó thì về trang trước; vì vậy là một chồng.
    /// Mỗi thư mục làm việc một chồng: agent ở hai worktree không giành trang của nhau.
    pub agent: HashMap<PathBuf, Vec<String>>,
}

#[derive(Deserialize)]
struct Told {
    active: Option<String>,
    tabs: Vec<ToldTab>,
    asks: Vec<WebAsk>,
    files: Vec<WebFile>,
}

#[derive(Deserialize)]
struct ToldTab {
    id: String,
    #[serde(flatten)]
    more: TabMore,
}

impl Running {
    /// Trạng thái plugin vừa báo: thứ tự tab, tab đang xem, câu hỏi, file.
    pub(super) fn told(&mut self, params: &Value) {
        let (Ok(told), Some(own)) = (Told::deserialize(params), &mut self.own) else { return };
        (own.asks, own.files) = (told.asks, told.files);
        let place = |target: &str| told.tabs.iter().position(|t| t.id == target).unwrap_or(usize::MAX);
        self.tabs.sort_by_key(|t| place(&t.target));
        for tab in &mut self.tabs {
            if let Some(more) = told.tabs.iter().find(|t| t.id == tab.target) {
                tab.more = more.more.clone();
            }
        }
        if let Some(at) = self.tabs.iter().position(|t| Some(&t.target) == told.active.as_ref()) {
            self.active = at;
        }
    }

    /// Tab mà lệnh này nhắm tới: tab được gọi tên, rồi tới tab của agent ở chỗ đó, rồi tới tab đang xem.
    pub(super) fn aim(&self, aim: &Aim) -> Option<usize> {
        let find = |id: &String| self.tabs.iter().position(|t| t.target == *id);
        if let Some(id) = &aim.tab {
            return find(id);
        }
        if let Some(own) = &self.own {
            let known = own.agent.get(&aim.place).and_then(|a| find(a.last()?));
            // Trình duyệt vừa mở lại, hay trang của nó vừa đóng: về trang agent mở gần nhất ở chỗ này, đừng mở thêm.
            let last =
                || self.tabs.iter().rposition(|t| t.more.bot && t.more.place == aim.place && !t.more.mine);
            return known.or_else(last);
        }
        (self.active < self.tabs.len()).then_some(self.active)
    }
}

/// Người ở máy khác xem một tab: báo cỡ khung và xin hình. Người ở máy này lấy hình thẳng từ plugin.
pub(super) fn show(running: &Running, watch: &Watch) {
    let Some(tab) = running.tabs.iter().find(|t| Some(&t.target) == watch.tab.as_ref()) else { return };
    size(running, &tab.target, watch.width, watch.height, watch.scale);
    let params = json!({ "quality": 72, "maxWidth": watch.width, "maxHeight": watch.height });
    running.pipe.send(Some(&tab.target), "Page.startScreencast", params);
}

pub(super) fn size(running: &Running, tab: &str, width: u32, height: u32, scale: f32) {
    let side = |px: u32| (px as f32 / scale).round();
    let size = json!({ "width": side(width), "height": side(height), "scale": scale });
    running.pipe.send(Some(tab), "XAgents.view", size);
}

/// Nơi plugin giữ đăng nhập; `main.js` cũng ghép đường dẫn này.
pub(super) fn profile(paths: &Paths) -> std::path::PathBuf {
    paths.plugin_data(crate::plugin::BROWSER).join("du-lieu")
}

pub(super) fn command(paths: &Paths, plugin: &crate::plugin::Installed) -> Command {
    let mut command = plugin.command(paths);
    command.env("X_AGENTS_WEB", paths.plugin_data(crate::plugin::BROWSER));
    // Biến này làm Electron chạy như Node thường.
    command.env_remove("ELECTRON_RUN_AS_NODE").env_remove("NODE_OPTIONS");
    crate::os::quiet(&mut command);
    // Chromium từ chối chạy bằng root khi còn hộp cát; chỉ gặp trong container.
    // SAFETY: chỉ đọc số người dùng.
    #[cfg(target_os = "linux")]
    if unsafe { libc::geteuid() } == 0 {
        command.arg("--no-sandbox");
    }
    command
}

/// Những trang trình duyệt đã ghi lại lúc tắt.
pub(super) fn kept(paths: &Paths) -> Vec<WebTab> {
    let file = paths.plugin_data(crate::plugin::BROWSER).join("tab.json");
    let saved = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let one = |t: &Value| WebTab {
        id: text(&t["id"]),
        title: text(&t["title"]),
        url: text(&t["url"]),
        loading: false,
        more: TabMore {
            icon: text(&t["icon"]),
            place: text(&t["place"]).into(),
            asleep: true,
            ..TabMore::default()
        },
        drive: None,
    };
    saved.iter().filter_map(|s| s["tabs"].as_array()).flatten().map(one).collect()
}

/// Bỏ một tab khỏi danh sách mở lại, lúc trình duyệt không chạy.
pub(super) fn forget(paths: &Paths, tab: &str) {
    let file = paths.plugin_data(crate::plugin::BROWSER).join("tab.json");
    let Some(mut saved) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return;
    };
    if let Some(tabs) = saved["tabs"].as_array_mut() {
        tabs.retain(|t| t["id"] != tab);
        let _ = std::fs::write(&file, saved.to_string());
    }
}
