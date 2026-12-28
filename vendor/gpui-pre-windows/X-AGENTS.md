# Khác gì bản gốc

Nguồn: `gpui-pre-windows` 0.3.14 trên crates.io (Apache-2.0, từ zed-industries/zed). Sửa hai chỗ:

1. Phần vẽ (HLSL) đã dịch sẵn vào `src/shaders/`, bằng `scripts/dich-hinh/chay.sh`. Bản gốc gọi `fxc.exe` lúc build nên
   chỉ build được trên Windows; bản này build được từ Linux, và app không phải dịch lúc mở.
2. Thiếu Direct Manipulation (cử chỉ trên touchpad) thì ghi lại rồi chạy tiếp, thay vì không mở được cửa sổ.
- `window.rs`: `zoom` đang phóng to thì trả về cỡ cũ, như trên macOS và Linux.
- `direct_write.rs`: `GetFontSet` hỏng (Wine) thì tìm phông bằng `FindFamilyName`, để chạy thử được trên Linux.
