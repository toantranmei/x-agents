//! Thông báo của hệ điều hành: mang tên và biểu tượng của x-agents, bấm vào thì tới đúng agent.
//!
//! Không gửi được thì thôi, trong app vẫn có chấm báo.

use crate::root::windows;
use gpui::{App, SystemNotification};

/// Nghe xem người dùng bấm vào thông báo nào. Gọi một lần lúc mở app.
pub fn start(cx: &mut App) {
    cx.set_app_identity("x-agents", "x-agents");
    #[cfg(target_os = "macos")]
    cx.on_system_notification_response(|said, cx| pressed(&said.tag, cx));
    #[cfg(not(target_os = "macos"))]
    {
        let (tx, rx) = async_channel::unbounded::<String>();
        let _ = PRESSED.set(tx);
        cx.spawn(async move |cx| {
            while let Ok(tag) = rx.recv().await {
                cx.update(|cx| pressed(&tag, cx));
            }
        })
        .detach();
    }
}

#[cfg(not(target_os = "macos"))]
static PRESSED: std::sync::OnceLock<async_channel::Sender<String>> = std::sync::OnceLock::new();

fn pressed(tag: &str, cx: &mut App) {
    cx.activate(true);
    if let Ok(term) = tag.parse() {
        windows::come_to(term, cx);
    }
}

/// Báo. Cùng `tag` thì tin mới thay tin cũ, nên một agent không chất đống thông báo.
pub fn ring(tag: String, title: String, body: String, cx: &App) {
    let news =
        SystemNotification { tag: tag.into(), title: title.into(), body: body.into(), actions: vec![] };
    #[cfg(target_os = "macos")]
    if own::has_bundle() {
        return cx.show_system_notification(news);
    }
    cx.background_executor().spawn(async move { own::show(&news) }).detach();
}

/// Xin quyền gửi thông báo, trước khi có tin đầu tiên: macOS bỏ luôn tin gửi lúc chưa được trả lời.
pub fn ask() {
    #[cfg(target_os = "macos")]
    own::ask();
}

/// Trang bật tắt thông báo của riêng app này trong Cài đặt hệ thống.
pub const SWITCH: &str =
    "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=local.x-agents";

/// macOS chưa cho app gửi thông báo: bị từ chối, bị tắt, hoặc câu hỏi xin quyền trôi mất mà chưa ai trả lời.
pub fn is_blocked() -> bool {
    #[cfg(target_os = "macos")]
    return own::is_blocked();
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
mod own {
    use block2::RcBlock;
    use gpui::SystemNotification;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSettings, UNUserNotificationCenter,
    };
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, Once};
    use std::time::{Duration, Instant};

    static BLOCKED: AtomicBool = AtomicBool::new(false);

    /// Chạy thẳng từ thư mục build thì không phải một app, macOS không cho gửi thông báo.
    pub fn has_bundle() -> bool {
        NSBundle::mainBundle().bundleIdentifier().is_some()
    }

    static ASKED: Once = Once::new();

    /// Trả lời ngay bằng lần xem trước, và xem lại ở nền: người dùng có thể vừa bật tắt trong Cài đặt hệ thống.
    pub fn is_blocked() -> bool {
        static LOOKED: Mutex<Option<Instant>> = Mutex::new(None);
        let mut looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
        if ASKED.is_completed() && looked.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            *looked = Some(Instant::now());
            look();
        }
        BLOCKED.load(Ordering::Relaxed)
    }

    fn look() {
        if !has_bundle() {
            return;
        }
        std::thread::spawn(|| {
            let answer = RcBlock::new(|now: NonNull<UNNotificationSettings>| {
                // SAFETY: hệ thống giữ đối tượng này sống suốt lúc gọi vào đây.
                let status = unsafe { now.as_ref() }.authorizationStatus();
                BLOCKED.store(status != UNAuthorizationStatus::Authorized, Ordering::Relaxed);
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .getNotificationSettingsWithCompletionHandler(&answer);
        });
    }

    pub fn ask() {
        // Gọi vào đây có thể phải chờ dịch vụ của hệ thống, nên không làm ở luồng vẽ.
        ASKED.call_once(|| {
            if has_bundle() {
                std::thread::spawn(|| {
                    let answer = RcBlock::new(|allowed: Bool, _: *mut NSError| {
                        BLOCKED.store(!allowed.as_bool(), Ordering::Relaxed);
                    });
                    let what = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
                    UNUserNotificationCenter::currentNotificationCenter()
                        .requestAuthorizationWithOptions_completionHandler(what, &answer);
                });
            }
        });
    }

    pub fn show(news: &SystemNotification) {
        let mut command = std::process::Command::new("osascript");
        // Nội dung đi qua tham số, không ghép vào mã, nên chữ gì cũng an toàn.
        let says = "display notification (item 2 of argv) with title (item 1 of argv)";
        command.args(["-e", "on run argv", "-e", says, "-e", "end run", "--", &news.title, &news.body]);
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        let _ = command.stderr(std::process::Stdio::null()).status();
    }
}

#[cfg(windows)]
mod own {
    use gpui::SystemNotification;
    use std::sync::Mutex;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, IInspectable, h};

    static KEPT: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());

    pub fn show(news: &SystemNotification) {
        if let Err(why) = toast(news) {
            eprintln!("notification: {why}");
        }
    }

    fn toast(news: &SystemNotification) -> windows::core::Result<()> {
        let key = windows_registry::CURRENT_USER.create(r"Software\Classes\AppUserModelId\x-agents")?;
        key.set_string("DisplayName", "x-agents")?;
        if let Some(icon) = super::icon() {
            key.set_string("IconUri", icon.to_string_lossy().as_ref())?;
        }
        let page = XmlDocument::new()?;
        page.LoadXml(h!(
            "<toast><visual><binding template='ToastGeneric'><text/><text/></binding></visual></toast>"
        ))?;
        let lines = page.GetElementsByTagName(h!("text"))?;
        for (at, text) in [&news.title, &news.body].into_iter().enumerate() {
            lines.Item(at as u32)?.SetInnerText(&HSTRING::from(text.as_ref()))?;
        }
        let toast = ToastNotification::CreateToastNotification(&page)?;
        toast.SetTag(&HSTRING::from(news.tag.as_ref()))?;
        let tag = news.tag.to_string();
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            if let Some(told) = super::PRESSED.get() {
                let _ = told.try_send(tag.clone());
            }
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(h!("x-agents"))?.Show(&toast)?;
        // Bỏ đối tượng đi thì Windows không báo lại khi bấm. Giữ một ít tin gần nhất là đủ.
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        kept.push(toast);
        if kept.len() > 20 {
            kept.remove(0);
        }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod own {
    use gpui::SystemNotification;

    pub fn show(news: &SystemNotification) {
        let mut note = notify_rust::Notification::new();
        note.appname("x-agents").summary(&news.title).body(&news.body).action("default", "default");
        if let Some(icon) = super::icon() {
            note.icon(&icon.to_string_lossy());
        }
        let tag = news.tag.to_string();
        // Phải chờ tới khi thông báo đóng mới biết có ai bấm không, nên có luồng riêng.
        std::thread::spawn(move || {
            let Ok(shown) = note.show() else { return };
            shown.wait_for_action(|what| {
                if let Some(told) = super::PRESSED.get().filter(|_| what == "default") {
                    let _ = told.try_send(tag);
                }
            });
        });
    }
}

/// Hệ thống đọc biểu tượng từ một file ảnh. Bản cài trên Windows có sẵn file đó, chỗ khác thì ghi ra.
#[cfg(not(target_os = "macos"))]
fn icon() -> Option<std::path::PathBuf> {
    let beside = std::env::current_exe().ok()?.with_file_name("x-agents.png");
    if beside.is_file() {
        return Some(beside);
    }
    let own = x_agents_core::os::home()?.join(".x-agents/x-agents.png");
    let same = own.metadata().is_ok_and(|m| m.len() == crate::LOGO.len() as u64);
    if !same {
        std::fs::create_dir_all(own.parent()?).ok()?;
        std::fs::write(&own, crate::LOGO).ok()?;
    }
    Some(own)
}
