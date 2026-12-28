//! Giải nén bằng phần cứng của Mac (VideoToolbox). Hình ra nằm sẵn trong bộ nhớ card đồ hoạ, GPUI vẽ thẳng.

use super::units::{kind, split};
use gpui::{DevicePixels, Size, size};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, kCFBooleanTrue,
};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionCreateFromH264ParameterSets, kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    CVImageBuffer, CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord, VTDecompressionSession,
    VTSession, VTSessionSetProperty, kVTDecompressionPropertyKey_RealTime,
};
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use x_agents_lang::t;

#[derive(Clone)]
pub struct Frame(pub CFRetained<CVPixelBuffer>);

// SAFETY: CoreVideo cho phép giữ và thả hình từ mọi luồng; giải nén xong thì không ai ghi vào nó nữa.
unsafe impl Send for Frame {}

impl Frame {
    pub fn size(&self) -> Size<DevicePixels> {
        let side = |n: usize| DevicePixels(n as i32);
        size(side(CVPixelBufferGetWidth(&self.0)), side(CVPixelBufferGetHeight(&self.0)))
    }
}

/// Chỗ để hệ thống bỏ hình vừa giải nén.
type Slot = Option<Result<CFRetained<CVImageBuffer>, i32>>;

struct Session {
    inner: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
    /// Địa chỉ này đã đưa cho hệ thống, nên phải nằm yên một chỗ tới khi đóng phiên.
    slot: *mut Slot,
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: đóng phiên xong thì hệ thống không còn gọi lại, lúc đó mới trả `slot`.
        unsafe {
            self.inner.invalidate();
            drop(Box::from_raw(self.slot));
        }
    }
}

#[derive(Default)]
pub struct Decoder {
    session: Option<Session>,
    /// Hai phần mở đầu của hình trọn vẹn gần nhất. Đổi nghĩa là hình đổi cỡ hay đổi cách nén.
    heads: (Vec<u8>, Vec<u8>),
}

// SAFETY: phiên giải nén dùng được từ mọi luồng, và mỗi lúc chỉ một luồng giữ `&mut Decoder`.
unsafe impl Send for Decoder {}

fn check(what: &str, status: i32) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(t!("{what}: error {status}")) }
}

unsafe extern "C-unwind" fn finished(
    slot: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    _: CMTime,
    _: CMTime,
) {
    // SAFETY: `slot` là địa chỉ đưa lúc mở phiên. Giải nén chạy đồng bộ, nên hàm này được gọi khi
    // `decode` đang chờ và không ai khác đụng vào nó.
    unsafe {
        let got = NonNull::new(image).map(|image| CFRetained::retain(image));
        *slot.cast::<Slot>() = Some(got.ok_or(status));
    }
}

fn open(sps: &[u8], pps: &[u8]) -> Result<Session, String> {
    // SAFETY: mọi con trỏ đều trỏ tới dữ liệu sống qua lời gọi; thứ hệ thống tạo ra được nhận quyền giữ ngay.
    unsafe {
        let mut heads = [NonNull::from(&sps[0]), NonNull::from(&pps[0])];
        let mut sizes = [sps.len(), pps.len()];
        let mut format: *const CMFormatDescription = null();
        let status = CMVideoFormatDescriptionCreateFromH264ParameterSets(
            None,
            2,
            NonNull::from(&mut heads[0]),
            NonNull::from(&mut sizes[0]),
            4,
            NonNull::from(&mut format),
        );
        check(t!("read the picture format"), status)?;
        let format = NonNull::new(format.cast_mut()).ok_or(t!("no picture format"))?;
        let format = CFRetained::from_raw(format);

        // Đúng kiểu mà GPUI vẽ được.
        let pixel = CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange as i32);
        let yes: &CFBoolean = kCFBooleanTrue.ok_or(t!("no correct value"))?;
        let want: CFRetained<CFDictionary<CFString, CFType>> = CFDictionary::from_slices(
            &[kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferMetalCompatibilityKey],
            &[pixel.as_ref(), yes.as_ref()],
        );
        let slot: *mut Slot = Box::into_raw(Box::new(None));
        let back = VTDecompressionOutputCallbackRecord {
            decompressionOutputCallback: Some(finished),
            decompressionOutputRefCon: slot.cast(),
        };
        let mut session: *mut VTDecompressionSession = null_mut();
        let status = VTDecompressionSession::create(
            None,
            &format,
            None,
            Some(want.as_opaque()),
            &back,
            NonNull::from(&mut session),
        );
        let Some(session) = NonNull::new(session).filter(|_| status == 0) else {
            drop(Box::from_raw(slot));
            return Err(t!("open the decoder: error {status}"));
        };
        let inner = CFRetained::from_raw(session);
        // Không đặt được cũng chỉ là chậm hơn một chút.
        let raw: &VTSession = inner.as_ref();
        VTSessionSetProperty(raw, kVTDecompressionPropertyKey_RealTime, Some(yes.as_ref()));
        Ok(Session { inner, format, slot })
    }
}

impl Decoder {
    /// `Ok(None)` là chưa đủ để ra hình.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Option<Frame>, String> {
        let units = split(bytes);
        let find = |of: u8| units.iter().find(|u| kind(u) == of).copied();
        if let (Some(sps), Some(pps)) = (find(7), find(8))
            && (self.session.is_none() || self.heads.0 != sps || self.heads.1 != pps)
        {
            self.session = None;
            self.session = Some(open(sps, pps)?);
            self.heads = (sps.to_vec(), pps.to_vec());
        }
        let Some(session) = &self.session else { return Err(t!("no complete picture yet").into()) };
        // Mac muốn mỗi phần mở đầu bằng độ dài của nó, thay cho 00 00 01.
        let mut packed = Vec::with_capacity(bytes.len() + 16);
        for unit in units.iter().filter(|u| (1..=5).contains(&kind(u))) {
            packed.extend((unit.len() as u32).to_be_bytes());
            packed.extend_from_slice(unit);
        }
        if packed.is_empty() {
            return Ok(None);
        }
        let done = unpack(session, &packed);
        if done.is_err() {
            // Phiên hỏng (máy vừa ngủ dậy chẳng hạn) thì hình trọn vẹn tới sẽ mở phiên mới.
            self.session = None;
        }
        done.map(|image| image.map(Frame))
    }
}

fn unpack(session: &Session, packed: &[u8]) -> Result<Option<CFRetained<CVImageBuffer>>, String> {
    // SAFETY: như `open`; `packed` được chép vào bộ nhớ của hệ thống trước khi giải nén.
    unsafe {
        let mut block: *mut CMBlockBuffer = null_mut();
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            null_mut(),
            packed.len(),
            None,
            null(),
            0,
            packed.len(),
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        check(t!("allocate memory"), status)?;
        let block = CFRetained::from_raw(NonNull::new(block).ok_or(t!("no memory"))?);
        let from = NonNull::from(&packed[0]).cast();
        check(t!("copy the picture"), CMBlockBuffer::replace_data_bytes(from, &block, 0, packed.len()))?;

        let mut sample: *mut CMSampleBuffer = null_mut();
        let length = packed.len();
        let status = CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(&session.format),
            1,
            0,
            null(),
            1,
            &length,
            NonNull::from(&mut sample),
        );
        check(t!("wrap the picture"), status)?;
        let sample = CFRetained::from_raw(NonNull::new(sample).ok_or(t!("could not wrap the picture"))?);

        *session.slot = None;
        // Không đặt cờ nào: hàm chỉ trở về khi đã giải nén xong.
        let status = session.inner.decode_frame(&sample, VTDecodeFrameFlags(0), null_mut(), null_mut());
        check(t!("decode"), status)?;
        match (*session.slot).take() {
            Some(Ok(image)) => Ok(Some(image)),
            Some(Err(status)) if status != 0 => Err(t!("decode: error {status}")),
            _ => Ok(None),
        }
    }
}
