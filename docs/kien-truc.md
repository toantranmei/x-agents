# Kiến trúc

Nguyên tắc: phần chạy nền (`crates/core`) giữ mọi thứ phải sống lâu. App và lệnh `x-agents` chỉ là máy khách, nói cùng một giao thức, và máy ở xa cũng dùng đúng giao thức đó.

## Từng phần

- `crates/pty`: lõi PTY lấy từ Orca (MIT), xem `crates/pty/LICENSE-ORCA`.
- `crates/core`: daemon giữ terminal, màn hình và danh sách dự án; giao thức; git.
- `crates/core/src/chat`: chat. `claude.rs`, `codex.rs` và `cursor.rs` dịch ba giao thức về một sổ ghi chung, `host.rs` giữ tiến trình, `keep.rs` lưu xuống đĩa.
- `crates/link`: đường nối nhanh qua QUIC. Tách riêng để daemon không phải kéo theo tokio.
- `crates/meet`: ghép hai máy bằng mã, nối thẳng qua Internet (iroh), và đường truyền màn hình (`src/desk`).
- `crates/may-nha`: dịch vụ trên Windows cho máy khác nối vào: mã ghép, chụp và nén màn hình, chuột và phím, đường tới phần chạy nền; và việc ghi tên app vào Windows.
- `crates/update`: tự cập nhật: tờ khai có chữ ký, miếng vá, đổi bản, quay về bản cũ. `crates/setup`: `x-agents-setup.exe`.
- `vendor/gpui-pre-windows`: bản Windows của GPUI, sửa vài chỗ để dựng được từ Linux.
- `crates/cli`: lệnh `x-agents`.
- `crates/app`: cửa sổ, vẽ bằng GPUI. Phần nhìn thấy nằm ở `src/ui`, chia theo atomic design: `tokens` → `atoms` → `molecules` → `organisms`, tầng dưới không biết tầng trên. Trạng thái và thao tác nằm ở `src/root`. Nó chỉ là một máy khách của daemon; máy khác cũng dùng đúng giao thức đó, `crates/core/src/scope.rs` thêm tên máy vào mọi số và đường dẫn.
- `plugins/trinh-duyet`: plugin trình duyệt, một chương trình Electron riêng. Danh sách plugin và số phiên bản: `plugins/plugins.json`.

## Đọc thêm

| Tài liệu | Nội dung |
|---|---|
| [man-hinh-tu-xa.md](man-hinh-tu-xa.md) | Cách truyền màn hình giữa hai máy, và số đo |
| [toc-do.md](toc-do.md) | Số đo so với Orca và từng lần tối ưu |
| [mau.md](mau.md) | Bộ màu và cách các mức màu được tính |
| [phat-hanh.md](phat-hanh.md) | Phát hành, chữ ký, tự cập nhật |
| [nghien-cuu/](nghien-cuu) | Ghi chú cũ, giữ lại để tra số đo |
