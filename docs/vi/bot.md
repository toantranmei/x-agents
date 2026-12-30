# Bot, người làm và việc tự động

So với Orca (mã nguồn đọc ngày 29/12/2026, bản `406348a4`). Phần này được viết lại từ đầu bằng Rust; chỉ đọc mã Orca để biết nó làm được gì.

## Dùng nhanh

- Bấm **+** ở mục Bot, chọn một nghề có sẵn hoặc tự viết. Có 25 mẫu.
- Nhắn cho bot như chat thường. Việc mã nguồn thì bot giao cho **người làm**, mỗi người một worktree, xong tự báo lại.
- Cần bạn quyết thì bot đặt câu hỏi có nút bấm. `⌘⇧I` (`Ctrl+Shift+I`) mở trang gom mọi câu hỏi và lời xin phép của mọi bot.
- Việc tự động, nhìn quanh và dọn trí nhớ đều **tắt sẵn**, vì mỗi lần chạy đều tốn hạn mức.
- Dòng lệnh: `x-agents bot`, `x-agents worker`, `x-agents auto`.

Mọi thứ nằm ở `~/.x-agents`: sổ là `bots.json`, nhà từng bot ở `bots/<tên>`, mã Telegram ở `bot-khoa/` (chỉ chủ máy đọc được).

## Đã có

| Orca | X Agents |
| --- | --- |
| Tạo, sửa, xoá, tạm dừng, xếp ngăn, mẫu có sẵn | Có. Mẫu tự viết lại |
| Cuộc chat chính, cuộc riêng, mở cuộc mới | Có |
| Việc cần theo dõi: câu hỏi có nút, chờ, hoãn, giao bot khác, chống ghi đè | Có |
| Việc tự động: lịch, một lần, chờ có hạn, theo dõi pull request, lời gọi web, lệnh kiểm tra trước, lịch sử chạy | Có |
| Sự kiện GitHub | Có 15 loại, hỏi bằng `gh` mỗi phút một lần. Orca nhận ngay qua máy chủ của họ |
| Nhóm bot, gọi tên bằng @, giới hạn lượt | Có |
| Giao việc cho agent khác, worktree riêng, xếp thứ tự, hỏi lại, nhắn thêm, dừng | Có |
| Giao việc sang máy khác | Có. Bật ở *Máy khác* trong trang chung của bot |
| Tự đổi tài khoản khi hết hạn mức | Có, thêm cả đổi sang agent khác |
| Luồng con trong nhóm | Có |
| Nhập bot từ app khác | Có, OpenClaw và Hermes |
| Nhìn quanh rồi gợi ý; bot đề nghị tạo bot khác | Có |
| Trí nhớ, dọn trí nhớ, lùi lại | Có |
| Ai được hỏi bot | Có, cho Telegram |
| Quyền, agent, model, mức nghĩ riêng từng bot | Có, thêm tài khoản riêng bằng lệnh như `claude-p` |
| Công cụ MCP riêng | Có, cho cả Claude, Codex, Cursor. Đăng nhập OAuth thì phải làm trong agent |
| Telegram | Có, nối thẳng từ máy bạn |

## Chưa có

| Orca | Vì sao |
| --- | --- |
| Slack, Discord, Lark, iMessage, Linear đánh thức bot | Cần máy chủ đứng giữa hoặc app riêng của từng hãng. Bot vẫn **dùng** được chúng qua công cụ MCP, chỉ là chúng không tự gọi bot dậy |
| Google (lịch, thư, tài liệu) có sẵn | Như trên: dùng qua MCP |
| Composio | Dịch vụ trả tiền của bên khác |
| Bot máy này nói với bot máy kia | Mỗi máy có sổ riêng. Giao việc sang máy kia thì được, và app xem, điều khiển được bot của mọi máy |
| Ảnh đại diện vẽ bằng AI | Có 8 mặt, 8 màu, hoặc ảnh của bạn |
| Gõ bằng giọng nói | Không làm lúc này |
| Nhập từ OpenBot | Có OpenClaw, Hermes và thư mục có `SOUL.md` |
| Điều phối viên bấm cho phép thay bạn | Cố ý không làm: lời xin phép của người làm luôn tới bạn |

## Làm khác Orca, theo điều người dùng Orca đang phàn nàn

| Họ gặp | Ở đây |
| --- | --- |
| Muốn mỗi bot một tài khoản (#47020, #46994) | Đặt lệnh gọi riêng cho từng bot |
| Câu hỏi của bot nằm rải rác (#48900) | Một trang gom hết, kèm số ở cột trái |
| Cuộc chat của các lần chạy chất đống (#47183, #60684) | Tự đóng, giữ mười cuộc gần nhất; hoặc gộp hết vào cuộc chính |
| Lời dặn nền quá dài, tốn token (#52849, #56869) | Khoảng 650 từ, cộng trí nhớ của bot, nạp một lần mỗi cuộc chat |
| Bot cảm ơn nhau mãi (#51377) | Câu trả lời không sinh ra câu trả lời nữa; trong nhóm tối đa sáu lượt |
| Lần sau chạy chồng lên lần trước (#19855) | Bỏ qua mặc định |
| Muốn chạy lệnh thường, nhắn câu có sẵn (#55101, #70732) | Có cả hai, không gọi agent |
| Báo xong khi vẫn đang làm (#27543) | Còn agent con hay người làm thì chưa tính là xong |
| Hết hạn mức thì nằm im (#70717) | Nói tiếp ngay bằng tài khoản hay agent dự phòng; không có thì đợi nạp lại |

## Giao việc sang máy khác

- Bật *Giao việc cho <máy>* thì máy kia ghi nhận một khoá riêng cho phần chạy nền ở đây và bật *Nhận việc của máy khác* trong sổ của nó. Bỏ ghép máy là khoá này mất theo.
- `x-agents worker start --machine <máy> --project <tên dự án ở máy đó> --new <nhánh> '...'`. Máy qua SSH thì thêm bằng `x-agents worker machines add <tên> <người@máy>`, và bật nhận việc ở đó bằng `x-agents worker machines take on`.
- Đường nối chỉ mở khi có việc ở đó. Mất mạng thì bên kia vẫn làm, báo cáo tới khi nối lại; mỗi việc có một mã nên hỏi lại không tạo ra hai người làm.
- Nhánh và file nằm ở máy kia. Muốn đưa về thì bảo người làm push. Lời xin phép của nó hiện ở máy kia, và ở dòng người làm bên này.
- Cả hai máy phải từ bản 0.1.9.

## Khi hết hạn mức

- Danh sách dự phòng ở cài đặt của bot, mặc định trống. Người làm do bot mở cũng dùng danh sách đó.
- Tài khoản khác của cùng agent: phiên được chép sang, bản cũ để nguyên. Hai tài khoản khác tổ chức thì Claude không dùng lại được phần nó đã suy nghĩ, còn lời nói và việc đã làm thì vẫn đủ. Agent khác: nhận tóm tắt kèm file ghi cả cuộc trò chuyện (`ban-giao.md`).
- Cuộc chat ở lại tài khoản mới tới khi tài khoản đó cũng hết.

## Giới hạn

- Việc tự động chạy khi máy còn thức và phần chạy nền còn bật. Đóng cửa sổ thì vẫn chạy; tắt máy rồi bật lại thì phải mở app một lần. Lỡ giờ thì chạy bù một lần.
- Địa chỉ nhận lời gọi web chỉ máy này gọi được.
- Đổi lời dặn của bot thì cuộc chat đang mở chưa biết; chọn *Bắt đầu cuộc chat mới*.
