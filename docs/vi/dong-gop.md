# Đóng góp cho x-agents

Issue và pull request viết bằng tiếng Việt hay tiếng Anh đều được. [English version](../../CONTRIBUTING.md).

## Trước khi bắt tay

- **Sửa nhỏ:** mở pull request luôn.
- **Chức năng mới hoặc đổi cách hoạt động:** mở issue trước. x-agents cố ý giữ gọn, nên thống nhất ý tưởng trước thì bạn đỡ phí công.
- **Lỗi bảo mật:** đừng mở issue, làm theo [SECURITY.md](../../SECURITY.md).

Chưa làm lúc này: sửa file trong app, bot, tự động theo lịch, nối với GitHub hay Linear, app điện thoại, tài khoản đám mây.

## Chuẩn bị

Cần [Rust](https://rustup.rs) 1.95 trở lên và Git.

**Linux (Debian, Ubuntu):**

```sh
sudo apt-get install -y build-essential clang pkg-config libssl-dev \
  libfontconfig-dev libfreetype-dev libvulkan-dev libwayland-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libxcb-render0-dev libxcb-shm0-dev libxcb-xkb-dev
```

**Mac:** `xcode-select --install`, rồi `rustup update stable` (GPUI trên Mac cần Rust mới)

**Bản Windows, build từ Linux hay Mac** (cần `mingw-w64`, đây cũng là cách dựng bản phát hành):

```sh
rustup target add x86_64-pc-windows-gnu
CXXSTDLIB_x86_64_pc_windows_gnu= cargo build --release \
  -p x-agents-app -p x-agents-cli -p may-nha --target x86_64-pc-windows-gnu
```

Bản Windows phải dựng bằng Rust 1.97: bản mới hơn làm mingw ghi ra file sập ngay khi mở trên Windows thật. Kiểm bằng `python3 scripts/check-relocs.py <file.exe>`.

Chạy thử với thư mục dữ liệu riêng để không đụng bản bạn dùng hằng ngày:

```sh
X_AGENTS_HOME=/tmp/x-agents-dev cargo run -p x-agents-app
```

## Trước khi mở pull request

GitHub cũng chạy đúng ba lệnh này:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Sửa giao diện thì chạy thêm `scripts/do-cua-so.sh`: nó mở app thật, đổi tab, gõ phím, kéo khung, rồi báo chỗ nào chậm đi so với lần trước. Trên Mac, đo cạnh Orca bằng `scripts/mac/So toc do.command`.

Thử chat với agent thật: đặt `X_AGENTS_THU_CLAUDE=claude`, `X_AGENTS_THU_CODEX=codex` hoặc `X_AGENTS_THU_CURSOR` rồi `cargo test -p x-agents-core --test chat`. Bài thử chờ những câu trả lời định sẵn, nên cần một máy chủ AI giả đứng sau.

## Quy ước

- **Giao diện:** `crates/app/src/ui` chia theo atomic design: `tokens` → `atoms` → `molecules` → `organisms`. Tầng dưới không biết tầng trên. Trạng thái và thao tác nằm ở `src/root`.
- **Màu:** dùng tên có trong `ui/tokens.rs` (`hover`, `chosen`, `line`…), không tự pha màu hay độ mờ. Có bài thử canh cả màu lẫn thứ tự tầng.
- **Tốc độ:** nhẹ là lý do dự án này tồn tại. Tránh việc phải làm ở mỗi khung hình, tránh hỏi đi hỏi lại, tránh thêm thư viện khi thư viện chuẩn đủ dùng. Thêm thư viện thì nói lý do.
- **Mọi hệ máy:** sửa `core` hay `app` thì phải build được trên Linux, macOS, Windows, và nên chạy được khi dự án nằm ở máy khác.
- **Mã của người khác:** không chép mã GPL hay AGPL. Chép từ dự án MIT, BSD hay Apache thì ghi vào [THIRD-PARTY.md](../../THIRD-PARTY.md) kèm giấy phép.
- **Dùng AI thì được.** Bạn chịu trách nhiệm về kết quả: đọc, chạy thử và giải thích được nó.

## Lời commit

Theo [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), viết bằng tiếng Anh: `<loại>(<phần>): <tóm tắt>`, ví dụ `fix(core): keep scrollback after a reconnect`.

- **Loại:** `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `revert`.
- **Tóm tắt:** câu mệnh lệnh, chữ thường, không dấu chấm cuối, cả dòng tối đa 72 ký tự.
- Thay đổi làm hỏng cách dùng cũ thì thêm `!` trước dấu hai chấm.

Mỗi pull request được gộp thành một commit mang tên của pull request, nên GitHub kiểm tên đó. Các commit trong nhánh của bạn viết sao cũng được.

## Pull request

1. Tách nhánh từ `main`, mỗi pull request một việc.
2. Nói vấn đề trước, rồi tới cách sửa. Thứ gì nhìn thấy được thì kèm ảnh trước và sau.
3. Sửa lỗi thì thêm bài thử, nếu thử được.
4. Người dùng nhận ra được thay đổi thì thêm một dòng vào mục **Unreleased** của [CHANGELOG.md](../../CHANGELOG.md).
5. Đừng đổi số phiên bản trong `Cargo.toml` và `plugins/plugins.json`: số tăng trên `main` là phát hành ngay, nên người giữ kho làm việc đó. Cách phát hành: [releasing.md](../releasing.md).

Gửi mã nghĩa là bạn đồng ý phát hành nó theo [giấy phép MIT](../../LICENSE) và theo [quy tắc ứng xử](../../CODE_OF_CONDUCT.md).
