//! Nhiều tài khoản cho một agent. Người dùng thường đặt sẵn lệnh riêng cho từng tài khoản, như
//! `alias claude-g='CLAUDE_CONFIG_DIR=~/.claude-g claude'`. Đọc lại các lệnh đó từ cấu hình shell, để menu có đủ
//! và để mở lại phiên bằng đúng lệnh đã sinh ra nó, thay vì lệnh mặc định.

use crate::agents::Kind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub kind: Kind,
    /// Tên hiện trong menu.
    pub name: String,
    /// Lệnh gõ vào shell.
    pub command: String,
    /// Thư mục cấu hình, khi khác mặc định.
    pub home: Option<PathBuf>,
}

/// Agent nào có nhiều thư mục cấu hình, và biến môi trường chọn thư mục đó.
const HOMES: [(Kind, &str, &str); 2] =
    [(Kind::Claude, "CLAUDE_CONFIG_DIR", ".claude"), (Kind::Codex, "CODEX_HOME", ".codex")];

/// File cấu hình lớn hơn mức này thì là thứ máy sinh ra, không phải nơi người ta viết alias.
const LARGEST: u64 = 256 * 1024;

/// Mọi lệnh riêng tìm được trên máy của `user`, theo shell đang dùng.
pub fn all(user: &Path, shell: &str) -> Vec<Account> {
    let mut out: Vec<Account> = Vec::new();
    let mut add = |found: Account| {
        if !out.iter().any(|a| a.name == found.name) {
            out.push(found);
        }
    };
    for text in configs(user, shell) {
        definitions(&text, user).into_iter().for_each(&mut add);
    }
    for dir in ["bin", ".local/bin"] {
        for path in listed(&user.join(dir)) {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let small = path.metadata().is_ok_and(|m| m.is_file() && m.len() < 8 * 1024);
            if !small || !KINDS_BY_NAME.iter().any(|k| name.starts_with(k)) {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            // File chạy thật cũng có thể nhỏ, nhưng không phải chữ.
            let script = text.starts_with("#!") || path.extension().is_some_and(|e| e != "exe");
            script.then(|| account(&name, &text, user)).flatten().into_iter().for_each(&mut add);
        }
    }
    // Thư mục cấu hình có người đăng nhập mà không có lệnh nào trỏ tới.
    for (kind, variable, default) in HOMES {
        for home in homes(user, kind).into_iter().filter(|h| *h != user.join(default)) {
            let used =
                [".claude.json", ".credentials.json", "auth.json"].iter().any(|f| home.join(f).is_file());
            if used && !out.iter().any(|a| a.home.as_ref() == Some(&home)) {
                let name = home.file_name().unwrap_or_default().to_string_lossy();
                out.push(Account {
                    kind,
                    name: name.trim_start_matches('.').to_owned(),
                    command: format!("{variable}={} {}", quoted(&home), kind.default_command()),
                    home: Some(home),
                });
            }
        }
    }
    // Dùng gần đây đứng trước: người có nhiều tài khoản khỏi phải tìm.
    let used = |a: &Account| {
        let default = HOMES.iter().find(|h| h.0 == a.kind).map(|h| user.join(h.2));
        let home = a.home.clone().or(default)?;
        home.join("history.jsonl").metadata().and_then(|m| m.modified()).ok()
    };
    out.sort_by_cached_key(|a| std::cmp::Reverse(used(a)));
    out
}

const KINDS_BY_NAME: [&str; 3] = ["claude", "codex", "cursor"];

fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// `~/.claude`, và mọi thư mục anh em như `~/.claude-congty` có phiên bên trong.
pub(crate) fn homes(user: &Path, kind: Kind) -> Vec<PathBuf> {
    let (start, inside) = match kind {
        Kind::Claude => (".claude", "projects"),
        Kind::Codex => (".codex", "sessions"),
        Kind::Cursor => return Vec::new(),
    };
    let mut all: Vec<PathBuf> = listed(user)
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(start)))
        .filter(|p| p.join(inside).is_dir())
        .collect();
    all.sort();
    all
}

/// Lệnh mở lại phiên `id`, vốn nằm trong thư mục cấu hình `home` (`None` là mặc định). `own` là lệnh người dùng đặt
/// cho agent này trong Cài đặt: chỉ dùng khi nó đúng là của tài khoản đó.
pub fn resume(all: &[Account], user: &Path, kind: Kind, home: Option<&Path>, id: &str, own: &str) -> String {
    let command = command_for(all, user, kind, home, own);
    match kind {
        Kind::Codex => format!("{command} resume {id}"),
        Kind::Claude | Kind::Cursor => format!("{command} --resume {id}"),
    }
}

/// Lệnh mở agent bằng tài khoản có thư mục cấu hình `home`.
pub fn command_for(all: &[Account], user: &Path, kind: Kind, home: Option<&Path>, own: &str) -> String {
    let entry = HOMES.iter().find(|h| h.0 == kind);
    let home = home.filter(|h| entry.is_none_or(|e| **h != user.join(e.2)));
    let own = own.trim();
    let word = first_word(own);
    let mine = all.iter().find(|a| a.kind == kind && Some(&a.name) == word.as_ref());
    // Lệnh không nhận ra được là của ai thì là của tài khoản mặc định, trừ khi nó tự đặt thư mục.
    let its = match mine {
        Some(account) => account.home.clone(),
        None => account("", own, user).and_then(|a| a.home),
    };
    if !own.is_empty() && its.as_deref() == home {
        return own.to_owned();
    }
    let Some(home) = home else { return kind.default_command().to_owned() };
    if let Some(account) = all.iter().find(|a| a.kind == kind && a.home.as_deref() == Some(home)) {
        return account.command.clone();
    }
    match entry {
        Some((_, variable, _)) => format!("{variable}={} {}", quoted(home), kind.default_command()),
        None => kind.default_command().to_owned(),
    }
}

/// Thư mục cấu hình mà lệnh `command` dùng. `None`: agent này không có thư mục như vậy.
pub fn home_of(all: &[Account], user: &Path, kind: Kind, command: &str) -> Option<PathBuf> {
    let default = user.join(HOMES.iter().find(|h| h.0 == kind)?.2);
    let word = first_word(command);
    let its = match all.iter().find(|a| a.kind == kind && Some(&a.name) == word.as_ref()) {
        Some(account) => account.home.clone(),
        None => account("", command, user).and_then(|a| a.home),
    };
    Some(its.unwrap_or(default))
}

/// `command` viết lại thành thứ chạy được mà không cần cấu hình shell của người dùng. Trên Windows, agent trong chat và
/// lúc hỏi hạn mức chạy qua `cmd`, nơi không có hàm nào của PowerShell.
pub fn plain(all: &[Account], user: &Path, kind: Kind, command: &str) -> String {
    let Some(word) = first_word(command) else { return command.to_owned() };
    let Some(own) = all.iter().find(|a| a.kind == kind && a.name == word) else { return command.to_owned() };
    // File chạy trong thư mục lệnh thì `cmd` tự tìm ra.
    if ["bin", ".local/bin"]
        .iter()
        .any(|d| ["cmd", "bat", "exe"].iter().any(|e| user.join(d).join(&word).with_extension(e).is_file()))
    {
        return command.to_owned();
    }
    let Some(rest) = command.trim().strip_prefix(&word) else { return command.to_owned() };
    let base = match &own.home {
        Some(home) => {
            let variable = HOMES.iter().find(|h| h.0 == kind).map_or("", |h| h.1);
            format!("{variable}={} {}", quoted(home), kind.default_command())
        }
        None => kind.default_command().to_owned(),
    };
    base + rest
}

/// Tên chương trình đứng đầu một dòng lệnh, bỏ qua các biến đặt trước nó.
pub(crate) fn first_word(line: &str) -> Option<String> {
    tokens(line).into_iter().find_map(|t| match t {
        Token::Word(w) if assignment(&w).is_none() => Some(w),
        _ => None,
    })
}

fn listed(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

/// Chữ trong các file cấu hình của shell, kể cả file mà chúng gọi tới.
fn configs(user: &Path, shell: &str) -> Vec<String> {
    let name = shell.rsplit(['/', '\\']).next().unwrap_or(shell).to_lowercase();
    let name = name.trim_end_matches(".exe").trim_start_matches('-');
    let mut left: Vec<PathBuf> = match name {
        "zsh" => [".zshenv", ".zprofile", ".zshrc", ".zsh_aliases", ".aliases"].map(|f| user.join(f)).into(),
        "fish" => {
            let own = user.join(".config/fish");
            let mut all = vec![own.join("config.fish")];
            all.extend(listed(&own.join("conf.d")));
            all.extend(listed(&own.join("functions")));
            all
        }
        "pwsh" | "powershell" => ["Documents", "OneDrive/Documents"]
            .iter()
            .flat_map(|d| ["PowerShell", "WindowsPowerShell"].map(|p| user.join(d).join(p)))
            .chain([user.join(".config/powershell")])
            .flat_map(|d| ["profile.ps1", "Microsoft.PowerShell_profile.ps1"].map(|f| d.join(f)))
            .collect(),
        "cmd" => Vec::new(),
        _ => {
            [".bash_profile", ".profile", ".bashrc", ".bash_aliases", ".aliases"].map(|f| user.join(f)).into()
        }
    };
    if name == "zsh" {
        let custom = listed(&user.join(".oh-my-zsh/custom"));
        left.extend(custom.into_iter().filter(|p| p.extension().is_some_and(|e| e == "zsh")));
    }
    let (mut seen, mut out) = (Vec::new(), Vec::new());
    // Đủ cho mọi cấu hình thật, và không đi vòng tròn mãi.
    while !left.is_empty() && seen.len() < 60 {
        let path = left.remove(0);
        if seen.contains(&path) {
            continue;
        }
        let fits = path.metadata().is_ok_and(|m| m.is_file() && m.len() <= LARGEST);
        if let Some(text) = fits.then(|| std::fs::read_to_string(&path).ok()).flatten() {
            left.extend(called(&text, user));
            out.push(text);
        }
        seen.push(path);
    }
    out
}

/// Các file được `source` trong `text`.
fn called(text: &str, user: &Path) -> Vec<PathBuf> {
    let lines = text.lines().filter(|l| l.contains("source ") || l.contains(". "));
    lines
        .flat_map(|line| {
            let words = tokens(line);
            words
                .windows(2)
                .filter_map(|pair| match pair {
                    [Token::Word(w), Token::Word(file)] if w == "source" || w == "." => {
                        Some(expand(file, user))
                    }
                    _ => None,
                })
                .filter(|p| p.starts_with(user))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Alias và hàm trong một file cấu hình, cái nào mở agent thì lấy.
fn definitions(text: &str, user: &Path) -> Vec<Account> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("alias ") {
            // `alias -g x=…` của zsh không phải là lệnh.
            let words = tokens(rest);
            let (name, body) = match &words[..] {
                [Token::Word(whole), ..] if whole.contains('=') => {
                    let (name, body) = whole.split_once('=').unwrap_or_default();
                    (name.to_owned(), body.to_owned())
                }
                // fish: `alias ten 'lenh'`.
                [Token::Word(name), Token::Word(body), ..] => (name.clone(), body.clone()),
                _ => continue,
            };
            out.extend(account(&name, &body, user));
            continue;
        }
        let Some((name, first)) = function(line) else { continue };
        let mut body = first.trim().trim_start_matches('{').to_owned();
        // Hàm viết gọn trên một dòng thì đã đóng ngay.
        if !body.trim_end().ends_with('}') {
            for next in lines.by_ref() {
                if matches!(next.trim(), "}" | "end" | "};") {
                    break;
                }
                body = format!("{body}\n{next}");
            }
        }
        out.extend(account(&name, body.trim_end().trim_end_matches('}'), user));
    }
    out
}

/// `ten() {…`, `function ten {…` hay `function ten` của fish: tên và phần còn lại của dòng.
fn function(line: &str) -> Option<(String, &str)> {
    let named = line.strip_prefix("function ").map(str::trim_start);
    let rest = named.unwrap_or(line);
    let end = rest.find(|c: char| !(c.is_alphanumeric() || "-_.:".contains(c))).unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    let after = after.trim_start();
    let body = after.strip_prefix("()").or_else(|| named.map(|_| after))?;
    (!name.is_empty()).then(|| (name.to_owned(), body))
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    /// Hết một lệnh: `;`, `&&`, `|`, xuống dòng.
    End,
}

/// Cắt một dòng lệnh thành từ, hiểu dấu nháy. Không thay biến.
fn tokens(line: &str) -> Vec<Token> {
    let (mut out, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"') | None, '\\') if chars.peek().is_some_and(|n| "\"'\\ $".contains(*n)) => {
                word.get_or_insert_default().extend(chars.next());
            }
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                word.get_or_insert_default();
                quote = Some(c);
            }
            (None, '#') if word.is_none() => while chars.next_if(|n| *n != '\n').is_some() {},
            (None, ';' | '&' | '|' | '\n') => {
                out.extend(word.take().map(Token::Word));
                if out.last() != Some(&Token::End) {
                    out.push(Token::End);
                }
            }
            (None, c) if c.is_whitespace() => out.extend(word.take().map(Token::Word)),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word.map(Token::Word));
    out
}

/// `TEN=gia-tri`, kể cả `$env:TEN=…` của PowerShell.
fn assignment(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let name = name.strip_prefix("$env:").unwrap_or(name);
    let fine = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    fine.then_some((name, value))
}

/// `body` có mở agent không, và với thư mục cấu hình nào.
fn account(name: &str, body: &str, user: &Path) -> Option<Account> {
    // PowerShell viết có dấu cách: `$env:X = "…"`.
    let body = body.replace(" = ", "=");
    let mut folder: Option<(Kind, PathBuf)> = None;
    let mut found = None;
    let mut starting = true;
    let mut words = tokens(&body).into_iter().peekable();
    while let Some(token) = words.next() {
        let Token::Word(word) = token else {
            starting = true;
            continue;
        };
        if let Some((variable, value)) = assignment(&word) {
            if let Some(entry) = HOMES.iter().find(|h| h.1 == variable) {
                folder = Some((entry.0, expand(value, user)));
            }
            continue;
        }
        let skip =
            ["command", "exec", "env", "export", "noglob", "set", "local", "setlocal", "call", "@echo"];
        if !starting || skip.contains(&word.as_str()) || word.starts_with('-') {
            // fish: `set -x CLAUDE_CONFIG_DIR ~/.claude-g`.
            if let Some(entry) = HOMES.iter().find(|h| h.1 == word)
                && let Some(Token::Word(value)) = words.peek()
            {
                folder = Some((entry.0, expand(value, user)));
            }
            continue;
        }
        if let Some(entry) = HOMES.iter().find(|h| h.1 == word) {
            if let Some(Token::Word(value)) = words.peek() {
                folder = Some((entry.0, expand(value, user)));
            }
            continue;
        }
        starting = false;
        let program = word.rsplit(['/', '\\']).next().unwrap_or(&word);
        let program = program.trim_end_matches(".exe").trim_end_matches(".cmd");
        let kind = crate::agents::KINDS.into_iter().find(|k| k.default_command() == program);
        // `claude update`, `claude mcp…` là việc vặt, không phải một tài khoản.
        let chore =
            matches!(words.peek(), Some(Token::Word(w)) if w.starts_with(|c: char| c.is_ascii_lowercase()));
        if let Some(kind) = kind.filter(|_| !chore) {
            found = Some(kind);
        }
    }
    let kind = found?;
    let default = HOMES.iter().find(|h| h.0 == kind).map(|h| user.join(h.2));
    let home =
        folder.filter(|(k, _)| *k == kind).map(|(_, home)| home).filter(|h| Some(h) != default.as_ref());
    // Đặt lại chính tên `claude` thì đó vẫn là lệnh mặc định.
    let safe = name.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c));
    (safe && name != kind.default_command()).then(|| Account {
        kind,
        name: name.to_owned(),
        command: name.to_owned(),
        home,
    })
}

/// Thay `~` và các cách viết của thư mục nhà.
fn expand(text: &str, user: &Path) -> PathBuf {
    let names = ["~", "${HOME}", "$HOME", "$env:USERPROFILE", "$env:HOME", "%USERPROFILE%"];
    let rest = names
        .iter()
        .find_map(|n| text.strip_prefix(n))
        .filter(|r| r.is_empty() || r.starts_with(['/', '\\']));
    match rest {
        Some(rest) => crate::os::slashed(&user.join(rest.trim_start_matches(['/', '\\']))),
        None => crate::os::slashed(Path::new(text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let user = std::env::temp_dir().join(format!("x-agents-tk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&user);
        for (path, text) in files {
            let path = user.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        crate::os::slashed(&user)
    }

    #[test]
    fn finds_every_way_people_write_them() {
        let zsh = r#"
export ZSH="$HOME/.oh-my-zsh"
source $HOME/.config/zsh/ai.zsh
alias claude-g='CLAUDE_CONFIG_DIR=~/.claude-g claude'  # cá nhân
alias claude="claude --verbose"
alias claude-up='claude update'
alias ll='ls -l'
claude-p() { CLAUDE_CONFIG_DIR="$HOME/.claude-p" command claude "$@"; }
function claude-x {
  export CLAUDE_CONFIG_DIR=$HOME/.claude-x
  claude --model opus "$@"
}
alias cc='claude --dangerously-skip-permissions'
"#;
        let user = home(
            "zsh",
            &[
                (".zshrc", zsh),
                (".config/zsh/ai.zsh", "alias codex-w='CODEX_HOME=\"$HOME/.codex-w\" codex'\n"),
                (".claude-le/.claude.json", "{}"),
                (".claude-le/projects/a/b.jsonl", ""),
                (".bashrc", "alias claude-b='claude'\n"),
            ],
        );
        let found = all(&user, "/bin/zsh");
        let of = |name: &str| found.iter().find(|a| a.name == name).map(|a| a.home.clone());
        assert_eq!(of("claude-g"), Some(Some(user.join(".claude-g"))));
        assert_eq!(of("claude-p"), Some(Some(user.join(".claude-p"))));
        assert_eq!(of("claude-x"), Some(Some(user.join(".claude-x"))));
        assert_eq!(of("codex-w"), Some(Some(user.join(".codex-w"))));
        assert_eq!(of("cc"), Some(None));
        assert_eq!(of("claude-le"), Some(Some(user.join(".claude-le"))));
        for absent in ["claude", "claude-up", "ll", "claude-b"] {
            assert_eq!(of(absent), None, "{absent}");
        }
        assert_eq!(found.len(), 6);
        std::fs::remove_dir_all(user).unwrap();
    }

    #[test]
    fn reads_other_shells() {
        let fish = "alias claude-a 'CLAUDE_CONFIG_DIR=~/.claude-a claude'\nfunction claude-f\n  set -lx CLAUDE_CONFIG_DIR ~/.claude-f\n  claude $argv\nend\n";
        let shell = "function claude-g {\n  $env:CLAUDE_CONFIG_DIR = \"$env:USERPROFILE\\.claude-g\"\n  claude @args\n}\n";
        let user = home(
            "khac",
            &[
                (".config/fish/config.fish", fish),
                ("Documents/PowerShell/Microsoft.PowerShell_profile.ps1", shell),
            ],
        );
        let names = |shell: &str| -> Vec<(String, Option<PathBuf>)> {
            all(&user, shell).into_iter().map(|a| (a.name, a.home)).collect()
        };
        assert_eq!(
            names("fish"),
            [
                ("claude-a".into(), Some(user.join(".claude-a"))),
                ("claude-f".into(), Some(user.join(".claude-f")))
            ]
        );
        assert_eq!(names(r"C:\x\pwsh.exe"), [("claude-g".into(), Some(user.join(".claude-g")))]);
        std::fs::remove_dir_all(user).unwrap();
    }

    #[test]
    fn a_shell_function_becomes_a_plain_command() {
        let user = Path::new("/u");
        let one = |name: &str, home: Option<&str>| Account {
            kind: Kind::Claude,
            name: name.into(),
            command: name.into(),
            home: home.map(|h| user.join(h)),
        };
        let all = [one("claude-h", Some(".claude-h")), one("cc", None)];
        let plain = |line: &str| plain(&all, user, Kind::Claude, line);
        assert_eq!(plain("claude-h --verbose"), "CLAUDE_CONFIG_DIR='/u/.claude-h' claude --verbose");
        assert_eq!(plain("cc"), "claude");
        for same in ["claude", "CLAUDE_CONFIG_DIR='/x' claude", "/opt/claude -c"] {
            assert_eq!(plain(same), same);
        }
    }

    #[test]
    fn a_session_comes_back_with_the_command_that_made_it() {
        let user = Path::new("/u");
        let account = |name: &str, home: &str| Account {
            kind: Kind::Claude,
            name: name.into(),
            command: name.into(),
            home: Some(user.join(home)),
        };
        let all = [account("claude-g", ".claude-g"), account("claude-p", ".claude-p")];
        let back = |home: Option<&str>, own: &str| {
            let home = home.map(|h| user.join(h));
            resume(&all, user, Kind::Claude, home.as_deref(), "s1", own)
        };
        assert_eq!(back(Some(".claude-g"), "claude"), "claude-g --resume s1");
        assert_eq!(back(Some(".claude-p"), "claude-p --verbose"), "claude-p --verbose --resume s1");
        // Đặt claude-p làm lệnh chính thì phiên của tài khoản mặc định vẫn phải về tài khoản mặc định.
        assert_eq!(back(None, "claude-p"), "claude --resume s1");
        assert_eq!(back(Some(".claude"), "/opt/claude"), "/opt/claude --resume s1");
        assert_eq!(back(Some(".claude-z"), "claude"), "CLAUDE_CONFIG_DIR='/u/.claude-z' claude --resume s1");
        assert_eq!(
            resume(&all, user, Kind::Codex, Some(Path::new("/u/.codex-w")), "s2", "codex"),
            "CODEX_HOME='/u/.codex-w' codex resume s2"
        );
    }
}
