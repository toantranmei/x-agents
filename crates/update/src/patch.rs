//! Miếng vá: từ file cũ và một ít dữ liệu, dựng lại đúng từng byte của file mới.

use crate::{Res, digest, fail};
use std::io::{Cursor, Read};
use x_agents_lang::t;

/// Chỉ đọc tới đúng cỡ đã khai, để dữ liệu hỏng không làm đầy bộ nhớ.
fn exactly(from: impl Read, size: u64, sha256: &str) -> Res<Vec<u8>> {
    let mut out = Vec::with_capacity(usize::try_from(size).map_err(fail)?);
    from.take(size + 1).read_to_end(&mut out).map_err(fail)?;
    if out.len() as u64 != size || digest(&out) != sha256 {
        return Err(t!("The downloaded data does not match the manifest.").into());
    }
    Ok(out)
}

pub fn unpack(packed: &[u8], size: u64, sha256: &str) -> Res<Vec<u8>> {
    exactly(zstd::Decoder::new(packed).map_err(fail)?, size, sha256)
}

/// Mở khối nén, không quá `most` byte. Người gọi đã đối chiếu dấu của khối.
#[cfg(feature = "net")]
pub fn open(packed: &[u8], most: u64) -> Res<Vec<u8>> {
    let mut out = Vec::new();
    zstd::Decoder::new(packed).map_err(fail)?.take(most + 1).read_to_end(&mut out).map_err(fail)?;
    if out.len() as u64 > most { Err(t!("The package is larger than allowed.").into()) } else { Ok(out) }
}

pub fn apply(old: &[u8], patch: &[u8], size: u64, sha256: &str) -> Res<Vec<u8>> {
    let patch = zstd::Decoder::new(patch).map_err(fail)?;
    exactly(bipatch::Reader::new(patch, Cursor::new(old)).map_err(fail)?, size, sha256)
}

#[cfg(feature = "pack")]
fn squeeze(bytes: &[u8]) -> Res<Vec<u8>> {
    let mut encoder = zstd::Encoder::new(Vec::new(), 19).map_err(fail)?;
    // Nhìn lại cả file thay vì vài MB gần nhất.
    encoder.window_log(26).map_err(fail)?;
    encoder.set_pledged_src_size(Some(bytes.len() as u64)).map_err(fail)?;
    std::io::Write::write_all(&mut encoder, bytes).map_err(fail)?;
    encoder.finish().map_err(fail)
}

#[cfg(feature = "pack")]
pub fn pack(bytes: &[u8]) -> Res<Vec<u8>> {
    squeeze(bytes)
}

#[cfg(feature = "pack")]
pub fn make(old: &[u8], new: &[u8]) -> Res<Vec<u8>> {
    let mut patch = Vec::new();
    bidiff::simple_diff(old, new, &mut patch).map_err(fail)?;
    squeeze(&patch)
}

#[cfg(all(test, feature = "pack"))]
mod tests {
    use super::*;

    #[test]
    fn a_patch_rebuilds_the_exact_file() {
        let old: Vec<u8> =
            (0..200_000u32).flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
        let mut new = old.clone();
        new.splice(1000..1010, *b"mot doan moi dai hon");
        new[500_000] ^= 0xff;
        let (patch, whole) = (make(&old, &new).unwrap(), pack(&new).unwrap());
        assert!(patch.len() * 50 < whole.len(), "patch {} against {}", patch.len(), whole.len());
        let (size, sum) = (new.len() as u64, digest(&new));
        assert_eq!(apply(&old, &patch, size, &sum).unwrap(), new);
        assert_eq!(unpack(&whole, size, &sum).unwrap(), new);
        // Vá nhầm file, hoặc file tải dở, thì phải báo chứ không được ghi ra rác.
        assert!(apply(&old[1..], &patch, size, &sum).is_err());
        assert!(unpack(&whole[..whole.len() / 2], size, &sum).is_err());
    }
}
