//! App cài từ Microsoft Store. Chúng không có trong Registry như app thường; chỉ PowerShell mới liệt kê và gỡ được.

use serde::Deserialize;
use std::path::PathBuf;
#[cfg(windows)]
use x_agents_lang::t;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreApp {
    /// Tên như trong menu Start.
    pub name: String,
    /// Mã đầy đủ, để gỡ.
    pub full: String,
    /// Tên thư mục dữ liệu trong `AppData\Local\Packages`.
    pub family: String,
    pub version: String,
    pub folder: Option<PathBuf>,
}

/// Chỉ kể app có trong menu Start: phần còn lại là thư viện và bộ giải mã mà app khác cần. App đi kèm Windows, thứ
/// gỡ ra là hỏng máy, thì Windows đánh dấu sẵn và cũng không kể.
#[cfg(windows)]
const LIST: &str = "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; \
    $names=@{}; Get-StartApps | ForEach-Object { $id=($_.AppID -split '!')[0]; \
    if ($_.AppID -like '*!*' -and -not $names[$id]) { $names[$id]=$_.Name } }; \
    ConvertTo-Json -Compress -InputObject @(Get-AppxPackage | Where-Object { $names[$_.PackageFamilyName] -and \
    -not $_.IsFramework -and -not $_.NonRemovable -and [string]$_.SignatureKind -ne 'System' } | ForEach-Object { \
    [pscustomobject]@{ Name=[string]$names[$_.PackageFamilyName]; Full=[string]$_.PackageFullName; \
    Family=[string]$_.PackageFamilyName; Version=[string]$_.Version; Folder=[string]$_.InstallLocation } })";

fn read(said: &str) -> Vec<StoreApp> {
    // Có dòng cảnh báo lẫn vào thì bỏ qua, chỉ lấy dòng là danh sách.
    let line = said.lines().map(|l| l.trim().trim_start_matches('\u{feff}')).find(|l| l.starts_with('['));
    let mut all: Vec<StoreApp> = line.and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default();
    all.retain(|a| is_name(&a.full) && is_name(&a.family) && !a.name.is_empty());
    for app in &mut all {
        app.folder.take_if(|f| f.as_os_str().is_empty());
    }
    all
}

/// Mã gói chỉ gồm những ký tự này. Nó được ghép vào một câu lệnh nên phải kiểm.
fn is_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-~".contains(&b))
}

#[cfg(windows)]
fn ask(line: &str) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let exe = PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut run = Command::new(exe);
    run.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", line]).stdin(Stdio::null());
    super::quiet(&mut run);
    let out = run.output().map_err(|e| t!("could not call PowerShell: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(why
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(t!("PowerShell reported an error"))
        .trim()
        .to_owned())
}

#[cfg(windows)]
pub fn list() -> Result<Vec<StoreApp>, String> {
    ask(LIST).map(|said| read(&said))
}

/// Windows xoá luôn dữ liệu của app cùng lúc, chỉ cho người dùng này.
#[cfg(windows)]
pub fn remove(full: &str) -> Result<(), String> {
    if !is_name(full) {
        return Err(t!("unexpected app identifier").into());
    }
    ask(&format!("$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; Remove-AppxPackage -Package '{full}'"))
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_and_drops_strange_names() {
        let said = "\u{feff}WARNING: gì đó\r\n[{\"Name\":\"Máy tính\",\"Full\":\"Microsoft.WindowsCalculator_11.2_x64__8wekyb3d8bbwe\",\"Family\":\"Microsoft.WindowsCalculator_8wekyb3d8bbwe\",\"Version\":\"11.2\",\"Folder\":\"C:\\\\Program Files\\\\WindowsApps\\\\x\"},{\"Name\":\"Lạ\",\"Full\":\"a'; rm\",\"Family\":\"a\",\"Version\":\"\",\"Folder\":\"\"}]\r\n";
        let all = read(said);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].name.as_str(), all[0].version.as_str()), ("Máy tính", "11.2"));
        assert!(all[0].folder.is_some());
        assert!(read("").is_empty() && read("[]").is_empty());
    }

    /// Hỏi Windows thật. Máy không có PowerShell (Wine) thì thôi.
    #[cfg(windows)]
    #[test]
    fn windows_answers() {
        if ask("'có'").is_ok() {
            assert!(list().unwrap().iter().all(|a| is_name(&a.full)));
        }
    }
}
