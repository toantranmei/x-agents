//! CSV và TSV thành bảng.

/// Dấu ngăn cột của file này: dấu nào chia mấy dòng đầu thành số cột đều nhau và nhiều nhất.
pub fn separator(text: &str, tabs: bool) -> char {
    if tabs {
        return '\t';
    }
    let score = |by: char| {
        let head = rows(text, by, 6);
        let first = head.first().map_or(0, Vec::len);
        let even = head.iter().filter(|r| r.len() == first).count();
        if first > 1 { even * 100 + first } else { 0 }
    };
    // Dấu phẩy đứng cuối: hoà nhau thì nó thắng.
    [';', '|', '\t', ','].into_iter().max_by_key(|by| score(*by)).unwrap_or(',')
}

/// Tách thành từng dòng, nhiều nhất `most` dòng. Ô có ngoặc kép thì bên trong được xuống dòng và chứa dấu ngăn.
pub fn rows(text: &str, by: char, most: usize) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut out, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut chars) = (false, text.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if quoted => cell.push(c),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                // Dòng trống thì không phải một dòng của bảng.
                let line = std::mem::take(&mut row);
                if line.len() > 1 || !line[0].is_empty() {
                    out.push(line);
                }
                if out.len() == most {
                    return out;
                }
            }
            c if c == by => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        out.push(row);
    }
    out
}

/// Cột này toàn số, nên canh phải cho dễ so.
pub fn is_number(text: &str) -> bool {
    let bare = text.trim().trim_start_matches(['-', '+', '$', '€']).trim_end_matches(['%', '₫', 'đ']);
    bare.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && bare.chars().all(|c| c.is_ascii_digit() || ".,_ eE-+".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_spreadsheets_write() {
        let text = "\u{feff}tên,giá\r\n\"Phở, bò\",\"5\"\"0\"\r\n\r\n\"hai\ndòng\",\r\ncuối";
        let all = rows(text, ',', usize::MAX);
        assert_eq!(all[0], ["tên", "giá"]);
        assert_eq!(all[1], ["Phở, bò", "5\"0"]);
        assert_eq!(all[2], ["hai\ndòng", ""]);
        assert_eq!(all[3], ["cuối"]);
        assert_eq!(all.len(), 4);
        assert_eq!(rows(text, ',', 2).len(), 2);
        assert!(rows("", ',', 9).is_empty());
    }

    #[test]
    fn finds_the_separator() {
        assert_eq!(separator("a,b\n1,2", false), ',');
        assert_eq!(separator("tên;giá\nphở;50,5\nbún;40,0", false), ';');
        assert_eq!(separator("a\tb\n1\t2", false), '\t');
        assert_eq!(separator("chỉ một cột", false), ',');
        assert_eq!(separator("a,b", true), '\t');
    }

    #[test]
    fn knows_numbers() {
        assert!(["12", "-3.5", "1,200", "45%", "$9", "1e9", ".5"].into_iter().all(is_number));
        assert!(["", "abc", "12a", "-"].into_iter().all(|t| !is_number(t)));
    }
}
