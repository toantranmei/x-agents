//! Lời hai máy nói với nhau, từng byte một.

use super::goods::Offer;
use crate::{Res, fail};
use bytes::Bytes;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use x_agents_lang::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

const BUTTONS: [Button; 5] = [Button::Left, Button::Right, Button::Middle, Button::Back, Button::Forward];

/// Toạ độ chạy từ 0 tới 65535 theo mỗi chiều của màn hình, không phụ thuộc cỡ hình đang xem.
pub type Spot = (u16, u16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Move(Spot),
    Button {
        which: Button,
        down: bool,
        at: Spot,
    },
    /// 120 là một nấc bánh xe; dương là sang phải và lên trên.
    Wheel {
        x: i16,
        y: i16,
    },
    /// Mã phím ảo của Windows.
    Key {
        code: u16,
        down: bool,
    },
}

/// Điều máy đi xem gửi cho máy nhà.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Say {
    /// Số thứ tự để bỏ vị trí cũ tới trễ.
    Input(u32, Input),
    /// Đã hiện hình số này.
    Seen(u32),
    /// Cần một hình trọn vẹn, vì không giải nén tiếp được.
    Whole,
    /// Vẫn còn đây.
    Here,
    /// Hình số này đã tới đủ, chưa giải nén.
    Came(u32),
    /// Cách người xem muốn xem, gửi lúc vừa nối và mỗi lần đổi.
    Want(Wants),
    /// Hình số này còn thiếu mấy mảnh, gửi lại.
    Miss(u32, Vec<u16>),
    /// Chữ vừa chép bên này.
    Text(String),
    /// Ctrl+Alt+Del: Windows không nhận tổ hợp này như phím thường.
    Secure,
}

/// Ưu tiên gì khi mạng có hạn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Quality {
    #[default]
    Auto,
    /// Hình nhỏ hơn và nhẹ hơn, để tới sớm.
    Smooth,
    /// Rõ từng chữ, tốn băng thông.
    Sharp,
    /// Dành cho 4G tính tiền theo dung lượng.
    Saver,
}

impl Quality {
    /// Nhiều nhất bao nhiêu bit mỗi giây.
    pub fn most(self) -> u32 {
        match self {
            Self::Auto => 40_000_000,
            Self::Smooth => 15_000_000,
            Self::Sharp => 80_000_000,
            Self::Saver => 3_000_000,
        }
    }

    /// Hình gửi đi rộng nhất chừng này điểm ảnh.
    pub fn widest(self) -> u32 {
        match self {
            Self::Auto => 2560,
            Self::Smooth => 1920,
            Self::Sharp => 3840,
            Self::Saver => 1600,
        }
    }

    /// Hai hình cách nhau ít nhất chừng này.
    pub fn gap(self) -> Duration {
        Duration::from_millis(if self == Self::Saver { 33 } else { 0 })
    }
}

/// Cách người xem muốn xem.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wants {
    /// Màn hình thứ mấy; `None` là màn hình chính.
    pub display: Option<usize>,
    /// Đổi màn hình bên kia về cỡ gần cỡ này nhất. `None` là để nguyên.
    pub size: Option<(u32, u32)>,
    pub quality: Quality,
    /// Tắt loa bên kia trong lúc điều khiển.
    pub quiet: bool,
    /// Khoá máy bên kia khi thôi xem.
    pub lock: bool,
    /// Muốn nhận những gì được chép bên kia.
    pub copies: bool,
}

/// Chữ chép dài hơn mức này thì không gửi sang.
pub(crate) const LONGEST_TEXT: usize = 1024 * 1024;

/// Phần thân của một lời có dài cố định không.
enum Size {
    Fixed(usize),
    /// Bốn byte ghi độ dài đứng trước.
    Free,
}

impl Say {
    pub fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        let free = |out: &mut Vec<u8>, tag: u8, length: usize| {
            out.push(tag);
            out.extend((length as u32).to_le_bytes());
        };
        match self {
            Say::Input(n, input) => {
                let tag = match input {
                    Input::Move(_) => 1,
                    Input::Button { .. } => 2,
                    Input::Wheel { .. } => 3,
                    Input::Key { .. } => 4,
                };
                out.push(tag);
                out.extend(n.to_le_bytes());
                match *input {
                    Input::Move((x, y)) => out.extend(pair(x, y)),
                    Input::Button { which, down, at } => {
                        out.extend(pair(at.0, at.1));
                        out.extend([which as u8, down.into()]);
                    }
                    Input::Wheel { x, y } => out.extend(pair(x as u16, y as u16)),
                    Input::Key { code, down } => {
                        out.extend(code.to_le_bytes());
                        out.push(down.into());
                    }
                }
            }
            Say::Seen(n) => {
                out.push(5);
                out.extend(n.to_le_bytes());
            }
            Say::Whole => out.push(6),
            Say::Here => out.push(7),
            Say::Came(n) => {
                out.push(8);
                out.extend(n.to_le_bytes());
            }
            Say::Want(wants) => {
                let body = serde_json::to_vec(wants).unwrap_or_default();
                free(&mut out, 9, body.len());
                out.extend(body);
            }
            Say::Secure => out.push(12),
            Say::Miss(n, parts) => {
                free(&mut out, 10, 4 + parts.len() * 2);
                out.extend(n.to_le_bytes());
                out.extend(parts.iter().flat_map(|p| p.to_le_bytes()));
            }
            Say::Text(text) => {
                free(&mut out, 11, text.len());
                out.extend(text.as_bytes());
            }
        }
        out
    }

    fn size(tag: u8) -> Option<Size> {
        Some(Size::Fixed(match tag {
            1 | 3 => 8,
            2 => 10,
            4 => 7,
            5 | 8 => 4,
            6 | 7 | 12 => 0,
            9..=11 => return Some(Size::Free),
            _ => return None,
        }))
    }

    pub fn unpack(bytes: &[u8]) -> Option<Say> {
        let (&tag, rest) = bytes.split_first()?;
        match Self::size(tag)? {
            Size::Fixed(length) => (rest.len() == length).then(|| Self::body(tag, rest))?,
            Size::Free => {
                let (length, rest) = rest.split_at_checked(4)?;
                (rest.len() == number(length) as usize).then(|| Self::body(tag, rest))?
            }
        }
    }

    fn body(tag: u8, rest: &[u8]) -> Option<Say> {
        let two = |bytes: &[u8], at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        Some(match tag {
            1..=4 => {
                let (n, rest) = rest.split_at(4);
                let input = match tag {
                    1 => Input::Move((two(rest, 0), two(rest, 2))),
                    2 => Input::Button {
                        which: *BUTTONS.get(usize::from(rest[4]))?,
                        down: rest[5] != 0,
                        at: (two(rest, 0), two(rest, 2)),
                    },
                    3 => Input::Wheel { x: two(rest, 0) as i16, y: two(rest, 2) as i16 },
                    _ => Input::Key { code: two(rest, 0), down: rest[2] != 0 },
                };
                Say::Input(number(n), input)
            }
            5 => Say::Seen(number(rest)),
            6 => Say::Whole,
            7 => Say::Here,
            8 => Say::Came(number(rest)),
            9 => Say::Want(serde_json::from_slice(rest).ok()?),
            10 => {
                let (n, parts) = rest.split_at_checked(4)?;
                Say::Miss(
                    number(n),
                    parts.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect(),
                )
            }
            12 => Say::Secure,
            _ => Say::Text(String::from_utf8(rest.to_vec()).ok()?),
        })
    }

    pub async fn read(from: &mut (impl AsyncRead + Unpin)) -> Res<Say> {
        let odd = || t!("The other machine sent something unexpected.").to_owned();
        let tag = from.read_u8().await.map_err(fail)?;
        let length = match Self::size(tag).ok_or_else(odd)? {
            Size::Fixed(length) => length,
            Size::Free => from.read_u32_le().await.map_err(fail)? as usize,
        };
        if length > LONGEST_TEXT {
            return Err(odd());
        }
        let mut rest = vec![0; length];
        from.read_exact(&mut rest).await.map_err(fail)?;
        Self::body(tag, &rest).ok_or_else(odd)
    }
}

fn pair(x: u16, y: u16) -> [u8; 4] {
    let ([a, b], [c, d]) = (x.to_le_bytes(), y.to_le_bytes());
    [a, b, c, d]
}

pub(crate) fn number(bytes: &[u8]) -> u32 {
    bytes.try_into().map_or(0, u32::from_le_bytes)
}

/// Một màn hình của máy nhà, theo thứ tự từ trái sang phải.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    pub main: bool,
    /// Những cỡ màn hình này đổi sang được, lớn trước.
    #[serde(default)]
    pub sizes: Vec<(u32, u32)>,
}

/// Điều máy nhà kể thêm, ngoài hình và tiếng.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Aside {
    Cursor(u8),
    /// Các màn hình, và đang chiếu cái thứ mấy.
    Displays(Vec<Display>, usize),
    Text(String),
    /// Hình hay file vừa được chép.
    Offer(Offer),
    /// Một câu cho người đang xem.
    Told(String),
}

impl Aside {
    pub async fn write(&self, to: &mut (impl AsyncWrite + Unpin)) -> Res<()> {
        let body = serde_json::to_vec(self).map_err(fail)?;
        to.write_all(&(body.len() as u32).to_le_bytes()).await.map_err(fail)?;
        to.write_all(&body).await.map_err(fail)
    }

    pub async fn read(from: &mut (impl AsyncRead + Unpin)) -> Res<Self> {
        let length = from.read_u32_le().await.map_err(fail)? as usize;
        // Chữ viết trong JSON có thể dài gấp vài lần vì dấu thoát.
        if length > LONGEST_TEXT * 6 {
            return Err(t!("The other machine sent something unexpected.").into());
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body).await.map_err(fail)?;
        serde_json::from_slice(&body).map_err(fail)
    }
}

/// Một hình đã nén H.264, mỗi phần mở đầu bằng 00 00 01.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Giải nén được mà không cần hình trước.
    pub whole: bool,
    pub bytes: Bytes,
    /// Máy nhà mất bao lâu để thu nhỏ, đổi màu và nén.
    pub took: Duration,
}

/// Kiểu con trỏ bên máy nhà. Máy đi xem tự vẽ con trỏ của nó, nên chuột không bao giờ chờ mạng.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Hand,
    Cross,
    LeftRight,
    UpDown,
    /// Chéo từ góc trên trái xuống dưới phải.
    Falling,
    Rising,
    All,
    No,
}

const CURSORS: [Cursor; 10] = [
    Cursor::Arrow,
    Cursor::Text,
    Cursor::Hand,
    Cursor::Cross,
    Cursor::LeftRight,
    Cursor::UpDown,
    Cursor::Falling,
    Cursor::Rising,
    Cursor::All,
    Cursor::No,
];

impl Cursor {
    pub(crate) fn from_byte(byte: u8) -> Self {
        CURSORS.get(usize::from(byte)).copied().unwrap_or_default()
    }
}
