//! Tự dọn theo lịch. Chỉ đụng tới những thứ mà trang Ổ đĩa vẫn chọn sẵn, và còn dè dặt hơn: không đóng app nào,
//! không hỏi mật khẩu, và kho tải về của công cụ lập trình chỉ dọn khi ổ sắp đầy, vì xoá nó mỗi tuần thì lần cài nào
//! cũng phải tải lại.

use super::*;
use x_agents_lang::t;

/// Lịch dọn của máy này, và lần dọn gần nhất.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tidy {
    /// Mấy ngày một lần; 0 là tắt.
    pub days: u32,
    /// Lúc bật, hoặc lúc dọn xong lần gần nhất: lịch tính từ đây.
    pub since: u64,
    /// Lần dọn gần nhất: lúc nào, lấy lại bao nhiêu, mấy mục.
    pub last: Option<(u64, u64, u32)>,
}

impl Tidy {
    pub fn next(&self) -> Option<u64> {
        (self.days > 0).then(|| self.since + u64::from(self.days) * 86400)
    }

    pub fn is_due(&self, now: u64) -> bool {
        self.next().is_some_and(|at| at <= now)
    }
}

/// Những gì được tự dọn: tên, các đường dẫn, và nặng bao nhiêu.
fn chosen(finds: &Finds, low: bool, now: u64) -> Vec<(String, Vec<PathBuf>, u64)> {
    let junk = finds.junk.iter().filter(|j| j.is_ready() && (low || j.group != Group::Tools));
    let junk = junk.map(|j| (j.name.clone(), j.paths.clone(), j.bytes));
    let light = finds.light.iter().filter(|l| l.is_idle(now));
    junk.chain(light.map(|l| (l.path.display().to_string(), vec![l.path.clone()], l.bytes))).collect()
}

impl Disks {
    /// Quét rồi dọn ngay. Trả về số byte lấy lại, số mục, và danh sách để ghi sổ.
    pub fn tidy(home: PathBuf, held: impl Fn() -> Held) -> Res<(u64, u32, Vec<String>)> {
        let disks = Self::new(home);
        disks.scan(Some(user()), held().terms)?;
        let start = Instant::now();
        while disks.look(None).busy {
            if start.elapsed() > Duration::from_secs(1800) {
                disks.close();
                return Err(t!("the scan took too long").into());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let low = os::volume(&user()).is_some_and(|v| v.is_low());
        let (mut bytes, mut count, mut log) = (0, 0, Vec::new());
        for (name, paths, size) in chosen(&disks.finds(), low, crate::status::now()) {
            // Trong lúc quét, app có thể đã được mở lên.
            let apps = running::list();
            if disks.junk_of(&paths[0]).is_some_and(|j| junk::holder(&j.path, &apps).is_some()) {
                continue;
            }
            let all = paths.len();
            let left = disks.remove(paths, How::Clean, &held()).len();
            if left < all {
                bytes += size * (all - left) as u64 / all as u64;
                count += 1;
                log.push(format!("{size:>14}  {name}"));
            }
        }
        disks.close();
        Ok((bytes, count, log))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_what_nobody_will_miss() {
        let junk = |group, note: Option<&str>, open: Option<&str>| Junk {
            group,
            name: format!("{group:?}"),
            path: "/a".into(),
            paths: vec!["/a".into()],
            bytes: 1,
            touched: 0,
            note: note.map(Into::into),
            kept: None,
            open: open.map(Into::into),
        };
        let now = 100 * 86400;
        let light = |touched, kept: Option<&str>| Light {
            path: "/d/node_modules".into(),
            repo: "/d".into(),
            kind: known::Kind::Library,
            bytes: 1,
            touched,
            kept: kept.map(Into::into),
        };
        let finds = Finds {
            junk: vec![
                junk(Group::Apps, None, None),
                junk(Group::Apps, Some("mất nhạc"), None),
                junk(Group::Apps, None, Some("Slack")),
                junk(Group::Logs, None, None),
                junk(Group::Tools, None, None),
                junk(Group::Trash, None, None),
                junk(Group::Models, None, None),
                junk(Group::System, None, None),
            ],
            light: vec![light(now - 86400, None), light(0, None), light(0, Some("open"))],
            big: vec![],
        };
        let names = |low| chosen(&finds, low, now).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(names(false), ["Apps", "Logs", "/d/node_modules"]);
        assert_eq!(names(true), ["Apps", "Logs", "Tools", "/d/node_modules"]);
    }

    #[test]
    fn waits_a_whole_turn_after_being_switched_on() {
        let tidy = Tidy { days: 7, since: 1000, last: None };
        assert!(!tidy.is_due(1000 + 6 * 86400) && tidy.is_due(1000 + 7 * 86400));
        assert!(!Tidy { days: 0, ..tidy }.is_due(u64::MAX));
    }
}
