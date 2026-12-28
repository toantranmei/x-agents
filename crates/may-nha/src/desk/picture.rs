//! Hình trong clipboard của Windows (DIB) và PNG.

use super::Res;
use x_agents_lang::t;

const MOST: u64 = 100_000_000;

fn four(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Dời một kênh màu về đúng tám bit.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let most = mask >> mask.trailing_zeros();
    let value = (pixel & mask) >> mask.trailing_zeros();
    (u64::from(value) * 255 / u64::from(most)) as u8
}

/// Chỉ nhận 24 và 32 bit, là những gì chương trình ngày nay chép ra. Bỏ qua độ trong suốt: nhiều chương trình
/// để số 0 ở đó dù hình đặc.
pub fn to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let head = four(dib, 0)? as usize;
    let (width, height) = (four(dib, 4)? as i32, four(dib, 8)? as i32);
    let bits = four(dib, 12)? >> 16;
    let packed = four(dib, 16)?;
    let (w, h) = (usize::try_from(width).ok()?, height.unsigned_abs() as usize);
    if w == 0 || h == 0 || w as u64 * h as u64 > MOST || !matches!(bits, 24 | 32) || !matches!(packed, 0 | 3)
    {
        return None;
    }
    let masks = if packed == 3 {
        [four(dib, 40)?, four(dib, 44)?, four(dib, 48)?]
    } else {
        [0xff_0000, 0xff00, 0xff]
    };
    let colors = four(dib, 32)? as usize * 4;
    // Đầu ngắn thì ba mặt nạ nằm ngay sau nó, không thuộc về nó.
    let from = head + colors + if packed == 3 && head == 40 { 12 } else { 0 };
    let bytes = bits as usize / 8;
    let line = (w * bytes).div_ceil(4) * 4;
    let pixels = dib.get(from..from.checked_add(line * h)?)?;
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        // Chiều cao dương là dòng dưới cùng đứng trước.
        let y = if height > 0 { h - 1 - y } else { y };
        for p in pixels[y * line..][..w * bytes].chunks_exact(bytes) {
            if packed == 0 {
                out.extend([p[2], p[1], p[0]]);
            } else {
                let pixel = u32::from_le_bytes([p[0], p[1], p[2], p.get(3).copied().unwrap_or(0)]);
                out.extend(masks.map(|m| channel(pixel, m)));
            }
        }
    }
    let mut png = Vec::new();
    let mut maker = png::Encoder::new(&mut png, w as u32, h as u32);
    maker.set_color(png::ColorType::Rgb);
    maker.set_compression(png::Compression::Fast);
    maker.write_header().ok()?.write_image_data(&out).ok()?;
    Some(png)
}

pub fn to_dib(png: &[u8]) -> Res<Vec<u8>> {
    let odd = |e: png::DecodingError| t!("The picture could not be read: {e}");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png));
    reader.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = reader.read_info().map_err(odd)?;
    let (w, h) = reader.info().size();
    if u64::from(w) * u64::from(h) > MOST {
        return Err(t!("The picture is too large.").into());
    }
    let mut pixels = vec![0; reader.output_buffer_size().ok_or(t!("The picture is too large."))?];
    let frame = reader.next_frame(&mut pixels).map_err(odd)?;
    let step = frame.color_type.samples();
    let mut out = Vec::with_capacity(40 + w as usize * h as usize * 4);
    let size = w * h * 4;
    for n in [40, w, h, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for line in pixels[..frame.buffer_size()].chunks_exact(frame.line_size).rev() {
        for p in line[..w as usize * step].chunks_exact(step) {
            out.extend(match *p {
                [l] => [l, l, l, 255],
                [l, a] => [l, l, l, a],
                [r, g, b] => [b, g, r, 255],
                [r, g, b, a, ..] => [b, g, r, a],
                [] => [0; 4],
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_there_and_back() {
        // Hai điểm trên, hai điểm dưới; 24 bit nên mỗi dòng có hai byte đệm.
        let mut dib = Vec::new();
        for n in [40u32, 2, 2, 1 | 24 << 16, 0, 16, 0, 0, 0, 0] {
            dib.extend(n.to_le_bytes());
        }
        dib.extend([7, 8, 9, 10, 11, 12, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0]);
        let png = to_png(&dib).unwrap();
        let back = to_dib(&png).unwrap();
        assert_eq!(&back[40..], [7, 8, 9, 255, 10, 11, 12, 255, 1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(to_png(&back).unwrap(), png);
        // Cắt cụt hay khai láo thì từ chối, không đọc bừa.
        assert!(to_png(&dib[..50]).is_none() && to_png(&[]).is_none());
        dib[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(to_png(&dib).is_none() && to_dib(b"la la").is_err());
    }

    #[test]
    fn odd_masks_become_plain_colors() {
        assert_eq!(channel(0xf800, 0xf800), 255);
        assert_eq!(channel(0x12_3456, 0xff00), 0x34);
        assert_eq!(channel(5, 0), 0);
    }
}
