//! Giao thức giữa daemon và app/CLI.
//!
//! Mỗi khung: `[u32 LE độ dài][u8 loại][nội dung]`. JSON cho lệnh và sự kiện, byte thô cho
//! chữ của terminal (`[u64 LE id terminal][byte]`), nên chữ không phải mã hoá qua JSON.

use crate::disk::apps::App;
use crate::disk::{Finds, How, Look, ProjectUse, Tidy};
use crate::files::Dir;
use crate::git::Weight;
use crate::grep::{Found, Query};
use crate::history::{Detail, Entry};
use crate::ports::Port;
use crate::sessions::Session;
use crate::status::{AgentInfo, Report};
use crate::usage::Account;
use crate::web;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Tăng khi đổi giao thức theo cách bản cũ không hiểu.
pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 32 * 1024 * 1024;

pub type TermId = u64;

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Json(Vec<u8>),
    Data(TermId, Vec<u8>),
    /// Hình của Chrome cho khung xem; chỉ gửi cho bên đã xin.
    Picture(Vec<u8>),
    /// Bên nhận ở xa báo đã đọc tới byte thứ mấy.
    Seen(u64),
    /// Một mẩu của khung lớn, để chữ của terminal chen vào giữa được.
    Part {
        id: u32,
        kind: u8,
        last: bool,
        body: Vec<u8>,
    },
    /// Không đi qua mạng: từ sau chỗ này, mọi byte được nén.
    Packed,
}

/// Khung lớn gửi cho máy ở xa được cắt thành từng mẩu chừng này.
pub const PART: usize = 8 * 1024;

pub(crate) const KIND_JSON: u8 = 0;
const KIND_DATA: u8 = 1;
pub(crate) const KIND_PICTURE: u8 = 2;
const KIND_SEEN: u8 = 3;
const KIND_PART: u8 = 4;

pub fn write_frame(out: &mut impl Write, frame: &Frame) -> io::Result<()> {
    let (kind, id, body) = match frame {
        Frame::Json(body) => (KIND_JSON, None, body),
        Frame::Data(id, body) => (KIND_DATA, Some(*id), body),
        Frame::Picture(body) => (KIND_PICTURE, None, body),
        Frame::Seen(total) => {
            out.write_all(&8u32.to_le_bytes())?;
            out.write_all(&[KIND_SEEN])?;
            return out.write_all(&total.to_le_bytes());
        }
        Frame::Part { id, kind, last, body } => {
            out.write_all(&(body.len() as u32 + 6).to_le_bytes())?;
            out.write_all(&[KIND_PART])?;
            out.write_all(&id.to_le_bytes())?;
            out.write_all(&[*kind, u8::from(*last)])?;
            return out.write_all(body);
        }
        Frame::Packed => return Ok(()),
    };
    let len = body.len() + if id.is_some() { 8 } else { 0 };
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("the frame is too large")));
    }
    out.write_all(&(len as u32).to_le_bytes())?;
    out.write_all(&[kind])?;
    if let Some(id) = id {
        out.write_all(&id.to_le_bytes())?;
    }
    out.write_all(body)
}

/// `None` khi bên kia đóng kết nối ở ranh giới khung.
pub fn read_frame(input: &mut impl Read) -> io::Result<Option<Frame>> {
    let bad = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, msg.to_owned());
    let mut first = [0u8; 1];
    loop {
        match input.read(&mut first) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let mut rest = [0u8; 4];
    input.read_exact(&mut rest)?;
    let len = u32::from_le_bytes([first[0], rest[0], rest[1], rest[2]]) as usize;
    if len > MAX_FRAME {
        return Err(bad(t!("the frame is too large")));
    }
    let mut body = vec![0u8; len];
    match rest[3] {
        KIND_JSON => {
            input.read_exact(&mut body)?;
            Ok(Some(Frame::Json(body)))
        }
        KIND_PICTURE => {
            input.read_exact(&mut body)?;
            Ok(Some(Frame::Picture(body)))
        }
        KIND_SEEN if len == 8 => {
            input.read_exact(&mut body)?;
            Ok(Some(Frame::Seen(u64::from_le_bytes(body[..8].try_into().unwrap_or_default()))))
        }
        KIND_PART if len >= 6 => {
            input.read_exact(&mut body)?;
            let id = u32::from_le_bytes(body[..4].try_into().unwrap_or_default());
            let (kind, last) = (body[4], body[5] != 0);
            Ok(Some(Frame::Part { id, kind, last, body: body.split_off(6) }))
        }
        KIND_DATA => {
            if len < 8 {
                return Err(bad(t!("the data frame is too short")));
            }
            let mut id = [0u8; 8];
            input.read_exact(&mut id)?;
            body.truncate(len - 8);
            input.read_exact(&mut body)?;
            Ok(Some(Frame::Data(u64::from_le_bytes(id), body)))
        }
        kind => Err(bad(&t!("unexpected frame type: {kind}"))),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Call {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Hello {
        version: u32,
        /// Nối từ xa: nén, cắt khung lớn, và báo đã đọc tới đâu.
        #[serde(default)]
        far: bool,
    },
    /// Mở terminal trong `cwd`. Không có `command` thì là shell; có thì chạy xong về shell.
    TermOpen {
        cwd: PathBuf,
        command: Option<String>,
        cols: u16,
        rows: u16,
    },
    /// Khởi động sẵn một shell ở `cwd`, giấu đi, để lần `TermOpen` tới đó khỏi chờ shell nạp cấu hình.
    TermPrepare {
        cwd: PathBuf,
        cols: u16,
        rows: u16,
    },
    TermList,
    /// Nhận màn hình hiện tại rồi mọi chữ in ra sau đó, dưới dạng khung `Data`.
    TermAttach {
        term: TermId,
    },
    TermDetach {
        term: TermId,
    },
    TermResize {
        term: TermId,
        cols: u16,
        rows: u16,
        /// Một ô rộng và cao bao nhiêu điểm ảnh.
        #[serde(default)]
        cell: Option<(u16, u16)>,
        /// Giành quyền chọn cỡ: người dùng đang ở máy này. Không thì chỉ báo cỡ của mình, để dùng khi
        /// không còn cửa sổ nào khác đang giữ cỡ.
        #[serde(default = "yes")]
        claim: bool,
    },
    /// Đóng hẳn: dừng chương trình và bỏ terminal.
    TermClose {
        term: TermId,
    },
    /// Bỏ phần đã cuộn qua. Shell đang rảnh thì xoá luôn màn hình.
    TermClear {
        term: TermId,
    },
    /// Tắt các chế độ mà chương trình chết giữa chừng để lại (chuột, màn hình phụ, con trỏ ẩn…).
    TermRepair {
        term: TermId,
    },
    /// Tên chương trình đang chạy ở tiền cảnh; `None` là shell đang rảnh, đóng không mất gì.
    TermBusy {
        term: TermId,
    },
    /// Chữ thuần của `lines` dòng cuối, cho script và agent.
    TermText {
        term: TermId,
        lines: usize,
    },
    /// Hook của agent báo trạng thái.
    AgentReport {
        term: TermId,
        report: Report,
    },
    /// Mở một cuộc chat. Có `session` thì mở lại phiên cũ, dù phiên đó sinh ra ở terminal.
    ChatOpen {
        cwd: PathBuf,
        kind: crate::agents::Kind,
        command: String,
        session: Option<String>,
        title: String,
        model: Option<String>,
        effort: Option<String>,
        mode: crate::chat::Mode,
    },
    Chat {
        term: TermId,
        act: crate::chat::Act,
    },
    /// Phiên agent cũ của thư mục này. `claude` và `codex` là lệnh người dùng hay gọi.
    AgentSessions {
        cwd: PathBuf,
        claude: String,
        codex: String,
        /// Lấy nhiều hơn mức vừa một menu.
        #[serde(default)]
        all: bool,
    },
    /// File khác với commit gần nhất.
    Changes {
        place: PathBuf,
    },
    Diff {
        place: PathBuf,
        path: String,
        old: Option<String>,
    },
    Commit {
        place: PathBuf,
        paths: Vec<String>,
        message: String,
    },
    /// Nhánh đang mở so với remote, không dùng mạng.
    RemoteLook {
        place: PathBuf,
    },
    /// Xem trên remote có gì mới, chưa đụng tới file nào.
    Fetch {
        place: PathBuf,
    },
    Pull {
        place: PathBuf,
    },
    Push {
        place: PathBuf,
    },
    /// Bỏ dở lần trộn hay rebase, quay về như trước.
    Abort {
        place: PathBuf,
    },
    /// Đưa file về commit gần nhất, có cất bản đang có.
    Discard {
        place: PathBuf,
        paths: Vec<String>,
    },
    Undiscard {
        place: PathBuf,
        // Không đặt tên là `id`: trùng với số của `Call`.
        kept: String,
    },
    /// Đọc một khúc file từ `from`. Dấu vẫn là `unless` thì chỉ báo là chưa đổi.
    FileRead {
        path: PathBuf,
        from: u64,
        unless: Option<u64>,
        /// Đọc nhiều nhất chừng này mỗi lần.
        #[serde(default)]
        most: Option<u64>,
        /// Chỉ đọc khi file thật sự nằm trong thư mục này, kể cả khi đi qua liên kết.
        #[serde(default)]
        within: Option<PathBuf>,
    },
    FileFind {
        place: PathBuf,
        query: String,
    },
    /// Chữ in trong terminal có phải một file thật không. `names` là các cách đọc, thử lần lượt.
    FileSpot {
        term: TermId,
        place: PathBuf,
        names: Vec<String>,
    },
    /// Bản gốc của một ảnh mà chương trình đã thu nhỏ để vẽ lên terminal.
    PictureWhole {
        term: TermId,
        file: PathBuf,
    },
    /// Tìm chữ trong mọi file. `asker` là số của ô đang hỏi: hỏi câu mới thì câu cũ của nó dừng.
    TextFind {
        place: PathBuf,
        query: Query,
        asker: u64,
    },
    /// Tạo file trống hoặc thư mục. Đã có rồi thì từ chối.
    FileMake {
        place: PathBuf,
        path: String,
        dir: bool,
    },
    /// Đưa file hay thư mục có sẵn trên máy vào thư mục `dir` của `place`. Trùng tên thì thêm số.
    FileBring {
        place: PathBuf,
        dir: String,
        from: Vec<PathBuf>,
        /// Bỏ bản cũ sau khi đưa vào: dùng cho file vừa gửi từ máy khác sang.
        take: bool,
    },
    FileRename {
        place: PathBuf,
        path: String,
        to: String,
    },
    /// Xoá, có cất 30 ngày.
    FileTrash {
        place: PathBuf,
        path: String,
    },
    FileUntrash {
        place: PathBuf,
        kept: String,
    },
    /// Một trang lịch sử commit, của cả kho hoặc của một file.
    Log {
        place: PathBuf,
        path: Option<String>,
        skip: usize,
    },
    CommitLook {
        place: PathBuf,
        hash: String,
    },
    CommitDiff {
        place: PathBuf,
        hash: String,
        path: String,
        old: Option<String>,
    },
    /// Đổi nhánh của worktree này, hoặc tách nhánh mới từ chỗ đang đứng.
    BranchSwitch {
        place: PathBuf,
        branch: String,
        create: bool,
    },
    Web {
        action: web::Action,
        #[serde(default)]
        aim: web::Aim,
    },
    WebStateGet,
    /// Nhận hình trang đang xem, không lớn hơn cỡ này. Người xem mới thay người cũ.
    WebWatch {
        width: u32,
        height: u32,
        /// Số điểm ảnh thật trên mỗi px của màn hình người xem.
        scale: f32,
        /// Tab nào, khi dùng plugin Trình duyệt.
        #[serde(default)]
        tab: Option<String>,
    },
    /// Cỡ của khung xem thẳng một tab: hình đi từ plugin tới app, không qua daemon.
    WebSize {
        tab: String,
        width: u32,
        height: u32,
        scale: f32,
    },
    WebUnwatch {
        #[serde(default)]
        tab: Option<String>,
    },
    /// Đã nhận một hình: cho gửi hình tiếp.
    WebSeen,
    /// Đã vẽ con trỏ của agent ở lần trỏ thứ `n`.
    WebSaw {
        n: u64,
    },
    WebInput {
        input: web::Input,
        #[serde(default)]
        tab: Option<String>,
    },
    /// Cổng web đang mở trên máy này.
    Ports {
        place: PathBuf,
    },
    ProjectList,
    ProjectAdd {
        path: PathBuf,
    },
    /// Tải kho về trong thư mục `into` rồi thêm vào danh sách. Tiến độ đi qua `Event::Cloning`.
    ProjectClone {
        into: PathBuf,
        url: String,
    },
    /// Thôi tải kho đang tải về `into`.
    ProjectCloneStop {
        into: PathBuf,
    },
    /// Tạo thư mục mới tên `title` trong `into` rồi thêm vào danh sách.
    ProjectCreate {
        into: PathBuf,
        title: String,
        git: bool,
    },
    /// Cho git theo dõi một dự án đang là thư mục thường.
    ProjectGit {
        project: String,
    },
    /// Máy này gọi được những agent nào.
    AgentsFind,
    /// Thư mục con của `at`, để chọn chỗ trên máy khác. Trống là thư mục nhà.
    Folders {
        at: Option<PathBuf>,
    },
    /// CPU, RAM và cổng của từng dự án.
    Loads,
    /// Dừng các chương trình này, kèm mọi thứ chúng đã mở: số và lúc sinh ra.
    ProgramsStop {
        all: Vec<(u32, u64)>,
    },
    /// Một khúc của file gửi sang máy này, bắt đầu ở byte `from`. Trả về đường dẫn của file ở đây.
    FilePut {
        key: String,
        name: String,
        from: u64,
        /// Base64.
        data: String,
    },
    /// Chỉ bỏ khỏi danh sách, không đụng tới file.
    ProjectForget {
        project: String,
    },
    /// Lệnh cài đặt chạy trong terminal đầu tiên của mỗi worktree mới. Trống là không có.
    ProjectSetup {
        project: String,
        setup: String,
    },
    /// Mọi tài khoản GitHub, GitLab trên máy. Chậm: phải hỏi `gh` và `glab`.
    LoginsFind,
    LoginDo {
        login: crate::forges::Login,
        deed: crate::forges::Deed,
    },
    /// Dự án dùng tài khoản nào. Trống là tài khoản chung của máy.
    ProjectLogin {
        project: String,
        forge: crate::forges::Forge,
        login: Option<crate::forges::Login>,
    },
    /// Dự án nối với kho nào, bằng cách nào.
    ProjectTie {
        project: String,
    },
    /// Cho dự án thấy thêm một thư mục nằm ngoài nó. Chỉ là lời nhắc đường, không chép và không tạo gì.
    ProjectLink {
        project: String,
        path: PathBuf,
    },
    ProjectUnlink {
        project: String,
        path: PathBuf,
    },
    BranchList {
        project: String,
    },
    WorktreeCreate {
        project: String,
        branch: String,
        base: Option<String>,
    },
    /// Xem trước những gì sẽ mất nếu xoá.
    WorktreeCheck {
        project: String,
        path: PathBuf,
    },
    /// Từ chối nếu còn gì chưa lưu, trừ khi `force`. Không bao giờ xoá nhánh.
    WorktreeRemove {
        project: String,
        path: PathBuf,
        force: bool,
    },
    /// Nội dung của `place` và các thư mục con trong `dirs` (đường dẫn tương đối, "" là chính nó).
    /// Dấu vẫn là `unless` thì chỉ báo là chưa đổi.
    DirList {
        place: PathBuf,
        dirs: Vec<String>,
        unless: Option<u64>,
    },
    /// Dung lượng và tuổi của một worktree. Chậm: phải đi hết thư mục.
    WorktreeWeigh {
        project: String,
        path: PathBuf,
    },
    /// Đi hết một thư mục để biết chỗ nào nặng. Trống là cả máy. Trả lời ngay, xem tiến độ bằng `DiskLook`.
    DiskScan {
        root: Option<PathBuf>,
    },
    /// Xem lại những chỗ đã đổi từ lần quét trước, số cũ vẫn hiện trong lúc đó.
    DiskRefresh,
    /// App và dự án của lần tính trước, trả lời ngay.
    DiskLast,
    /// Tiến độ, hoặc nội dung của một thư mục khi đã quét xong.
    DiskLook {
        path: Option<PathBuf>,
    },
    /// Những thứ đáng dọn, sau khi quét xong.
    DiskFinds,
    /// Mỗi dự án đã tạo bao nhiêu dữ liệu, ở những đâu. Chậm.
    DiskProjects,
    /// Các app đang cài và file sót của app đã gỡ. Chậm.
    DiskApps,
    /// Gỡ từng app cùng những phần đã chọn. Trả về những mục không gỡ được.
    AppsRemove {
        apps: Vec<(String, Vec<PathBuf>)>,
    },
    /// Trả về những mục không xoá được.
    DiskRemove {
        paths: Vec<PathBuf>,
        how: How,
    },
    /// Không xem nữa.
    DiskClose,
    /// Hạn mức đã dùng của các tài khoản agent trên máy này.
    Usage,
    /// Hỏi thẳng Codex hạn mức và số lượt nạp lại của một tài khoản. `own`: lệnh Codex đặt trong Cài đặt.
    UsageAsk {
        /// `claude`; trống là Codex, như bản cũ vẫn hỏi.
        #[serde(default)]
        kind: String,
        home: Option<PathBuf>,
        own: String,
    },
    /// Dùng một lượt nạp lại của Codex. Cùng `key` thì không tốn thêm lượt.
    UsageRefill {
        home: Option<PathBuf>,
        own: String,
        key: String,
    },
    /// Giữ máy không ngủ khi agent đang làm.
    AwakeSet {
        on: bool,
    },
    /// Chương trình cần tới đã có trên máy đó chưa, và cài bằng gì.
    ToolsFind,
    /// Mọi việc của bot. `from`: terminal hay cuộc chat đã gõ lệnh này; không có là app của chủ.
    Bot {
        act: Box<crate::bots::Act>,
        #[serde(default)]
        from: Option<TermId>,
    },
    /// Agent nào đã được cài hướng dẫn dùng lệnh `x-agents`.
    GuidesGet,
    GuideSet {
        kind: crate::agents::Kind,
        on: bool,
    },
    /// Lịch tự dọn ổ đĩa của máy đó.
    TidyGet,
    /// Mấy ngày một lần; 0 là tắt.
    TidySet {
        days: u32,
    },
    /// Màu của app: 16 màu cơ bản, chữ, nền, con trỏ. Agent hỏi terminal để biết nền sáng hay tối.
    ColorsSet {
        colors: Vec<u32>,
    },
    SettingsGet,
    /// Từ chối và giữ nguyên cài đặt cũ nếu máy không có shell này. Trống là shell hệ thống.
    ShellSet {
        shell: String,
    },
    /// Thay bản mới cho daemon, terminal vẫn sống. Trả lời xong là đứt kết nối, hãy nối lại.
    Upgrade {
        exe: PathBuf,
    },
    /// Tắt daemon. Còn terminal sống thì từ chối, trừ khi `force`.
    Shutdown {
        force: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Ok { id: u64, reply: Reply },
    Err { id: u64, error: String },
    Event { event: Event },
}

impl Request {
    /// Chỉ hỏi, không đổi gì: hỏi lại lần nữa cũng không sao. Đứt mạng giữa chừng thì cứ chờ rồi hỏi lại.
    pub fn is_look(&self) -> bool {
        use Request::*;
        matches!(
            self,
            TermText { .. }
                | AgentSessions { .. }
                | Changes { .. }
                | Diff { .. }
                | RemoteLook { .. }
                | FileRead { .. }
                | FileFind { .. }
                | FileSpot { .. }
                | PictureWhole { .. }
                | TextFind { .. }
                | Log { .. }
                | CommitLook { .. }
                | CommitDiff { .. }
                | WebStateGet
                | Ports { .. }
                | ProjectList
                | AgentsFind
                | GuidesGet
                | ToolsFind
                | Folders { .. }
                | BranchList { .. }
                | WorktreeCheck { .. }
                | DirList { .. }
                | WorktreeWeigh { .. }
                | DiskLook { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    /// Các mẩu cũ hơn của cuộc chat; `more` là phía trước còn nữa.
    ChatItems {
        items: Vec<crate::chat::Item>,
        more: bool,
    },
    Done,
    Hello {
        version: u32,
        pid: u32,
        /// Khác `BUILD` của app nghĩa là daemon còn chạy bản cũ.
        #[serde(default)]
        build: String,
        /// Số phiên bản; bản 0.1.6 trở về trước không nói.
        #[serde(default)]
        release: String,
        #[serde(default)]
        far: bool,
    },
    Settings {
        shell: String,
        system_shell: String,
        #[serde(default)]
        awake: bool,
    },
    Dirs {
        /// `None` là chưa đổi.
        dirs: Option<Vec<Dir>>,
        stamp: u64,
    },
    Weight {
        weight: Weight,
    },
    Disk {
        look: Look,
    },
    DiskFinds {
        finds: Finds,
    },
    DiskLast {
        kept: crate::disk::Kept,
    },
    DiskProjects {
        projects: Vec<ProjectUse>,
    },
    DiskApps {
        apps: Vec<App>,
    },
    Bot {
        said: crate::bots::Said,
    },
    Tools {
        tools: Vec<crate::tools::Tool>,
    },
    Logins {
        desks: Vec<crate::forges::Desk>,
    },
    Tie {
        tie: crate::forges::Tie,
    },
    Guides {
        guides: Vec<crate::guide::Guide>,
    },
    Tidy {
        tidy: Tidy,
    },
    DiskLeft {
        /// Mục nào còn lại, và vì sao.
        failed: Vec<(PathBuf, String)>,
    },
    Usage {
        accounts: Vec<Account>,
    },
    Term {
        term: TermInfo,
    },
    Terms {
        terms: Vec<TermInfo>,
    },
    Text {
        text: String,
    },
    Busy {
        program: Option<String>,
    },
    Sessions {
        sessions: Vec<Session>,
    },
    Ports {
        ports: Vec<Port>,
    },
    Changes {
        changes: Vec<Change>,
    },
    Remote {
        remote: Remote,
    },
    /// Số để lấy lại thứ vừa bỏ.
    Kept {
        kept: Option<String>,
    },
    File {
        /// Khúc vừa đọc, base64; `None` là file chưa đổi.
        data: Option<String>,
        stamp: u64,
        size: u64,
    },
    /// Đường dẫn tính từ chỗ làm việc.
    Files {
        files: Vec<PathBuf>,
    },
    Texts {
        found: Vec<Found>,
        /// Còn chỗ khớp chưa kể ra.
        more: bool,
    },
    Log {
        entries: Vec<Entry>,
    },
    CommitInfo {
        detail: Detail,
    },
    CommitDiff {
        diff: String,
        /// Nội dung file sau commit, để tô màu.
        after: Option<String>,
    },
    Web {
        state: web::WebState,
    },
    /// Dữ liệu nhị phân, mã hoá base64.
    Bytes {
        data: String,
    },
    Project {
        project: Project,
    },
    Projects {
        projects: Vec<Project>,
    },
    Agents {
        found: Vec<crate::agents::Kind>,
        git: bool,
        /// Lệnh riêng cho từng tài khoản.
        #[serde(default)]
        accounts: Vec<crate::accounts::Account>,
    },
    Loads {
        load: crate::load::Load,
    },
    /// Cách đọc thứ mấy là đúng, và nó ở đâu.
    Spot {
        spot: Option<crate::files::Spot>,
    },
    Folders {
        here: PathBuf,
        up: Option<PathBuf>,
        all: Vec<crate::files::Folder>,
    },
    Branches {
        branches: Vec<String>,
        /// Nhánh chỉ có trên mạng.
        #[serde(default)]
        remote: Vec<String>,
        default: Option<String>,
    },
    Worktree {
        worktree: Worktree,
    },
    Removal {
        check: RemovalCheck,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Event {
    TermOpened {
        term: TermInfo,
    },
    /// Tiêu đề, kích thước hoặc chương trình đang chạy đổi.
    TermChanged {
        term: TermInfo,
    },
    TermExited {
        term: TermId,
        code: u32,
        signal: Option<u32>,
    },
    TermClosed {
        term: TermId,
    },
    TermBell {
        term: TermId,
    },
    /// Ngay sau đây là ảnh chụp màn hình đầy đủ: bỏ hình cũ, dựng lại với kích thước này.
    TermReset {
        term: TermId,
        cols: u16,
        rows: u16,
    },
    /// Chương trình trong terminal muốn chép vào clipboard (OSC 52).
    TermCopy {
        term: TermId,
        text: String,
    },
    /// Những ô đánh dấu trong terminal này hiện ảnh nào. Chỉ có phần mới.
    TermPictures {
        term: TermId,
        pictures: Vec<crate::pictures::Picture>,
    },
    /// Cuộc chat đang xem có gì mới.
    Chat {
        term: TermId,
        changes: Vec<crate::chat::Change>,
    },
    ProjectsChanged,
    /// Sổ bot vừa đổi; app hỏi lại khi rảnh.
    BotsChanged,
    /// Kho đang tải về `into` tới đâu.
    Cloning {
        into: PathBuf,
        text: String,
    },
    WebChanged {
        state: web::WebState,
    },
}

impl Event {
    /// Terminal mà tin này nói tới.
    pub fn term(&self) -> Option<TermId> {
        use Event::*;
        match self {
            TermOpened { term } | TermChanged { term } => Some(term.id),
            TermExited { term, .. }
            | TermClosed { term }
            | TermBell { term }
            | TermReset { term, .. }
            | TermCopy { term, .. }
            | TermPictures { term, .. }
            | Chat { term, .. } => Some(*term),
            ProjectsChanged | BotsChanged | Cloning { .. } | WebChanged { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TermInfo {
    pub id: TermId,
    /// Thư mục lúc mở; app dùng nó để biết terminal thuộc workspace nào.
    pub cwd: PathBuf,
    pub command: Option<String>,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    pub alive: bool,
    #[serde(default)]
    pub agent: Option<AgentInfo>,
    /// Không phải terminal mà là cuộc chat với agent này.
    #[serde(default)]
    pub chat: Option<crate::agents::Kind>,
    /// Còn từ trước khi máy tắt, chưa chạy lại: xem tới thì nó mới chạy.
    #[serde(default)]
    pub resting: bool,
    /// Cuộc chat này là của bot hay của người làm nào.
    #[serde(default)]
    pub role: Option<crate::bots::Role>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// `false`: thư mục thường, không có git nên không có worktree.
    pub git: bool,
    pub worktrees: Vec<Worktree>,
    /// Vì sao không đọc được dự án (ví dụ ổ đĩa chưa cắm). Dự án vẫn được giữ.
    pub problem: Option<String>,
    #[serde(default)]
    pub setup: String,
    /// Thư mục ngoài dự án mà agent và cây thư mục cũng thấy.
    #[serde(default)]
    pub folders: Vec<PathBuf>,
    /// Tài khoản GitHub, GitLab riêng của dự án. Trống là dùng tài khoản chung của máy.
    #[serde(default)]
    pub logins: Vec<crate::forges::Login>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: PathBuf,
    /// `None` khi đang đứng ở một commit rời.
    pub branch: Option<String>,
    pub head: String,
    pub main: bool,
    pub locked: bool,
    /// Git còn ghi nhận nhưng thư mục đã mất.
    pub missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// Tên cũ khi file được đổi tên.
    pub old: Option<String>,
    pub kind: ChangeKind,
    pub added: u32,
    pub removed: u32,
    /// Chưa `git add` phần nào. Khi đang trộn, đó là file không thuộc lần trộn.
    pub loose: bool,
}

/// Việc git đang làm dở, thường vì có file xung đột.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Working {
    Merge,
    Rebase,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    /// `None` khi đang ở một commit rời.
    pub branch: Option<String>,
    /// Nơi kéo về và đẩy lên, dạng `origin/main`. `None` là dự án chưa có remote.
    pub target: Option<String>,
    /// Nơi đó đã có nhánh này chưa.
    pub published: bool,
    pub ahead: u32,
    pub behind: u32,
    pub working: Option<Working>,
    /// Lần xem mạng gần nhất, giây từ 1970.
    pub fetched: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemovalCheck {
    /// File sửa hoặc thêm mà chưa commit.
    pub changed: Vec<String>,
    /// Commit chỉ có ở nhánh này, chưa đẩy lên đâu. Nhánh được giữ nên chúng không mất.
    pub unpushed: usize,
    /// Commit rời không nhánh nào giữ: xoá worktree là mất.
    pub orphaned: usize,
    /// File git bỏ qua nhưng không tự tạo lại được, như `.env`.
    pub local_files: Vec<String>,
    /// Terminal đang mở bên trong.
    pub terminals: Vec<TermId>,
    pub locked: bool,
    /// Chương trình không thuộc terminal nào mà còn đứng trong đó, như máy chủ thử chạy lạc.
    #[serde(default)]
    pub programs: Vec<crate::load::Program>,
    /// Git không đọc được worktree này nữa, nên không biết sẽ mất gì.
    #[serde(default)]
    pub broken: Option<String>,
}

impl RemovalCheck {
    /// Có gì sẽ mất hoặc bị dừng không.
    pub fn is_safe(&self) -> bool {
        self.changed.is_empty()
            && self.orphaned == 0
            && self.local_files.is_empty()
            && self.terminals.is_empty()
            && !self.locked
            && self.programs.is_empty()
            && self.broken.is_none()
    }
}

/// Chỗ làm việc (worktree, hoặc thư mục dự án không dùng git) chứa `dir`.
pub fn place_of<'a>(projects: &'a [Project], dir: &Path) -> Option<&'a Path> {
    projects
        .iter()
        .flat_map(|p| std::iter::once(&p.path).filter(|_| !p.git).chain(p.worktrees.iter().map(|w| &w.path)))
        .filter(|place| dir.starts_with(place))
        // Worktree có thể nằm bên trong worktree chính: lấy cái sát nhất.
        .max_by_key(|place| place.as_os_str().len())
        .map(PathBuf::as_path)
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_reject_garbage() {
        let frames =
            [Frame::Json(b"{}".to_vec()), Frame::Data(7, "tiếng Việt".into()), Frame::Data(1, vec![])];
        let mut buf = Vec::new();
        for f in &frames {
            write_frame(&mut buf, f).unwrap();
        }
        let mut input = &buf[..];
        for f in &frames {
            assert_eq!(read_frame(&mut input).unwrap().as_ref(), Some(f));
        }
        assert_eq!(read_frame(&mut input).unwrap(), None);
        // Đứt giữa khung là lỗi, không phải kết thúc sạch.
        assert!(read_frame(&mut &buf[..3]).is_err());
        assert!(read_frame(&mut &[0xff, 0xff, 0xff, 0xff, 0][..]).is_err());
        assert!(read_frame(&mut &[3, 0, 0, 0, 1, 0, 0, 0][..]).is_err());
    }

    #[test]
    fn a_folder_belongs_to_the_nearest_worktree() {
        let tree = |path: &str| Worktree {
            path: path.into(),
            branch: None,
            head: String::new(),
            main: false,
            locked: false,
            missing: false,
        };
        let project = |path: &str, git, worktrees| Project {
            id: String::new(),
            name: String::new(),
            path: path.into(),
            git,
            worktrees,
            problem: None,
            setup: String::new(),
            folders: Vec::new(),
            logins: Vec::new(),
        };
        let all = [project("/a", true, vec![tree("/a"), tree("/a/wt/x")]), project("/notes", false, vec![])];
        let place = |dir: &str| place_of(&all, Path::new(dir)).map(|p| p.to_str().unwrap());
        assert_eq!(place("/a/src"), Some("/a"));
        assert_eq!(place("/a/wt/x/src"), Some("/a/wt/x"));
        assert_eq!(place("/notes"), Some("/notes"));
        assert_eq!(place("/ab"), None);
    }
}
