# Bộ màu riêng: căn cứ và cách tính

## Nghiên cứu đã dựa vào

| Nghiên cứu | Người tham gia | Kết quả dùng tới |
|---|---|---|
| [Ou và cộng sự, 2015](https://zendy.io/title/10.1002/col.21873) | Hai thí nghiệm, 41 và 40 người theo [bài trình bày của tác giả](https://archive.color.org/events/taipei/08_Display_Comfort_Li-Chen_Ou.pdf) | Nền tối thì chênh lệch độ sáng vừa phải là dễ chịu nhất; nền sáng thì càng chênh càng dễ chịu |
| [Huang và cộng sự, 2017](https://zendy.io/title/10.1002/col.22089) | 43 (21 trẻ, 22 lớn tuổi) | Người trẻ thích chênh vừa phải, người lớn tuổi thích chênh rất lớn |
| [Xie và cộng sự, 2021](https://scispace.com/pdf/study-on-the-effects-of-display-color-mode-and-luminance-321roe10lt.pdf) | 60 | Nền tối, ban đêm: tự chấm thì mức 0,725 tới 0,868 đỡ mỏi và được thích nhất; khuyên không xuống dưới 0,725 |
| [Fan và cộng sự, 2024](https://pmc.ncbi.nlm.nih.gov/articles/PMC11175232/) | 50, đọc 20 phút mỗi buổi | Chữ vàng và trắng ít mỏi nhất, đỏ mỏi nhất; vàng và trắng không khác nhau có ý nghĩa |
| [Vision Research, 2024](https://www.sciencedirect.com/science/article/abs/pii/S0042698924001688) | 20 | Sắc màu của chữ không ảnh hưởng đáng kể tới độ dễ chịu; chữ gần nền quá thì khó chịu |

## Từ đó ra con số

Mức 0,725 tới 0,868 của Xie là độ tương phản Michelson, đổi ra tỉ lệ độ sáng khoảng 6:1 tới 14:1.

| | Trước | Nay |
|---|---|---|
| Chữ trên nền | `#e2e4d8` | `#d4c6a2` |
| Tỉ lệ tương phản (WCAG) | 12,7:1 | 9,7:1 |
| Chênh độ sáng L* | 78 | 68 |
| Hai màu terminal giống nhau nhất cách nhau (OKLab × 100) | 4,5 | 10,6 |
| Như trên, với người mù màu lục (mô phỏng Machado 2009) | 2,6 | 6,2 |

- Sáu màu terminal tìm bằng máy: cho độ sáng, độ đậm và sắc chạy trong khoảng của từng màu, lấy bộ có hai màu gần nhau
  nhất cách xa nhau nhất, với điều kiện màu nào cũng đạt 4,5:1.
- Chữ đỏ, lục, lam không dùng cho đoạn dài, chỉ cho tín hiệu và mã.
- Claude Code và vài chương trình gửi màu trắng cố định, bỏ qua bảng màu của terminal. Bộ này đổi trắng và xám viết cứng
  sang tông chữ của mình, giữ nguyên độ sáng của chữ mờ (`Theme::tamed`).

## Điều nghiên cứu không nói

- Không có bằng chứng nền xanh lục tốt hơn nền đen hay xám. Nền xanh là chọn theo tên app.
- Không có bằng chứng chữ vàng hơn chữ trắng rõ rệt. Lợi ích đo được đến từ việc giảm chênh sáng.
- Các thử nghiệm đọc 20 phút tới một giờ, chủ yếu là sinh viên, đọc văn xuôi. Chưa ai đo cả ngày lập trình với bộ này.
- Xie thấy số đo ở mắt và cảm nhận trái nhau: đo ở mắt thì mức tương phản cao nhất lại ít mỏi nhất.
- Fan để các màu chữ có độ sáng khác nhau (đỏ 3:1, trắng 19,6:1) nên không tách được là do màu hay do độ sáng.
- Đọc và soát lỗi thì chữ tối trên nền sáng thường chính xác hơn ([Nielsen Norman tổng hợp](https://www.nngroup.com/articles/dark-mode/)),
  nhất là chữ nhỏ. Vì vậy phòng sáng nên dùng bộ Sáng.

## Nền, viền và trạng thái

Mỗi bộ chỉ có bốn nền (`side`, `base`, `frame`, `panel`) và một màu `tint`. Mọi viền và nền trạng thái là `tint` pha loãng:

| Mức trong `tokens` | Dùng cho |
|---|---|
| `hover` | Chuột ở trên, nút phụ, thẻ nằm yên |
| `around` | Thẻ chứa dòng đang chọn |
| `chosen` | Đúng thứ đang chọn, mỗi vùng một chỗ |
| `soft_line`, `line`, `field_line` | Vạch trong một vùng, viền giữa hai vùng, viền thứ gõ được |

Màu nhấn, màu trạng thái chỉ dành cho tín hiệu, không làm nền dòng chọn. Bài kiểm tra `layers_and_colors_stay_in_order`
báo lỗi khi có chỗ tự pha màu nền hay viền, hoặc khi atom, molecule gọi lên tầng trên.
