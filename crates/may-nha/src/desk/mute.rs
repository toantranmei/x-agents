//! Tắt loa của máy này trong lúc người khác nghe từ xa.

use std::path::PathBuf;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::HSTRING;

/// Có file này nghĩa là chính x-agents đã tắt loa. Chương trình bị tắt ngang thì lần chạy sau bật lại.
fn mark() -> PathBuf {
    crate::place::folder().join("dang-tat-loa")
}

/// Loa mang tên này, hoặc loa mặc định.
fn speaker(name: Option<&HSTRING>) -> windows::core::Result<(HSTRING, IAudioEndpointVolume)> {
    // SAFETY: các đối tượng COM tự đếm tham chiếu; chuỗi tên được trả lại.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = match name {
            Some(name) => all.GetDevice(name)?,
            None => all.GetDefaultAudioEndpoint(eRender, eConsole)?,
        };
        let id = device.GetId()?;
        let name = id.to_hstring();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((name, device.Activate(CLSCTX_ALL, None)?))
    }
}

#[derive(Default)]
pub struct Mute {
    /// Loa đã bị tắt. Nhớ đúng tên, vì loa mặc định có thể đổi giữa chừng.
    held: Option<HSTRING>,
    asked: bool,
}

impl Mute {
    pub fn new() -> Self {
        let mut own = Self::default();
        if let Ok(name) = std::fs::read_to_string(mark()) {
            own.held = Some(HSTRING::from(name));
            own.free();
        }
        own
    }

    pub fn set(&mut self, quiet: bool) {
        if std::mem::replace(&mut self.asked, quiet) == quiet {
            return;
        }
        if !quiet {
            return self.free();
        }
        let done = speaker(None).and_then(|(name, speaker)| {
            // SAFETY: như trên; không có ai cần biết vì sao loa tắt.
            unsafe {
                // Người dùng đã tự tắt thì không phải việc của x-agents, và lúc trả lại cũng để yên.
                if !speaker.GetMute()?.as_bool() {
                    let _ = std::fs::write(mark(), name.to_string());
                    speaker.SetMute(true, std::ptr::null())?;
                    self.held = Some(name);
                }
            }
            Ok(())
        });
        if let Err(e) = done {
            crate::log(&format!("could not mute the speakers: {e}"));
        }
    }

    fn free(&mut self) {
        if let Some(name) = self.held.take()
            && let Ok((_, speaker)) = speaker(Some(&name))
        {
            // SAFETY: như trên.
            let _ = unsafe { speaker.SetMute(false, std::ptr::null()) };
        }
        let _ = std::fs::remove_file(mark());
    }
}
