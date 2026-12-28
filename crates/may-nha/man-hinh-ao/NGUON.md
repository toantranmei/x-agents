# Virtual Display Driver

- Nguồn: https://github.com/VirtualDrivers/Virtual-Display-Driver, bản 25.7.23,
  file `VirtualDisplayDriver-x86.Driver.Only.zip` (tên ghi x86, bên trong là x64).
- Giấy phép: MIT, xem `LICENSE.txt`.
- Chữ ký: SignPath Foundation, chứng thư do GlobalSign cấp. Mã băm của `MttVDD.dll` và `MttVDD.inf` khớp với
  mã ghi trong `mttvdd.cat`. Không được sửa ba file này: sửa một byte là Windows không nhận nữa.

Đây là phần duy nhất trong x-agents không viết lại, vì driver tự viết phải có chữ ký mà Windows tin.
