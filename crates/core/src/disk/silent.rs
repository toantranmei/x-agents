//! Gỡ một app Windows mà không để trình gỡ của nó dừng lại hỏi.
//!
//! Windows không có lệnh gỡ chung: mỗi app khai một dòng lệnh, và mặc định dòng đó mở một cửa sổ. Nhưng gần như mọi
//! app đều dùng một trong vài bộ đóng gói, và bộ nào cũng có cách chạy im lặng của nó. Ở đây chỉ nhận ra bộ đóng gói
//! rồi viết đúng cách đó. Không nhận ra thì nói thẳng, và để trình gỡ tự hỏi.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Quiet {
        exe: PathBuf,
        /// Nguyên văn phần sau tên chương trình.
        args: String,
    },
    /// Game của Steam: không có trình gỡ, chỉ có lời nhờ Steam mở hộp hỏi. Tự xoá như Steam vẫn xoá.
    Steam(u32),
    /// Chỉ có cách mở cửa sổ của nó ra.
    Ask,
}

/// Tách chương trình khỏi tham số. Có dòng để tên có dấu cách mà không bọc nháy.
pub fn split(command: &str, exists: &dyn Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let (exe, args) = rest.split_once('"')?;
        return Some((exe.into(), args.trim().into()));
    }
    let ends = command.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).chain([command.len()]);
    for end in ends {
        let exe = Path::new(&command[..end]);
        if exists(exe) {
            return Some((exe.into(), command[end..].trim().into()));
        }
    }
    // "MsiExec.exe /I{…}": chỉ có tên, Windows tự tìm.
    let (exe, args) = command.split_once(' ').unwrap_or((command, ""));
    Some((exe.into(), args.trim().into()))
}

fn product(text: &str) -> Option<&str> {
    let from = text.find('{')?;
    let code = text.get(from..from + 38)?;
    let inside = code.strip_prefix('{')?.strip_suffix('}')?;
    inside.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-').then_some(code)
}

fn name_of(exe: &Path) -> String {
    let text = exe.to_string_lossy().replace('/', "\\").to_lowercase();
    text.rsplit('\\').next().unwrap_or_default().to_owned()
}

/// `key` là tên mục trong danh sách của Windows. `peek` đọc phần đầu của file để nhận ra bộ đóng gói.
pub fn way(
    key: &str,
    command: &str,
    quiet: Option<&str>,
    exists: &dyn Fn(&Path) -> bool,
    peek: &dyn Fn(&Path) -> Vec<u8>,
) -> Way {
    let name = key.split_once(':').map_or(key, |(_, n)| n);
    if let Some(id) = name.strip_prefix("Steam App ").and_then(|n| n.parse().ok()) {
        return Way::Steam(id);
    }
    let Some((exe, args)) = split(command, exists) else { return Way::Ask };
    let program = name_of(&exe);
    if program.trim_end_matches(".exe") == "msiexec" {
        return match product(&args).or_else(|| product(name)) {
            Some(code) => Way::Quiet { exe: "msiexec.exe".into(), args: format!("/x {code} /qn /norestart") },
            None => Way::Ask,
        };
    }
    // Bản NSIS tự chép mình sang thư mục tạm rồi chạy từ đó; lời này bảo nó chạy tại chỗ, để biết lúc nào xong và để
    // không ai kịp tráo file. Phải đứng cuối và không bọc nháy.
    let nsis = |exe: &Path, args: &str| {
        let text = exe.to_string_lossy().into_owned();
        let folder = text.rfind(['\\', '/']).map_or("", |i| &text[..i]).to_owned();
        let args =
            if args.split_whitespace().any(|a| a == "/S") { args.to_owned() } else { format!("{args} /S") };
        Way::Quiet { exe: exe.into(), args: format!("{} _?={folder}", args.trim()) }
    };
    let is_nsis = |exe: &Path| {
        let head = peek(exe);
        let has = |mark: &[u8]| head.windows(mark.len()).any(|w| w == mark);
        has(b"Nullsoft.NSIS") || has(b"NullsoftInst")
    };
    // Hãng đã khai sẵn cách chạy im lặng thì đó là cách đúng nhất.
    if let Some((exe, args)) = quiet.and_then(|q| split(q, exists)) {
        if name_of(&exe).trim_end_matches(".exe") == "msiexec" {
            return way(name, quiet.unwrap_or_default(), None, exists, peek);
        }
        return if is_nsis(&exe) { nsis(&exe, &args) } else { Way::Quiet { exe, args } };
    }
    let inno = program.strip_prefix("unins").and_then(|r| r.strip_suffix(".exe"));
    if inno.is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit())) {
        let args = format!("{args} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART");
        return Way::Quiet { exe, args: args.trim().into() };
    }
    if program == "update.exe" && args.contains("--uninstall") {
        return Way::Quiet { exe, args: format!("{args} -s") };
    }
    // Chrome và các trình duyệt cùng gốc.
    if program == "setup.exe" && args.contains("--uninstall") && args.contains("--channel")
        || program == "setup.exe" && args.contains("--uninstall") && args.contains("--system-level")
    {
        return Way::Quiet { exe, args: format!("{args} --force-uninstall") };
    }
    if is_nsis(&exe) { nsis(&exe, &args) } else { Way::Ask }
}

/// Những gì Steam để lại cho một game, tính từ thư mục của game. Trống nếu chỗ đó không giống thư viện của Steam: thà
/// không xoá còn hơn xoá nhầm.
pub fn steam_parts(folder: &Path, id: u32, read: &dyn Fn(&Path) -> Option<String>) -> Option<Vec<PathBuf>> {
    let common = folder.parent()?;
    let library = common.parent()?;
    let is = |p: &Path, name: &str| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name));
    if !is(common, "common") || !is(library, "steamapps") {
        return None;
    }
    let sheet = library.join(format!("appmanifest_{id}.acf"));
    let text = read(&sheet)?;
    let line = text.lines().map(str::trim).find_map(|l| l.strip_prefix("\"installdir\""))?;
    if !folder.file_name()?.to_string_lossy().eq_ignore_ascii_case(line.trim().trim_matches('"')) {
        return None;
    }
    let id = id.to_string();
    Some(vec![
        // Tờ khai đi trước: có mất điện giữa chừng thì Steam cũng coi là chưa cài.
        sheet,
        folder.to_owned(),
        library.join("shadercache").join(&id),
        library.join("downloading").join(&id),
        library.join("workshop").join(format!("appworkshop_{id}.acf")),
        library.join("workshop/content").join(&id),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(key: &str, command: &str, quiet: Option<&str>, head: &'static [u8]) -> Way {
        way(key, command, quiet, &|p| p.to_string_lossy().to_lowercase().ends_with(".exe"), &|_| {
            head.to_vec()
        })
    }

    fn quiet(exe: &str, args: &str) -> Way {
        Way::Quiet { exe: exe.into(), args: args.into() }
    }

    const CODE: &str = "{23170F69-40C1-2702-2409-000001000000}";

    #[test]
    fn knows_how_each_packer_goes_quietly() {
        let msi = format!("/x {CODE} /qn /norestart");
        assert_eq!(is("m:x", &format!("MsiExec.exe /I{CODE}"), None, b""), quiet("msiexec.exe", &msi));
        assert_eq!(is(&format!("m:{CODE}"), "msiexec /x", None, b""), quiet("msiexec.exe", &msi));
        assert_eq!(
            is("m:Git_is1", r#""C:\Program Files\Git\unins000.exe""#, None, b""),
            quiet(r"C:\Program Files\Git\unins000.exe", "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART")
        );
        assert_eq!(
            is("m:7", r"C:\Program Files\A B\uninst.exe", None, b"..Nullsoft.NSIS.exehead.."),
            quiet(r"C:\Program Files\A B\uninst.exe", r"/S _?=C:\Program Files\A B")
        );
        assert_eq!(
            is("u:Discord", r#""C:\U\Discord\Update.exe" --uninstall"#, None, b""),
            quiet(r"C:\U\Discord\Update.exe", "--uninstall -s")
        );
        assert_eq!(
            is("m:a", r#""C:\A\u.exe""#, Some(r#""C:\A\u.exe" /allusers /S"#), b"NullsoftInst"),
            quiet(r"C:\A\u.exe", r"/allusers /S _?=C:\A")
        );
        assert_eq!(is("m:a", r#""C:\A\u.exe""#, Some(r#""C:\A\u.exe" -q"#), b""), quiet(r"C:\A\u.exe", "-q"));
        assert_eq!(is("m:Steam App 252490", "steam steam://uninstall/252490", None, b""), Way::Steam(252490));
        assert_eq!(is("m:Riot", r#""C:\Riot\R.exe" --uninstall-product=valorant"#, None, b"MZ"), Way::Ask);
    }

    #[test]
    fn steam_games_go_only_when_the_sheet_agrees() {
        let game = Path::new("D:/SteamLibrary/steamapps/common/Rust");
        let sheet = |_: &Path| {
            Some("\"AppState\"\n{\n\t\"appid\"\t\t\"252490\"\n\t\"installdir\"\t\t\"Rust\"\n}".into())
        };
        let all = steam_parts(game, 252490, &sheet).unwrap();
        assert_eq!(all[0], Path::new("D:/SteamLibrary/steamapps/appmanifest_252490.acf"));
        assert_eq!(all[1], game);
        assert!(steam_parts(Path::new("D:/SteamLibrary/steamapps/common/Khac"), 252490, &sheet).is_none());
        assert!(steam_parts(Path::new("D:/Rust"), 252490, &sheet).is_none());
        assert!(steam_parts(game, 252490, &|_| None).is_none());
    }
}
