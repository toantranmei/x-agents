//! Lõi PTY: mở, đọc, ghi, đổi kích thước và dọn sạch tiến trình của một terminal.
//!
//! Nguồn: `native/orca-terminal-host` của stablyai/orca (MIT, xem `LICENSE-ORCA`).
//! Đã bỏ `server.rs`, `main.rs`, `wire.rs` (giao thức bàn giao với daemon TypeScript):
//! ở đây daemon viết bằng Rust và gọi thẳng `PtySession`.

mod process_inspect;
mod pty_session;
#[cfg(windows)]
mod startup_vt_filter;
#[cfg(unix)]
mod unix_pty;
#[cfg(windows)]
mod windows_conpty;

#[cfg(unix)]
pub use pty_session::drain_pending_dispose_escalations;
pub use pty_session::{
    DataCallback, EventCallback, HostEvent, InspectResponse, Kept, PendingSessionIo, PtySession,
    SessionSummary, SpawnRequest, SpawnResponse,
};
