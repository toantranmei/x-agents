<div align="center">

<img src="crates/app/bieu-tuong/x-agents.png" width="96" height="96" alt="Logo x-agents">

# x-agents

**Chỗ làm việc nhẹ để chạy nhiều agent viết mã cùng lúc.**<br>
Git worktree, terminal vẫn sống khi đóng cửa sổ, và cả máy kia của bạn, trong một app viết bằng Rust.

[![Bản mới nhất](https://img.shields.io/github/v/release/toantranmei/x-agents?label=b%E1%BA%A3n%20m%E1%BB%9Bi%20nh%E1%BA%A5t&color=3f7f5b)](https://github.com/toantranmei/x-agents/releases/latest)
[![CI](https://github.com/toantranmei/x-agents/actions/workflows/ci.yml/badge.svg)](https://github.com/toantranmei/x-agents/actions/workflows/ci.yml)
[![Giấy phép MIT](https://img.shields.io/badge/gi%E1%BA%A5y%20ph%C3%A9p-MIT-3f7f5b)](LICENSE)

[Cài](#cài) · [Có gì](#có-gì) · [Hướng dẫn dùng](docs/vi/huong-dan.md) · [Đóng góp](docs/vi/dong-gop.md) · [English](README.md)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/anh/tong-quan-sang.webp">
  <img src="docs/anh/tong-quan-toi.webp" alt="Cửa sổ x-agents: bên trái là dự án và các agent đang chạy, ở giữa là terminal của Claude Code, bên phải là trang web nó đang sửa">
</picture>

</div>

## Cài

**Windows 10, 11** (x64), mở PowerShell rồi chạy:

```powershell
irm https://github.com/toantranmei/x-agents/releases/latest/download/install.ps1 | iex
```

**Mac chip M**, chạy trong Terminal:

```sh
curl -fsSL https://github.com/toantranmei/x-agents/releases/latest/download/install.sh | sh
```

Linux và Mac Intel thì [tự build](#tự-build).

Cài một lần thôi. Từ đó x-agents tự tìm bản mới mỗi 6 tiếng, chỉ tải phần đã đổi, và cài mà không dừng terminal nào.

<details>
<summary>Muốn tải file về cài?</summary>
<br>

App chưa có chứng chỉ trả phí của Microsoft và Apple, nên file tải bằng trình duyệt bị cảnh báo lần đầu. Hai lệnh trên thì không bị. Mọi bản cập nhật vẫn được kiểm chữ ký ed25519 trước khi cài.

- **Windows:** mở [x-agents-setup.exe](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-setup.exe). Ở bảng xanh SmartScreen, bấm *More info* rồi *Run anyway*.
- **macOS:** mở [bản .dmg](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-mac-arm64.dmg), rồi vào *Cài đặt hệ thống › Quyền riêng tư và bảo mật › Vẫn mở*.

Windows 11 đang bật **Smart App Control** thì mọi app không có chữ ký đều bị chặn, cài cách nào cũng vậy.

</details>

## Có gì

<table>
<tr>
<td width="42%" valign="top"><img src="docs/anh/agent.webp" alt="Cột trái liệt kê agent, agent con và một máy khác"></td>
<td valign="top">

### Biết từng agent đang làm gì

Mỗi agent có một dòng dưới worktree của nó: việc bạn giao, đang làm tới đâu, có cần bạn không. Agent con nằm ngay bên dưới. Bấm vào dòng là tới đúng terminal.

Claude Code tự báo trạng thái. Codex và Cursor không có cách báo nên trạng thái của chúng là phỏng đoán.

### Terminal không chết theo cửa sổ

Phần chạy nền giữ terminal. Đóng app, lên bản mới hay đứt mạng thì chúng vẫn chạy. Khởi động lại máy thì các tab trở về, Claude và Codex tiếp đúng cuộc trò chuyện cũ.

### Máy kia nằm ngay trong cột trái

Ghép hai máy bằng một mã ngắn, không cần VPN hay mở cổng. Dự án, terminal, diff và cổng web của máy kia hiện cạnh máy này. Cần thì điều khiển được cả màn hình máy Windows.

</td>
</tr>
</table>

### Chỉ vào trang, khỏi phải tả

<table>
<tr>
<td valign="top">

Trình duyệt là một plugin, ai cần thì cài. Bạn và agent dùng chung. Bấm vào một phần của trang hoặc vẽ lên đó, viết điều bạn muốn rồi gửi.

Agent nhận lời dặn, selector, hình chụp, và component React hay Vue cùng file nguồn khi trang có.

Agent tự lái được trình duyệt này bằng `x-agents web`, hoặc qua MCP bằng `x-agents mcp`.

</td>
<td width="52%" valign="top"><img width="440" src="docs/anh/chi-cho-agent.webp" alt="Một nút trên trang đang được chọn, bên dưới là ô viết lời dặn cho agent"></td>
</tr>
</table>

### Soát và commit tại chỗ

<img src="docs/anh/thay-doi.webp" alt="Danh sách file đã đổi bên trái, diff tô màu bên phải">

Diff tô màu theo ngữ pháp, lịch sử, đẩy và kéo. Không bao giờ force push, thay đổi đã bỏ được cất 30 ngày, file trông như chứa khoá thì không chọn sẵn.

### Biết trước lúc hết hạn mức

<table>
<tr>
<td width="46%" valign="top"><img width="400" src="docs/anh/han-muc.webp" alt="Bảng hạn mức với thanh 5 giờ và thanh tuần của hai tài khoản"></td>
<td valign="top">

Hạn mức của từng tài khoản Claude và Codex, giờ làm mới, và theo đà này thì hết lúc nào.

**Dùng nhiều tài khoản cùng lúc.** Đặt cho mỗi tài khoản một lệnh, app tự thấy và cho vào menu:

```sh
alias claude-congty='CLAUDE_CONFIG_DIR=~/.claude-congty claude'
```

x-agents không đọc và không giữ mật khẩu hay token.

</td>
</tr>
</table>

**Ngoài ra:** chat với Claude, Codex và Cursor, chia khung và tách cửa sổ, nhảy nhanh tới mọi thứ (<kbd>⌘J</kbd> / <kbd>Ctrl+Shift+J</kbd>), tìm chữ trong cả dự án, bộ nhớ và CPU theo từng dự án, dọn ổ đĩa.

Đầy đủ chức năng, phím tắt và giới hạn: [hướng dẫn dùng](docs/vi/huong-dan.md). Số đo tốc độ: [docs/vi/toc-do.md](docs/vi/toc-do.md).

## Tự build

Cần Rust 1.95 trở lên. Trên Mac thì dùng bản Rust ổn định mới nhất (`rustup update stable`) và chạy thêm `xcode-select --install`. Gói cần cho Linux nằm ở [hướng dẫn đóng góp](docs/vi/dong-gop.md#chuẩn-bị).

```sh
git clone https://github.com/toantranmei/x-agents
cd x-agents
cargo run --release -p x-agents-app   # mở app
cargo install --path crates/cli       # cài lệnh x-agents
```

Lần đầu mất nhiều phút vì phải dựng thư viện giao diện GPUI. Bản tự build không tự cập nhật.

## Đóng góp

Báo lỗi, sửa lỗi hay góp ý đều được, bằng tiếng Việt hoặc tiếng Anh. Xem [hướng dẫn đóng góp](docs/vi/dong-gop.md) và [cách các phần khớp với nhau](docs/architecture.md). Lỗi bảo mật thì [báo riêng](SECURITY.md).

## Giấy phép

[MIT](LICENSE). Phần của người khác giữ giấy phép riêng, liệt kê ở [THIRD-PARTY.md](THIRD-PARTY.md). Lõi terminal lấy từ [Orca](https://github.com/stablyai/orca) (MIT), phần còn lại viết mới.

Claude, Codex và Cursor là nhãn hiệu của chủ sở hữu. x-agents không liên kết với họ.
