//! Lịch: năm cột kiểu cron, theo giờ của máy. Các cách nói quen thuộc (`daily 09:00`) được đổi về cùng dạng đó.

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone, Timelike};
use std::collections::BTreeSet;
use x_agents_lang::t;

#[derive(Clone, Debug, PartialEq)]
pub struct Cron {
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    days: BTreeSet<u32>,
    months: BTreeSet<u32>,
    /// 0 là Chủ nhật.
    weekdays: BTreeSet<u32>,
    /// Cả ngày trong tháng lẫn thứ đều được nêu: khớp một trong hai là đủ, như cron vẫn làm.
    either: bool,
}

const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// `hourly`, `daily 09:00`, `weekdays 9:30`, `weekly mon 09:00`, hoặc năm cột cron. Trả về năm cột cron.
pub fn normal(text: &str) -> Result<String, String> {
    let bad = || {
        t!("\"{text}\" is not a schedule. Use hourly, daily 09:00, weekdays 09:00, weekly mon 09:00, \
             or five cron fields such as \"0 9 * * 1-5\".")
    };
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let time = |text: &str| -> Option<(u32, u32)> {
        let (h, m) = text.split_once(':')?;
        let (h, m) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some((h, m))
    };
    let at = |t: Option<&&str>| t.map_or(Some((9, 0)), |t| time(t)).ok_or_else(bad);
    let cron = match words[..] {
        ["hourly"] => "0 * * * *".to_owned(),
        ["daily", ref rest @ ..] if rest.len() < 2 => {
            let (h, m) = at(rest.first())?;
            format!("{m} {h} * * *")
        }
        ["weekdays", ref rest @ ..] if rest.len() < 2 => {
            let (h, m) = at(rest.first())?;
            format!("{m} {h} * * 1-5")
        }
        ["weekly", day, ref rest @ ..] if rest.len() < 2 => {
            let day = DAYS.iter().position(|d| day.starts_with(d)).ok_or_else(bad)?;
            let (h, m) = at(rest.first())?;
            format!("{m} {h} * * {day}")
        }
        _ => words.join(" "),
    };
    Cron::read(&cron).ok_or_else(bad)?;
    Ok(cron)
}

impl Cron {
    pub fn read(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let [minutes, hours, days, months, weekdays] = parts[..] else { return None };
        let mut week = field(weekdays, 0, 7)?;
        if week.remove(&7) {
            week.insert(0);
        }
        Some(Self {
            minutes: field(minutes, 0, 59)?,
            hours: field(hours, 0, 23)?,
            days: field(days, 1, 31)?,
            months: field(months, 1, 12)?,
            weekdays: week,
            either: !days.starts_with('*') && !weekdays.starts_with('*'),
        })
    }

    fn on(&self, day: NaiveDate) -> bool {
        let (date, week) =
            (self.days.contains(&day.day()), self.weekdays.contains(&day.weekday().num_days_from_sunday()));
        self.months.contains(&day.month()) && if self.either { date || week } else { date && week }
    }

    /// Lần kế tiếp sau giây `after`. `None` với lịch không bao giờ tới, như ngày 31 tháng 2.
    pub fn next(&self, after: u64) -> Option<u64> {
        let from = clock(after)?;
        // 29/2 cách nhau xa nhất là tám năm.
        for ahead in 0..=(366 * 8) {
            let day = from.date_naive().checked_add_days(Days::new(ahead))?;
            if !self.on(day) {
                continue;
            }
            for (hour, minute) in self.hours.iter().flat_map(|h| self.minutes.iter().map(move |m| (*h, *m))) {
                let time = day.and_time(NaiveTime::from_hms_opt(hour, minute, 0)?);
                // Giờ bị nhảy qua lúc đổi giờ mùa hè thì bỏ, như cron.
                let Some(at) = Local.from_local_datetime(&time).earliest() else { continue };
                if at.timestamp() > after as i64 {
                    return Some(at.timestamp() as u64);
                }
            }
        }
        None
    }

    /// Khoảng cách ngắn nhất giữa hai lần, tính bằng phút; để từ chối lịch dày tới mức chỉ tốn tiền.
    pub fn gap(&self) -> u32 {
        let mut all: Vec<u32> = Vec::new();
        for h in &self.hours {
            all.extend(self.minutes.iter().map(|m| h * 60 + m));
        }
        let around = all.first().map_or(1440, |f| 1440 - all[all.len() - 1] + f);
        all.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(1440).min(around)
    }
}

fn field(text: &str, least: u32, most: u32) -> Option<BTreeSet<u32>> {
    let number = |t: &str| t.parse::<u32>().ok().filter(|n| (least..=most).contains(n));
    let mut out = BTreeSet::new();
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (from, to) = match range.split_once('-') {
            _ if range == "*" => (least, most),
            Some((from, to)) => (number(from)?, number(to)?),
            // `5/15` là từ phút 5 trở đi, cứ 15 phút.
            None => (number(range)?, if part.contains('/') { most } else { number(range)? }),
        };
        if from > to {
            return None;
        }
        out.extend((from..=to).step_by(step as usize));
    }
    Some(out)
}

pub fn clock(at: u64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(i64::try_from(at).ok()?, 0).single()
}

/// Một thời điểm người ta gõ: ISO có múi giờ, `2026-12-31 09:00` theo giờ máy, hoặc `45m`, `2h`, `3d` kể từ bây giờ.
pub fn moment(text: &str, now: u64) -> Result<u64, String> {
    let bad = || t!("\"{text}\" is not a time. Use 45m, 2h, 3d, or 2026-12-31T09:00.");
    let text = text.trim();
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return u64::try_from(at.timestamp()).map_err(|_| bad());
    }
    for shape in ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(at) = chrono::NaiveDateTime::parse_from_str(text, shape) {
            let at = Local.from_local_datetime(&at).earliest().ok_or_else(bad)?;
            return u64::try_from(at.timestamp()).map_err(|_| bad());
        }
    }
    let unit = match text.chars().last() {
        Some('m') => 60,
        Some('h') => 3600,
        Some('d') => 86_400,
        _ => return Err(bad()),
    };
    let count: u64 = text[..text.len() - 1].parse().map_err(|_| bad())?;
    Ok(now + count * unit)
}

/// `2026-12-30 09:05`, để viết vào nhật ký và nói với agent.
pub fn stamp(at: u64) -> String {
    clock(at).map_or_else(String::new, |c| c.format("%Y-%m-%d %H:%M").to_string())
}

pub fn day(at: u64) -> String {
    clock(at).map_or_else(String::new, |c| c.format("%Y-%m-%d").to_string())
}

pub fn hour(at: u64) -> u32 {
    clock(at).map_or(0, |c| c.hour())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> u64 {
        moment(text, 0).unwrap()
    }

    #[test]
    fn finds_the_next_time() {
        let next = |cron: &str, after: &str| stamp(Cron::read(cron).unwrap().next(at(after)).unwrap());
        assert_eq!(next("0 9 * * 1-5", "2026-12-30 08:59"), "2026-12-30 09:00");
        assert_eq!(next("0 9 * * 1-5", "2026-12-30 09:00"), "2026-12-31 09:00");
        // Thứ Sáu tới thứ Hai.
        assert_eq!(next("0 9 * * 1-5", "2027-01-01 10:00"), "2027-01-04 09:00");
        assert_eq!(next("*/15 8-10 * * *", "2026-12-30 08:16"), "2026-12-30 08:30");
        assert_eq!(next("0 0 29 2 *", "2026-12-30 08:16"), "2028-02-29 00:00");
        assert_eq!(next("0 8 1 * 0", "2026-12-30 08:16"), "2027-01-01 08:00", "ngày 1 hoặc Chủ nhật");
        assert_eq!(next("0 8 * * 7", "2026-12-30 08:16"), "2027-01-03 08:00");
        assert_eq!(Cron::read("0 0 31 2 *").unwrap().next(0), None);
    }

    #[test]
    fn understands_how_people_say_it() {
        assert_eq!(normal("daily").unwrap(), "0 9 * * *");
        assert_eq!(normal("Weekdays 9:30").unwrap(), "30 9 * * 1-5");
        assert_eq!(normal("weekly Monday 16:00").unwrap(), "0 16 * * 1");
        assert_eq!(normal(" 5/20  *  * * * ").unwrap(), "5/20 * * * *");
        for bad in
            ["", "daily 25:00", "weekly", "60 * * * *", "* * * *", "0 9 * * 5-1", "0 9 * * x", "*/0 * * * *"]
        {
            assert!(normal(bad).is_err(), "{bad}");
        }
        assert_eq!(Cron::read("*/5 * * * *").unwrap().gap(), 5);
        assert_eq!(Cron::read("0 8,12,20 * * *").unwrap().gap(), 240);
        assert_eq!(Cron::read("0 9 * * *").unwrap().gap(), 1440);
        assert_eq!(moment("2h", 100).unwrap(), 7300);
        assert_eq!(moment("1970-01-02T00:00:00Z", 0).unwrap(), 86_400);
        assert!(moment("mai", 0).is_err());
    }
}
