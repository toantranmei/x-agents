//! Bảng tính thành chữ, từng trang tính một. App tự vẽ bảng nên cuộn mượt cả khi có hàng trăm nghìn dòng.

use crate::Trouble;
use calamine::{Data, ExcelDateTime, Reader, open_workbook_auto_from_rs};
use serde::Serialize;
use std::io::Cursor;

/// Số ô nhiều nhất của cả file. Quá nữa thì cắt và nói là đã cắt.
const MOST_CELLS: usize = 4_000_000;
const MOST_COLUMNS: usize = 2_000;

#[derive(Debug, PartialEq, Serialize)]
pub struct Sheet {
    pub name: String,
    /// Tính từ ô A1. Ô trống cuối dòng thì bỏ.
    pub rows: Vec<Vec<String>>,
    /// Còn phần chưa đưa ra.
    pub cut: bool,
}

pub fn read(end: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Trouble> {
    let sheets = open(bytes).map_err(|why| match why.to_lowercase().contains("password") {
        true => Trouble::Locked,
        false => Trouble::Other(format!("{end}: {why}")),
    })?;
    serde_json::to_vec(&sheets).map_err(|e| Trouble::Other(e.to_string()))
}

fn open(bytes: Vec<u8>) -> Result<Vec<Sheet>, String> {
    let mut book = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut left = MOST_CELLS;
    let mut out = Vec::new();
    for name in book.sheet_names().to_owned() {
        // Trang chỉ có biểu đồ thì không có ô nào để đọc.
        let Ok(cells) = book.worksheet_range(&name) else { continue };
        let formulas = book.worksheet_formula(&name).ok();
        let (mut rows, mut cut) = (Vec::new(), false);
        if let (Some((top, side)), Some((_, last))) = (cells.start(), cells.end()) {
            cut = last as usize >= MOST_COLUMNS;
            rows.resize(top as usize, Vec::new());
            for (at, line) in cells.rows().enumerate() {
                let mut row = vec![String::new(); side as usize];
                for (column, cell) in line.iter().enumerate().take(MOST_COLUMNS.saturating_sub(side as usize))
                {
                    // File do chương trình khác viết ra thường có công thức mà chưa có kết quả.
                    let raw = || {
                        let place = (top + at as u32, side + column as u32);
                        let found = formulas.as_ref()?.get_value(place)?;
                        (!found.is_empty()).then(|| format!("={found}"))
                    };
                    row.push(match cell {
                        Data::Empty => raw().unwrap_or_default(),
                        cell => words(cell),
                    });
                }
                while row.last().is_some_and(String::is_empty) {
                    row.pop();
                }
                if row.len() > left {
                    cut = true;
                    break;
                }
                left -= row.len();
                rows.push(row);
            }
        }
        out.push(Sheet { name, rows, cut });
    }
    if out.is_empty() { Err("the workbook has no sheets with cells".into()) } else { Ok(out) }
}

fn words(cell: &Data) -> String {
    match cell {
        Data::DateTime(at) => date(at),
        Data::DateTimeIso(text) => text.trim_end_matches("T00:00:00").replacen('T', " ", 1),
        Data::Float(n) => number(*n),
        Data::Bool(yes) => if *yes { "TRUE" } else { "FALSE" }.into(),
        other => other.to_string(),
    }
}

/// 0,1 + 0,2 phải ra 0,3 như Excel hiện, không phải 0,30000000000000004.
fn number(n: f64) -> String {
    let short: f64 = format!("{n:.14e}").parse().unwrap_or(n);
    short.to_string()
}

fn date(at: &ExcelDateTime) -> String {
    let two = |n: u32| format!("{n:02}");
    if at.is_duration() {
        let all = (at.as_f64() * 86400.).round() as u64;
        return format!("{}:{:02}:{:02}", all / 3600, all / 60 % 60, all % 60);
    }
    let (year, month, day, hour, minute, second, _) = at.to_ymd_hms_milli();
    let (year, month, day) = (u32::from(year), u32::from(month), u32::from(day));
    let (hour, minute, second) = (u32::from(hour), u32::from(minute), u32::from(second));
    let time = match second {
        0 => format!("{}:{}", two(hour), two(minute)),
        _ => format!("{}:{}:{}", two(hour), two(minute), two(second)),
    };
    // Ô chỉ có giờ thì phần ngày là số 0.
    if at.as_f64() < 1. {
        return time;
    }
    let day = format!("{year}-{}-{}", two(month), two(day));
    if hour + minute + second == 0 { day } else { format!("{day} {time}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_sheet_from_its_first_cell() {
        let sheets = open(include_bytes!("../samples/a.xlsx").to_vec()).unwrap();
        assert_eq!(sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Doanh thu", "Ngày"]);
        let first = &sheets[0].rows;
        assert_eq!(first[0], Vec::<String>::new(), "dòng 1 trống nên bảng vẫn bắt đầu từ dòng 1");
        assert_eq!(first[1], ["", "Tháng", "Tiền"]);
        assert_eq!(first[2], ["", "Tháng 1", "1500000"]);
        assert_eq!(first[3], ["", "Tổng", "=SUM(C3:C3)"]);
        assert_eq!(sheets[1].rows[0], ["2024-01-31", "2024-02-01 08:30", "09:05", "0.3", "TRUE"]);
        assert!(!sheets[0].cut);
    }
}
