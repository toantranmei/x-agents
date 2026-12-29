//! Đọc ảnh Sixel: mỗi ký tự là sáu điểm ảnh xếp dọc.

/// Ảnh rộng hoặc cao quá mức này thì cắt bớt.
const MOST: usize = 8192;

/// Trả về bề rộng, chiều cao và điểm ảnh RGBA.
pub fn decode(body: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let start = body.iter().position(|b| *b == b'q')? + 1;
    let data = &body[start..];
    let mut colors = [[0u8; 3]; 256];
    for (i, slot) in colors.iter_mut().enumerate().take(16) {
        let on = |bit: usize| if i & bit > 0 { if i > 7 { 255 } else { 180 } } else { 0 };
        *slot = [on(1), on(2), on(4)];
    }
    let mut lines: Vec<Vec<[u8; 4]>> = Vec::new();
    let (mut x, mut y, mut color, mut wide, mut asked) = (0, 0, 0usize, 0usize, (0, 0));
    let mut at = 0;
    // Các số cách nhau bằng `;`, bắt đầu từ `at`.
    let numbers = |at: &mut usize| {
        let mut all = vec![0usize];
        while let Some(b) = data.get(*at) {
            match b {
                b'0'..=b'9' => {
                    let last = all.last_mut().expect("never empty");
                    *last = (*last * 10 + usize::from(b - b'0')).min(1 << 20);
                }
                b';' => all.push(0),
                _ => break,
            }
            *at += 1;
        }
        all
    };
    while let Some(&b) = data.get(at) {
        at += 1;
        let (b, times) = match b {
            b'!' => {
                let times = numbers(&mut at)[0].clamp(1, MOST);
                let Some(&b) = data.get(at) else { break };
                at += 1;
                (b, times)
            }
            b => (b, 1),
        };
        match b {
            b'"' => {
                let n = numbers(&mut at);
                asked = (*n.get(2).unwrap_or(&0), *n.get(3).unwrap_or(&0));
            }
            b'#' => {
                let n = numbers(&mut at);
                color = n[0] % 256;
                if let [_, kind, a, b, c] = n[..] {
                    let part = |v: usize| (v.min(100) * 255 / 100) as u8;
                    colors[color] = if kind == 1 { from_hls(a, b, c) } else { [part(a), part(b), part(c)] };
                }
            }
            b'$' => x = 0,
            b'-' => (x, y) = (0, y + 6),
            b'?'..=b'~' => {
                let bits = b - b'?';
                let to = (x + times).min(MOST);
                for row in (0..6).filter(|r| bits & (1 << r) > 0 && y + r < MOST) {
                    if lines.len() <= y + row {
                        lines.resize(y + row + 1, Vec::new());
                    }
                    let line = &mut lines[y + row];
                    if line.len() < to {
                        line.resize(to, [0; 4]);
                    }
                    let [r, g, b] = colors[color];
                    line[x.min(to)..to].fill([r, g, b, 255]);
                }
                x = to;
                wide = wide.max(x);
            }
            _ => {}
        }
    }
    let (width, height) = (wide.max(asked.0).min(MOST), lines.len().max(asked.1).min(MOST));
    if width == 0 || height == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let line = lines.get(y).map_or(&[][..], Vec::as_slice);
        out.extend(line.iter().take(width).flatten());
        out.resize((y + 1) * width * 4, 0);
    }
    Some((width as u32, height as u32, out))
}

/// Sixel đặt màu xanh dương ở 0 độ.
fn from_hls(h: usize, l: usize, s: usize) -> [u8; 3] {
    let (h, l, s) = (((h + 240) % 360) as f32 / 60., l.min(100) as f32 / 100., s.min(100) as f32 / 100.);
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - (h % 2. - 1.).abs());
    let (r, g, b) = match h as u8 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    [r, g, b].map(|v| ((v + l - c / 2.) * 255.).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_stripes() {
        // Hai cột đỏ cao 6, rồi hàng sau ba cột xanh cao 1.
        let (w, h, px) = decode(b"0;1q#1;2;100;0;0!2~-#2;2;0;0;100!3@").unwrap();
        assert_eq!((w, h), (3, 7));
        assert_eq!(px[..4], [255, 0, 0, 255]);
        assert_eq!(px[8..12], [0, 0, 0, 0]);
        assert_eq!(px[6 * 3 * 4..][..4], [0, 0, 255, 255]);
        assert_eq!(decode(b"q"), None);
        assert_eq!(from_hls(120, 50, 100), [255, 0, 0]);
    }
}
