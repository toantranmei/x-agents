# Tốc độ so với Orca

Đo ngày 24/12/2026 trên cùng một máy Linux 2 nhân, bản release của x-agents và Orca 1.4.214 (commit 406348a4) tự build phần máy chủ `orcad`. Số giữa của nhiều lần đo.

| Việc | Orca | x-agents | Nhanh hơn / nhẹ hơn |
|---|---|---|---|
| Phần nền khởi động tới lúc nhận lệnh | 3.653 ms | 3,1 ms | khoảng 1.100 lần |
| Bộ nhớ phần nền, không có terminal (PSS) | 262 MB | khoảng 7 MB | 37 lần |
| CPU phần nền lúc để yên, trong 10 giây | 180 ms | dưới 10 ms (mức nhỏ nhất đo được) | trên 18 lần |
| Một lệnh CLI (`orca status`, `x-agents ls`) | 199 ms | 2,5 ms | khoảng 79 lần |
| Đọc hiểu chữ terminal, tiếng Trung và emoji | 6,8 MB/s | 108 MB/s | 16 lần |
| Đọc hiểu chữ terminal, ba mẫu còn lại | 26 đến 41 MB/s | 98 đến 151 MB/s | 3,7 đến 3,8 lần |
| `cat` 30 MB qua terminal chạy nền | 1.347 đến 2.462 ms | 398 đến 495 ms | 3,4 đến 5 lần |
| Mở terminal tới lúc lệnh chạy | 60 ms | 37 ms (gồm cả CLI) | 1,6 lần |

Phần nền của Orca làm nhiều việc hơn (tài khoản, bot, chat), nên số bộ nhớ và khởi động không phải so cùng một lượng việc.

## Vẽ cửa sổ

Thời gian luồng chính dựng một khung hình khi chương trình trong terminal vẽ lại 20 dòng, 30 lần mỗi giây, có 9 agent ở cột dự án. Cùng máy trên, cùng kiểu build để so với nhau.

| | Mỗi khung |
|---|---|
| Trước | 5,9 ms |
| Tra bảng hình ký tự thay vì xếp chữ lại, nhớ màu của ô liền trước | 4,8 ms |
| Thêm: vẽ chữ thành một lớp; cột dự án, hàng tab, thanh dưới dùng lại hình cũ | 2,3 ms |

Khoảng một phần ba của 2,3 ms là thời gian gửi hình cho card đồ hoạ. App nằm sau app khác thì hỏi git và file thưa đi ba lần.

### Từng thao tác, đo ngày 27/12/2026

Phần app tự làm cho một khung hình (dựng cây, xếp chỗ, sơn), chưa tính card đồ hoạ. App thật, 8 tab, máy 2 nhân không có card đồ hoạ. Màn hình 120 Hz cho mỗi khung 8,3 ms.

| Thao tác | Trước, giữa / 95% | Sau, giữa / 95% |
|---|---|---|
| Terminal vẽ lại 20 dòng, 30 lần mỗi giây | 0,74 / 1,01 ms | 0,61 / 0,70 ms |
| Gõ phím | 0,65 / 1,05 ms | 0,63 / 0,76 ms |
| Đổi tab | 1,34 / 2,21 ms | 1,23 / 1,79 ms |
| Kéo vạch chia khung | 1,80 / 2,52 ms | 1,67 / 1,91 ms |
| Bảng nhảy nhanh | 2,73 / 4,76 ms | 1,93 / 2,58 ms |

Đã đổi: bảng nhảy nhanh chỉ dựng những dòng đang nhìn thấy; đang kéo đổi cỡ thì cột dự án, hàng tab và thanh dưới dùng lại hình cũ. Đo lại: `scripts/do-cua-so.sh`.

## Từng việc của phần nền

Đo ở kho mã Orca (50 nghìn file), cùng máy trên, git thật. Đo lại bằng ví dụ `do_yeu_cau`.

| Việc | Trước | Sau | Đã đổi gì |
|---|---|---|---|
| Cây thư mục, mở 4 nhánh | 592 ms | 27 ms | Hỏi git xem file nào bị bỏ qua mà không bắt nó đọc danh sách cả kho |
| Tìm file, mỗi phím gõ | 120 ms | 2 đến 3 ms | Giữ danh sách tên trong lúc bạn đang tìm (lần gõ đầu vẫn 120 đến 160 ms) |
| Danh sách phiên agent cũ (120 phiên Claude, 400 Codex) | 122 ms | 2 ms | Nhớ tên phiên tới khi file đổi (lần đầu vẫn phải đọc đĩa) |
| Xoá worktree | 2.060 ms | 330 đến 950 ms | Đổi tên thư mục rồi xoá thật sau lưng; phần còn lại là kiểm tra việc chưa lưu |
| File thay đổi | 174 ms | 140 đến 165 ms | Chỉ đếm dòng ở file đã đổi, nên git đỡ phải soát cả kho hai lần |
| Diff một file | 24 ms | 18 ms | Bớt một lệnh git |
| Tạo worktree | 1.511 ms | 1.511 đến 2.100 ms | Không nhanh hơn ở máy 2 nhân: gần như toàn bộ là ghi 50 nghìn file ra đĩa. Đã bật ghi song song theo số nhân |
| Tìm chữ trong mọi file | chưa có | 5 đến 280 ms | `git grep` cùng việc mất 600 ms. Lần đầu sau khi bật máy phải đọc cả kho từ đĩa, lâu hơn nhiều |
| Lịch sử commit | chưa có | dưới 10 ms | Đo ở kho chỉ tải một commit, nên kho lịch sử dài sẽ lâu hơn |
| Danh sách dự án, nhánh, đọc file, cổng web, hạn mức | 0,1 đến 5 ms | như cũ | |

"File thay đổi" chạy nền, và tự hỏi thưa đi khi kho lớn để không quá một phần mười thời gian máy.

## Quét ổ đĩa

Đo trên máy 2 nhân, chưa đo trên Mac hay Windows thật.

| Việc | x-agents | `du` |
| --- | --- | --- |
| 147 nghìn file, lần đầu | 2,15 đến 2,5 s | 3,5 đến 4,0 s |
| 147 nghìn file, lần sau | 0,32 s | khoảng 0,32 s |
| Cả ổ, 690 nghìn file | 9,5 s, tối đa khoảng 12 MB RAM | chưa đo |

Đo lại: `cargo run --release -p x-agents-core --example do_o_dia -- THƯ_MỤC`.

## Tô màu

Đã đo trên file thật: tree-sitter 4 đến 11 MB/s, syntect 0,08 đến 0,6 MB/s. Chọn tree-sitter. File thường mất 1 đến 5 ms, file 491 KB mất 28 ms, lần đầu gặp một ngôn ngữ thêm 15 đến 55 ms. Việc này chạy nền: chữ hiện ngay với màu theo từ khoá, rồi thay bằng màu đúng.

Giá phải trả: app từ 36 MB lên 49 MB trên đĩa, phần nền từ 5 lên 7 MB bộ nhớ.

## zsh và nvm

Trên Mac của bạn, zsh không cấu hình mở mất 27 ms, có cấu hình mất 1.416 ms, phần lớn do nvm. Ở máy đo, `scripts/nvm-nhanh.sh` đưa một zsh chỉ có nvm từ khoảng 280 ms xuống 28 ms.

## Chỗ không thể đạt 10 lần

- `cat` qua terminal: hệ điều hành chỉ chuyển được khoảng 81 MB/s qua PTY dù không xử lý gì. x-agents đã ở khoảng 65 MB/s.
- Mở terminal: phần lớn là thời gian của chính shell.
- Độ trễ gõ phím: bị chặn bởi nhịp màn hình (8 đến 17 ms) và mạng khi làm từ xa.

## Chưa đo

Cửa sổ Orca (Electron) không chạy được ở máy đo. `scripts/mac/So toc do.command` đo cả hai app ngay trên Mac. Đo lại phần đọc chữ: `cargo run --release -p x-agents-app --example toc_do_man_hinh -- FILE…`, mẫu lấy từ `terminal-pipeline-bench.mjs` của Orca.
