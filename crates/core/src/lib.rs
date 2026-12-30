//! Lõi của x-agents: daemon giữ terminal và dự án, client nói chuyện với nó qua socket.
//!
//! Mọi trạng thái nằm ở máy chạy code. App và CLI chỉ là "màn hình": đóng chúng không
//! làm dừng việc gì, và sau này nối từ máy khác cũng dùng đúng giao thức này.

/// Dấu thời gian lúc build phần lõi.
pub const BUILD: &str = env!("X_AGENTS_BUILD");

pub mod accounts;
pub mod agents;
pub mod awake;
pub mod begin;
pub mod bots;
pub mod chat;
pub mod client;
pub mod daemon;
pub mod disk;
pub mod edit;
pub mod files;
pub mod fold;
pub mod forges;
pub mod git;
pub mod grep;
pub mod guide;
pub mod handover;
pub mod history;
mod lanes;
pub mod load;
pub mod memory;
pub mod os;
pub mod pace;
pub mod paths;
pub mod pictures;
pub mod plugin;
pub mod ports;
pub mod proto;
pub mod quick;
pub mod remote;
pub mod scope;
pub mod screen;
pub mod sessions;
pub mod settings;
pub mod status;
pub mod store;
pub mod sync;
pub mod tools;
pub mod usage;
pub mod web;

x_agents_lang::watch!();
