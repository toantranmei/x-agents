//! Dịch vụ tự lên bản mới, để máy ở nhà không bao giờ cần ai tới bấm.
//!
//! Tải và cài là việc của lệnh `x-agents update`, chạy bằng quyền của người dùng. Dịch vụ chỉ nhìn bản vừa cài, và
//! vì chỗ đó người dùng sửa được mà dịch vụ thì có quyền hệ thống, nó chỉ nhận file đúng với tờ khai đã ký.

use crate::desk::person;
use crate::place::log;
use crate::{office, service};
use std::path::Path;
use std::time::{Duration, Instant};
use x_agents_lang::t;
use x_agents_meet::Host;
use x_agents_update::news::is_newer;

type Res<T> = Result<T, String>;

const LOOK: Duration = Duration::from_secs(10 * 60);
const ASK: Duration = Duration::from_secs(6 * 3600);

/// Chạy mãi. Lên bản mới thì tiến trình này thoát, dịch vụ sẽ mở lại nó từ file mới.
pub fn keep(host: &Host) {
    let Some(key) = x_agents_update::key() else { return };
    let mut asked: Option<Instant> = None;
    loop {
        std::thread::sleep(if asked.is_none() { Duration::from_secs(90) } else { LOOK });
        if asked.is_none_or(|at| at.elapsed() >= ASK) {
            asked = Some(Instant::now());
            if let Err(e) = ask() {
                log(&format!("update: {e}"));
            }
            continue;
        }
        // Đang có người điều khiển thì đợi họ xong. Người chỉ dùng terminal thì nối lại sau một hai giây.
        if host.view().driven {
            continue;
        }
        match take(&key) {
            Ok(None) => {}
            Ok(Some(version)) => {
                log(&format!("update: moving to version {version}"));
                std::process::exit(0);
            }
            Err(e) => log(&format!("update: {e}")),
        }
    }
}

/// Nhờ lệnh `x-agents` của người dùng tìm và cài bản mới. Bản tự build thì nó tự từ chối.
fn ask() -> Res<()> {
    person::beside(|token, home| {
        let exe = office::tool(home).ok_or(t!("the full app is not installed"))?;
        office::start(token, &exe, "update", home)
    })
}

/// Đưa `may-nha.exe` của bản vừa cài vào chỗ của dịch vụ, nếu nó mới hơn và đúng là của người phát hành.
fn take(key: &[u8; 32]) -> Res<Option<String>> {
    let found = person::with(|_, home| {
        let Some(root) = office::tool(home).and_then(|exe| Some(exe.parent()?.parent()?.to_owned())) else {
            return Ok(None);
        };
        let place = x_agents_update::Place { root };
        // Đọc số phiên bản trước cho nhẹ; nó chưa đáng tin nên lát nữa còn xem lại trong tờ khai.
        let newer = place.version().is_some_and(|v| is_newer(&v, env!("CARGO_PKG_VERSION")));
        if newer { place.trusted("may-nha.exe", key).map(Some) } else { Ok(None) }
    })?;
    let Some((news, bytes)) = found else { return Ok(None) };
    if !is_newer(&news.version, env!("CARGO_PKG_VERSION")) || service::is_refused(&news.version) {
        return Ok(None);
    }
    service::replace(&bytes, &news.version)?;
    Ok(Some(news.version))
}

/// File mới có mở nổi không.
pub fn runs(exe: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let flags = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    std::process::Command::new(exe)
        .arg("--build")
        .creation_flags(flags)
        .output()
        .is_ok_and(|o| o.status.success())
}
