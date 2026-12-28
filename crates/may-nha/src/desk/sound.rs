//! Thu lại đúng tiếng máy đang phát ra loa.

use std::time::Duration;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use x_agents_meet::Link;
use x_agents_meet::voice::{BLOCK, Voice};

/// Im lặng chừng này gói thì thôi gửi.
const QUIET: u32 = 30;

/// Chạy tới khi `on` tắt. Máy không có loa thì cứ chờ, vì tai nghe có thể được cắm sau.
pub fn listen(link: &Link, on: &dyn Fn() -> bool) {
    let mut last = String::new();
    while on() {
        if let Err(e) = record(link, on) {
            let why = e.to_string();
            if why != last {
                crate::log(&format!("âm thanh: {why}"));
                last = why;
            }
        }
        for _ in 0..10 {
            if on() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Trả về khi loa mặc định đổi, để mở lại cái mới.
fn record(link: &Link, on: &dyn Fn() -> bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut voice = Voice::new()?;
    let mut block = [0f32; BLOCK];
    let (mut have, mut quiet, mut rounds) = (0, 0, 0u32);
    // SAFETY: các đối tượng COM tự đếm tham chiếu; vùng nhớ tiếng chỉ đọc giữa `GetBuffer` và `ReleaseBuffer`.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let current = || -> windows::core::Result<(IMMDevice, String)> {
            let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            Ok((device, name))
        };
        let (device, name) = current()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // Xin thẳng dạng mà Opus cần; Windows tự đổi từ dạng của loa.
        let kind = WAVEFORMATEX {
            wFormatTag: 3, // số thực
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let how = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // 40 ms, tính bằng đơn vị 100 nano giây: dư để chịu được lúc máy bận.
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, how, 400_000, 0, &kind, None)?;
        let source: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        while on() {
            std::thread::sleep(Duration::from_millis(3));
            rounds += 1;
            if rounds % 500 == 0 && current()?.1 != name {
                return Ok(());
            }
            while source.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                source.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let count = frames as usize * 2;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                for i in 0..count {
                    block[have] = if silent { 0. } else { data.cast::<f32>().add(i).read_unaligned() };
                    have += 1;
                    if have == BLOCK {
                        have = 0;
                        let still = block.iter().all(|s| s.abs() < 1e-5);
                        quiet = if still { quiet + 1 } else { 0 };
                        if quiet < QUIET
                            && let Some(packet) = voice.pack(&block)
                        {
                            link.sound(&packet);
                        }
                    }
                }
                source.ReleaseBuffer(frames)?;
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}
