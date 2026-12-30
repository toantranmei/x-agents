use super::Foreground;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use x_agents_lang::t;
use x_agents_pty::PtySession;

/// Đưa cho tokio dùng tiếp.
pub fn into_std(stream: Stream) -> Stream {
    stream
}

pub fn tool_name() -> &'static str {
    "x-agents"
}

/// Tách phiên, để đóng app hay cửa sổ terminal đã gọi không kéo tiến trình này tắt theo.
pub fn detach(command: &mut Command) {
    // SAFETY: `setsid` an toàn giữa fork và exec.
    unsafe {
        command.pre_exec(|| if libc::setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
}

/// Chỉ Windows mới nháy cửa sổ đen khi chạy lệnh.
pub fn quiet(_: &mut Command) {}

pub fn symlink(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    let id = |p: &Path| p.symlink_metadata().map(|m| (m.dev(), m.ino())).ok();
    id(a) == id(b)
}

/// Số thật của file có nhiều tên, để không đếm hai lần.
pub(crate) fn hidden_id(meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    (meta.nlink() > 1 && !meta.is_dir()).then(|| (meta.dev(), meta.ino()))
}

/// Chỗ thật sự chiếm trên đĩa.
pub fn weigh_file(meta: &std::fs::Metadata) -> u64 {
    meta.blocks() * 512
}

/// Có bao nhiêu tên cùng trỏ tới file này.
pub(crate) fn names_of(meta: &std::fs::Metadata) -> u64 {
    meta.nlink()
}

/// Thư mục của iCloud hay Google Drive chưa tải về: mở ra xem là bắt máy tải.
#[cfg(target_os = "macos")]
pub(crate) fn is_online_only(entry: &std::fs::DirEntry) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    entry.metadata().is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_online_only(_: &std::fs::DirEntry) -> bool {
    false
}

/// Phần của riêng file này, không tính những khối dùng chung với bản nhân (clone) khác trên APFS. File nhỏ thì
/// khỏi hỏi, vì mỗi lần hỏi tốn một lệnh hệ thống.
#[cfg(target_os = "macos")]
pub(crate) fn own_bytes(path: &Path, bytes: u64) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    if bytes < 64 * 1024 {
        return bytes;
    }
    let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return bytes };
    // SAFETY: `attrlist` toàn số nên để không được; hệ thống ghi tối đa 12 byte vào vùng nhớ đã khai.
    unsafe {
        let mut ask: libc::attrlist = std::mem::zeroed();
        ask.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        ask.forkattr = libc::ATTR_CMNEXT_PRIVATESIZE;
        let mut said = [0u8; 12];
        let options = libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW;
        let (ask, into) = ((&raw mut ask).cast(), said.as_mut_ptr().cast());
        if libc::getattrlist(name.as_ptr(), ask, into, said.len(), options) != 0 {
            return bytes;
        }
        let [a, b, c, d, rest @ ..] = said;
        // Ổ không hỗ trợ thì trả về thiếu.
        if u32::from_ne_bytes([a, b, c, d]) != 12 { bytes } else { u64::from_ne_bytes(rest).min(bytes) }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn own_bytes(_: &Path, bytes: u64) -> u64 {
    bytes
}

pub fn volume(path: &Path) -> Option<crate::disk::Volume> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: vùng nhớ đúng kiểu, chỉ đọc khi hệ thống báo thành công.
    let said = unsafe {
        let mut said: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(name.as_ptr(), &mut said) == 0).then_some(said)?
    };
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    let (block, all, free) = (said.f_frsize as u64, u64::from(said.f_blocks), u64::from(said.f_bavail));
    Some(crate::disk::Volume { total: all * block, free: free * block })
}

#[cfg(target_os = "macos")]
pub(crate) fn to_trash(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let name = path.to_str().ok_or(t!("the name has unusual characters"))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(name));
    let files = NSFileManager::defaultManager();
    files.trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn to_trash(path: &Path) -> Result<(), String> {
    let out = Command::new("gio").arg("trash").arg("--").arg(path).output();
    match out {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
        Err(_) => Err(t!("this machine has no Trash (the gio command is missing)").into()),
    }
}

/// Thùng rác nằm ở đâu, trong đó có gì, nặng bao nhiêu.
pub fn trash(home: &Path) -> Option<(PathBuf, Vec<PathBuf>, u64)> {
    let dir = home.join(if cfg!(target_os = "macos") { ".Trash" } else { ".local/share/Trash" });
    let inner = if cfg!(target_os = "macos") { dir.clone() } else { dir.join("files") };
    let list = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect()
    };
    let mut all = list(&inner);
    let bytes = all.iter().map(|p| crate::disk::weight(p)).sum();
    if inner != dir {
        all.extend(list(&dir.join("info")));
    }
    Some((dir, all, bytes))
}

pub fn empty_trash() -> Result<(), String> {
    Err(t!("not used on this machine").into())
}

pub fn is_alive(id: i32) -> bool {
    // SAFETY: tín hiệu 0 chỉ hỏi, không gửi gì.
    id > 0
        && (unsafe { libc::kill(id, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// Mã và file chạy của mọi tiến trình của bạn.
#[cfg(target_os = "macos")]
pub fn programs() -> Vec<(u32, PathBuf)> {
    use std::os::unix::ffi::OsStringExt;
    let mut ids = vec![0i32; 8192];
    // SAFETY: hệ thống ghi tối đa số byte đã khai, trả về số tiến trình.
    let count = unsafe { libc::proc_listallpids(ids.as_mut_ptr().cast(), (ids.len() * 4) as i32) };
    ids.truncate(count.max(0) as usize);
    ids.into_iter()
        .filter_map(|id| {
            let mut room = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
            // SAFETY: như trên; tiến trình của người khác thì trả về 0.
            let len = unsafe { libc::proc_pidpath(id, room.as_mut_ptr().cast(), room.len() as u32) };
            room.truncate(usize::try_from(len).ok().filter(|l| *l > 0)?);
            Some((id as u32, std::ffi::OsString::from_vec(room).into()))
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn programs() -> Vec<(u32, PathBuf)> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|e| {
        let id = e.file_name().to_str()?.parse().ok()?;
        Some((id, std::fs::read_link(e.path().join("exe")).ok()?))
    })
    .collect()
}

/// Như bấm "Thoát" trong menu: app còn việc chưa lưu thì nó tự hỏi.
#[cfg(target_os = "macos")]
pub fn ask_to_quit(ids: &[u32]) {
    use objc2_app_kit::NSRunningApplication;
    for id in ids {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(*id as i32) {
            app.terminate();
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn ask_to_quit(ids: &[u32]) {
    for id in ids {
        // SAFETY: chỉ gửi lời mời dừng tới tiến trình đã liệt kê.
        unsafe { libc::kill(*id as i32, libc::SIGTERM) };
    }
}

pub fn open_app(path: &Path) {
    let mut command = if cfg!(target_os = "macos") {
        let mut open = Command::new("/usr/bin/open");
        // Mở phía sau, không cướp màn hình.
        open.arg("-g").arg(path);
        open
    } else {
        Command::new(path)
    };
    let null = std::process::Stdio::null;
    if let Ok(mut child) = command.stdin(null()).stdout(null()).stderr(null()).spawn() {
        // Có người chờ thì nó dừng xong mới được dọn khỏi bảng tiến trình.
        std::thread::spawn(move || child.wait());
    }
}

/// Lần cuối app được mở, theo Spotlight.
#[cfg(target_os = "macos")]
pub(crate) fn last_used(path: &Path) -> u64 {
    let ask = Command::new("/usr/bin/mdls").args(["-raw", "-name", "kMDItemLastUsedDate"]).arg(path).output();
    let text = ask.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    // "2026-12-01 08:30:00 +0000", hoặc "(null)".
    let number = |at: std::ops::Range<usize>| text.get(at).and_then(|t| t.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (number(0..4), number(5..7), number(8..10)) else { return 0 };
    let (Some(h), Some(min)) = (number(11..13), number(14..16)) else { return 0 };
    // Số ngày từ 1970, cách tính của Howard Hinnant.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let day = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + day - 719_468;
    u64::try_from(days * 86400 + h * 3600 + min * 60).unwrap_or(0)
}

#[cfg(target_os = "macos")]
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Chạy một đoạn lệnh bằng quyền quản trị. macOS hiện hộp thoại mật khẩu của chính nó, x-agents không thấy mật khẩu.
/// Đoạn lệnh đi thẳng qua tham số chứ không qua file, để không ai chen vào sửa được.
#[cfg(target_os = "macos")]
fn as_admin(script: &str, why: &str) -> Result<(), String> {
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv"])
        .args([
            "-e",
            "do shell script (item 1 of argv) with prompt (item 2 of argv) with administrator privileges",
        ])
        .args(["-e", "end run", "--", script, why])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    Err(if said.contains("-128") {
        t!("you did not grant administrator rights").into()
    } else {
        said.trim().to_owned()
    })
}

#[cfg(target_os = "macos")]
pub fn delete_as_admin(paths: &[PathBuf]) -> Result<(), String> {
    let all: Vec<String> = paths.iter().map(|p| quoted(p)).collect();
    as_admin(&format!("/bin/rm -rf -- {}", all.join(" ")), t!("X Agents wants to clean the system caches."))
}

#[cfg(not(target_os = "macos"))]
pub fn delete_as_admin(_: &[PathBuf]) -> Result<(), String> {
    Err(t!("needs administrator rights").into())
}

/// Đưa vào Thùng rác những gì chỉ quản trị mới đụng được: app từ App Store, trình trợ giúp trong `/Library`.
#[cfg(target_os = "macos")]
pub(crate) fn trash_as_admin(paths: &[PathBuf], home: &Path) -> Result<(), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // SAFETY: hàm này luôn thành công.
    let me = unsafe { libc::getuid() };
    let mut script = String::new();
    for (i, path) in paths.iter().enumerate() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let to = home.join(".Trash").join(format!("{stamp}-{i} {name}"));
        let (from, to) = (quoted(path), quoted(&to));
        if path.starts_with("/Library/LaunchDaemons") {
            script += &format!("/bin/launchctl bootout system {from} >/dev/null 2>&1; ");
        }
        script += &format!("/bin/mv -- {from} {to} && /usr/sbin/chown -R {me} {to}; ");
    }
    as_admin(&script, t!("X Agents wants to remove the parts outside your folder."))
}

pub fn is_runnable(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn find_program(name: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path).map(|dir| dir.join(name)).find(|p| is_runnable(p))
}

pub fn login_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| s.starts_with('/') && Path::new(s).exists()).unwrap_or_else(|| {
        let fallback = if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/sh" };
        fallback.into()
    })
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Lệnh để nói chuyện với agent qua đường ống, có đủ PATH và alias như bạn gõ tay.
///
/// Cấu hình shell hay in linh tinh, và có khi đọc cả bàn phím (oh-my-zsh hỏi cập nhật). Nên đường ống thật nằm ở số 8
/// và 9, chỉ agent được dùng; cấu hình shell chỉ thấy đầu vào trống, và chữ nó in ra đi vào chỗ báo lỗi.
pub fn talk_to(command: &str, args: &[String], env: Vec<(String, String)>) -> Command {
    let shell = login_shell();
    let args: Vec<String> = args.iter().map(|a| quote(a)).collect();
    let line = format!("{command} {} <&9 >&8 9<&- 8>&-", args.join(" "));
    let mut run = Command::new(shell);
    run.args(["-l", "-i", "-c", &line]).env_clear().envs(env);
    // SAFETY: chỉ gọi hàm hệ thống an toàn giữa fork và exec, trên các số của chính tiến trình con.
    unsafe {
        run.pre_exec(|| {
            let ok = |n: i32| if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n) };
            ok(libc::setsid())?;
            ok(libc::dup2(0, 9))?;
            ok(libc::dup2(1, 8))?;
            let nothing = ok(libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY))?;
            ok(libc::dup2(nothing, 0))?;
            ok(libc::dup2(2, 1))?;
            if nothing > 2 {
                libc::close(nothing);
            }
            Ok(())
        });
    }
    run
}

/// Một dòng lệnh bạn tự gõ, chạy trong shell của bạn. Lỗi và kết quả đi chung một đường, theo đúng thứ tự.
pub fn shell_line(line: &str) -> String {
    let fish = Path::new(&login_shell()).file_name().is_some_and(|n| n == "fish");
    if fish { format!("begin; {line}\nend 2>&1") } else { format!("{{ ( {line}\n) 2>&1\n}}") }
}

/// Tắt một tiến trình cùng mọi thứ nó đã mở.
pub(crate) fn end_group(id: u32) {
    let Ok(id) = i32::try_from(id) else { return };
    // SAFETY: gửi tín hiệu tới nhóm do chính ta tạo; nhóm không còn thì hàm chỉ báo lỗi.
    let send = |signal| id > 1 && unsafe { libc::kill(-id, signal) } == 0;
    if send(libc::SIGTERM) {
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if !send(0) {
                return;
            }
        }
        send(libc::SIGKILL);
    }
}

pub fn shell_args(shell: &str, run: Option<&str>, _: &Path) -> Vec<String> {
    match run {
        // -i để có PATH và alias như bạn gõ tay; xong việc thì về shell, không mất terminal.
        // `trap`: thiếu nó thì Ctrl+C dừng luôn cả zsh, terminal biến mất cùng với lệnh.
        Some(run) => ["-l", "-i", "-c", &format!("trap : INT\n{run}\nexec {} -l", quote(shell))]
            .map(str::to_owned)
            .to_vec(),
        None => vec!["-l".into()],
    }
}

/// App mở từ Finder chỉ có PATH tối thiểu, nên `claude`, `codex`… cài ở thư mục riêng sẽ không thấy.
pub fn tool_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ]
    .map(PathBuf::from)
    .into();
    dirs.extend(
        [
            ".homebrew/bin",
            ".local/bin",
            "bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
            ".deno/bin",
            ".asdf/shims",
            ".local/share/mise/shims",
            ".local/share/pnpm",
            "Library/pnpm",
            ".yarn/bin",
            ".opencode/bin",
            ".local/share/fnm/aliases/default/bin",
            "Library/Application Support/fnm/aliases/default/bin",
        ]
        .map(|d| home.join(d)),
    );
    // nvm giữ công cụ riêng cho từng bản Node, và agent có thể nằm ở bản cũ: thêm hết, mới trước.
    let number = |p: &PathBuf| -> Vec<u32> {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        name.trim_start_matches('v').split('.').filter_map(|n| n.parse().ok()).collect()
    };
    let nodes = std::fs::read_dir(home.join(".nvm/versions/node"));
    let mut nodes: Vec<PathBuf> = nodes.into_iter().flatten().flatten().map(|e| e.path()).collect();
    nodes.sort_by_key(|p| std::cmp::Reverse(number(p)));
    dirs.extend(nodes.into_iter().map(|p| p.join("bin")));
    // App Codex và ChatGPT trên Mac có sẵn lệnh `codex` bên trong.
    for app in ["ChatGPT.app", "Codex.app"] {
        for part in ["Contents/Resources/codex-cli/bin", "Contents/Resources"] {
            let dir = Path::new("/Applications").join(app).join(part);
            if dir.join("codex").is_file() {
                dirs.push(dir);
            }
        }
    }
    dirs
}

pub fn foreground(session: &PtySession) -> Option<Foreground> {
    let look = session.inspect();
    let id = look.fg_pgid?;
    Some(Foreground { id, at_shell: Some(id as u32) == look.pid, name: look.foreground_process })
}

/// Thư mục mà tiến trình này đang đứng.
#[cfg(target_os = "macos")]
pub fn cwd_of(id: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: cấu trúc toàn số nên để trống được; hệ điều hành ghi vào đúng cỡ ta báo.
    let info = unsafe {
        let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_vnodepathinfo>() as i32;
        let got = libc::proc_pidinfo(id as i32, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut info).cast(), size);
        (got == size).then_some(info)?
    };
    let bytes: Vec<u8> = info.pvi_cdir.vip_path.as_flattened().iter().map(|c| *c as u8).collect();
    let path = bytes.split(|b| *b == 0).next().filter(|p| !p.is_empty())?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(path)))
}

#[cfg(not(target_os = "macos"))]
pub fn cwd_of(id: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{id}/cwd")).ok()
}

/// Bảo một chương trình dừng; `force` là không cho nó dọn dẹp.
pub fn end(id: u32, force: bool) {
    // SAFETY: số lớn hơn 1 nên không bao giờ là cả nhóm hay tiến trình gốc của máy.
    if let Ok(id @ 2..) = i32::try_from(id) {
        unsafe { libc::kill(id, if force { libc::SIGKILL } else { libc::SIGTERM }) };
    }
}

#[cfg(not(target_os = "macos"))]
pub fn programs_seen() -> Vec<super::Seen> {
    // SAFETY: chỉ hỏi hai hằng số của máy.
    let (tick, page) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK), libc::sysconf(libc::_SC_PAGESIZE)) };
    let (tick, page) = (tick.max(1) as u64, page.max(1) as u64);
    let read = |entry: std::fs::DirEntry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        let at = entry.path();
        // Của người khác thì không đọc được.
        let cwd = std::fs::read_link(at.join("cwd")).ok()?;
        let stat = std::fs::read_to_string(at.join("stat")).ok()?;
        // Tên nằm trong ngoặc và có thể chứa bất kỳ ký tự nào.
        let (head, rest) = stat.rsplit_once(')')?;
        let field: Vec<&str> = rest.split_whitespace().collect();
        let number = |i: usize| field.get(i).and_then(|f| f.parse::<u64>().ok()).unwrap_or(0);
        let line = std::fs::read(at.join("cmdline")).unwrap_or_default();
        Some(super::Seen {
            pid,
            parent: number(1) as u32,
            started: number(19),
            name: head.split_once('(')?.1.to_owned(),
            line: String::from_utf8_lossy(&line).replace('\0', " ").trim().to_owned(),
            cpu: (number(11) + number(12)) * 1_000_000 / tick,
            memory: number(21) * page,
            cwd: Some(cwd),
        })
    };
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(read).collect()
}

#[cfg(target_os = "macos")]
pub fn programs_seen() -> Vec<super::Seen> {
    // SAFETY: mọi vùng nhớ dưới đây khai đúng cỡ và sống qua lời gọi; cấu trúc toàn số nên để trống được.
    unsafe {
        let me = libc::getuid();
        let mut ids = vec![0i32; 8192];
        let got = libc::proc_listallpids(ids.as_mut_ptr().cast(), (ids.len() * 4) as i32);
        ids.truncate(got.max(0) as usize);
        // Chip M đếm CPU bằng nhịp riêng, không phải nano giây.
        #[allow(deprecated)]
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        #[allow(deprecated)]
        libc::mach_timebase_info(&mut base);
        #[allow(deprecated)]
        let (up, down) = (u64::from(base.numer.max(1)), u64::from(base.denom.max(1)));
        let read = |id: i32| {
            let mut own: libc::proc_bsdinfo = std::mem::zeroed();
            let size = size_of::<libc::proc_bsdinfo>() as i32;
            let got = libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut own).cast(), size);
            if id <= 1 || got != size || own.pbi_uid != me {
                return None;
            }
            let mut used: libc::rusage_info_v2 = std::mem::zeroed();
            libc::proc_pid_rusage(id, libc::RUSAGE_INFO_V2, (&raw mut used).cast());
            let line = arguments(id);
            let name = line.split(['\0']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
            let short: Vec<u8> = own.pbi_comm.iter().map(|c| *c as u8).take_while(|c| *c != 0).collect();
            let short = String::from_utf8_lossy(&short).into_owned();
            Some(super::Seen {
                pid: id as u32,
                parent: own.pbi_ppid,
                started: own.pbi_start_tvsec * 1_000_000 + own.pbi_start_tvusec,
                name: if name.is_empty() { short } else { name.trim_start_matches('-').to_owned() },
                line: line.replace('\0', " ").trim().to_owned(),
                cpu: (used.ri_user_time + used.ri_system_time) / down * up / 1000,
                // Đúng con số của Activity Monitor.
                memory: used.ri_phys_footprint,
                cwd: cwd_of(id as u32),
            })
        };
        ids.into_iter().filter_map(read).collect()
    }
}

/// Dòng lệnh của một tiến trình, các từ cách nhau bằng byte 0.
#[cfg(target_os = "macos")]
fn arguments(id: i32) -> String {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, id];
    let mut room = vec![0u8; 16 * 1024];
    let mut size = room.len();
    // SAFETY: `size` là đúng cỡ của `room`; hệ điều hành không ghi quá nó.
    let bad = unsafe {
        libc::sysctl(name.as_mut_ptr(), 3, room.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0)
    };
    if bad != 0 || size < 8 {
        return String::new();
    }
    let count = u32::from_ne_bytes([room[0], room[1], room[2], room[3]]) as usize;
    // Đường dẫn của file chạy, vài byte 0 đệm, rồi tới các từ, sau đó là biến môi trường: không lấy phần đó.
    let rest = &room[4..size];
    let path = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
    let from = rest[path..].iter().position(|b| *b != 0).map_or(rest.len(), |n| path + n);
    let words: Vec<_> = rest[from..].split(|b| *b == 0).take(count).collect();
    String::from_utf8_lossy(&words.join(&0)).into_owned()
}

/// RAM của máy, và phần đang dùng.
#[cfg(not(target_os = "macos"))]
pub fn memory() -> (u64, Option<u64>) {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    };
    let all = of("MemTotal:").unwrap_or(0);
    (all, of("MemAvailable:").map(|free| all.saturating_sub(free)))
}

#[cfg(target_os = "macos")]
pub fn memory() -> (u64, Option<u64>) {
    let (mut all, mut size) = (0u64, 8usize);
    // SAFETY: số 8 byte, cỡ khai đúng.
    unsafe {
        let to = (&raw mut all).cast();
        libc::sysctlbyname(c"hw.memsize".as_ptr(), to, &mut size, std::ptr::null_mut(), 0);
    }
    // SAFETY: cấu trúc toàn số, `count` là cỡ của nó tính theo số 4 byte như hàm này đòi.
    let used = unsafe {
        let mut stats: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = (size_of::<libc::vm_statistics64>() / 4) as u32;
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        let bad = libc::host_statistics64(host, libc::HOST_VM_INFO64, (&raw mut stats).cast(), &mut count);
        let page = libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64;
        // Cách Activity Monitor tính: của app, của hệ thống, và phần đã nén.
        let app = u64::from(stats.internal_page_count).saturating_sub(u64::from(stats.purgeable_count));
        let held = app + u64::from(stats.wire_count) + u64::from(stats.compressor_page_count);
        (bad == 0).then_some(held * page)
    };
    (all, used)
}

/// Dòng lệnh của mọi chương trình trong nhóm đang giữ tiền cảnh. Gọi `ps` một lần, dùng cho nhiều terminal.
#[derive(Default)]
pub struct Running(Option<String>);

impl Running {
    pub fn lines(&mut self, _: &PtySession, id: i32) -> Vec<String> {
        let all = self.0.get_or_insert_with(|| {
            let out = Command::new("ps").args(["-ax", "-o", "pgid=,command="]).output();
            out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
        });
        in_group(all, id)
    }
}

pub(crate) fn in_group(all: &str, id: i32) -> Vec<String> {
    let of = |line: &str| {
        let (group, command) = line.trim_start().split_once(' ')?;
        (group.parse() == Ok(id)).then(|| command.to_owned())
    };
    all.lines().filter_map(of).collect()
}

/// Giữ máy không ngủ chừng nào còn sống.
pub struct Asleep(Child);

impl Asleep {
    pub fn hold() -> Option<Self> {
        let me = std::process::id().to_string();
        let mut command = if cfg!(target_os = "macos") {
            // `-w`: daemon chết kiểu gì thì lệnh này cũng tự thôi.
            let mut c = Command::new("/usr/bin/caffeinate");
            c.args(["-i", "-w", &me]);
            c
        } else {
            let mut c = Command::new("systemd-inhibit");
            c.args(["--what=idle:sleep", "--who=x-agents", t!("--why=An agent is working"), "--mode=block"]);
            c.args(["tail", "-f", "/dev/null", "--pid", &me]);
            c
        };
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok().map(Self)
    }

    /// Có thể đã bị ai đó tắt.
    pub fn is_held(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Asleep {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Chỉ Windows cần kèm bộ cửa sổ lệnh riêng.
pub fn console_host(_: &Path) -> Option<String> {
    None
}

/// Chrome nào đang giữ thư mục hồ sơ này. Nó tự ghi tên máy và số tiến trình vào một liên kết.
pub fn holder_of(profile: &Path) -> Option<u32> {
    let mark = std::fs::read_link(profile.join("SingletonLock")).ok()?;
    let id = mark.to_str()?.rsplit('-').next()?.parse::<i32>().ok()?;
    // Số có thể đã về tay chương trình khác sau khi Chrome cũ chết ngang.
    let line = command_line(id)?.to_lowercase();
    let browser = ["chrom", "electron", "brave", "edge", "x-agents"].iter().any(|n| line.contains(n));
    (browser && is_alive(id)).then_some(id as u32)
}

#[cfg(target_os = "linux")]
fn command_line(id: i32) -> Option<String> {
    let bytes = std::fs::read(format!("/proc/{id}/cmdline")).ok()?;
    Some(String::from_utf8_lossy(&bytes).replace('\0', " "))
}

#[cfg(not(target_os = "linux"))]
fn command_line(id: i32) -> Option<String> {
    let id = id.to_string();
    let out = Command::new("/bin/ps").args(["-ww", "-o", "command=", "-p", &id]).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}
