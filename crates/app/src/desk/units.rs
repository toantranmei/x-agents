//! Cắt một hình H.264 thành từng phần. Mỗi phần mở đầu bằng 00 00 01 hoặc 00 00 00 01.

/// Loại của một phần.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn kind(unit: &[u8]) -> u8 {
    unit.first().map_or(0, |b| b & 31)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn split(bytes: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if bytes[i..i + 3] == [0, 0, 1] {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([bytes.len()]);
    let cut = starts.iter().zip(ends).map(|(&from, to)| {
        // Số 0 ở cuối là của dấu mở đầu bốn byte phía sau; một phần không bao giờ tự kết thúc bằng 0.
        let unit = &bytes[from + 3..to];
        &unit[..unit.iter().rposition(|b| *b != 0).map_or(0, |last| last + 1)]
    });
    cut.filter(|unit| !unit.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_at_both_kinds_of_mark() {
        let bytes = [0, 0, 0, 1, 0x67, 9, 0, 0, 0, 1, 0x68, 7, 0, 0, 1, 0x65, 1, 0, 0, 3, 2];
        let units = split(&bytes);
        assert_eq!(units, [&[0x67, 9][..], &[0x68, 7], &[0x65, 1, 0, 0, 3, 2]]);
        assert_eq!(units.iter().map(|u| kind(u)).collect::<Vec<_>>(), [7, 8, 5]);
        assert!(split(&[]).is_empty() && split(&[0, 0, 1]).is_empty() && split(&[1, 2, 3]).is_empty());
    }
}
