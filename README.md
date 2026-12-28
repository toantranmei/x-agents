# x-agents

App nhẹ viết bằng Rust để quản lý dự án, git worktree và những terminal sống lâu, làm chỗ cho các agent như Claude Code và Codex chạy.

## Cài

**Windows 10 và 11:** tải [x-agents-setup.exe](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-setup.exe) rồi mở. File chưa có chữ ký trả phí nên Windows có thể hiện bảng xanh: bấm More info › Run anyway.

**Mac chip M:** mở Terminal và chạy lệnh dưới đây. Tải [bản .dmg](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-mac-arm64.dmg) bằng trình duyệt cũng được, nhưng lần mở đầu macOS chặn, phải vào Cài đặt hệ thống › Quyền riêng tư và bảo mật › Vẫn mở.

```sh
curl -fsSL https://github.com/toantranmei/x-agents/releases/latest/download/cai-dat.sh | sh
```

Cài một lần thôi. Từ đó x-agents tự tìm bản mới mỗi 6 tiếng, chỉ tải phần đã đổi, cài ở phía sau rồi mời mở lại; terminal đang chạy không mất. Xem ở Cài đặt › Phiên bản, hoặc gõ `x-agents update`. Phát hành bản mới: `docs/phat-hanh.md`.

## Tự build

Cần Rust 1.95 trở lên (`rustup update stable`) và trên Mac là Command Line Tools (`xcode-select --install`).

```sh
cargo run --release -p x-agents-app      # mở app
cargo install --path crates/cli       # cài lệnh `x-agents`
./scripts/dong-goi-mac.sh             # tạo target/x-agents.app
```

Lần build đầu mất vài phút tới hơn mười phút vì phải dựng thư viện giao diện GPUI. Các lần sau chỉ vài chục giây. Bản tự build không tự cập nhật.

## Dùng

| Việc | Mac | Windows, Linux |
|---|---|---|
| Nhảy nhanh tới agent, worktree, tab, file, hoặc một việc | ⌘J | Ctrl+Shift+J |
| Cây thư mục | ⇧⌘E | Ctrl+Alt+E |
| Tab mới | ⌘T | Ctrl+Shift+T |
| Mở agent đầu tiên trong menu | ⌥⌘T | Ctrl+Shift+A |
| Chia phải, chia dưới | ⌘D, ⇧⌘D | Ctrl+Shift+D, Ctrl+Shift+E |
| Đóng terminal | ⌘W | Ctrl+Shift+W |
| Chuyển ô | ⌘] ⌘[ | Alt+→ Alt+← |
| Chuyển tab | ⌘1…9, ⇧⌘] ⇧⌘[ | Alt+1…9, Ctrl+PageDown/Up |
| Chuyển worktree | ⌥⌘↓ ⌥⌘↑ | Ctrl+Alt+↓ ↑ |
| Worktree mới | ⌘N | Ctrl+Shift+N |
| Thêm dự án | ⌘O, hoặc thả thư mục vào cột trái | Ctrl+Shift+O |
| Mở lại tab vừa đóng | ⇧⌘T | Ctrl+Alt+Shift+T |
| Đổi tên tab | F2, hoặc bấm đúp | F2 |
| Phóng to ô đang chọn | ⇧⌘Enter | Ctrl+Shift+Enter |
| Tìm trong terminal, file hoặc diff | ⌘F | Ctrl+Shift+F |
| Thay đổi và commit | ⇧⌘G | Ctrl+Shift+G |
| Ẩn cột dự án | ⌘B | Ctrl+Shift+B |
| Cỡ chữ terminal, file, thay đổi | ⌘+ ⌘- ⌘0 | Ctrl+= Ctrl+- Ctrl+0 |
| Phóng cả giao diện | ⌥⌘= ⌥⌘- ⌥⌘0 | Ctrl+Alt+= Ctrl+Alt+- Ctrl+Alt+0 |
| Tìm chữ trong cả dự án | ⇧⌘F | Ctrl+Alt+F |
| Lịch sử commit | ⇧⌘H | Ctrl+Alt+H |
| Đưa worktree sang cửa sổ mới | ⇧⌘N | Ctrl+Alt+N |
| Mở liên kết hoặc file in trong terminal | ⌘ bấm chuột | Ctrl bấm chuột |

Phần lớn phím trên đổi được trong Cài đặt › Phím tắt.

Giữ Shift khi kéo chuột để chọn chữ lúc chương trình bên trong đang nhận chuột.

Đóng app không dừng terminal. Mở lại sẽ thấy đúng màn hình cũ. Máy tắt, mất điện hay phần chạy nền chết thì terminal vẫn được nhớ: mở app lên là đủ tab cũ, xem tới cái nào thì cái đó chạy lại, Claude và Codex tiếp đúng cuộc trò chuyện. Lệnh thường đang chạy dở (như `npm run dev`) thì không tự chạy lại, chỉ có dòng nhắc lần trước chạy gì. Chữ trên màn hình được giữ ở `~/.x-agents/terms`, tối đa 1.000 dòng mỗi terminal, 30 ngày. Gõ `x-agents` để xem các lệnh; agent cũng dùng được chúng.

Xếp chỗ bằng chuột:

- Kéo tab vào mép vùng làm việc để tách thành khung mới, mỗi khung có hàng tab riêng. Thả vào giữa hoặc lên hàng tab của khung khác để chuyển sang đó. Khung hết tab thì tự mất.
- Tab chia nhiều ô thì mỗi ô có ba chấm ở mép trên: nắm vào đó để kéo ô sang chỗ khác, hoặc thả lên hàng tab cho nó thành một tab riêng.
- Kéo vạch giữa hai khung hoặc hai ô để đổi cỡ, bấm đúp vạch để chia đều. Mép cột dự án và mép cây thư mục cũng kéo được, bấm đúp để về cỡ gốc.
- Đang kéo mà đổi ý thì bấm Esc.
- Kéo tab ra ngoài cửa sổ (hay chuột phải › "Đưa ra cửa sổ mới") để nó có cửa sổ riêng; thả lên cửa sổ khác của cùng worktree thì sang đó. Đóng cửa sổ riêng là các tab về chỗ cũ, không tab nào mất.
- Nút đồng hồ ở góc phải mở danh sách phiên cũ của Claude và Codex ở chỗ đang xem: bấm để mở tiếp, hoặc kéo vào đúng khung bạn muốn. Phiên trong menu "+" cũng kéo được.

Giữ Ctrl và bấm Tab để đi qua các tab vừa dùng, thả Ctrl là tới; bấm rồi thả ngay thì về tab trước đó. ⌥⌘← và ⌥⌘→ lùi, tiến giữa các worktree đã xem. Chuột phải vào tab để gắn màu.

Kéo để xếp lại dự án. Bấm tên dự án để thu gọn, bấm hình ghim để đưa lên đầu.

Cửa sổ hẹp thì cột dự án tự ẩn, bấm nút cột hoặc ⌘B để nó trượt ra; cây thư mục đè lên thay vì bóp terminal. Cỡ và chỗ đứng của cửa sổ được nhớ.

Mỗi worktree chỉ hiện ở một cửa sổ. Bấm worktree đang ở cửa sổ khác thì cửa sổ đó nổi lên. Đóng cửa sổ phụ không dừng terminal nào, worktree đó lại mở được ở cửa sổ còn lại.

Nút **+** cạnh dãy tab mở menu: tìm tab, file, phiên agent cũ; gõ địa chỉ để mở bằng Chrome; gõ lệnh để chạy trong tab mới; hoặc chọn agent. Bấm mũi tên (hay phím Tab) để chọn model, mức suy nghĩ và lời nhắc. Hàng biểu tượng mở terminal, trình duyệt trong khung, thay đổi và commit, ghi chú mới.

### Cây thư mục

Theo chỗ đang xem, tự cập nhật, tô màu file đã đổi so với commit gần nhất. Bấm để xem file; rê chuột rồi bấm biểu tượng terminal để gõ đường dẫn vào ô đang dùng (agent thì có sẵn `@`).

Bấm chuột phải để tạo, đổi tên, xoá; hai nút ở đầu cây tạo ở thư mục gốc. Gõ tên có dấu `/` thì các thư mục ở giữa được tạo luôn. Không bao giờ đè lên file đang có. Đổi tên thì tab đang xem file đó đi theo. Xoá không hỏi lại, nhưng bản đã xoá được cất ở `~/.x-agents/discarded` 30 ngày và có nút "Lấy lại" ngay bên dưới.

### Tìm chữ trong cả dự án

⇧⌘F. Gõ tới đâu tìm tới đó, ↑ ↓ rồi Enter để mở file ở đúng dòng. Bỏ qua những gì git bỏ qua, file không phải chữ và file trên 16 MB; hiện tối đa 2.000 dòng. Có hai nút để phân biệt hoa thường và để tìm theo biểu thức chính quy.

### Xem file và diff

Mã được tô màu cho khoảng 20 ngôn ngữ, cả trong diff và trong đoạn mã của Markdown. Kéo chuột để bôi, bấm đúp lấy từ, bấm ba lần lấy dòng, ⌘C để chép. Bấm chuột phải › **Gửi chỗ này cho agent** sẽ gõ `file:dòng-dòng` vào agent gần nhất, bạn chỉ việc viết thêm yêu cầu. ⌘ bấm vào `file.rs:42` trong terminal thì mở đúng dòng 42.

Markdown: bấm liên kết `#mục` để nhảy tới mục, rê chuột vào đoạn mã để thấy nút chép.

### Hạn mức

Thanh dưới hiện phần còn lại của Claude và Codex. x-agents không đọc mật khẩu hay token: Claude mở từ đây được kèm `--settings ~/.x-agents/claude.json` để tự báo con số, còn Codex ghi sẵn trong nhật ký phiên. Vì vậy phải dùng agent một lượt thì mới có số. Dòng trạng thái riêng của bạn trong Claude vẫn chạy bình thường.

### Ổ đĩa

Bấm biểu tượng chổi cạnh chữ "Dự án". Trang này xem được cả máy này lẫn máy đã ghép, và chỉ đọc cỡ file cho tới khi bạn bấm xoá.

- **Tổng quan**: quét toàn máy, thư mục nào nặng, bấm vào để đi sâu dần, và dọn được ngay bao nhiêu.
- **Dọn rác**: kho tạm của mọi app (Chrome, Slack, VS Code, Spotify…), kho tải về của npm, pip, Cargo, Homebrew, Xcode…, nhật ký, Thùng rác, bộ cài cũ trong Downloads, model AI, bản sao lưu iPhone, và `node_modules`, `target`… của dự án. Thứ an toàn được chọn sẵn; thứ mất là tiếc thì không, và nói rõ sẽ mất gì. App đang mở thì không chọn sẵn; chọn thì x-agents nhờ nó đóng, dọn xong mở lại, và không bao giờ ép đóng. Docker và máy ảo iPhone được dọn bằng chính công cụ của chúng. Kho tạm của hệ thống thì máy hỏi mật khẩu quản trị, x-agents không thấy mật khẩu đó.
- **Ứng dụng**: gỡ app kèm mọi file của nó, và file sót của app đã gỡ. Trên Mac khớp theo mã của app chứ không đoán theo tên, mọi thứ vào Thùng rác. Trên Windows thì chạy trình gỡ của chính app rồi dọn phần còn lại.
- **Tự dọn** (nằm ở mục Dọn rác, mặc định tắt): mỗi tuần hoặc mỗi tháng, tự dọn kho tạm, nhật ký, và thư viện của dự án nghỉ hơn 7 ngày. Không đóng app nào, không hỏi mật khẩu, không đụng tới Thùng rác hay thứ có ghi chú; kho tải về của công cụ lập trình chỉ dọn khi ổ sắp đầy. Chạy lúc x-agents đang mở và không agent nào đang làm. Danh sách đã dọn lần gần nhất: `~/.x-agents/tu-don.txt`.
- **Homebrew**: bản cũ của các gói và gói không còn ai cần được dọn bằng chính `brew`. Gỡ app cài qua Homebrew thì ghi chép của nó đi theo, để sau này cài lại được; app bạn đã tự kéo vào Thùng rác mà Homebrew vẫn tưởng còn thì hiện ở "File sót của app đã gỡ".
- **Windows**: gỡ được cả app từ Microsoft Store, và dọn Windows.old bằng Disk Cleanup của Windows (hỏi quyền quản trị, không chọn sẵn vì dọn rồi thì không quay lại bản cũ được).
- **Dự án**: mỗi dự án nặng bao nhiêu và nằm ở đâu: mã nguồn, git, thư viện, worktree, và phiên của Claude, Codex, Gemini, Cursor, VS Code. Có cả phiên của những thư mục đã bị xoá. Chuột phải vào dự án › "Dung lượng dự án…" cũng tới đây.
- **Worktree**: worktree cũ hơn 14 ngày, kèm việc chưa lưu và nhánh đã gộp hay chưa.
- **File lớn**: từ 50 MB, lọc theo cỡ và tuổi.

Xoá phiên agent thì không mở lại được cuộc trò chuyện đó. Phiên đang mở và thư mục `memory` của Claude luôn được giữ. Ở mục Dự án và File lớn, "Vào Thùng rác" lấy lại được, "Xoá hẳn" phải bấm hai lần. File của hệ thống và cài đặt của chương trình khác thì không chọn được.

Trên Mac nên bật x-agents trong System Settings › Privacy & Security › Full Disk Access trước khi quét, để khỏi bị hỏi từng thư mục. Ổ còn dưới 10% và dưới 50 GB thì thanh dưới nhắc; x-agents không tự dọn.

Dung lượng lấy lại là mức tối đa: trên Windows, file dùng chung chỗ (như của pnpm) chưa nhận ra được.

### Trạng thái agent

Mỗi agent có một dòng riêng dưới worktree của nó: việc bạn giao, nó đang làm gì, đã bao lâu; agent con nằm thụt vào bên dưới. Bấm vào dòng là tới đúng terminal đó. Dự án đang gập thì hiện dấu của agent gấp nhất. Agent bạn tự gõ lệnh mở cũng có mặt sau vài giây; riêng Codex và Cursor chỉ có tên và trạng thái, vì chúng không báo việc đang làm.

Dấu của mỗi dòng: vòng quay là đang làm; nhịp tim là đã trả lời nhưng việc nó để chạy nền vẫn chạy; dấu hỏi là cần bạn; chấm than đỏ là dừng vì lỗi; ô vuông là bạn đã bấm dừng; dấu tích là xong (xanh khi bạn chưa xem); vòng đứt nét là đang rảnh.

Trên tab: chấm xanh dương là đang làm, vàng là cần bạn, xanh lá là vừa xong mà bạn chưa xem. Khi bạn đang nhìn chỗ khác thì hệ điều hành báo (tắt được trong Cài đặt). Claude Code báo qua một plugin mà x-agents chỉ nạp cho Claude mở từ đây (`~/.x-agents/claude-plugin`), không sửa cấu hình của bạn. Agent khác thì đoán từ tiêu đề terminal.

Kiểm tra tất cả trạng thái với Claude thật: `bash "Thu trang thai.command"`. Nó mở 11 phiên cùng lúc trong một dự án nháp, tự đối chiếu rồi in bảng đạt/trượt.

### Chat

Nói chuyện với Claude, Codex hoặc Cursor trong khung chat thay vì terminal: bấm biểu tượng chat cạnh tên agent trong menu “+”, hoặc chọn Chat ở Cài đặt › Agent để lúc nào cũng mở chat.

- Enter gửi, Shift+Enter xuống dòng, Esc dừng. `/` hiện lệnh của agent, `@` nhắc tới file, dán hoặc thả ảnh (tới 5 MB). Mũi tên lên ở ô trống lấy lại câu trước. Chữ gõ dở được giữ lại.
- Nhắn khi agent đang làm: nó đọc ở bước nghỉ gần nhất. Với Claude, câu đang chờ có thể rút lại hoặc bắt đọc ngay; Cursor cũng vậy, nhưng nó chỉ đọc khi xong lượt.
- Agent xin phép, hỏi, hay đưa kế hoạch thì khung hỏi nằm ngay trên ô gõ. Nút cạnh ô gõ nói rõ Enter lúc đó nghĩa là gì, ví dụ “Từ chối kèm lời này”. Ctrl+Enter (Mac: ⌘Enter) là đồng ý.
- Các việc đọc và tìm liền nhau gộp thành một dòng khi xong. Lời agent, việc sửa file và việc hỏng thì không bao giờ gộp.
- Mức quyền, model và mức suy nghĩ chọn ngay dưới ô gõ. “Theo máy” là dùng đúng cấu hình bạn đã đặt cho agent.
- Mở đầu bằng `!` là bạn tự chạy một lệnh, ngay trong thư mục đó, kể cả lúc agent đang bận. Agent được nghe kể lệnh và kết quả ở câu bạn gửi tiếp theo. Esc để dừng lệnh.
- Rê chuột vào một câu bạn đã gửi, bấm mũi tên, là quay về trước câu đó để hỏi khác đi. Claude trả được cả file nó đã sửa về lúc đó; Codex thì file giữ nguyên, bỏ thay đổi bằng Git. Cuộc trò chuyện cũ không mất, vẫn nằm trong các phiên cũ. Cursor chưa cho làm việc này.
- Chuyển qua lại với terminal bằng biểu tượng ở góc trên phải, hoặc bấm chuột phải vào tab. Vẫn là một phiên. Phiên cũ trong menu “+” mở bằng chat được. Riêng Cursor giữ phiên chat và phiên terminal ở hai chỗ, nên không chuyển qua lại được.
- Phần chạy nền giữ agent, nên đóng app thì agent vẫn làm, và máy đã ghép xem được cùng cuộc chat. Rảnh 10 phút thì tiến trình agent tự tắt, nhắn tiếp là bật lại đúng phiên.

Nội dung lưu ở `~/.x-agents/chats`; đóng tab là xoá bản đó, còn phiên của Claude và Codex vẫn ở chỗ của chúng.

### Nhiều tài khoản

Đặt mỗi tài khoản một lệnh trong cấu hình shell, app tự thấy và cho vào menu “+”, ngay dưới agent của nó:

```sh
alias claude-g='CLAUDE_CONFIG_DIR=~/.claude-g claude'
```

Hàm của zsh, bash, fish, PowerShell và script trong `~/bin`, `~/.local/bin` cũng được; Codex thì dùng `CODEX_HOME`. Lần đầu mở, agent sẽ hỏi đăng nhập cho tài khoản đó. App không giữ mật khẩu hay token nào.

Dòng agent ở cột trái ghi tài khoản đang dùng. Mở lại phiên cũ, mở lại tab vừa đóng, hay bật lại sau khi tắt máy đều dùng đúng tài khoản đã mở phiên đó, kể cả khi bạn tự gõ lệnh. Hai lệnh dùng chung một thư mục cấu hình thì app không phân biệt được.

### Agent giao việc cho nhau

Agent gõ `x-agents guide` để biết cách mở agent khác, tạo worktree, điều khiển Chrome. Claude mở từ x-agents có sẵn kỹ năng này.

### Máy khác

Cài đặt › Máy qua SSH: đặt tên và gõ địa chỉ SSH (`toan@may-nha`, hoặc tên trong `~/.ssh/config`). Cần đăng nhập được bằng khoá, không hỏi mật khẩu. App tự chép lệnh `x-agents` sang; máy kia khác hệ thì cần file `may-khac/x-agents-<hệ>-<chip>` lúc đóng gói. Đứt mạng thì tự nối lại, terminal bên đó vẫn chạy.

Nếu máy kia là Mac, mở x-agents ở đó một lần trước: phần chạy nền sinh ra từ SSH không đọc được Keychain, nên Claude có thể báo chưa đăng nhập.

Ghép với máy Windows ở nhà, không cần VPN hay SSH: trên máy đó mở x-agents › Cài đặt › **Máy này**, bấm **Bật** rồi đồng ý quyền quản trị, app hiện một mã ngắn. Trên Mac vào Cài đặt › Điều khiển từ xa, nhập mã rồi bấm Ghép. Mã dùng một lần, sống 10 phút.

Ghép xong, dự án và terminal của máy Windows hiện ngay ở cột trái như của máy này: mở terminal, chạy agent, xem diff, commit, mở web ở cổng của nó. Phần này chỉ gửi chữ nên mạng yếu vẫn mượt, không cần mở màn hình.

Có từ hai máy thì cột trái chia thành từng vùng, bấm tên máy để gập, nút + thêm dự án vào đúng máy đó. Terminal thuộc về máy chứa dự án: gõ ở đây nhưng lệnh, file và agent chạy bên đó, và hàng tab ghi tên máy. Mất nối thì dự án của nó mờ đi chứ không biến mất.

Tín hiệu tới máy đó hiện bằng bốn vạch sóng và số mili giây, ở cột trái, hàng tab và thanh dưới. Rê chuột vào để xem lần chậm nhất, mức lên xuống, đang nối thẳng hay đi vòng.

Gõ ở máy khác: phím luôn đi trước file và chữ đang đổ ra ở terminal khác. Mạng trễ thì chữ hiện ngay lúc gõ rồi máy kia xác nhận sau; mật khẩu và phím lệnh không bao giờ hiện trước, vì chỉ đoán ở ô vừa dội lại chữ. Terminal in ra quá nhanh so với mạng thì phần cũ bị bỏ, màn hình mới nhất được gửi thẳng, và phần cuộn lại được có thể ngắn hơn ở máy đó.

Làm việc ở máy khác mà như ngồi ở đó: dán ảnh hoặc thả file vào terminal thì file được gửi sang trước (tối đa 1 GB, giữ 7 ngày ở `~/.x-agents/nhan`), bấm `http://localhost:3000` in ra bên đó thì cổng được đưa về đây rồi mới mở.

**Máy đã ghép xem và điều khiển được toàn bộ máy Windows**, nên chỉ ghép máy của chính bạn. Bấm tên máy ở cuối cột trái để dùng. ⌃⌘F là toàn màn hình, đưa chuột lên mép trên để gọi thanh công cụ. Có nhiều màn hình thì chọn bằng nút 1, 2…

Nút tuỳ chỉnh trên thanh đó đổi độ phân giải, ưu tiên hình, tiếng, và gửi những phím macOS không có (Win+E, Ctrl+Alt+Del…). Mỗi máy nhớ lựa chọn riêng. Mặc định máy Windows đổi sang cỡ gần với màn hình Mac nhất, thôi xem thì về cỡ cũ.

Phím, chuột, chép dán, khoá máy và loa ở nhà nằm trong Cài đặt › Điều khiển từ xa. Chép dán hai chiều: chữ và hình tự sang; file từ Mac đi khi bấm dán; file chép bên Windows thì hiện nút **Tải về**. Bộ gõ tiếng Việt phải bật ở máy Windows.

Phần nhận kết nối chạy như một dịch vụ Windows ở `C:\Program Files\x-agents`: vào được màn hình khoá, hộp hỏi quyền quản trị và sau khi máy khởi động lại. Nó cũng tự lên bản mới khi không có ai đang điều khiển, và quay về bản cũ nếu bản mới không trụ được. Cách truyền và số đo: `docs/man-hinh-tu-xa.md`.

Hay tắt màn hình ở nhà thì bấm thêm **Cài** ở mục "Khi màn hình tắt". Windows sẽ hỏi có tin SignPath Foundation không. Màn hình ảo chỉ bật khi có người điều khiển mà màn hình thật đang tắt.

Khung trình duyệt ở mạng chậm: lúc trang chuyển động thì hình nhỏ và thô hơn cho kịp, dừng lại là có hình nét. Chữ của terminal luôn đi trước hình.

Nối với máy ở nhà sao cho trễ thấp nhất: `docs/ket-noi-may-nha.md`.

"Đường nhanh" (thử nghiệm) chuyển dữ liệu qua UDP. Cần hai máy thấy nhau trực tiếp, ví dụ qua Tailscale; không được thì tự dùng SSH.

### Đang chạy gì, tốn bao nhiêu

Thanh dưới có hai nút: số terminal đang mở (số vàng trong ngoặc là chương trình không ai trông), và số cổng web đang mở. Bấm vào để mở bảng:

- **Tài nguyên**: bộ nhớ chia theo x-agents, trình duyệt, agent và chương trình của bạn; bên dưới là dự án, worktree rồi từng terminal. Bấm tên cột để xếp, bấm một dòng để tới đó, rê chuột để hiện nút đóng. CPU tính theo một nhân, nên chương trình dùng hai nhân sẽ là 200%.
- **Terminal**: mọi terminal của máy, bấm để xem thư mục và những gì đang chạy bên trong.
- **Cổng**: bấm để mở web, bấm **Dừng** hai lần để dừng chương trình giữ cổng.
- **Dọn dẹp**: dừng chương trình không ai trông, dọn worktree, dọn ổ đĩa.

"Không ai trông" là chương trình đứng trong dự án mà thứ mở ra nó đã đóng, ví dụ máy chủ thử còn sót lại. Chương trình do ứng dụng khác đang mở (iTerm, VS Code) không bị tính vào đây và không bị nút "Dừng hết" đụng tới.

Xoá worktree thì mọi chương trình còn đứng trong đó bị dừng trước, hộp hỏi ghi rõ tên và cổng. Git không đọc được worktree đó nữa thì vẫn xoá được.

### Trình duyệt

Trình duyệt là một **plugin**: ai cần thì cài ở mục Plugins đầu cột trái (tải khoảng 125 MB), không cài thì app không nặng thêm gì. Cài xong, mỗi trang web là một tab trên hàng tab như terminal: kéo chia khung, tách cửa sổ, đổi màu, mở lại tab vừa đóng đều như nhau. Plugin tự cập nhật từ GitHub Releases, bản mới không mở được thì tự quay về bản trước.

- Đăng nhập được Google và các trang khác, và nhớ đăng nhập. Nút kiểu "Sign in with…" mở một cửa sổ thật, tên cửa sổ luôn là địa chỉ của trang đó.
- Tab trống liệt kê server đang chạy trong dự án, bấm là mở. Gõ chữ ở thanh địa chỉ để tìm hoặc chọn trang từng vào.
- Agent dùng chung trình duyệt này qua `x-agents web`. Mỗi worktree nó có trang riêng, hiện thành tab ở đúng worktree đó, không đè lên trang bạn đang xem. Chấm vàng trên biểu tượng là agent đang lái trang ấy.
- Chặn quảng cáo và theo dõi (luật của EasyList, EasyPrivacy và ABPVN, tải về mỗi tuần). Trang trên máy bạn thì không chặn. Tắt cho một trang hoặc mọi trang ở nút ⋯.
- Trang khuất 10 phút thì nhả bộ nhớ, bấm vào là tải lại; quá 4 trang khuất thì trang cũ nhất nhả sau 1 phút. Trang `localhost` và trang agent vừa dùng được giữ một tiếng. Trang đang phát tiếng hay còn chữ gõ dở thì không nhả. Khi mọi trang đã nhả, trình duyệt tự tắt và mở lại lúc bạn bấm vào một tab.
- Nút con trỏ cạnh thanh địa chỉ: bấm vào một phần của trang rồi viết điều bạn muốn, hoặc vẽ lên trang, xong bấm **Đưa cho agent**. Agent nhận được lời dặn, selector, component React hay Vue, file nguồn (khi trang có) và hình chụp. Agent cũng tự đọc được bằng `x-agents web notes`.
- Hạn mức ở thanh dưới: vạch đứng là bây giờ, phần tô là đã dùng. Bấm vào để xem từng tài khoản, giờ làm mới, theo đà này hết lúc nào, và dùng lượt nạp lại (Codex hỏi qua `codex app-server`, Claude qua lệnh `/limit-reset` của chính nó).
- Nút bàn tay hiện ở trang agent đang dùng: bấm để giành quyền lái. Agent chỉ còn đọc được trang đó cho tới khi bạn bấm lần nữa để trả lại.
- Agent làm được mọi việc bằng `x-agents web`: bấm, gõ, kéo thả, tải file, chờ, chụp, đọc nhật ký và mạng, trả lời giả một API, giả điện thoại, vị trí, mất mạng. Gõ `x-agents web help` để xem hết, `x-agents web help cookie` để tìm. Chỉ một thứ bằng số trong `snapshot`, CSS, XPath, `text=`, `label=` hay `role=`. Cả những khung lấy từ trang khác (ô thanh toán, captcha) cũng đọc và bấm được.
- Nhiều bước thì viết thành một đoạn: `x-agents web run`. Đoạn mã chạy ngay cạnh trình duyệt, không có file hay mạng, và agent chỉ nhận lại thứ nó in ra, nên tốn ít token hơn nhiều.
- Agent không có dòng lệnh thì dùng MCP: lệnh `x-agents mcp`, chỉ hai công cụ là `run` và `help`.
- Dữ liệu nằm ở `~/.x-agents/plugins/data`. Gỡ plugin thì được hỏi giữ hay xoá.
- Dòng lệnh: `x-agents plugin list | install browser | update | remove browser [--data]`.

Chưa cài plugin thì `x-agents web` vẫn chạy, bằng Chrome có sẵn trên máy với hồ sơ riêng ở `~/.x-agents/chrome`. Chrome đó tự khai là đang bị chương trình điều khiển, nên Google và nhiều trang hay bắt giải captcha: chỉ nên dùng để agent xem và thử web của bạn.

### Git

⌘⇧G mở ô "Thay đổi". Thanh trên cùng cho biết nhánh đang đẩy lên đâu, và có nút xem mạng, kéo về, đẩy lên.

- Trong danh sách file: ↑ ↓ để đi, phím cách để chọn hoặc bỏ chọn. File mới trông như chứa khoá (`.env`, `*.pem`, `id_rsa`…) không được chọn sẵn.
- Không bao giờ force push. Nhánh tách từ `main` thì đẩy lên tên của chính nó, không lên `main`.
- Kéo về theo `pull.rebase` và `pull.ff` của bạn; chưa đặt thì trộn. Vướng xung đột thì sửa rồi commit ngay trong ô này, hoặc bấm "Bỏ dở…" để quay về như trước.
- Bỏ thay đổi: bấm chuột phải vào file, hoặc mũi tên cong cho các file đã chọn. Bản đang có được cất ở `~/.x-agents/discarded` 30 ngày; bấm "Lấy lại" ngay sau đó để trả về.
- Lịch sử (⇧⌘H): chọn commit, chọn file trong đó, xem diff. Bấm chuột phải vào một file › "Các lần sửa" để xem riêng file đó, qua cả những lần đổi tên. Lần trộn thì so với nhánh nhận.
- Đổi nhánh: bấm tên nhánh ở thanh dưới. Gõ tên chưa có là tạo nhánh mới từ chỗ đang đứng. Nhánh đang mở ở worktree khác thì chuyển tới đó. Nếu việc chưa commit sẽ bị đè thì git từ chối và x-agents nói file nào. Có agent đang làm ở đó thì hỏi lại trước.
- x-agents không tự xem mạng theo giờ, vì có máy sẽ hỏi khoá SSH mỗi lần.

### Chuột phải

Terminal, tab, worktree, dự án, dòng agent, cây thư mục và danh sách thay đổi đều có menu riêng. Trong terminal, bấm đúng vào liên kết hoặc đường dẫn thì có thêm mục mở và chép nó. Lệnh nhanh chạy ngay trong terminal đó.

- Chương trình tự dùng chuột phải (vim, htop) thì giữ Alt (Option trên Mac) khi bấm.
- Tab ghim đứng đầu hàng, và không bị đóng bởi ⌘W, chuột giữa hay "Đóng các tab khác".
- Bấm chuột giữa vào tab là đóng. "Đóng các tab khác" giữ lại tab đang chạy việc hoặc đang có agent.
- "Sửa terminal bị loạn" dùng khi chương trình chết giữa chừng làm mất con trỏ hoặc rê chuột ra ký tự lạ.

### Cài đặt

⌘, hoặc bánh răng ở góc dưới bên phải: shell, lệnh mở agent, lệnh nhanh, máy khác, bộ màu, giữ máy thức khi agent đang làm, thông báo, phím tắt. Mỗi thứ là một file JSON trong `~/.x-agents`.

Bộ màu riêng dựa trên nghiên cứu nào, và nghiên cứu đó không nói gì: `docs/mau.md`.

Mở terminal thấy chậm thì chạy `x-agents time`: nó đo shell trơn, shell với cấu hình của bạn, và qua x-agents, rồi chỉ ra file cấu hình nào tốn thời gian nhất.

## Cấu trúc

- `crates/pty`: lõi PTY lấy từ Orca (MIT), xem `crates/pty/LICENSE-ORCA`.
- `crates/core`: daemon giữ terminal, màn hình và danh sách dự án; giao thức; git.
- `crates/core/src/chat`: chat. `claude.rs`, `codex.rs` và `cursor.rs` dịch ba giao thức về một sổ ghi chung, `host.rs` giữ tiến trình, `keep.rs` lưu xuống đĩa.
- `crates/link`: đường nối nhanh qua QUIC. Tách riêng để daemon không phải kéo theo tokio.
- `crates/meet`: ghép hai máy bằng mã, nối thẳng qua Internet (iroh), và đường truyền màn hình (`src/desk`).
- `crates/may-nha`: dịch vụ trên Windows cho máy khác nối vào: mã ghép, chụp và nén màn hình, chuột và phím, đường tới phần chạy nền; và việc ghi tên app vào Windows.
- `crates/update`: tự cập nhật: tờ khai có chữ ký, miếng vá, đổi bản, quay về bản cũ. `crates/setup`: `x-agents-setup.exe`.
- `vendor/gpui-pre-windows`: bản Windows của GPUI, sửa vài chỗ để dựng được từ Linux.
- `crates/cli`: lệnh `x-agents`.
- `crates/app`: cửa sổ, vẽ bằng GPUI. Phần nhìn thấy nằm ở `src/ui`, chia theo atomic design: `tokens` → `atoms` → `molecules` → `organisms`, tầng dưới không biết tầng trên. Trạng thái và thao tác nằm ở `src/root`. Nó chỉ là một máy khách của daemon; máy khác cũng dùng đúng giao thức đó, `crates/core/src/scope.rs` thêm tên máy vào mọi số và đường dẫn.

Dữ liệu nằm ở `~/.x-agents` (đổi bằng biến `X_AGENTS_HOME`). Worktree mới nằm ở `~/.x-agents/worktrees/<dự án>/`.

Lần đầu mở app có màn chào bốn bước: agent hay dùng, màu, cách báo, dự án đầu tiên. Xem lại ở Cài đặt › Phiên bản. Dấu + cạnh chữ Dự án có ba cách thêm: mở thư mục có sẵn, tải về từ Git (dán địa chỉ, hoặc gõ `chủ/kho` cho GitHub), tạo dự án mới. Chưa mở tab nào thì vùng làm việc liệt kê những việc hay làm ở đó: agent, terminal, trình duyệt, thay đổi, worktree mới và các phiên cũ; chọn bằng chuột hoặc phím mũi tên. Agent chưa cài thì bấm vào là chạy lệnh cài chính thức của hãng trong một terminal.

File mà git bỏ qua nhưng worktree mới cần: liệt kê trong `.worktreeinclude` ở gốc dự án, mỗi dòng một đường dẫn (không dùng được dấu `*`). Không có file đó thì x-agents tự chép các file `.env*` ở gốc.

## Giới hạn hiện tại

- Tắt daemon (`x-agents stop --force`) hoặc khởi động lại máy sẽ dừng các terminal bên trong. Cập nhật thì không.
- Có bản cài cho Windows x64 và Mac chip M. Mac Intel và Linux phải tự build.
- Agent không có hook (Codex, Cursor) thì trạng thái chỉ là phỏng đoán.
- Xem file chứ không sửa: việc sửa để agent lo, hoặc mở bằng app khác. Tô màu theo đúng ngữ pháp (tree-sitter) cho Bash, C, C++, CSS, Dockerfile, Go, HTML, Java, JavaScript, JSON, Lua, PHP, Python, Rust, TOML, TypeScript, XML, YAML. C#, Kotlin, Ruby, Scala, SQL, Swift, Dart và file trên 2 MB vẫn tô theo từ khoá, có thể lệch vài chỗ: bộ ngữ pháp của chúng quá nặng so với app.
- Chat với Cursor viết theo tài liệu và thử với một bản giả đúng giao thức, chưa chạy với Cursor thật. Cần `cursor-agent` đã đăng nhập, và thư mục đã được bạn cho phép một lần ở terminal.
- Gỡ app Microsoft Store và dọn Windows.old viết theo tài liệu của Microsoft, chưa chạy trên máy Windows thật.
- MCP hỏi thêm giữa chừng thì chat tự từ chối và báo cho bạn. Phiên Claude rất dài thì chỉ hiện 12 MB cuối (agent vẫn nhớ đủ).
- Video mở bằng trình phát của máy, chưa phát trong app.

## Tốc độ

Terminal mở chậm vì nvm: `scripts/nvm-nhanh.sh` đưa Node mặc định vào PATH ngay và chỉ nạp nvm khi bạn gõ `nvm`. Nó thử trước ở thư mục tạm, cho xem sẽ đổi gì rồi mới hỏi. Trả lại như cũ: thêm `--undo`.

Số đo so với Orca và những chỗ không thể nhanh hơn: `docs/toc-do.md`. Sửa gì ở giao diện thì đo lại bằng `scripts/do-cua-so.sh`: nó mở app thật, đổi tab, gõ phím, kéo khung, rồi báo mục nào chậm đi so với lần trước. Đo trên Mac: mở cả hai app rồi bấm đúp `So toc do.command`.

## Kiểm tra

```sh
cargo test
cargo clippy --all-targets
```

Thử chat với agent thật: đặt `X_AGENTS_THU_CLAUDE=claude` hoặc `X_AGENTS_THU_CODEX=codex` (Cursor: `X_AGENTS_THU_CURSOR`) rồi `cargo test -p x-agents-core --test chat`. Bài thử chờ những câu trả lời định sẵn, nên cần một máy chủ AI giả đứng sau.

Build bản Windows từ Linux hay Mac (cần `mingw-w64`):

```sh
CXXSTDLIB_x86_64_pc_windows_gnu= cargo build --release -p x-agents-app -p x-agents-cli -p may-nha --target x86_64-pc-windows-gnu
```
