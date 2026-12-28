//! Đọc và ghi một luồng mạng theo kiểu thường, cho những luồng làm việc với đĩa.

use iroh::endpoint::{RecvStream, SendStream};
use std::io::{Error, Read, Result, Write};
use tokio::runtime::Handle;

pub(crate) struct Pipe<T> {
    hand: Handle,
    stream: T,
    /// Đã có byte nào đi qua chưa.
    pub used: bool,
}

impl<T> Pipe<T> {
    pub fn new(hand: Handle, stream: T) -> Self {
        Self { hand, stream, used: false }
    }
}

impl Pipe<SendStream> {
    pub fn finish(&mut self) {
        let _ = self.stream.finish();
    }

    /// Cắt ngang, để bên kia biết là chưa đủ.
    pub fn give_up(&mut self) {
        let _ = self.stream.reset(1u32.into());
    }
}

impl Read for Pipe<RecvStream> {
    fn read(&mut self, room: &mut [u8]) -> Result<usize> {
        let got = self.hand.block_on(self.stream.read(room)).map_err(Error::other)?;
        self.used = true;
        Ok(got.unwrap_or(0))
    }
}

impl Write for Pipe<SendStream> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.used = true;
        self.hand.block_on(self.stream.write(bytes)).map_err(Error::other)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
