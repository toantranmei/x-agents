# Màn hình từ xa

Xem và điều khiển máy Windows ở nhà từ Mac. Ưu tiên theo thứ tự: chuột và phím tới nhanh, hình tới nhanh, hình nét.

## Một hình đi như thế nào

1. **Chụp** bằng Desktop Duplication, thẳng trong card đồ hoạ. Con trỏ chuột không nằm trong hình.
2. **Thu nhỏ, đổi màu** bằng bộ xử lý video của card.
3. **Nén H.264** bằng bộ nén của card (NVENC, AMF, Quick Sync) qua Media Foundation: không hình B, hình trọn vẹn chỉ khi
   cần, mỗi hình tối đa bằng một hình rưỡi so với trung bình.
4. **Cắt mảnh, thêm mảnh dự phòng**, gửi bằng gói rời của QUIC. Rơi vài mảnh thì dựng lại tại chỗ; rơi nhiều hơn thì xin
   lại đúng mảnh thiếu; kẹt quá lâu thì xin hình trọn vẹn mới.
5. **Giải nén** bằng phần cứng của Mac, vẽ thẳng từ bộ nhớ card.

Không chỗ nào có hàng chờ hình. Mạng hay máy xem không kịp thì máy nhà không nén hình mới, rồi lấy hình mới nhất khi có chỗ.

Chuột đi bằng gói rời, chỉ vị trí cuối là đáng kể. Bấm, cuộn, gõ và chữ chép đi theo luồng có thứ tự. Con trỏ do Mac tự vẽ.

## Học được gì từ mã mở

Chỉ đọc để hiểu cách làm. Không chép dòng nào: Sunshine, Moonlight, Looking Glass theo GPL, RustDesk theo AGPL.

| Ý tưởng | Thấy ở | Trong X Agents |
| --- | --- | --- |
| Gói dự phòng thay vì chờ gửi lại | Sunshine, Moonlight | Có, số lượng tự đổi theo mức rơi gói |
| Mỗi hình không được phình quá mức | Sunshine (VBV một hình) | Có, một hình rưỡi |
| Hình trọn vẹn chỉ khi cần | Sunshine | Có |
| Ưu tiên card đồ hoạ và tiến trình | Sunshine | Có; không dùng mức "thời gian thực" vì có thể treo máy |
| Dịch vụ giữ một tiến trình quyền hệ thống trong phiên đang hiện | Sunshine, RustDesk | Có |
| Luồng chụp và luồng bấm phím tự sang mặt bàn khoá | Sunshine, RustDesk | Có |
| Gộp vị trí chuột đang chờ | Moonlight | Có |
| Mốc "lúc rảnh" để biết đường nghẽn | RustDesk | Có, nhưng đo bằng gói nhỏ chứ không bằng hình |
| Gọi thẳng NVENC, chế độ trễ cực thấp | Sunshine, Parsec | Chưa. Chờ số "nén" trên máy thật |
| Đưa hình thẳng lên màn hình, không chờ giao diện vẽ | Moonlight, Parsec | Có, chọn "Nhanh" trong Cài đặt; chưa thử trên Mac thật |

QUIC mặc định coi mỗi gói rơi là nghẽn. Trên 4G rơi 0,5%, hình 30 Mbit/s tụt còn 1,5. `crates/meet/src/road.rs` thay cách
đó: chỉ giảm khi hàng đợi dài ra, hoặc khi rơi quá một phần mười.

## Những gì đổi tạm trên máy nhà

Độ phân giải đổi kiểu tạm: Windows vẫn nhớ cỡ người dùng đặt, và tự về cỡ đó nếu X Agents bị tắt ngang. Cỡ được chọn theo hai
tiêu chí, ít viền đen rồi tới số điểm ảnh; cỡ đang có được cộng thêm chút điểm để không đổi khi chỉ hơn kém chút đỉnh.

Thôi xem thì trả lại độ phân giải và loa ngay, rồi khoá máy nếu đã chọn. Rớt mạng thì chờ khoảng 30 giây xem có nối lại không.

Hình và file đi trên luồng riêng, ưu tiên thấp hơn hình màn hình. Khi chạy như dịch vụ, việc đọc ghi file dùng quyền của người
đang đăng nhập, không dùng quyền hệ thống.

Ctrl+Alt+Del chỉ dịch vụ mới gửi được. Máy chưa ai đặt luật thì dịch vụ cho phép đúng trong lúc gửi rồi xoá luật đó; quản trị
viên đã cấm thì thôi.

## Khi màn hình thật đang tắt

Nhiều màn hình tắt nguồn thì máy coi như bị rút dây. Không còn màn hình nào thì Windows thôi vẽ, nên không có gì
để chụp. Parsec giải quyết bằng "Fallback To Virtual Display"; X Agents làm cùng cách:

1. Không có màn hình thật, hoặc 2,5 giây mà chưa chụp được hình nào: bật màn hình ảo, đúng cỡ người xem muốn, và
   để nó làm màn hình chính.
2. Màn hình thật được bật lại: tắt màn hình ảo. Người điều khiển rời đi cũng vậy.
3. Chưa cài màn hình ảo: chụp thử bằng GDI, và nói rõ lý do ở giữa cửa sổ bên Mac.

Việc chọn bước nằm trong `desk/spare.rs`, hàm `step`, có kiểm thử riêng. Driver là
[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT), chép nguyên vì driver phải
có chữ ký; xem `crates/may-nha/man-hinh-ao/NGUON.md`. Bản viết bằng Rust, `virtual-display-rs`, bắt cài một chứng
thư tự ký vào kho gốc của Windows nên không dùng.

Driver luôn ở trạng thái tắt khi không có ai điều khiển. Trong lúc bật, nó mở một đường ống mà mọi chương trình trên
máy đó đều gọi được, để đổi số màn hình hay cỡ; không đọc được hình qua đó.

Chưa thử được trên Windows thật: cài driver, bật tắt nó, và card đồ hoạ nén hình của màn hình ảo.

## Số đo

Hai tiến trình thật, mạng giả giữa hai máy ảo trên Linux, hình giả 60 lần mỗi giây, 15 giây mỗi lần. Tính từ lúc nén xong tới
lúc máy kia có đủ hình. Chưa có chụp, nén, giải nén, vẽ.

Mỗi ô: giữa / 95% số hình tới trong chừng đó (ms), và độ nét thật tới nơi (Mbit/s). Trước là bản 7d111f7.

| Mạng | Đường đi về | Trước | Sau | Nét trước | Nét sau |
| --- | --- | --- | --- | --- | --- |
| Cáp quang, 100 Mbit/s | 10 ms | 11,5 / 16 | 11,4 / 16 | 29,8 | 29,8 |
| Wifi quán, 20 Mbit/s, rơi 1% từng chùm | 30 ms | 25 / 45 | 33 / 38 | 1,6 | 10 |
| 4G, 30 Mbit/s, rơi 0,5% | 50 ms | 34 / 73 | 43 / 51 đến 59 | 1,5 | 17 đến 18 |
| Hẹp, 8 Mbit/s, rơi 0,2% | 50 ms | 32 / 47 | 38 / 50 | 2,0 | 3,8 |
| Rất xấu, 10 Mbit/s, rơi 4% | 80 ms | 87 / 243 | 58 đến 61 / 63 đến 67 | 0,9 | 1 đến 1,8 |

Ở mạng giữa, số giữa cao hơn trước 6 đến 10 ms vì mỗi hình nặng gấp 2 đến 12 lần. Đổi lại hình nét hơn, và trừ mạng hẹp thì ít giật hơn.

Từ lúc gõ phím tới lúc thấy chữ, chạy cả hai đầu trong một máy ảo hai nhân không có card đồ hoạ: khoảng 160 đến 230 ms ở
cả hai bản, không khác nhau rõ. Con số đó là máy ảo tự vẽ và tự nén bằng CPU, không nói được gì về máy thật.

### Đi vòng qua trạm

Hai máy không nối thẳng được thì hình đi vòng qua trạm công cộng của iroh. Trạm này miễn phí nhưng giới hạn tốc độ, nên chỉ đủ
dùng tạm. Đo trên 4G thật ngày 25/12/2026: đi về 420 ms lúc rảnh, 1285 ms khi có hình, hình tới khoảng 0,5 Mbit/s. Bản lúc đó
đứt nối cứ vài giây một lần vì lời đáp "còn sống" kẹt sau hình quá 4 giây.

Dựng lại đường đó trong mạng giả, 20 đến 25 giây mỗi lần:

| Mạng | Trước: giữa / đứt | Sau: giữa / đứt |
| --- | --- | --- |
| 0,5 Mbit/s, đi về 420 ms | 3652 ms / 5 lần | khoảng 460 ms / 0 |
| 1,5 Mbit/s, đi về 220 ms | 1915 ms / 5 lần | 154 ms / 0 |
| 4G yếu, 3 Mbit/s, rơi 1% | 175 ms / 0 | 77 ms / 0 |

Cách làm: đường hẹp thì hình nhỏ lại (1600 rồi 1280 điểm ảnh) và thưa ra (30 rồi 15 hình một giây); còn byte chờ ở máy nhà thì
không nén hình mới; dưới 0,9 Mbit/s thì tạm tắt tiếng; gói nào tới cũng tính là còn sống.

Muốn nối thẳng: máy nhà luôn dùng cổng UDP 47810 nếu còn trống, tự xin router mở cổng (UPnP, NAT-PMP), và khi bật "Dùng cả khi máy
khoá" thì mở tường lửa Windows cho riêng X Agents. Nút **Đo** trong Cài đặt nói vì sao chưa nối thẳng được.

Chạy lại: `cargo build --release -p x-agents-meet --example do`, rồi `do nha <thư mục>` và `do xem <thư mục> <địa chỉ> <giây>`.

Trên máy thật, thanh trạng thái của cửa sổ màn hình ghi từng chặng: mạng (đi và về), nén, giải nén.
