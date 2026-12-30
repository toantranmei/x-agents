//! Chạy ở máy nhà (Windows): hiện mã ghép máy, và cho những máy đã ghép xem, điều khiển, làm việc với máy này.
//!
//! App đầy đủ dùng `control` để hiện và chỉnh dịch vụ ngay trong Cài đặt.

#![cfg(windows)]

pub mod control;
pub mod desk;
mod errand;
mod office;
pub mod pipe;
pub mod place;
mod renew;
pub mod service;
pub mod setup;
mod window;

use place::log;

x_agents_lang::watch!();

/// Máy ngủ thì không ai nối vào được. Màn hình vẫn tắt như thường.
fn stay_awake() {
    use windows_sys::Win32::System::Power::*;
    // SAFETY: chỉ nhận cờ.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
}

/// Chạy theo lời gọi trên dòng lệnh. Không có lời nào thì hiện cửa sổ.
pub fn run(words: &[String]) {
    // Dịch vụ chạy bằng tài khoản hệ thống nên không thấy lựa chọn của người dùng, chỉ thấy ngôn ngữ của máy.
    x_agents_lang::load(
        &x_agents_core::os::home().map_or_else(Default::default, |user| x_agents_core::paths::home_in(&user)),
    );
    match words.first().map(String::as_str) {
        // Bộ cập nhật chạy thử file mới bằng lời này: tới được đây là chạy được.
        Some("--build") => println!("{}", place::build()),
        Some(service::RUN) => service::run(),
        Some(service::HAND) => service::hand(),
        Some(errand::GO) => std::process::exit(errand::go(&words[1..])),
        Some(service::ASK) => std::process::exit(service::forward(&words[1..])),
        Some(setup::REGISTER) => std::process::exit(setup::finish(setup::register())),
        Some(setup::REMOVE) => std::process::exit(setup::finish(setup::remove())),
        Some(
            service::TURN_ON
            | service::TURN_OFF
            | service::ADD_SPARE
            | service::DROP_SPARE
            | service::GO_ON
            | service::GO_OFF,
        ) => std::process::exit(service::admin(words)),
        _ => window::run(),
    }
}
