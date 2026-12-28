//! Mã ghép máy: `7KX4P-9QTM2`.
//!
//! Mã sinh ra một khoá tạm và một bí mật chung. Máy cho nối mở cửa bằng khoá tạm; ai có mã thì tính ra được
//! khoá công khai của nó nên tìm thấy cửa, rồi dùng bí mật chung để chứng minh mình có mã. Nhờ vậy mã không
//! bao giờ đi qua mạng, và không cần máy chủ riêng nào để đổi mã lấy địa chỉ.

use crate::Res;
use iroh::{EndpointId, SecretKey};
use ring::rand::SecureRandom;
use ring::{hmac, pbkdf2};
use std::num::NonZeroU32;
use x_agents_lang::t;

/// Bỏ I, L, O, U để không đọc nhầm.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 10;
/// Mỗi lần đoán phải tính chừng này vòng: dò hết 50 bit là không thể trong mười phút.
const ROUNDS: NonZeroU32 = NonZeroU32::new(400_000).unwrap();

pub(crate) fn new() -> Res<String> {
    let mut bytes = [0u8; LENGTH];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| t!("The machine could not produce random numbers"))?;
    Ok(bytes.iter().map(|b| char::from(LETTERS[usize::from(b % 32)])).collect())
}

/// Chia đôi cho dễ đọc.
pub(crate) fn pretty(code: &str) -> String {
    let (a, b) = code.split_at(code.len() / 2);
    format!("{a}-{b}")
}

/// Mã người dùng gõ hoặc dán, viết lại cho chuẩn. `None` khi chưa đủ hoặc có chữ lạ.
pub fn tidy(typed: &str) -> Option<String> {
    let mut out = String::new();
    for c in typed.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | '—')) {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !LETTERS.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == LENGTH).then_some(out)
}

pub(crate) struct Secret {
    pub door: SecretKey,
    shared: hmac::Key,
}

impl Secret {
    pub fn of(code: &str) -> Self {
        let mut bytes = [0u8; 64];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, b"x-agents/ghep/1", code.as_bytes(), &mut bytes);
        let (door, shared) = bytes.split_at(32);
        let mut key = [0u8; 32];
        key.copy_from_slice(door);
        Self { door: SecretKey::from_bytes(&key), shared: hmac::Key::new(hmac::HMAC_SHA256, shared) }
    }

    /// Lời chứng minh gắn với đúng máy đang nối, nên chép lại dùng ở máy khác không được.
    pub fn prove(&self, guest: EndpointId) -> Vec<u8> {
        hmac::sign(&self.shared, guest.as_bytes()).as_ref().to_vec()
    }

    pub fn check(&self, guest: EndpointId, proof: &[u8]) -> bool {
        hmac::verify(&self.shared, guest.as_bytes(), proof).is_ok()
    }
}
