//! Tự cập nhật: tìm, tải và cài bản mới ở luồng nền, rồi mời mở lại. Terminal không mất gì vì chúng thuộc về phần
//! chạy nền, và phần đó đổi bản mà vẫn giữ chúng.

use gpui::*;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};
use x_agents_lang::t;
use x_agents_update::news::is_newer;
use x_agents_update::{News, Place};

const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Chưa thấy gì mới; lần hỏi gần nhất.
    Current(Option<SystemTime>),
    Looking,
    /// Bản nào, đã tải bao nhiêu trên tổng số byte.
    Loading(String, u64, u64),
    /// Đã nằm trên đĩa, mở lại là dùng.
    Ready(String),
    Failed(String),
}

pub struct Updates {
    home: PathBuf,
    /// `None` là bản tự build.
    place: Option<Place>,
    pub state: State,
    /// Có gì trong bản mới.
    pub notes: String,
    pub auto: bool,
    /// Bản mà người dùng đã đóng thẻ mời. Thanh trạng thái vẫn nhắc.
    pub put_off: Option<String>,
}

impl Global for Updates {}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

impl Updates {
    pub fn is_released(&self) -> bool {
        self.place.is_some()
    }

    fn off(&self) -> PathBuf {
        self.home.join("cap-nhat/khong-tu-dong")
    }

    /// Dịch vụ hoặc lệnh `x-agents update` có thể đã cài sẵn bản mới trong lúc app đang mở.
    fn waiting(&self) -> Option<String> {
        let there = self.place.as_ref()?.version()?;
        is_newer(&there, version()).then_some(there)
    }
}

pub fn start(home: PathBuf, cx: &mut App) {
    let mut own = Updates {
        place: Place::own(),
        state: State::Current(None),
        notes: String::new(),
        auto: true,
        put_off: None,
        home: home.clone(),
    };
    own.auto = !own.off().exists();
    let released = own.is_released();
    // Để xem thử thẻ mời trên bản tự dựng.
    #[cfg(debug_assertions)]
    if let Ok(version) = std::env::var("X_AGENTS_BAN_MOI") {
        own.state = State::Ready(version);
    }
    cx.set_global(own);
    // Tự tay đóng app cũng là bằng chứng nó chạy được.
    let quitting = home.clone();
    cx.on_app_quit(move |_| {
        x_agents_update::fine(&quitting, version());
        async {}
    })
    .detach();
    if !released {
        return;
    }
    cx.spawn(async move |cx| {
        let mut last: Option<SystemTime> = None;
        cx.background_executor().timer(Duration::from_secs(5)).await;
        for round in 0u32.. {
            // Đồng hồ thật chứ không đếm giờ chạy: máy ngủ cả đêm thì sáng dậy phải hỏi ngay.
            let due = last.is_none_or(|at| at.elapsed().is_ok_and(|gone| gone >= EVERY));
            cx.update(|cx| {
                let own = cx.global::<Updates>();
                if let Some(there) = own.waiting().filter(|v| own.state != State::Ready(v.clone())) {
                    set(State::Ready(there), cx);
                } else if due && own.auto {
                    look(cx);
                }
            });
            if due {
                last = Some(SystemTime::now());
            }
            cx.background_executor().timer(Duration::from_secs(if round == 0 { 25 } else { 60 })).await;
            if round == 0 {
                #[cfg(windows)]
                cx.background_spawn(async { may_nha::control::register() }).detach();
                // Chạy được nửa phút là bản này ổn, bỏ bản cũ.
                let home = home.clone();
                cx.background_spawn(async move { x_agents_update::fine(&home, version()) }).detach();
            }
        }
    })
    .detach();
}

fn set(state: State, cx: &mut App) {
    cx.global_mut::<Updates>().state = state;
    cx.refresh_windows();
}

/// Đóng thẻ mời của bản đang chờ.
pub fn put_off(cx: &mut App) {
    let own = cx.global_mut::<Updates>();
    if let State::Ready(version) = &own.state {
        own.put_off = Some(version.clone());
    }
    cx.refresh_windows();
}

/// Trang kể bản này có gì mới.
pub fn page(version: &str) -> String {
    let place = x_agents_update::address().unwrap_or_default();
    format!("https://github.com/{place}/releases/tag/v{version}")
}

pub fn set_auto(on: bool, cx: &mut App) {
    let own = cx.global_mut::<Updates>();
    own.auto = on;
    let file = own.off();
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = if on { std::fs::remove_file(file) } else { std::fs::write(file, "") };
    cx.refresh_windows();
}

/// Hỏi có bản mới không; có thì tải và cài luôn.
pub fn look(cx: &mut App) {
    let own = cx.global::<Updates>();
    let Some(place) = own.place.clone() else { return };
    if matches!(own.state, State::Looking | State::Loading(..) | State::Ready(_)) {
        return;
    }
    let home = own.home.clone();
    set(State::Looking, cx);
    let (tx, rx) = async_channel::unbounded();
    let work = cx.background_spawn(async move {
        let now = place.version().unwrap_or_else(|| version().into());
        let Some(found) = x_agents_update::look(&home, &now)? else { return Ok(None) };
        let version = found.news.version.clone();
        let mut told = 0;
        x_agents_update::bring(&place, &home, &found, |done, whole| {
            // Vài trăm lần báo mỗi giây thì chỉ tốn công vẽ.
            if done == 0 || done == whole || done - told > whole / 100 {
                told = done;
                let _ = tx.try_send(State::Loading(version.clone(), done, whole));
            }
        })?;
        Ok::<Option<News>, String>(Some(found.news))
    });
    cx.spawn(async move |cx| {
        while let Ok(state) = rx.recv().await {
            cx.update(|cx| set(state, cx));
        }
        let done = work.await;
        cx.update(|cx| {
            let state = match done {
                Ok(Some(news)) => {
                    cx.global_mut::<Updates>().notes = news.notes;
                    State::Ready(news.version)
                }
                Ok(None) => State::Current(Some(SystemTime::now())),
                Err(why) => State::Failed(why),
            };
            set(state, cx);
        });
    })
    .detach();
}

/// File của app, hỏi một lần lúc mở: sau khi thay bản mới, Linux trả lời bằng chỗ cất bản cũ.
pub fn own_exe() -> &'static Path {
    static EXE: LazyLock<PathBuf> = LazyLock::new(|| std::env::current_exe().unwrap_or_default());
    &EXE
}

/// Đời sau của app, mở sẵn và chờ app này thoát hẳn rồi mới hiện.
pub const WAIT: &str = "--cho";

pub fn restart(cx: &mut App) {
    // macOS phải mở qua hệ thống thì app mới đứng tên mình mà giữ các quyền đã cấp.
    if cfg!(target_os = "macos") {
        return cx.restart();
    }
    let mut next = std::process::Command::new(own_exe());
    let next = next.arg(WAIT).stdin(std::process::Stdio::piped()).spawn();
    match next {
        // Đường ống đóng khi tiến trình này thoát, đó là hiệu lệnh.
        Ok(child) => std::mem::forget(child),
        Err(e) => {
            return set(
                State::Failed(t!("Could not reopen: {e}. Please close and open the app yourself.")),
                cx,
            );
        }
    }
    cx.quit();
}

/// Nửa còn lại của `restart`.
pub fn wait_for_the_old_one() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}
