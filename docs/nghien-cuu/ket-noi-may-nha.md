# Nối MacBook tới máy bàn ở nhà, trễ thấp nhất có thể

> Ghi chú nghiên cứu ngày 24/12/2026, trước khi x-agents tự nối thẳng được hai máy (Cài đặt › Máy này). Giữ lại vì các số đo; cách dùng hiện tại nằm ở [hướng dẫn](../huong-dan.md#máy-khác).

Viết ngày 24/12/2026. Chưa chạm vào máy nào của bạn.

Cách đọc nhãn:

- **[đo]**: tôi vừa đo ở máy đám mây Linux 2 nhân, không có card đồ hoạ. Máy của bạn sẽ ra số khác.
- **[tài liệu]**: nguồn ghi, có liên kết.
- **[mã]**: đọc thẳng từ mã nguồn.
- **[ước tính]**: tôi tự tính, chưa đo.
- **[chưa kiểm]**: tôi biết từ trước, chưa thử trên máy thật.

Số dòng trong mã x-agents lấy tối 24/12. Mã đang được sửa nên có thể lệch vài dòng, hãy tìm theo tên hàm.

## 1. Nên làm gì

1. **Đường mạng: Tailscale ở cả hai máy, và phải đạt trạng thái `direct`.** Ở nhà cùng mạng thì cũng dùng tên đó, nó tự đi thẳng trong LAN.
2. **Xem web đang phát triển ở máy bàn: đừng truyền hình.** Đưa cổng về Mac rồi mở bằng Chrome trên Mac. Cuộn và gõ không còn trễ do hình. x-agents đã có sẵn việc này (menu **+**, mục cổng web).
3. **Phải thao tác đúng Chrome ở nhà (đã đăng nhập, cần IP nhà): dùng Parsec trước.** Parsec chỉ cho máy Windows và Mac làm máy chủ. Máy bàn Linux thì dùng Sunshine + Moonlight.
4. **Terminal, worktree, agent, và nhìn agent lái Chrome: dùng x-agents**, bật "Đường nhanh" sau khi Tailscale đã `direct`.
5. **Sửa x-agents một dòng trước tiên:** thêm `sendLastFrame` khi xin hình. Hiện nay ở mạng xa, hình cuối cùng hay bị mất nên màn hình đứng ở trạng thái cũ (mục 4).

Nếu Tailscale chỉ ra `relay`, làm lần lượt: bật IPv6 hai đầu → bật UPnP hoặc mở UDP 41641 trên router nhà → xin nhà mạng IP public → thuê VPS nhỏ ở Việt Nam làm peer relay.

## 2. Ngân sách trễ

| | LAN | Tailscale direct | Qua DERP |
|---|---|---|---|
| Đi và về trên mạng | 1–10 ms | 5–30 ms cùng miền; khoảng 25–60 ms Bắc–Nam hoặc 4G | 50–120 ms |
| Gõ phím → thấy chữ | 10–30 ms | 20–75 ms | 65–150 ms |
| Bấm chuột → thấy hình, x-agents bây giờ | 45–90 ms | 70–200 ms | 130–330 ms |
| Bấm chuột → thấy hình, Parsec hoặc Moonlight | 15–35 ms | 25–90 ms | không nên dùng |

Cả bảng là **[ước tính]**, cộng từ các phần sau:

- Chrome nhận cú bấm → JPEG tới tay daemon: giữa 16 ms, từ 15 đến 27 ms, 25 lần **[đo]**. Trong đó chụp và nén khoảng 4,5 ms.
- Giải nén JPEG theo đúng cách của x-agents: 14–22 ms ở 1600×1200, 30–35 ms ở 2560×1600 **[đo]**. Chip Apple có lẽ nhanh gấp đôi **[ước tính]**.
- Một hình nặng 88 KB (trang chữ thưa, đo từ Chrome) **[đo]**. Ảnh thử dày chữ hoặc nhiều chi tiết: 280–520 KB **[đo]**. Hình 300 KB qua đường tải lên 40 Mbit/s mất 60 ms **[ước tính]**. Vì vậy **tốc độ tải lên của mạng nhà** quan trọng ngang với ping.
- Chờ nhịp màn hình: 8–17 ms.
- Ping giữa các trung tâm dữ liệu **[tài liệu]**: Hà Nội–Singapore 52 ms, Hà Nội–Hong Kong 59 ms, Hà Nội–TP.HCM ít nhất 24 ms ([WonderNetwork Hà Nội](https://wondernetwork.com/pings/Hanoi)); TP.HCM–Singapore 40 ms, TP.HCM–Hong Kong 26 ms ([WonderNetwork TP.HCM](https://wondernetwork.com/pings/Ho%20Chi%20Minh%20City)). Mạng gia đình thường chậm hơn.
- Đi qua DERP thì phải cộng ping của cả hai máy tới trạm. Hai máy cùng ở TP.HCM qua Hong Kong là khoảng 52 ms; cùng ở Hà Nội qua Singapore là khoảng 103 ms **[ước tính từ số trên]**.

## 3. Đường mạng

### So các cách

| Cách | Trễ | Nhận xét |
|---|---|---|
| WireGuard thuần | Thấp nhất | Cần ít nhất một đầu có IP public hoặc IPv6 vào được. Tự lo khoá và đổi IP |
| Tailscale `direct` | Gần bằng WireGuard | Tự xuyên NAT. **Chọn cái này** |
| Tailscale peer relay trên VPS Việt Nam | Thêm một chặng trong nước | Kế hoạch B khi không direct được |
| Tailscale DERP | Thêm vòng ra nước ngoài | Chỉ để cứu nguy |
| ZeroTier | Tương tự khi đi thẳng | Lúc phải qua relay TCP thì [tài liệu của họ](https://docs.zerotier.com/relay/) nói thẳng là chậm |
| Cloudflare Tunnel | Luôn vòng qua Cloudflare | Hợp để đưa web cho người khác xem, không hợp điều khiển từ xa ([tài liệu](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/use-cases/ssh/ssh-device-client)) |
| Mở cổng SSH ra Internet | Thấp | **Không làm**: phơi máy ra cho cả Internet dò |
| Headscale | Đường dữ liệu như Tailscale | Chỉ thay máy điều phối, không giảm trễ. Không cần |

### Điều cần biết về Tailscale

- Mọi kết nối bắt đầu qua DERP rồi mới thử nâng lên đường thẳng; không được thì thử peer relay ([Connection types](https://tailscale.com/docs/reference/connection-types)). Vài ping đầu qua DERP là bình thường.
- DERP ở châu Á: Singapore, Hong Kong, Tokyo, Bengaluru; có thêm Sydney. **Không có ở Việt Nam** ([DERP servers](https://tailscale.com/docs/reference/derp-servers)).
- NAT "dễ" với NAT "dễ" thì đi thẳng được. Một bên NAT "khó" thì thường phải qua trạm. IPv6 được coi như NAT dễ. UPnP, NAT-PMP hay PCP trên router giúp nhiều ([Device connectivity](https://tailscale.com/docs/reference/device-connectivity)).
- Cổng mặc định của đường thẳng là UDP 41641 ([Firewall ports](https://tailscale.com/docs/reference/faq/firewall-ports)). Có IP public thì mở riêng cổng UDP này về máy bàn. Đây là cổng WireGuard, không phải cổng SSH.
- Gói cá nhân miễn phí, tối đa 6 người, không giới hạn thiết bị, cho việc phi thương mại ([Pricing](https://tailscale.com/pricing?plan=personal)). Peer relay có cả ở gói này ([Peer relays GA](https://tailscale.com/blog/peer-relays-ga)).

Peer relay trên VPS (cần bản 1.86 trở lên, [tài liệu](https://tailscale.com/docs/features/peer-relay)):

```sh
sudo tailscale set --relay-server-port=40000
# VPS nằm sau NAT của nhà cung cấp thì thêm:
sudo tailscale set --relay-server-static-endpoints="IP_PUBLIC_CUA_VPS:40000"
```

Mở UDP 40000 ở tường lửa VPS, rồi thêm quyền `tailscale.com/cap/relay` trong Access controls như trang trên. VPS trong nước có thể cho khoảng 10–50 ms thay vì 50–120 ms **[ước tính]**. Hãy ping thử VPS từ cả hai mạng trước khi trả tiền lâu dài.

### CGNAT và IPv6 ở Việt Nam

Không nhà mạng nào công bố rõ gói gia đình có CGNAT hay không. Đừng tin danh sách trên mạng, hãy tự kiểm ở mục 7.

| Nhà mạng | IP public | IPv6 (tự nhà mạng báo) |
|---|---|---|
| Viettel | Không tìm được nguồn chính thức | Khoảng 96% thuê bao cố định |
| VNPT | Bài năm 2023 ghi gói có IP tĩnh khoảng 500–600 nghìn đồng/tháng; hotline 18001166 | Khoảng 80% thuê bao cáp quang |
| FPT | Trang gói chỉ nói IP tĩnh cho doanh nghiệp; hotline 1900 6600. Có người kể gọi là được gỡ NAT, chưa có nguồn chính thức | 93% thuê bao cố định |

Nguồn: [IP public và CGNAT](https://www.ssdnodes.com/learn/lang/vi/public-ip-and-cgnat-on-vietnamese-isps), [IPv6 ở ba nhà mạng](https://www.ssdnodes.com/learn/lang/vi/should-you-turn-off-ipv6-viettel-vnpt-fpt). Đây là trang của một hãng bán VPS tổng hợp lại, nên xem là nguồn hạng hai. FPT còn đang chuyển dần sang chỉ IPv6, IPv4 đi qua NAT dùng chung ([slide VNIX-NOG 2025](https://www.vnix-nog.vn/sites/default/files/4.-fpt-ipv6-only-vnix-nog-2025-v2.pdf)).

**IPv6 là hy vọng tốt nhất** để đi thẳng mà không phải xin gì. Đừng tắt nó trên router.

Câu nói với tổng đài: "Đường truyền của tôi đang nằm sau NAT dùng chung. Tôi cần IP public (IP động cũng được) để truy cập camera và máy ở nhà. Nhờ chuyển giúp, và cho tôi biết có mất phí không." Hỏi thêm: "Đường của tôi có IPv6 chưa, modem có chặn kết nối vào không?"

## 4. x-agents hiện làm thế nào và nên sửa gì

### Đang có

- x-agents gọi `ssh` có sẵn của máy, chép `~/.x-agents/bin/x-agents` sang, rồi chạy `x-agents connect` (`crates/core/src/remote.rs:41-51`, `:171`). Chữ, lệnh, hình đi chung **một** dòng TCP.
- "Đường nhanh" đã viết xong bằng QUIC trên UDP. SSH chỉ trao chứng chỉ và mã vào cửa (`crates/link/src/client.rs:37` trở đi). Mặc định **tắt** (`remote.rs:22-23`).
- Trên đường nhanh, mỗi hình đi một luồng riêng, ưu tiên thấp hơn chữ (`crates/link/src/server.rs:132-144`).
- Hình là JPEG chất lượng 72, đúng cỡ khung xem, lấy từ `Page.startScreencast` (`crates/core/src/web/mod.rs:861-864`).
- App báo "đã nhận" sau khi giải nén và đưa hình ra vẽ (`web_pane.rs:155`). Daemon giữ lại phép gửi khi đã có 3 hình trên đường (`web/mod.rs:183`, `:493-508`).
- Phím và chữ được đẩy đi ngay, không gom (`crates/cli/src/main.rs:279`, `crates/core/src/client.rs:165-169`).

Những thứ **không** cần lo: OpenSSH luôn bật `TCP_NODELAY`, tôi đã xem mã bản 8.9, 9.6, 9.9, 10.0 và 10.2 ([packet.c](https://github.com/openssh/openssh-portable/blob/V_9_9_P2/packet.c)) **[mã]**. Tính năng giấu nhịp gõ phím của SSH chỉ chạy khi có tty, còn x-agents dùng `-T` ([clientloop.c](https://github.com/openssh/openssh-portable/blob/master/clientloop.c)) **[mã]**.

### Việc 1: sửa mất hình cuối (nhỏ, làm ngay)

`web/mod.rs:861-863`, `:502-506`, `:545-551`.

Chrome mặc định cho 3 hình chưa báo nhận. Khi đã đủ 3, nó **bỏ luôn** hình mới, kể cả hình cuối cùng ([page_handler.cc](https://github.com/chromium/chromium/blob/main/content/browser/devtools/protocol/page_handler.cc)) **[mã]**. Trang đứng yên thì không có hình nào sau đó để sửa lại. Bạn sẽ thấy nút chưa đổi màu hay chữ thiếu, dù ở nhà đã xong.

Tôi chạy lại đúng cách tính của x-agents với Chrome 159 thật, 20 lần mỗi mức **[đo]**:

| Trễ báo nhận | Hình cuối đúng, bây giờ | Khi thêm `sendLastFrame` |
|---|---|---|
| 20 ms | 20/20 | 20/20 |
| 50 ms | 16/20 | 20/20 |
| 100 ms | 12/20 | 20/20 |
| 200 ms | 5/20 | 20/20 |

Cách sửa: thêm `"sendLastFrame": true` vào tham số. Tuỳ chọn này mới vào giao thức khoảng 21/08/2026 ([nhật ký giao thức](https://github.com/ChromeDevTools/devtools-protocol/blob/master/changelog.md)). Chrome bỏ qua tham số lạ **[đo]**, nên máy có Chrome cũ không hỏng, chỉ là không được sửa. Với Chrome cũ, có thể chụp một hình khi trang đã yên.

Lỗi đi kèm: `held` chỉ nhớ được **một** phép gửi. Khi 3 hình về sát nhau thì cái sau đè cái trước, và Chrome mất dần lượt gửi. Thực đo có lúc 5 hình trên đường chứ không phải 3 **[đo]**. Nên thay bằng số đếm.

Lợi: không phải vài ms, mà là hết cảnh màn hình đứng ở trạng thái cũ.

### Việc 2: chỉ giữ hình mới nhất, và cho hình khỏi chặn chữ (vừa)

- **Hình có thể hiện ngược thứ tự** **[mã]**. Trên đường nhanh, hình nào nhận xong trước thì vào trước (`link/src/client.rs:122-131`). Việc giải nén cũng chạy song song, xong trước hiện trước, kể cả khi đi SSH (`web_picture` trong `crates/app/src/root/extras.rs:224`). Cần đánh số hình và bỏ hình cũ hơn cái đang hiện.
- **Hàng chờ gửi của daemon xếp hình chung với chữ** (`crates/core/src/daemon.rs:283-309`). Có hình mới thì nên bỏ hình cũ chưa gửi, và cho chữ đi trước.
- **Đường SSH**: 3–5 hình × 300 KB qua 40 Mbit/s có thể giữ chân phím gõ 180–300 ms **[ước tính]**. Nên tự thử đường nhanh khi máy kia có địa chỉ Tailscale, hoặc mở một SSH riêng cho hình.
- **`IPQoS`** (`remote.rs:45`). Vì dùng `-T`, OpenSSH tới bản 10.0 gắn nhãn CS1 cho kết nối này **[mã]**. Wi-Fi xếp CS1 vào hàng ưu tiên thấp nhất ([RFC 8325](https://www.rfc-editor.org/rfc/rfc8325.html)). Từ 10.1 đã bỏ CS1 ([ghi chú phát hành](https://www.openssh.org/releasenotes.html)). Thêm `-o IPQoS=none`. Chỉ có tác dụng khi SSH đi thẳng qua Wi-Fi; trong Tailscale thì nhãn nằm bên trong gói mã hoá nên có lẽ không đổi gì **[chưa kiểm]**.
- **BBR của quinn** (`link/src/lib.rs:33`) được chính thư viện ghi là thử nghiệm ([tài liệu quinn](https://docs.rs/quinn/latest/quinn/congestion/index.html)). Nên đo so với Cubic trước khi bật mặc định.

Lợi: gõ phím khi hình đang chạy bớt khoảng 60–300 ms trên SSH; gần 0 khi không xem hình **[ước tính]**.

### Việc 3: hình nhỏ hơn, rồi mới tới video (lớn)

- Trước hết: khi đang cuộn thì hạ chất lượng và cỡ, khi đứng yên thì gửi lại một hình nét. Bớt khoảng 20–60 ms mỗi hình ở mạng 40 Mbit/s **[ước tính]**.
- Giải nén bằng phần cứng hoặc ImageIO của macOS thay cho `web_pane.rs:70`. Bớt khoảng 5–15 ms **[ước tính]**.
- Sau cùng: H.264 bằng card đồ hoạ. 15 Mbit/s ở 60 hình/giây là khoảng 31 KB mỗi hình, thay vì 100–500 KB. Bớt khoảng 40–100 ms trên mạng xa **[ước tính]**. Chrome vừa có lệnh thử nghiệm `Page.startScreenRecording` trả về luồng video; tôi chưa đo trễ của nó, nên thử lệnh này trước khi tự viết bộ nén.

### Việc khác, để sau

- **Hiện chữ trước khi máy kia trả lời**, như mosh. Bài báo của mosh đo trên mạng 3G trễ nửa giây: thời gian phản hồi giữa còn 5 ms so với 503 ms của SSH, và khoảng 70% phím đoán được ngay ([bài báo](https://mosh.org/mosh-paper.pdf)). Với direct dưới 30 ms thì lợi ít; qua DERP thì lợi khoảng 50–120 ms. Lưu ý Claude Code tự vẽ màn hình nên khó đoán hơn shell thường.
- **Chrome ẩn trên Linux vẽ bằng CPU.** Tài liệu Chromium nói cần `--enable-gpu` ([nguồn](https://chromium.googlesource.com/chromium/src.git/+/main/docs/gpu/using-gpu-hardware-in-headless-chrome.md)); `web/mod.rs:273-275` chưa có cờ này.
- **Nối ban đầu bắt tay SSH hai lần** (`crates/app/src/root/machines.rs:17` và `:26`). `ControlMaster` giúp mở kết nối nhanh hơn, không giảm trễ lúc gõ. Đừng dồn hình và chữ vào chung một kết nối bằng cách này.
- **WebRTC**: không cần. QUIC đã giải quyết phần chặn nhau, còn xuyên NAT đã có Tailscale lo.

## 5. Hình trình duyệt: Parsec làm gì, và chọn gì

Parsec nhanh nhờ bốn điều **[tài liệu]**:

1. Chụp, nén, giải nén, vẽ đều nằm trong card đồ hoạ. Họ báo nén cộng giải nén dưới 10 ms trên card mới ([mô tả](https://parsec.app/blog/description-of-parsec-technology-b2738dcc3842)).
2. Giao thức riêng BUD trên UDP, có mã hoá, tự hạ bitrate trước khi đường bị nghẽn ([bài về BUD](https://parsec.app/blog/a-networking-protocol-built-for-the-lowest-latency-interactive-game-streaming-1fd5a03a6007)).
3. Không giữ hình trong hàng chờ. Dồn hình thì bỏ.
4. Ưu tiên theo thứ tự: trễ, số hình mỗi giây, rồi mới tới độ nét.

Họ công bố thêm 7 ms trên LAN có dây ([Technology](https://parsec.app/technology)). Đây là số của hãng, trên máy có card rời.

Bài học cho x-agents là điều 3 và 4, làm được mà không cần bộ nén video.

| Cách | Hợp nhất cho | Điều kiện |
|---|---|---|
| Đưa cổng về, mở Chrome trên Mac | Web đang phát triển | Không trễ hình. Mỗi lượt gọi máy chủ vẫn mất một vòng mạng |
| Parsec | Chrome hằng ngày ở nhà, kéo thả, video | Máy chủ chỉ Windows hoặc macOS, Linux chỉ làm máy xem ([bảng tính năng](https://support.parsec.app/hc/en-us/articles/4407194154253-Feature-Matrix)) |
| Sunshine + Moonlight | Máy bàn Linux, hoặc muốn mã nguồn mở | Windows 11, macOS 14.2+, Ubuntu 22.04+, Debian 13+, Fedora 43+; nên có card nén được video ([tài liệu](https://docs.lizardbyte.dev/projects/sunshine/latest/)) |
| Chia sẻ màn hình hiệu năng cao của Apple | Mac sang Mac | Hai máy chip Apple, macOS 14+, UDP 5900–5902, khoảng 75 Mbps cho một màn 4K ([Apple](https://support.apple.com/guide/mac-help/mchl1883115d/mac)) |
| Khung trình duyệt của x-agents | Nhìn và can thiệp Chrome mà agent đang lái | Đường direct |
| Chrome DevTools qua đường hầm | Soi lỗi trang ở máy kia | Vẫn là JPEG, không nhanh hơn x-agents. Từ Chrome 136 phải dùng `--user-data-dir` riêng ([Chrome](https://developer.chrome.com/blog/remote-debugging-port)). Không mở cổng này ra mạng |

Đưa cổng bằng tay, ví dụ cổng 3000:

```sh
ssh -N -L 127.0.0.1:3000:localhost:3000 may-nha
```

## 6. Cài đặt từng bước

### Trên MacBook (mọi trường hợp)

1. Cài Tailscale **bản Standalone** từ trang của họ, không dùng bản App Store ([lý do](https://tailscale.com/docs/concepts/macos-variants)). Đăng nhập.
2. Tạo khoá, nếu chưa có. Nên đặt mật khẩu cho khoá:

```sh
[ -f ~/.ssh/id_ed25519 ] || ssh-keygen -t ed25519
ssh-add --apple-use-keychain ~/.ssh/id_ed25519
```

3. Thêm vào `~/.ssh/config`:

```
Host may-nha
  HostName TEN-MAY-TRONG-TAILSCALE
  User TEN-NGUOI-DUNG
  IdentityFile ~/.ssh/id_ed25519
  AddKeysToAgent yes
  UseKeychain yes
  IPQoS none
```

### Máy bàn là Linux

```sh
sudo apt update && sudo apt install -y openssh-server   # Fedora: sudo dnf install openssh-server
sudo systemctl enable --now ssh                         # Fedora: sshd
curl -fsSL https://tailscale.com/install.sh | sh
sudo tailscale up
sudo loginctl enable-linger "$USER"
sudo systemctl mask sleep.target suspend.target hibernate.target hybrid-sleep.target
```

Trên Mac: `ssh-copy-id may-nha`, rồi `ssh may-nha` để chắc là vào được bằng khoá.

**Chỉ khi đã vào được bằng khoá**, tắt mật khẩu. Giữ một cửa sổ SSH đang mở để phòng hỏng:

```sh
printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\nPermitRootLogin no\n' | sudo tee /etc/ssh/sshd_config.d/00-chi-khoa.conf
sudo sshd -t && sudo systemctl reload ssh
```

Nếu máy dùng `ufw`, đường nhanh cần UDP từ Tailscale: `sudo ufw allow in on tailscale0`.

Máy Linux chip Intel/AMD thì không phải làm gì: thư mục x-agents trên Mac đã có sẵn `may-khac/x-agents-linux-x86_64`, đóng gói xong app tự chép sang. Chỉ máy Linux chip ARM mới phải tự build: chép **đúng cùng mã nguồn** sang máy bàn, cài Rust 1.95 trở lên, rồi:

```sh
cargo build --release -p x-agents-cli && mkdir -p ~/.x-agents/bin && cp target/release/x-agents ~/.x-agents/bin/
```

Mã phải giống hệt trên Mac: đường nhanh chỉ chạy khi hai bên trùng dấu bản (`remote.rs:54-57`). Lệch bản thì nó lặng lẽ về SSH. Muốn app tự chép sang thì đặt file đó vào `may-khac/x-agents-linux-x86_64` trước khi chạy `./scripts/dong-goi-mac.sh`.

Cài thêm Google Chrome trên máy bàn. Vào từ SSH thì không có màn hình, x-agents tự chạy Chrome ẩn.

### Máy bàn là Mac

1. Cài đặt hệ thống › Chung › Chia sẻ › bật **Đăng nhập từ xa**, chỉ cho đúng người dùng của bạn ([Apple](https://support.apple.com/guide/mac-help/mchlp1066)).
2. Cài đặt hệ thống › Năng lượng: bật không tự ngủ khi tắt màn hình, và đánh thức khi có truy cập mạng ([Apple](https://support.apple.com/guide/mac-help/mchle41a6ccd/mac)).
3. Cài Tailscale Standalone. Nó **chỉ chạy sau khi đã đăng nhập vào máy** ([tài liệu](https://tailscale.com/docs/how-to/run-unattended)). Mất điện rồi bật lại thì phải có người đăng nhập.
4. Trên MacBook: `ssh-copy-id may-nha`.
5. Tắt mật khẩu bằng cùng ba dòng như Linux, đặt trong `/etc/ssh/sshd_config.d/`, rồi `sudo sshd -t`. macOS tự nạp ở lần nối sau **[chưa kiểm]**.
6. Mở x-agents trên máy bàn một lần. README ghi: phần nền sinh ra từ SSH không đọc được Keychain, nên Claude có thể báo chưa đăng nhập.
7. Hai máy cùng chip thì app tự chép `x-agents` sang.

### Máy bàn là Windows

**Đoạn dưới đây đã cũ.** x-agents giờ chạy thẳng trên Windows và nối bằng mã ghép, không cần SSH hay WSL2; xem README. Giữ lại cho ai muốn đi đường SSH vào WSL2:

- **Trình duyệt: Parsec trên Windows.** Không cần WSL2.
- **Terminal, worktree, agent: x-agents trong WSL2.** Khung Chrome của x-agents lúc đó là Chrome bản Linux bên trong WSL2, có thể vẽ bằng CPU. Đừng trỏ x-agents vào `chrome.exe`: x-agents nói chuyện với Chrome qua ống số 3 và 4 (`crates/core/src/web/pipe.rs:50-63`), thứ không đi qua được ranh giới WSL **[chưa kiểm]**.

Trong PowerShell **quyền quản trị** (các lệnh OpenSSH lấy từ hiểu biết sẵn có; [trang Microsoft](https://learn.microsoft.com/windows-server/administration/openssh/openssh_install_firstuse) tôi đọc được chỉ hiện cách bấm chuột):

```powershell
wsl --install -d Ubuntu
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
Set-Service -Name sshd -StartupType Automatic
Start-Service sshd
powercfg /change standby-timeout-ac 0
powercfg /change hibernate-timeout-ac 0
```

Khoá cho tài khoản quản trị phải nằm ở `C:\ProgramData\ssh\administrators_authorized_keys` ([Microsoft](https://learn.microsoft.com/windows-server/administration/openssh/openssh_server_configuration)). `ssh-copy-id` không làm được việc này. Dán một dòng `id_ed25519.pub` vào file đó rồi chạy:

```powershell
icacls.exe "C:\ProgramData\ssh\administrators_authorized_keys" /inheritance:r /grant "Administrators:F" /grant "SYSTEM:F"
```

Cài Tailscale **trên Windows, không cài thêm trong WSL2**; Tailscale khuyên vậy ([tài liệu](https://tailscale.com/docs/install/windows/wsl2)). Bấm phải biểu tượng › Preferences › **Run unattended** để nó chạy cả khi chưa đăng nhập.

Trong WSL2, SSH nghe ở cổng 2222:

```sh
sudo apt update && sudo apt install -y openssh-server
printf 'Port 2222\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n' | sudo tee /etc/ssh/sshd_config.d/00-x-agents.conf
mkdir -p ~/.ssh && chmod 700 ~/.ssh
nano ~/.ssh/authorized_keys        # dán khoá .pub của MacBook
chmod 600 ~/.ssh/authorized_keys
sudo systemctl disable --now ssh.socket; sudo systemctl enable --now ssh
```

Trên MacBook, đi qua Windows để vào WSL2, khỏi mở thêm cổng:

```
Host nha-win
  HostName TEN-MAY-TRONG-TAILSCALE
  User TEN-NGUOI-DUNG-WINDOWS

Host may-nha
  HostName 127.0.0.1
  Port 2222
  User TEN-NGUOI-DUNG-UBUNTU
  ProxyJump nha-win
```

Cách này dùng SSH, **không dùng được đường nhanh**, vì x-agents lấy `HostName` làm địa chỉ UDP (`remote.rs:68-72`). Hãy để đường nhanh tắt. Muốn có đường nhanh thì cần chế độ mạng `mirrored` và mở tường lửa Hyper-V ([Microsoft](https://learn.microsoft.com/en-us/windows/wsl/networking)). Chưa kiểm được `mirrored` có chạy êm với Tailscale trên Windows không.

**Giữ WSL2 sống.** Microsoft ghi rõ dịch vụ systemd không giữ WSL chạy ([nguồn](https://learn.microsoft.com/en-us/windows/wsl/systemd)). Sửa `%UserProfile%\.wslconfig` ([các mục](https://learn.microsoft.com/windows/wsl/wsl-config)):

```ini
[general]
instanceIdleTimeout=-1

[wsl2]
vmIdleTimeout=-1
```

Chạy `wsl --shutdown`, rồi tạo việc trong Task Scheduler, lúc đăng nhập: `wsl.exe -d Ubuntu --exec sleep infinity`. Có người báo riêng `vmIdleTimeout` là chưa đủ ([issue 13291](https://github.com/microsoft/WSL/issues/13291)). Chưa kiểm trên máy thật.

### Bật máy từ xa

Wake-on-LAN không đi thẳng qua Tailscale. Cần một thiết bị luôn bật ở nhà, như Raspberry Pi hoặc router có tính năng này, để phát gói đánh thức ([Tailscale](https://tailscale.com/blog/wake-on-lan-tailscale-upsnap)). Đơn giản nhất là đừng cho máy bàn ngủ.

### Trong x-agents

1. `ssh may-nha` trong terminal trước, gõ `yes` để nhận máy. x-agents không hỏi được mật khẩu hay câu này.
2. Cài đặt (⌘,) › Máy qua SSH: đặt tên, địa chỉ là `may-nha`.
3. Bật **Đường nhanh** nếu `tailscale ping` đã ra đường thẳng (trừ cách ProxyJump).
4. Rời trang cài đặt để nó nối. Thanh dưới hiện tên máy, số ms, và chữ "nhanh" nếu đang đi UDP.

### An toàn tối thiểu

- Không mở cổng 22 hay cổng gỡ lỗi của Chrome trên router.
- Chỉ dùng khoá, tắt mật khẩu.
- Bật xác thực hai lớp cho tài khoản dùng đăng nhập Tailscale và Parsec. Mất tài khoản đó là mất đường vào nhà.
- Cập nhật OpenSSH: bản mới nhất là 10.6p2, vá lỗi vượt mật khẩu trên một số bản Linux ([ghi chú](https://www.openssh.org/releasenotes.html)).

## 7. Chẩn đoán trong 2 phút

Trên MacBook, dùng **mạng khác ở nhà** (4G phát từ điện thoại hoặc quán cà phê):

```sh
alias ts=/Applications/Tailscale.app/Contents/MacOS/Tailscale   # nếu gõ tailscale không có
ts netcheck
ts status
ts ping -c 10 may-nha
ping -c 50 may-nha
networkQuality -v
```

Trên máy bàn:

```sh
curl -4 https://api.ipify.org; echo
curl -6 https://api6.ipify.org; echo
tailscale netcheck
uname -a                                   # Linux, Mac
nvidia-smi; vainfo                         # Linux: card nén được video không
```

```powershell
Get-ComputerInfo OsName,OsVersion
Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion
Get-NetAdapter | Select-Object Name,Status,LinkSpeed
```

Trong PowerShell cũ, gõ `curl.exe` thay cho `curl`. Ở `ping` và `ts ping`, dùng tên máy trong Tailscale.

| Thấy | Nghĩa là | Làm |
|---|---|---|
| WAN trên trang modem trùng số `api.ipify.org` | Có IP public | Bật UPnP hoặc mở UDP 41641 |
| Hai số khác nhau, hoặc WAN dạng `100.64`–`100.127` | Sau CGNAT | Dùng IPv6, xin IP public |
| `curl -6` ra địa chỉ ở **cả hai** đầu | Có IPv6 | Nhiều khả năng đi thẳng được |
| `MappingVariesByDestIP: true` | NAT khó | Dễ rơi về relay |
| `UDP: false` | Mạng đó chặn UDP | Đổi sang 4G |
| `ts ping` ra `via 1.2.3.4:41641` | Đi thẳng | Bật Đường nhanh |
| `ts ping` ra `via DERP(sin)` hoặc `(hkg)` tới dòng cuối | Qua trạm | Làm các bước cuối mục 1 |
| `ping` có `stddev` trên 10 ms | Mạng rung | Cắm dây máy bàn, dùng Wi-Fi 5 GHz |
| `networkQuality` báo Responsiveness thấp | Đường đầy là trễ tăng | Bật SQM hoặc QoS trên router |
| Tải lên ở nhà dưới 20 Mbit/s | Hình JPEG sẽ giật | Ưu tiên Parsec, hoặc đưa cổng về |

Chọn kế hoạch:

- **Windows có card đồ hoạ:** Parsec cho trình duyệt, x-agents trong WSL2 cho terminal.
- **Linux:** x-agents đầy đủ với đường nhanh, Sunshine + Moonlight khi cần cả màn hình.
- **Mac:** x-agents đầy đủ, Parsec hoặc chia sẻ màn hình của Apple.

## 8. Còn chưa biết

- Hệ điều hành và card đồ hoạ của máy bàn.
- Nhà mạng, CGNAT, IPv6, tốc độ tải lên ở nhà.
- Ping thật giữa hai máy. Mọi số ở mục 2 cho direct và DERP là tính ra, chưa đo.
- Đường nhanh của x-agents chạy qua Tailscale thật thì thế nào: tôi chỉ đọc mã, chưa chạy.
- Phiên bản OpenSSH trên macOS của bạn: gõ `ssh -V`.
- Hình ngược thứ tự ở việc 2: suy ra từ mã, chưa dựng lại được tận mắt.
- Trễ của Parsec với Chrome: số là của hãng, đo với trò chơi.

Phép đo của tôi: Chrome 159 không cửa sổ, trang 800×600 phóng gấp đôi, chất lượng 72, trễ báo nhận giả lập bằng hẹn giờ. Không giả lập mất gói hay băng thông hẹp.
