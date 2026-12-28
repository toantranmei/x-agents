//! Nén H.264 bằng bộ nén nằm sẵn trong card đồ hoạ (NVENC, AMF, Quick Sync), gọi chung qua Media Foundation.

use super::{Stop, has_unit};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface, PWSTR};
use x_agents_lang::t;
use x_agents_meet::Picture;

pub struct Encoder {
    pub name: String,
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    tuning: ICodecAPI,
    /// Giữ card đồ hoạ cho bộ nén.
    _manager: IMFDXGIDeviceManager,
    rate: u32,
    count: i64,
    /// Bộ nén đang chờ bấy nhiêu hình.
    hungry: u32,
}

/// Đủ lâu cho bộ nén chậm nhất; quá mức này thì hình đó sẽ ra ở lượt sau.
const PATIENCE: Duration = Duration::from_millis(100);
const START: u32 = 10_000_000;

/// Bộ nén được dồn tối đa chừng này byte vào một hình: một hình rưỡi so với mức trung bình. Để mặc định thì lúc
/// màn hình đổi nhiều, một hình có thể to gấp chục lần và mất chục lần thời gian để đi hết đường truyền.
fn room(rate: u32) -> u32 {
    rate / 8 / 60 * 3 / 2
}

fn both(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

fn kind(subtype: &GUID, (w, h): (u32, u32)) -> windows::core::Result<IMFMediaType> {
    // SAFETY: đối tượng COM tự đếm tham chiếu.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, both(w, h))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, both(60, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, both(1, 1))?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(kind)
    }
}

/// Các bộ nén phần cứng của máy, tốt nhất trước.
fn list() -> Result<Vec<IMFActivate>, Stop> {
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let (mut all, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: hệ thống cấp mảng `count` phần tử; lấy hết ra rồi trả lại mảng.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&output),
            &mut all,
            &mut count,
        )?;
        let found = (0..count as usize).filter_map(|i| all.add(i).read()).collect();
        CoTaskMemFree(Some(all.cast()));
        Ok(found)
    }
}

fn name_of(activate: &IMFActivate) -> String {
    let (mut text, mut length) = (PWSTR::null(), 0);
    // SAFETY: hệ thống cấp chuỗi, đọc xong thì trả lại.
    unsafe {
        if activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut length).is_err() {
            return t!("unnamed encoder").into();
        }
        let name = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        name
    }
}

impl Encoder {
    pub fn open(device: &ID3D11Device, size: (u32, u32)) -> Result<Self, Stop> {
        // SAFETY: gọi nhiều lần được; không tắt vì chương trình còn dùng lại.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        let mut why = String::from(t!("the machine has no hardware encoder"));
        for activate in list()? {
            let name = name_of(&activate);
            // Máy có hai card: bộ nén của card kia sẽ từ chối card đang vẽ màn hình.
            match Self::with(&activate, &name, device, size) {
                Ok(encoder) => return Ok(encoder),
                Err(e) => why = format!("{name}: {e}"),
            }
        }
        Err(Stop::Failed(why))
    }

    fn with(
        activate: &IMFActivate,
        name: &str,
        device: &ID3D11Device,
        size: (u32, u32),
    ) -> windows::core::Result<Self> {
        // SAFETY: đối tượng COM tự đếm tham chiếu; `manager` sống lâu bằng bộ nén.
        unsafe {
            let mft: IMFTransform = activate.ActivateObject()?;
            let traits = mft.GetAttributes()?;
            traits.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = traits.SetUINT32(&MF_LOW_LATENCY, 1);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or(windows::core::Error::from(MF_E_UNEXPECTED))?;
            manager.ResetDevice(device, token)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;

            let tuning: ICodecAPI = mft.cast()?;
            // Bộ nén nào không có nút nào thì bỏ qua nút đó.
            let tune = |what: &GUID, value: VARIANT| drop(tuning.SetValue(what, &value));
            tune(&CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_CBR.0 as u32).into());
            tune(&CODECAPI_AVEncCommonMeanBitRate, START.into());
            tune(&CODECAPI_AVEncCommonBufferSize, room(START).into());
            tune(&CODECAPI_AVLowLatencyMode, true.into());
            // Hình trọn vẹn rất to: chỉ gửi khi bên kia cần. Hình chờ hình sau (B) thì thêm trễ.
            tune(&CODECAPI_AVEncMPVGOPSize, 36_000u32.into());
            tune(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());

            let output = kind(&MFVideoFormat_H264, size)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, START)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            mft.SetOutputType(0, &output, 0)?;
            mft.SetInputType(0, &kind(&MFVideoFormat_NV12, size)?, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            let events = mft.cast()?;
            let name = name.to_owned();
            Ok(Self { name, mft, events, tuning, _manager: manager, rate: START, count: 0, hungry: 0 })
        }
    }

    fn tune(&self, what: &GUID, value: u32) {
        // SAFETY: hai tham chiếu sống qua lời gọi.
        let _ = unsafe { self.tuning.SetValue(what, &value.into()) };
    }

    pub fn encode(
        &mut self,
        picture: &ID3D11Texture2D,
        rate: u32,
        whole: bool,
    ) -> Result<Vec<Picture>, Stop> {
        // Chỉnh lắt nhắt thì vài bộ nén khựng lại.
        if rate.abs_diff(self.rate) > self.rate / 20 {
            self.tune(&CODECAPI_AVEncCommonMeanBitRate, rate);
            self.tune(&CODECAPI_AVEncCommonBufferSize, room(rate));
            self.rate = rate;
        }
        let mut out = Vec::new();
        let start = Instant::now();
        while self.hungry == 0 {
            if !self.listen(&mut out)? {
                if start.elapsed() > Duration::from_secs(2) {
                    return Err(Stop::Failed(t!("{}: stalled", self.name)));
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        if whole {
            self.tune(&CODECAPI_AVEncVideoForceKeyFrame, 1);
        }
        // SAFETY: đối tượng COM tự đếm tham chiếu.
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, picture, 0, false)?;
            if let Ok(flat) = buffer.cast::<IMF2DBuffer>() {
                buffer.SetCurrentLength(flat.GetContiguousLength()?)?;
            }
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            // Đơn vị là 100 nano giây.
            sample.SetSampleTime(self.count * 166_667)?;
            sample.SetSampleDuration(166_667)?;
            self.mft.ProcessInput(0, &sample, 0)?;
        }
        self.count += 1;
        self.hungry -= 1;
        // Chờ đúng hình vừa đưa vào, để nó đi ngay chứ không đợi hình sau.
        let start = Instant::now();
        let had = out.len();
        while out.len() == had && start.elapsed() < PATIENCE {
            if !self.listen(&mut out)? {
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        Ok(out)
    }

    /// Nghe một chuyện từ bộ nén; `false` là chưa có gì.
    fn listen(&mut self, out: &mut Vec<Picture>) -> Result<bool, Stop> {
        // SAFETY: đối tượng COM tự đếm tham chiếu.
        let event = match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(event) => event,
            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        // SAFETY: như trên.
        let what = unsafe { event.GetType()? } as i32;
        if what == METransformNeedInput.0 {
            self.hungry += 1;
        } else if what == METransformHaveOutput.0 {
            out.extend(self.take()?);
        } else if what == MEError.0 {
            return Err(Stop::Failed(t!("{}: reported an error", self.name)));
        }
        Ok(true)
    }

    fn take(&mut self) -> Result<Option<Picture>, Stop> {
        let mut buffer = [MFT_OUTPUT_DATA_BUFFER::default()];
        let mut status = 0;
        // SAFETY: bộ nén phần cứng tự cấp `pSample`; hai con trỏ trong `buffer` được trả lại ngay sau.
        let (done, sample) = unsafe {
            let done = self.mft.ProcessOutput(0, &mut buffer, &mut status);
            let [mut buffer] = buffer;
            ManuallyDrop::drop(&mut buffer.pEvents);
            (done, ManuallyDrop::take(&mut buffer.pSample))
        };
        match done {
            Ok(()) => {}
            // Bộ nén muốn tự ghi lại kiểu hình ra: đồng ý là xong.
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                // SAFETY: như trên.
                unsafe {
                    let kind = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &kind, 0)?;
                }
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }
        let Some(sample) = sample else { return Ok(None) };
        let mut bytes = Vec::new();
        // SAFETY: vùng nhớ bị khoá trong lúc chép, đúng `length` byte.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut start, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut start, None, Some(&mut length))?;
            bytes.extend_from_slice(std::slice::from_raw_parts(start, length as usize));
            buffer.Unlock()?;
        }
        let whole = has_unit(&bytes, 5);
        // Vài bộ nén chỉ đưa phần mở đầu một lần, ở chỗ khác.
        if whole && !has_unit(&bytes, 7) {
            let mut head = self.head()?;
            head.append(&mut bytes);
            bytes = head;
        }
        Ok(Some(Picture { whole, bytes: bytes.into(), took: Duration::ZERO }))
    }

    fn head(&self) -> Result<Vec<u8>, Stop> {
        // SAFETY: bộ đệm đúng cỡ hệ thống vừa báo.
        unsafe {
            let kind = self.mft.GetOutputCurrentType(0)?;
            let mut head = vec![0; kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
            kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut head, None)?;
            Ok(head)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: báo dừng rồi mới thả, kẻo card còn giữ bộ nén; máy thường chỉ cho vài bộ chạy cùng lúc.
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(stop) = self.mft.cast::<IMFShutdown>() {
                let _ = stop.Shutdown();
            }
        }
    }
}
