//! Những chương trình mà x-agents nhờ tới: có trên máy này chưa, đã đăng nhập chưa, và cài bằng lệnh nào.
//! Chỉ đưa ra lệnh chính thức của từng hãng để chạy trong một terminal người dùng nhìn thấy, không tự cài ngầm.

use crate::agents::Kind;
use crate::os;
use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Git,
    /// GitHub CLI: pull request, issue, CI.
    Gh,
    /// GitLab CLI: merge request, issue, pipeline.
    Glab,
    Agent(Kind),
}

pub const PROGRAMS: [Program; 6] = [
    Program::Agent(Kind::Claude),
    Program::Agent(Kind::Codex),
    Program::Agent(Kind::Cursor),
    Program::Git,
    Program::Gh,
    Program::Glab,
];

impl Program {
    pub fn label(self) -> &'static str {
        match self {
            Self::Git => "Git",
            Self::Gh => "GitHub CLI",
            Self::Glab => "GitLab CLI",
            Self::Agent(kind) => kind.label(),
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Gh => "gh",
            Self::Glab => "glab",
            Self::Agent(kind) => kind.default_command(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub program: Program,
    pub installed: bool,
    /// `None`: không biết, hoặc không cần đăng nhập.
    pub signed: Option<bool>,
    /// Lệnh cài. `None` là máy này không có cách cài bằng một lệnh, phải tải ở `page`.
    pub install: Option<String>,
    pub login: Option<String>,
    pub page: String,
    /// "2.1.316". Trống là chưa cài, hoặc chương trình không chịu nói.
    #[serde(default)]
    pub version: Option<String>,
    /// Lệnh lên bản mới, theo đúng cách nó đã được cài. Trống là hệ thống tự lo.
    #[serde(default)]
    pub update: Option<String>,
}

fn install_line(program: Program, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let windows = cfg!(windows);
    let powershell = |url: &str| format!("powershell -ExecutionPolicy ByPass -c \"irm '{url}' | iex\"");
    let winget = |id: &str| has("winget").then(|| format!("winget install --id {id} -e --source winget"));
    let line = match program {
        Program::Agent(Kind::Claude) if windows => powershell("https://claude.ai/install.ps1"),
        Program::Agent(Kind::Claude) => "curl -fsSL https://claude.ai/install.sh | bash".into(),
        Program::Agent(Kind::Codex) if windows => powershell("https://chatgpt.com/codex/install.ps1"),
        Program::Agent(Kind::Codex) => "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
        Program::Agent(Kind::Cursor) if windows => powershell("https://cursor.com/install?win32=true"),
        Program::Agent(Kind::Cursor) => "curl https://cursor.com/install -fsS | bash".into(),
        Program::Git if windows => winget("Git.Git")?,
        Program::Git if cfg!(target_os = "macos") => "xcode-select --install".into(),
        Program::Gh if windows => winget("GitHub.cli")?,
        Program::Glab if windows => winget("GLab.GLab")?,
        Program::Git | Program::Gh | Program::Glab => {
            let name = program.command();
            // Mỗi hệ một trình quản lý gói; máy nào không có cái nào thì mở trang tải.
            [
                ("brew", format!("brew install {name}")),
                ("apt-get", format!("sudo apt-get update && sudo apt-get install -y {name}")),
                ("dnf", format!("sudo dnf install -y {name}")),
                ("pacman", format!("sudo pacman -S {}", if name == "gh" { "github-cli" } else { name })),
            ]
            .into_iter()
            .find(|(tool, _)| has(tool))?
            .1
        }
    };
    Some(line)
}

fn login_line(program: Program) -> Option<&'static str> {
    Some(match program {
        Program::Git => return None,
        Program::Gh => "x-agents account add github",
        Program::Glab => "x-agents account add gitlab",
        Program::Agent(Kind::Claude) => "claude auth login",
        Program::Agent(Kind::Codex) => "codex login",
        Program::Agent(Kind::Cursor) => "cursor-agent login",
    })
}

fn page(program: Program) -> &'static str {
    match program {
        Program::Git => "https://git-scm.com/downloads",
        Program::Gh => "https://cli.github.com",
        Program::Glab => "https://gitlab.com/gitlab-org/cli#installation",
        Program::Agent(Kind::Claude) => "https://claude.com/product/claude-code",
        Program::Agent(Kind::Codex) => "https://developers.openai.com/codex/cli",
        Program::Agent(Kind::Cursor) => "https://cursor.com/cli",
    }
}

/// `gh auth token` chỉ đọc kho khoá của máy, không ra mạng. Không giữ và không in khoá ra đâu.
fn gh_signed(path: &str) -> Option<bool> {
    let mut run = Command::new(os::find_program("gh", path)?);
    os::quiet(&mut run);
    let run = run.args(["auth", "token"]).env("PATH", path).stdin(Stdio::null());
    run.stdout(Stdio::null()).stderr(Stdio::null()).status().ok().map(|s| s.success())
}

/// Lên bản mới theo đúng cách đã cài. Dùng cách khác là thành hai bản cạnh nhau, và bản cũ vẫn được gọi.
fn update_line(program: Program, real: &str, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let real = real.replace('\\', "/");
    let after = |mark: &str| real.split_once(mark).map(|(_, rest)| rest.split('/').collect::<Vec<_>>());
    if let Some(name) = after("/Cellar/").or_else(|| after("/Caskroom/")).and_then(|r| r.first().copied()) {
        return Some(format!("brew upgrade {name}"));
    }
    if let Some([first, second, ..]) = after("/node_modules/").as_deref() {
        let name = if first.starts_with('@') { format!("{first}/{second}") } else { (*first).to_owned() };
        return Some(format!("npm install -g {name}@latest"));
    }
    let name = program.command();
    match program {
        Program::Agent(Kind::Claude) => Some("claude update".into()),
        Program::Agent(Kind::Codex) => Some("codex update".into()),
        Program::Agent(Kind::Cursor) => Some("cursor-agent update".into()),
        _ if cfg!(windows) => {
            let id = match program {
                Program::Git => "Git.Git",
                Program::Gh => "GitHub.cli",
                _ => "GLab.GLab",
            };
            has("winget").then(|| format!("winget upgrade --id {id} -e --source winget"))
        }
        _ if !real.starts_with("/usr/bin/") || cfg!(target_os = "macos") => None,
        _ => [
            ("apt-get", format!("sudo apt-get update && sudo apt-get install --only-upgrade -y {name}")),
            ("dnf", format!("sudo dnf upgrade -y {name}")),
        ]
        .into_iter()
        .find(|(tool, _)| has(tool))
        .map(|(_, line)| line),
    }
}

/// Số phiên bản đầu tiên trong câu trả lời: "gh version 2.89.0 (…)", "2.1.316 (Claude Code)", "2026.12.03-abc".
fn number(said: &str) -> Option<String> {
    let is = |c: char| c.is_ascii_digit() || c == '.';
    let words = said.split(|c: char| !is(c)).map(|w| w.trim_matches('.'));
    words.into_iter().find(|w| w.contains('.') && w.len() > 2).map(str::to_owned)
}

fn version(program: Program, exe: &std::path::Path, path: &str) -> Option<String> {
    let mut run = Command::new(exe);
    os::quiet(&mut run);
    let _ = program;
    let run = run.arg("--version").env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped());
    let mut child = run.stderr(Stdio::null()).spawn().ok()?;
    let since = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if since.elapsed().as_secs() > 15 {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut said = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut said).ok()?;
    number(&said)
}

pub fn look(path: &str) -> Vec<Tool> {
    let has = |name: &str| os::find_program(name, path).is_some();
    let of = &|program: Program| {
        let mut installed = has(program.command());
        // Máy Mac nào cũng có /usr/bin/git, nhưng đó chỉ là lời mời cài công cụ của Apple.
        if cfg!(target_os = "macos") && program == Program::Git && installed {
            installed = crate::git::git(std::path::Path::new("/"), ["--version"]).is_ok();
        }
        let exe = os::find_program(program.command(), path).filter(|_| installed);
        let real = exe.as_ref().and_then(|e| os::real(e).ok()).unwrap_or_default();
        Tool {
            program,
            installed,
            version: exe.as_ref().and_then(|e| version(program, e, path)),
            update: exe.and_then(|_| update_line(program, &real.to_string_lossy(), &has)),
            signed: (installed && program == Program::Gh).then(|| gh_signed(path)).flatten(),
            install: install_line(program, &has),
            login: login_line(program).map(str::to_owned),
            page: page(program).into(),
        }
    };
    // Mỗi chương trình tự nói phiên bản mất tới nửa giây, nên hỏi cùng lúc.
    std::thread::scope(|scope| {
        let all = PROGRAMS.map(|program| scope.spawn(move || of(program)));
        all.into_iter().filter_map(|t| t.join().ok()).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_the_way_it_was_installed() {
        let line = |program, real: &str| update_line(program, real, &|_| false);
        let claude = Program::Agent(Kind::Claude);
        assert_eq!(line(Program::Gh, "/opt/homebrew/Cellar/gh/2.89.0/bin/gh").unwrap(), "brew upgrade gh");
        assert_eq!(
            line(claude, "/opt/homebrew/Caskroom/claude-code@latest/2.1/claude").unwrap(),
            "brew upgrade claude-code@latest"
        );
        assert_eq!(
            line(Program::Agent(Kind::Codex), "/x/lib/node_modules/@openai/codex/bin/codex.js").unwrap(),
            "npm install -g @openai/codex@latest"
        );
        assert_eq!(line(claude, "/Users/a/.local/share/claude/versions/2.1.3").unwrap(), "claude update");
        for (said, wanted) in [
            ("gh version 2.89.0 (2026-03-26)", "2.89.0"),
            ("2.1.316 (Claude Code)", "2.1.316"),
            ("codex-cli 0.177.4", "0.177.4"),
            ("2026.12.03-abc", "2026.12.03"),
            ("git version 2.51.0.windows.1", "2.51.0"),
        ] {
            assert_eq!(number(said).as_deref(), Some(wanted));
        }
    }

    #[test]
    fn every_missing_program_has_a_way_in() {
        let none = look("/khong/co/gi");
        assert!(none.iter().all(|t| !t.installed && t.signed.is_none() && t.page.starts_with("https://")));
        assert!(none.iter().filter(|t| matches!(t.program, Program::Agent(_))).all(|t| t.install.is_some()));
        #[cfg(target_os = "linux")]
        {
            let by = |tool: &'static str| install_line(Program::Gh, &move |n| n == tool);
            assert_eq!(by("pacman").unwrap(), "sudo pacman -S github-cli");
            assert_eq!(by("khong"), None);
        }
    }
}
