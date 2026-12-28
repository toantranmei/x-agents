# Phát hành và tự cập nhật

## Phát hành một bản

Bấm đúp `scripts/mac/Phat hanh.command`. Nó hỏi số phiên bản và một dòng "có gì mới", rồi đẩy lên nhánh `main`. Ai có quyền đẩy vào kho thì chỉ cần tăng số trong `Cargo.toml` rồi đẩy, không cần mở file này; số đã phát hành thì GitHub bỏ qua. GitHub Actions (`.github/workflows/phat-hanh.yml`) làm phần còn lại, khoảng 20 tới 40 phút:

1. Dựng ba chương trình Windows và lệnh `x-agents` cho Linux trên máy Linux.
2. Dựng, ký và chạy thử `x-agents.app` trên máy Mac.
3. Lấy 5 bản gần nhất về, làm miếng vá từ từng bản đó lên bản mới, ký tờ khai.
4. Đăng nháp với đủ file rồi mới công bố, nên không máy nào thấy một bản thiếu file.

### Chỉ lên bản mới cho plugin

Sửa trong `plugins/`, tăng `version` của plugin đó trong `plugins/plugins.json`, giữ nguyên số trong `Cargo.toml`, rồi đẩy lên `main`. GitHub đóng gói, ký và thay danh sách plugin của bản phát hành gần nhất, mất vài phút; máy đang dùng tự lấy. Plugin mới cần app mới hơn thì ghi số app vào `needs`: máy chưa lên app đó sẽ giữ plugin cũ.

Lần đầu nó tạo kho và hai khoá, gửi vào GitHub Secrets (`X_AGENTS_KHOA`, `X_AGENTS_KY`). Từ đó phát hành chỉ dùng bản trên GitHub. `~/.x-agents-khoa` là bản dự phòng, vì GitHub Secrets không đọc ra lại được: cất nó vào trình quản lý mật khẩu, rồi xoá khỏi máy cũng được.

| File | Dùng để | Mất thì |
|---|---|---|
| `khoa` | ký tờ khai cập nhật | các máy đã cài không nhận bản mới nữa, phải cài lại bằng tay |
| `ky.pem` | ký app Mac | macOS hỏi lại các quyền đã cấp |

Kho phải công khai, vì các máy tải bản mới mà không đăng nhập.

## Máy người dùng làm gì

1. Tải tờ khai `ban-moi.json` ở `releases/latest/download`. Dòng đầu là chữ ký ed25519, sai là bỏ.
2. So dấu SHA-256 của từng file đang có với tờ khai. File nào khác thì tải miếng vá từ đúng file cũ đó; không có miếng vá hợp thì tải nguyên file. Đứt mạng thì tải tiếp từ chỗ dở.
3. Dựng file mới ở chỗ riêng, đối chiếu dấu, chạy thử từng chương trình. Có gì sai thì dừng, bản đang dùng chưa bị đụng tới.
4. Đổi tên vào chỗ. Trên Mac hai gói `.app` đổi chỗ trong một bước.
5. App mời mở lại. App mới bảo phần chạy nền đổi bản: nó đưa tay nắm của mọi terminal cho bản mới, shell không hề biết.
6. Mở ba lần mà lần nào cũng sập thì bản cũ tự về chỗ, và bản hỏng đó không được cài lại nữa.

Dịch vụ trên Windows có quyền hệ thống mà app nằm ở chỗ người dùng sửa được, nên dịch vụ không tin file nào ở đó: nó tự kiểm chữ ký và dấu của `may-nha.exe` rồi mới chép sang chỗ của mình.

## Chữ ký của Apple và Microsoft

Chưa có, vì đều tốn tiền hằng năm. Hệ quả chỉ nằm ở **lần cài đầu**: Windows hiện bảng SmartScreen, macOS chặn file tải bằng trình duyệt. Các lần tự cập nhật không bị hỏi, vì file do chính app tải.

App Mac được ký bằng chứng chỉ tự tạo. macOS nhớ quyền Trợ năng theo chứng chỉ đó nên lên bản mới không phải cấp lại. **[Chưa kiểm trên máy thật]**
