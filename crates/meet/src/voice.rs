//! Nén và giải nén tiếng bằng Opus: 48 kHz, hai kênh, mỗi gói 10 ms.

use crate::Res;
use unsafe_libopus::*;
use x_agents_lang::t;

/// Số mẫu mỗi kênh trong một gói.
pub const SAMPLES: usize = 480;
/// Hai kênh xen kẽ nhau.
pub const BLOCK: usize = SAMPLES * 2;

const RATE: i32 = 48_000;
/// Đủ hay cho nhạc, và chỉ bằng một phần trăm băng thông của hình.
const BITS: i32 = 128_000;

pub struct Voice(*mut OpusEncoder);

// SAFETY: bộ nén không gắn với luồng nào, và chỉ dùng qua `&mut`.
unsafe impl Send for Voice {}

impl Voice {
    pub fn new() -> Res<Self> {
        let mut error = 0;
        // SAFETY: `error` sống qua lời gọi; con trỏ trả về được thả đúng một lần trong `drop`.
        let made =
            unsafe { opus_encoder_create(RATE, 2, OPUS_APPLICATION_RESTRICTED_LOWDELAY, &raw mut error) };
        if made.is_null() || error != OPUS_OK {
            return Err(t!("Could not open the audio encoder: {error}"));
        }
        // SAFETY: vừa tạo xong.
        unsafe { opus_encoder_ctl!(made, OPUS_SET_BITRATE_REQUEST, BITS) };
        Ok(Self(made))
    }

    pub fn pack(&mut self, block: &[f32; BLOCK]) -> Option<Vec<u8>> {
        let mut out = vec![0; 1000];
        // SAFETY: hai vùng nhớ đúng cỡ đã khai.
        let length = unsafe {
            opus_encode_float(self.0, block.as_ptr(), SAMPLES as i32, out.as_mut_ptr(), out.len() as i32)
        };
        out.truncate(usize::try_from(length).ok().filter(|n| *n > 0)?);
        Some(out)
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        // SAFETY: tạo trong `new`, thả đúng một lần.
        unsafe { opus_encoder_destroy(self.0) };
    }
}

pub struct Listen(*mut OpusDecoder);

// SAFETY: như `Voice`.
unsafe impl Send for Listen {}

impl Listen {
    pub fn new() -> Res<Self> {
        let mut error = 0;
        // SAFETY: như `Voice::new`.
        let made = unsafe { opus_decoder_create(RATE, 2, &raw mut error) };
        if made.is_null() || error != OPUS_OK {
            return Err(t!("Could not open the audio decoder: {error}"));
        }
        Ok(Self(made))
    }

    /// `None` là gói bị mất: đoán phần đó cho đỡ nghe tiếng lách tách.
    pub fn unpack(&mut self, packet: Option<&[u8]>) -> Option<[f32; BLOCK]> {
        let mut out = [0.; BLOCK];
        let (data, length) = packet.map_or((std::ptr::null(), 0), |p| (p.as_ptr(), p.len() as i32));
        // SAFETY: hai vùng nhớ đúng cỡ đã khai; con trỏ rỗng là cách báo gói bị mất.
        let got =
            unsafe { opus_decode_float(&mut *self.0, data, length, out.as_mut_ptr(), SAMPLES as i32, 0) };
        (got == SAMPLES as i32).then_some(out)
    }
}

impl Drop for Listen {
    fn drop(&mut self) {
        // SAFETY: tạo trong `new`, thả đúng một lần.
        unsafe { opus_decoder_destroy(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_comes_out_the_other_side() {
        let (mut voice, mut listen) = (Voice::new().unwrap(), Listen::new().unwrap());
        let mut heard = Vec::new();
        for n in 0..50 {
            let block = std::array::from_fn(|i| {
                ((n * SAMPLES + i / 2) as f32 * 440. * std::f32::consts::TAU / 48_000.).sin() * 0.5
            });
            let packet = voice.pack(&block).unwrap();
            assert!(packet.len() < 400);
            // Gói 20 bị mất: vẫn phải ra đủ mẫu.
            let packet = (n != 20).then_some(&packet[..]);
            heard.extend(listen.unpack(packet).unwrap());
        }
        let power = heard[9600..].iter().map(|s| s * s).sum::<f32>() / (heard.len() - 9600) as f32;
        assert!((0.1..0.15).contains(&power), "{power}");
    }
}
