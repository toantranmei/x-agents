# Kế hoạch đêm 23/12

> Đã làm xong đêm 23/12. Cách dùng từng phần nằm trong README.

Nguyên tắc: daemon giữ mọi thứ sống lâu, app và CLI chỉ là máy khách; phần nào cũng phải chạy được khi dự án nằm ở máy khác.

## A. Dự án và terminal
- Lệnh cài đặt của từng dự án, chạy trong terminal đầu tiên của worktree mới.
- Kéo để sắp xếp dự án, bấm tên để thu gọn, ghim lên đầu.
- Kéo vạch chia để đổi cỡ ô; phóng to một ô tạm thời.
- Kéo tab, đổi tên (bấm đúp), mở lại tab vừa đóng.
- Tìm chữ trong terminal. Lệnh nhanh lưu sẵn.

## B. Agent
- Trạng thái: đang chạy, chờ bạn, xong. Claude báo qua hook truyền bằng tham số, không sửa cấu hình của bạn. Agent không có hook thì đoán theo tiêu đề.
- Thông báo của máy khi app không ở trước mặt.
- Mở lại phiên cũ của Claude và Codex.
- `x-agents agent`, `x-agents wait`: agent này giao việc và chờ agent kia.

## C. Nhiều máy
- App nối tới máy khác bằng một lệnh cho ra stdio (`ssh máy x-agents connect`), dùng đúng giao thức nội bộ.
- Số terminal, đường dẫn và mã dự án của máy khác được gắn tên máy ngay ở cửa vào; phần còn lại của app không phải biết.
- Chuyển cổng web qua SSH, giữ nguyên số cổng nếu trống.
- Đường QUIC: SSH chỉ để trao khoá, dữ liệu đi UDP; không được thì về SSH.

## D. Trình duyệt
- Daemon mở Chrome thật với hồ sơ riêng và lái qua CDP. Agent dùng `x-agents web …`.
- Khung xem trước trong app: hình từ Chrome, bấm và gõ được, nên cũng là cách điều khiển Chrome ở máy nhà.

## E. Thay đổi và xem trước
- Xem diff, chọn file, commit.
- Xem trước Markdown và ảnh trong app; video mở bằng trình phát của máy.
