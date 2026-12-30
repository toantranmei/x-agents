//! Tài khoản GitHub và GitLab trên máy này, và dự án nào dùng tài khoản nào.
//!
//! x-agents không giữ khoá nào của bạn: khoá nằm ở `gh` và `glab`, trong kho khoá của máy. Muốn một dự án dùng riêng
//! một tài khoản thì dựng cho nó một thư mục cài đặt `gh` trỏ sẵn vào tài khoản đó, rồi mở terminal và agent với
//! biến `GH_CONFIG_DIR`. Tài khoản dùng chung của máy không bị đổi, nên hai dự án chạy cùng lúc không giẫm chân nhau.

use crate::os;
use crate::paths::{Paths, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};
use x_agents_lang::t;

type Res<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    GitHub,
    GitLab,
}

pub const FORGES: [Forge; 2] = [Forge::GitHub, Forge::GitLab];

impl Forge {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
        }
    }

    pub fn home(self) -> &'static str {
        match self {
            Self::GitHub => "github.com",
            Self::GitLab => "gitlab.com",
        }
    }

    /// Biến chỉ cho công cụ biết đọc cài đặt ở đâu.
    fn variable(self) -> &'static str {
        match self {
            Self::GitHub => "GH_CONFIG_DIR",
            Self::GitLab => "GLAB_CONFIG_DIR",
        }
    }

    /// Khoá đặt sẵn trong biến môi trường thắng mọi cài đặt, nên phải gỡ đi thì tài khoản đã chọn mới có hiệu lực.
    fn overrides(self) -> &'static [&'static str] {
        match self {
            Self::GitHub => {
                &["GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN", "GH_HOST"]
            }
            Self::GitLab => &["GITLAB_TOKEN", "GITLAB_ACCESS_TOKEN", "OAUTH_TOKEN", "GITLAB_HOST"],
        }
    }
}

/// Một tài khoản, đủ để tìm lại nó.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Login {
    pub forge: Forge,
    pub host: String,
    pub user: String,
}

impl Login {
    /// Hai thứ này đi vào tên thư mục và dòng lệnh.
    pub fn is_sound(&self) -> bool {
        let host = self.host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b));
        let user = self.user.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-@+".contains(&b));
        let edge = |s: &str| s.starts_with(|c: char| c.is_ascii_alphanumeric());
        host && user && edge(&self.host) && !self.user.is_empty() && !self.user.starts_with(['-', '.'])
    }

    fn folder(&self) -> String {
        format!("{}-{}", self.host.replace(':', "_"), self.user)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub login: Login,
    /// Là tài khoản mà mọi nơi chưa chọn riêng sẽ dùng.
    pub active: bool,
    /// Khoá đến từ biến môi trường này, không phải từ lần đăng nhập nào: không đổi và không gán được.
    pub env: Option<String>,
    /// Vì sao tài khoản này đang không dùng được.
    pub trouble: Option<String>,
    /// Đăng nhập riêng trong x-agents, vì `glab` mỗi nơi chỉ nhớ được một tài khoản.
    #[serde(default)]
    pub own: bool,
}

/// Một công cụ trên máy này và các tài khoản của nó.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Desk {
    pub forge: Forge,
    pub installed: bool,
    pub accounts: Vec<Account>,
    /// Lệnh để thêm một tài khoản, chạy trong terminal.
    pub add: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deed {
    /// Dùng tài khoản này ở mọi nơi chưa chọn riêng.
    Prefer,
    SignOut,
}

fn shelf(paths: &Paths, forge: Forge) -> PathBuf {
    paths.home.join("tai-khoan").join(forge.command())
}

/// Chạy `gh` hoặc `glab`, không bao giờ để nó hỏi. Trả về có thoát êm không, và hai đường ra.
fn run(forge: Forge, path: &str, config: Option<&Path>, args: &[&str]) -> Res<(bool, String, String)> {
    let exe = os::find_program(forge.command(), path)
        .ok_or_else(|| t!("{} is not installed on this machine", forge.command()))?;
    let mut run = Command::new(exe);
    os::quiet(&mut run);
    run.args(args).env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    run.env("GH_PROMPT_DISABLED", "1").env("NO_PROMPT", "1").env("NO_COLOR", "1");
    if let Some(config) = config {
        run.env(forge.variable(), config);
        for name in forge.overrides() {
            run.env_remove(name);
        }
    }
    let mut child = run.spawn().map_err(|e| e.to_string())?;
    let read = |from: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(mut from) = from {
                let _ = from.read_to_end(&mut all);
            }
            String::from_utf8_lossy(&all).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|e| Box::new(e) as _));
    let since = Instant::now();
    let ok = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status.success(),
            // Kho khoá của máy có thể đang hiện hộp hỏi mật khẩu, mà ở đây không ai trả lời.
            None if since.elapsed() > Duration::from_secs(20) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(t!("{} did not answer in time", forge.command()));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    Ok((ok, out.join().unwrap_or_default(), err.join().unwrap_or_default()))
}

/// `gh auth status --json hosts`, có từ bản 2.81.
fn read_json(said: &str) -> Option<Vec<Account>> {
    let all: serde_json::Value = serde_json::from_str(said.trim()).ok()?;
    let hosts = all.get("hosts")?.as_object()?;
    let text = |one: &serde_json::Value, key: &str| one[key].as_str().unwrap_or_default().to_owned();
    let accounts = hosts.iter().flat_map(|(host, list)| {
        list.as_array().into_iter().flatten().map(move |one| {
            let source = text(one, "tokenSource");
            let trouble = (text(one, "state") != "success").then(|| match text(one, "error") {
                why if why.is_empty() => t!("could not be checked").to_owned(),
                why => why,
            });
            Account {
                login: Login { forge: Forge::GitHub, host: host.clone(), user: text(one, "login") },
                active: one["active"].as_bool().unwrap_or_default(),
                env: source.ends_with("_TOKEN").then_some(source),
                trouble,
                own: false,
            }
        })
    });
    Some(accounts.filter(|a| !a.login.user.is_empty()).collect())
}

/// Chữ cho người đọc, của `gh` bản cũ và của `glab`. Hai bên viết gần giống nhau:
/// "Logged in to github.com account toan (keyring)" và "Logged in to gitlab.com as toan (…)".
fn read_text(forge: Forge, said: &str) -> Vec<Account> {
    let mut out: Vec<Account> = Vec::new();
    for line in said.lines().map(str::trim) {
        if let Some(rest) = line.split_once("Logged in to ").map(|(_, r)| r) {
            let mut words = rest.split_whitespace();
            let (Some(host), Some("account" | "as"), Some(user)) = (words.next(), words.next(), words.next())
            else {
                continue;
            };
            let source = rest.split_once('(').map_or("", |(_, s)| s.trim_end_matches(')'));
            out.push(Account {
                login: Login { forge, host: host.to_lowercase(), user: user.to_owned() },
                // Bản rất cũ chỉ có một tài khoản và không nói câu này.
                active: true,
                env: source.ends_with("_TOKEN").then(|| source.to_owned()),
                trouble: line.starts_with(['X', '✗', 'x']).then(|| t!("could not be checked").into()),
                own: false,
            });
        } else if let (Some(last), Some((_, on))) = (out.last_mut(), line.split_once("Active account: ")) {
            last.active = on.trim() == "true";
        } else if let (true, Some(last)) =
            (line.contains("oken in") && line.contains("invalid"), out.last_mut())
        {
            last.trouble = Some(t!("the sign-in has expired").into());
        }
    }
    out
}

fn github(path: &str) -> Res<Vec<Account>> {
    // Có tài khoản hỏng thì lệnh thoát với mã lỗi, nhưng vẫn kể đủ.
    let (_, said, why) = run(Forge::GitHub, path, None, &["auth", "status", "--json", "hosts"])?;
    if let Some(all) = read_json(&said) {
        return Ok(all);
    }
    if !why.contains("unknown flag") {
        return Ok(Vec::new());
    }
    let (_, out, err) = run(Forge::GitHub, path, None, &["auth", "status"])?;
    Ok(read_text(Forge::GitHub, &format!("{out}\n{err}")))
}

/// Ngăn chung của máy, rồi từng ngăn đăng nhập riêng trong x-agents.
fn gitlab(paths: &Paths, path: &str) -> Res<Vec<Account>> {
    let look = |config: Option<&Path>| {
        let (_, out, err) = run(Forge::GitLab, path, config, &["auth", "status"])?;
        Ok::<_, String>(read_text(Forge::GitLab, &format!("{out}\n{err}")))
    };
    let mut all = look(None)?;
    for folder in own_folders(paths) {
        for mut one in look(Some(&folder)).unwrap_or_default() {
            (one.own, one.active) = (true, false);
            if all.iter().all(|a| a.login != one.login) {
                let _ = std::fs::write(folder.join(WHO), format!("{}\n{}", one.login.host, one.login.user));
                all.push(one);
            }
        }
    }
    Ok(all)
}

/// Ghi trong mỗi ngăn: của tài khoản nào.
const WHO: &str = "cua-ai.txt";

fn own_folders(paths: &Paths) -> Vec<PathBuf> {
    let inside = std::fs::read_dir(shelf(paths, Forge::GitLab)).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = inside.map(|e| e.path()).filter(|p| p.join("config.yml").is_file()).collect();
    all.sort();
    all
}

fn own_folder(paths: &Paths, login: &Login) -> Option<PathBuf> {
    let mark = format!("{}\n{}", login.host, login.user);
    own_folders(paths).into_iter().find(|f| std::fs::read_to_string(f.join(WHO)).is_ok_and(|w| w == mark))
}

/// Mọi tài khoản trên máy này. Chậm: phải hỏi từng công cụ, và chúng có thể ra mạng.
pub fn look(paths: &Paths, path: &str) -> Vec<Desk> {
    let one = |forge: Forge| {
        let installed = os::find_program(forge.command(), path).is_some();
        let found = match (installed, forge) {
            (false, _) => Ok(Vec::new()),
            (_, Forge::GitHub) => github(path),
            (_, Forge::GitLab) => gitlab(paths, path),
        };
        let (accounts, error) = found.map_or_else(|e| (Vec::new(), Some(e)), |a| (a, None));
        let add = match forge {
            // Thêm chứ không thay: từ bản 2.40 `gh` nhớ được nhiều tài khoản.
            Forge::GitHub => "x-agents account add github".to_owned(),
            Forge::GitLab => "x-agents account add gitlab".to_owned(),
        };
        Desk { forge, installed, accounts, add, error }
    };
    std::thread::scope(|scope| {
        FORGES
            .map(|forge| scope.spawn(move || one(forge)))
            .map(|t| t.join().ok())
            .into_iter()
            .flatten()
            .collect()
    })
}

/// Đăng nhập thêm một tài khoản, ngay trong terminal đang gõ. Không theo tài khoản riêng của dự án đang đứng, và khoá
/// đặt sẵn trong biến môi trường cũng phải gỡ ra, kẻo công cụ từ chối.
pub fn add(paths: &Paths, path: &str, forge: Forge, host: Option<&str>) -> Res<()> {
    let exe = os::find_program(forge.command(), path)
        .ok_or_else(|| t!("{} is not installed on this machine", forge.command()))?;
    let host = host.unwrap_or(forge.home());
    if !(Login { forge, host: host.into(), user: "x".into() }).is_sound() {
        return Err(t!("This account name looks wrong").into());
    }
    let mut run = Command::new(exe);
    run.env_remove(forge.variable());
    for name in forge.overrides() {
        run.env_remove(name);
    }
    match forge {
        // Thêm chứ không thay: từ bản 2.40 `gh` nhớ được nhiều tài khoản.
        Forge::GitHub => {
            run.args(["auth", "login", "--web", "--git-protocol", "https", "--hostname", host]);
        }
        Forge::GitLab => {
            run.args(["auth", "login", "--hostname", host]);
            if gitlab(paths, path)?.iter().any(|a| !a.own && a.login.host == host) {
                let folder = (1..).map(|n| shelf(paths, forge).join(n.to_string())).find(|f| !f.exists());
                let folder = folder.unwrap_or_default();
                make_private(&folder)?;
                run.env(forge.variable(), folder);
            }
        }
    }
    let ended = run.status().map_err(|e| e.to_string())?;
    if ended.success() { Ok(()) } else { Err(t!("The sign-in did not finish").into()) }
}

pub fn act(paths: &Paths, path: &str, login: &Login, deed: &Deed) -> Res<()> {
    if !login.is_sound() {
        return Err(t!("This account name looks wrong").into());
    }
    let own = own_folder(paths, login).filter(|_| login.forge == Forge::GitLab);
    let args = match (login.forge, deed) {
        (Forge::GitHub, Deed::Prefer) => ["auth", "switch", "--hostname", &login.host, "--user", &login.user],
        (Forge::GitHub, Deed::SignOut) => {
            ["auth", "logout", "--hostname", &login.host, "--user", &login.user]
        }
        (Forge::GitLab, Deed::Prefer) => {
            return Err(t!("glab keeps one shared account. Choose this one for each project instead.").into());
        }
        (Forge::GitLab, Deed::SignOut) => ["auth", "logout", "--hostname", &login.host, "", ""],
    };
    let args: Vec<&str> = args.into_iter().filter(|a| !a.is_empty()).collect();
    let (ok, out, err) = run(login.forge, path, own.as_deref(), &args)?;
    if !ok {
        let said = if err.trim().is_empty() { out } else { err };
        return Err(crate::chat::first_line(&said));
    }
    if *deed == Deed::SignOut {
        // Ngăn dựng cho các dự án cũng phải đi theo, kẻo còn sót khoá.
        let _ = std::fs::remove_dir_all(shelf(paths, login.forge).join(login.folder()));
        own.map(std::fs::remove_dir_all);
    }
    Ok(())
}

// ---- Dự án nào dùng tài khoản nào ----

/// Cài đặt chung của `gh` nằm ở đâu.
fn shared() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("GH_CONFIG_DIR")
        .or_else(|| set("XDG_CONFIG_HOME").map(|d| d.join("gh")))
        .or_else(|| if cfg!(windows) { set("APPDATA").map(|d| d.join("GitHub CLI")) } else { None })
        .or_else(|| os::home().map(|h| h.join(".config/gh")))
}

/// Khoá của tài khoản này nằm trong file chung chứ không trong kho khoá của máy thì lấy ra. File của `gh` do chính nó
/// viết, luôn đúng một kiểu thụt dòng.
fn plain_token(hosts: &str, login: &Login) -> Option<String> {
    let deep = |line: &str| line.len() - line.trim_start().len();
    let mut lines = hosts.lines().skip_while(|l| l.trim_end() != format!("{}:", login.host)).skip(1);
    let inside: Vec<&str> = lines.by_ref().take_while(|l| deep(l) > 0 || l.trim().is_empty()).collect();
    let at = inside.iter().position(|l| l.trim() == format!("{}:", login.user))?;
    let level = deep(inside[at]);
    let mine = inside[at + 1..].iter().take_while(|l| deep(l) > level);
    mine.filter_map(|l| l.trim().strip_prefix("oauth_token:")).map(|t| t.trim().to_owned()).next()
}

/// Dựng thư mục cài đặt cho riêng một tài khoản GitHub, rồi hỏi lại chính `gh` xem nó có ra đúng tài khoản đó không.
fn prepare(paths: &Paths, path: &str, login: &Login) -> Res<PathBuf> {
    let gone = || t!("{} is not signed in on this machine any more", login.user);
    if login.forge == Forge::GitLab {
        if let Some(own) = own_folder(paths, login) {
            return Ok(own);
        }
        // Tài khoản dùng chung: chỉ đúng khi nó vẫn là tài khoản đó.
        let shared = gitlab(paths, path)?.into_iter().any(|a| a.login == *login && !a.own);
        return if shared { Ok(PathBuf::new()) } else { Err(gone()) };
    }
    let ask = |config: Option<&Path>, user: bool| {
        let mut args = vec!["auth", "token", "--hostname", &login.host];
        if user {
            args.extend(["--user", &login.user]);
        }
        run(login.forge, path, config, &args).map(|(ok, out, _)| (ok, out.trim().to_owned()))
    };
    let base = shared().unwrap_or_default();
    // Hỏi trong thư mục chung, và bỏ qua mọi khoá đặt sẵn trong biến môi trường.
    let (known, wanted) = ask(Some(&base), true)?;
    if !known || wanted.is_empty() {
        return Err(gone());
    }
    let folder = shelf(paths, login.forge).join(login.folder());
    make_private(&folder)?;
    let hosts = std::fs::read_to_string(base.join("hosts.yml")).unwrap_or_default();
    let token = plain_token(&hosts, login);
    let mut text = format!("{}:\n    users:\n        {}:\n", login.host, login.user);
    if let Some(token) = &token {
        text += &format!("            oauth_token: {token}\n");
    }
    text += &format!("    git_protocol: https\n    user: {}\n", login.user);
    if let Some(token) = &token {
        text += &format!("    oauth_token: {token}\n");
    }
    write_private(&folder.join("hosts.yml"), &text)?;
    // Thiếu số phiên bản thì `gh` tưởng là cài đặt đời cũ và đòi chuyển đổi.
    let mut own = std::fs::read_to_string(base.join("config.yml")).unwrap_or_default();
    if !own.lines().any(|l| l.starts_with("version:")) {
        own = format!("version: \"1\"\n{own}");
    }
    write_private(&folder.join("config.yml"), &own)?;
    let (_, seen) = ask(Some(&folder), false)?;
    if seen != wanted {
        let _ = std::fs::remove_file(folder.join("hosts.yml"));
        return Err(
            t!("This version of gh cannot keep two accounts apart. Update it to 2.40 or later.").into()
        );
    }
    Ok(folder)
}

fn make_private(folder: &Path) -> Res<()> {
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder).map_err(|e| t!("Could not create {}: {e}", folder.display()))
}

fn write_private(file: &Path, text: &str) -> Res<()> {
    write_atomic(file, text.as_bytes()).map_err(|e| t!("Could not write {}: {e}", file.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Biến cần đặt thêm và cần bỏ đi.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Env {
    pub set: Vec<(String, String)>,
    pub drop: Vec<&'static str>,
}

impl Env {
    pub fn lay_over(&self, env: &mut Vec<(String, String)>) {
        env.retain(|(k, _)| !self.drop.contains(&k.as_str()) && !self.set.iter().any(|(own, _)| own == k));
        env.extend(self.set.iter().cloned());
    }

    pub fn put_on(&self, run: &mut Command) {
        for name in &self.drop {
            run.env_remove(name);
        }
        run.envs(self.set.iter().map(|(k, v)| (k, v)));
    }
}

#[derive(Clone, Debug)]
struct Bound {
    root: PathBuf,
    logins: Vec<Login>,
}

struct State {
    paths: Option<Paths>,
    bound: Vec<Bound>,
    /// Nhà của mỗi bot, và dự án nó lo.
    homes: Vec<(PathBuf, PathBuf)>,
}

static STATE: RwLock<State> = RwLock::new(State { paths: None, bound: Vec::new(), homes: Vec::new() });
/// Tài khoản nào vừa kiểm lại, để không hỏi `gh` mỗi lần mở terminal.
static CHECKED: Mutex<Vec<(Login, Instant)>> = Mutex::new(Vec::new());

fn state() -> std::sync::RwLockReadGuard<'static, State> {
    STATE.read().unwrap_or_else(|e| e.into_inner())
}

/// Danh sách dự án vừa đọc hoặc vừa đổi.
pub(crate) fn bind(paths: &Paths, all: Vec<(PathBuf, Vec<Login>)>) {
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    state.paths = Some(paths.clone());
    let all = all.into_iter().filter(|(_, logins)| !logins.is_empty());
    state.bound = all.map(|(root, logins)| Bound { root, logins }).collect();
}

pub(crate) fn set_homes(homes: Vec<(PathBuf, PathBuf)>) {
    STATE.write().unwrap_or_else(|e| e.into_inner()).homes = homes;
}

/// Gốc của kho git chứa `dir`, kể cả khi đang đứng trong một worktree. Chỉ đọc một file nhỏ, không gọi git.
fn root_of(dir: &Path) -> Option<PathBuf> {
    let at = dir.ancestors().find(|p| p.join(".git").exists())?;
    let mark = at.join(".git");
    if mark.is_dir() {
        return Some(at.to_owned());
    }
    let text = std::fs::read_to_string(mark).ok()?;
    let inside = at.join(text.trim().strip_prefix("gitdir:")?.trim());
    // `…/.git/worktrees/ten` → thư mục chứa `.git`.
    inside.ancestors().find(|p| p.ends_with(".git"))?.parent().map(Path::to_owned)
}

/// Tài khoản đã chọn cho thư mục này.
pub fn logins_at(dir: &Path) -> Vec<Login> {
    let state = state();
    if state.bound.is_empty() {
        return Vec::new();
    }
    let dir = state.homes.iter().find(|(home, _)| dir.starts_with(home)).map_or(dir, |(_, project)| project);
    let exact = |root: &Path| state.bound.iter().find(|b| b.root == root);
    let found =
        state.bound.iter().filter(|b| dir.starts_with(&b.root)).max_by_key(|b| b.root.as_os_str().len());
    let found = found.or_else(|| root_of(dir).and_then(|root| exact(&root)));
    found.map(|b| b.logins.clone()).unwrap_or_default()
}

/// Biến môi trường để mọi thứ chạy ở `dir` dùng đúng tài khoản. Không chọn riêng thì trống.
///
/// Tài khoản đã chọn mà không còn dùng được thì trỏ vào một ngăn rỗng: thà `gh` nói chưa đăng nhập còn hơn âm thầm
/// làm bằng tài khoản khác.
pub fn env_at(dir: &Path) -> Env {
    let logins = logins_at(dir);
    let Some(paths) = state().paths.clone().filter(|_| !logins.is_empty()) else { return Env::default() };
    env_for(&paths, &crate::daemon::user_path(), &logins)
}

fn env_for(paths: &Paths, path: &str, logins: &[Login]) -> Env {
    let mut env = Env::default();
    let mut git: Vec<(String, String)> = Vec::new();
    for login in logins.iter().filter(|l| l.is_sound()) {
        let forge = login.forge;
        let ready = match forge {
            Forge::GitHub => {
                Some(shelf(paths, forge).join(login.folder())).filter(|f| f.join("hosts.yml").is_file())
            }
            Forge::GitLab => own_folder(paths, login),
        };
        let folder = match ready {
            Some(folder) => {
                check_later(paths, path, login);
                Some(folder)
            }
            // `glab` dùng tài khoản chung thì để nguyên cài đặt chung.
            // Vừa hỏng xong thì đừng hỏi lại ngay: git được gọi vài lần mỗi giây.
            None => match if failed(login) { Err(String::new()) } else { prepare(paths, path, login) } {
                Ok(folder) => Some(folder).filter(|f| !f.as_os_str().is_empty()),
                Err(_) => {
                    lock_failed().push((login.clone(), Instant::now()));
                    let empty = shelf(paths, forge).join("khong-co");
                    let _ = make_private(&empty);
                    Some(empty)
                }
            },
        };
        if let Some(folder) = folder {
            env.set.push((forge.variable().into(), folder.to_string_lossy().into_owned()));
        }
        env.drop.extend(forge.overrides());
        // `git push` qua https cũng phải hỏi đúng công cụ này, thay vì kho khoá chung của máy.
        if let Some(exe) = os::find_program(forge.command(), path) {
            let exe = os::slashed(&exe).to_string_lossy().replace('\'', r"'\''");
            let key = format!("credential.https://{}.helper", login.host);
            git.push((key.clone(), String::new()));
            git.push((key, format!("!'{exe}' auth git-credential")));
        }
    }
    if !git.is_empty() {
        env.set.push(("GIT_CONFIG_COUNT".into(), git.len().to_string()));
        for (i, (key, value)) in git.into_iter().enumerate() {
            env.set.push((format!("GIT_CONFIG_KEY_{i}"), key));
            env.set.push((format!("GIT_CONFIG_VALUE_{i}"), value));
        }
    }
    env
}

static FAILED: Mutex<Vec<(Login, Instant)>> = Mutex::new(Vec::new());

fn lock_failed() -> std::sync::MutexGuard<'static, Vec<(Login, Instant)>> {
    FAILED.lock().unwrap_or_else(|e| e.into_inner())
}

fn failed(login: &Login) -> bool {
    let mut all = lock_failed();
    all.retain(|(_, at)| at.elapsed() < Duration::from_secs(30));
    all.iter().any(|(one, _)| one == login)
}

/// Đăng nhập lại hay đăng xuất ở ngoài thì ngăn đã dựng thành cũ. Mười phút xem lại một lần, ở phía sau.
fn check_later(paths: &Paths, path: &str, login: &Login) {
    const EVERY: Duration = Duration::from_secs(600);
    {
        let mut checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
        checked.retain(|(_, at)| at.elapsed() < EVERY);
        if checked.iter().any(|(one, _)| one == login) {
            return;
        }
        checked.push((login.clone(), Instant::now()));
    }
    let (paths, path, login) = (paths.clone(), path.to_owned(), login.clone());
    std::thread::spawn(move || {
        let folder = shelf(&paths, login.forge).join(login.folder());
        // Kho khoá bận thì thôi; chỉ gỡ khi chắc chắn tài khoản không còn.
        if login.forge == Forge::GitHub
            && prepare(&paths, &path, &login).is_err()
            && github(&path).is_ok_and(|all| all.iter().all(|a| a.login != login))
        {
            let _ = std::fs::remove_dir_all(folder);
        }
    });
}

/// Trước khi ghi lại lựa chọn: tài khoản có dùng riêng được thật không.
pub fn verify(paths: &Paths, path: &str, login: &Login) -> Res<()> {
    if !login.is_sound() {
        return Err(t!("This account name looks wrong").into());
    }
    lock_failed().clear();
    prepare(paths, path, login).map(drop)
}

/// `chu/kho` trên GitHub thuộc dự án nào, để việc tự động của bot hỏi bằng đúng tài khoản.
pub fn env_of_repo(repo: &str) -> Env {
    let roots: HashSet<PathBuf> = state().bound.iter().map(|b| b.root.clone()).collect();
    let wanted = repo.to_lowercase();
    let mine = |root: &PathBuf| {
        let url =
            crate::git::git_line(root, ["remote", "get-url", "origin"]).unwrap_or_default().to_lowercase();
        let tail = url.trim_end_matches('/').trim_end_matches(".git").to_owned();
        tail.ends_with(&format!("/{wanted}")) || tail.ends_with(&format!(":{wanted}"))
    };
    roots.iter().find(|r| mine(r)).map(|root| env_at(root)).unwrap_or_default()
}

/// Dự án nối với kho bằng gì, và ghi tên ai trong commit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tie {
    pub forge: Option<Forge>,
    pub host: String,
    /// `chu/kho`.
    pub repo: String,
    /// Đi bằng SSH thì khoá SSH mới quyết định ai được push, không phải tài khoản chọn ở đây.
    pub ssh: bool,
    pub email: String,
}

/// "git@github.com-work:a/b.git" → ("github.com-work", "a/b", true).
fn split(url: &str) -> Option<(String, String, bool)> {
    let url = url.trim();
    let (ssh, rest) = match url.split_once("://") {
        Some((kind, rest)) => (kind.contains("ssh"), rest.to_owned()),
        None => (true, url.replacen(':', "/", 1)),
    };
    let rest = rest.rsplit_once('@').map_or(rest.as_str(), |(_, r)| r);
    let (host, repo) = rest.split_once('/')?;
    let host = host.split(':').next().unwrap_or(host);
    let repo = repo.trim_matches('/').trim_end_matches(".git");
    (!host.is_empty() && repo.contains('/')).then(|| (host.to_lowercase(), repo.to_owned(), ssh))
}

pub fn tie(root: &Path) -> Tie {
    let email = crate::git::git_line(root, ["config", "user.email"]).unwrap_or_default();
    let Ok(url) = crate::git::git_line(root, ["remote", "get-url", "origin"]) else {
        return Tie { email, ..Tie::default() };
    };
    let Some((mut host, repo, ssh)) = split(&url) else { return Tie { email, ..Tie::default() } };
    if ssh {
        // Người có hai tài khoản hay đặt tên riêng trong ~/.ssh/config, như `github.com-work`.
        let mut ask = Command::new("ssh");
        os::quiet(&mut ask);
        let said = ask.args(["-G", &host]).stdin(Stdio::null()).output().ok();
        let said = said.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        if let Some(real) = said.lines().find_map(|l| l.strip_prefix("hostname ")) {
            host = real.trim().to_lowercase();
        }
    }
    let forge = match &*host {
        "github.com" | "ssh.github.com" => Some(Forge::GitHub),
        h if h.contains("github") || h.ends_with(".ghe.com") => Some(Forge::GitHub),
        h if h.contains("gitlab") => Some(Forge::GitLab),
        _ => None,
    };
    let host = if host == "ssh.github.com" { "github.com".into() } else { host };
    Tie { forge, host, repo, ssh, email }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub(user: &str) -> Login {
        Login { forge: Forge::GitHub, host: "github.com".into(), user: user.into() }
    }

    #[test]
    fn reads_both_ways_gh_talks() {
        let json = r#"{"hosts":{"github.com":[
            {"state":"success","active":true,"host":"github.com","login":"toan","tokenSource":"keyring"},
            {"state":"error","active":false,"login":"congty","tokenSource":"GH_TOKEN","error":"bad"}]}}"#;
        let all = read_json(json).unwrap();
        assert_eq!((&*all[0].login.user, all[0].active, &all[0].trouble), ("toan", true, &None));
        assert_eq!((all[1].env.as_deref(), all[1].trouble.as_deref()), (Some("GH_TOKEN"), Some("bad")));
        let old = "github.com\n  ✓ Logged in to github.com account toan (keyring)\n  - Active account: true\n\n  \
             ✓ Logged in to github.com account congty (/x/hosts.yml)\n  - Active account: false\n";
        let all = read_text(Forge::GitHub, old);
        assert_eq!(
            all.iter().map(|a| (&*a.login.user, a.active)).collect::<Vec<_>>(),
            [("toan", true), ("congty", false)]
        );
        let lab = "gitlab.com\n  ✓ Logged in to gitlab.com as toan.mei (/x/config.yml)\n  ✓ Token: ****";
        assert_eq!(read_text(Forge::GitLab, lab)[0].login.user, "toan.mei");
    }

    #[test]
    fn finds_a_token_only_under_its_own_account() {
        let hosts = "ghe.x.vn:\n    users:\n        toan:\n            oauth_token: sai\n    user: toan\n\
            github.com:\n    users:\n        toan:\n        congty:\n            oauth_token: hai\n    user: toan\n";
        assert_eq!(plain_token(hosts, &hub("congty")).as_deref(), Some("hai"));
        assert_eq!(plain_token(hosts, &hub("toan")), None, "it is in the keyring");
        assert_eq!(plain_token(hosts, &hub("ai-do")), None);
    }

    #[test]
    fn understands_every_way_to_write_a_remote() {
        let is = |url: &str, host: &str, repo: &str, ssh: bool| {
            assert_eq!(split(url), Some((host.into(), repo.into(), ssh)), "{url}");
        };
        is("https://github.com/a/b.git", "github.com", "a/b", false);
        is("https://toan@github.com/a/b", "github.com", "a/b", false);
        is("git@github.com-work:a/b.git", "github.com-work", "a/b", true);
        is("ssh://git@gitlab.x.vn:2222/nhom/con/b.git", "gitlab.x.vn", "nhom/con/b", true);
        assert_eq!(split("/home/toan/kho"), None);
    }

    #[test]
    fn strange_names_go_nowhere() {
        assert!(hub("toan-mei").is_sound());
        for bad in ["", "../x", "-h", "a b", "a;b", "a/b"] {
            assert!(!hub(bad).is_sound(), "{bad}");
        }
    }

    /// `gh` giả: khoá nằm ngay trong thư mục cài đặt nó được chỉ tới, như bản thật khi không có kho khoá.
    #[cfg(unix)]
    #[test]
    fn a_project_gets_its_own_account_and_never_another() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("x-agents-thu-tk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let gh = bin.join("gh");
        std::fs::write(
            &gh,
            "#!/bin/sh\nf=\"$GH_CONFIG_DIR/hosts.yml\"\n[ -n \"$GH_TOKEN\" ] && echo \"$GH_TOKEN\" && exit\n\
             case \"$*\" in *--user*) u=${6};; *) u=$(sed -n 's/^    user: //p' \"$f\");; esac\n\
             t=$(grep -A1 \"^        $u:\" \"$f\" | sed -n 's/.*oauth_token: //p'); [ -n \"$t\" ] && echo \"$t\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let paths = Paths::at(dir.join("nha"));
        let folder = shelf(&paths, Forge::GitHub).join(hub("congty").folder());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("hosts.yml"),
            "github.com:\n    users:\n        congty:\n            oauth_token: hai\n    user: congty\n",
        )
        .unwrap();

        let env = env_for(&paths, &path, &[hub("congty")]);
        let get = |k: &str| env.set.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("GH_CONFIG_DIR"), Some(folder.display().to_string()));
        assert_eq!(get("GIT_CONFIG_COUNT").as_deref(), Some("2"));
        assert_eq!(
            get("GIT_CONFIG_VALUE_0").as_deref(),
            Some(""),
            "the machine's own helper must not answer"
        );
        assert!(get("GIT_CONFIG_VALUE_1").unwrap().ends_with("gh' auth git-credential"));
        let mut all = vec![("GH_TOKEN".to_owned(), "cua-ai".to_owned()), ("A".into(), "b".into())];
        env.lay_over(&mut all);
        assert!(all.iter().all(|(k, _)| k != "GH_TOKEN") && all.iter().any(|(k, _)| k == "A"));

        // Tài khoản không còn: trỏ vào chỗ trống, không rơi về tài khoản chung.
        let env = env_for(&paths, &path, &[hub("da-xoa")]);
        assert!(env.set[0].1.ends_with("khong-co"), "{:?}", env.set[0]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_worktree_belongs_to_its_project() {
        let dir = std::env::temp_dir().join(format!("x-agents-thu-goc-{}", std::process::id()));
        let (main, side) = (dir.join("kho"), dir.join("nhanh"));
        std::fs::create_dir_all(main.join(".git/worktrees/nhanh")).unwrap();
        std::fs::create_dir_all(side.join("sau/nua")).unwrap();
        let mark = format!("gitdir: {}\n", main.join(".git/worktrees/nhanh").display());
        std::fs::write(side.join(".git"), mark).unwrap();
        assert_eq!(root_of(&side.join("sau/nua")), Some(main.clone()));
        assert_eq!(root_of(&main), Some(main));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
