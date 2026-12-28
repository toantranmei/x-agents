//! Đường chính: chụp bằng Desktop Duplication, thu nhỏ và đổi màu ngay trong card đồ hoạ.
//!
//! Hình không bao giờ xuống bộ nhớ máy. Con trỏ chuột không nằm trong hình, vì máy kia tự vẽ.

use super::displays::Area;
use super::encode::Encoder;
use super::{Source, Stop, fit};
use std::mem::ManuallyDrop;
use std::time::Duration;
use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::Interface;
use x_agents_lang::t;
use x_agents_meet::Picture;

/// Bộ nén có thể còn đọc hình trước trong lúc vẽ hình sau.
const RING: usize = 4;

pub struct Gpu {
    context: ID3D11DeviceContext,
    copy: IDXGIOutputDuplication,
    latest: ID3D11Texture2D,
    filled: bool,
    painter: Painter,
    encoder: Encoder,
}

/// Thu nhỏ và đổi từ RGB sang YUV.
struct Painter {
    context: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    turn: usize,
}

/// Màn hình đó và card đang vẽ nó.
fn find_screen(area: Area) -> Result<(IDXGIAdapter1, IDXGIOutput1), Stop> {
    // SAFETY: các đối tượng COM tự đếm tham chiếu.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            a += 1;
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                o += 1;
                let desc = output.GetDesc()?;
                let corner = (desc.DesktopCoordinates.left, desc.DesktopCoordinates.top);
                if desc.AttachedToDesktop.as_bool() && corner == (area.left, area.top) {
                    return Ok((adapter, output.cast()?));
                }
            }
        }
    }
    Err(Stop::Failed(t!("no graphics card owns this screen").into()))
}

fn texture(
    device: &ID3D11Device,
    (width, height): (u32, u32),
    format: DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Texture2D, Stop> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: `desc` và `made` sống qua lời gọi.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut made))? };
    made.ok_or_else(|| Stop::Failed(t!("could not create a picture on the graphics card").into()))
}

/// Xin card đồ hoạ làm việc này trước, để máy đang nặng (chơi game, dựng hình) vẫn có hình ngay.
fn hurry(device: &ID3D11Device) {
    // SAFETY: đối tượng COM tự đếm tham chiếu. Không được thì thôi, chỉ là chậm hơn lúc máy bận.
    unsafe {
        if let Ok(device) = device.cast::<IDXGIDevice1>() {
            let _ = device.SetGPUThreadPriority(7);
            let _ = device.SetMaximumFrameLatency(1);
        }
    }
}

impl Gpu {
    pub fn open(area: Area, widest: u32) -> Result<Self, Stop> {
        // SAFETY: các đối tượng COM tự đếm tham chiếu; mọi con trỏ ra đều sống qua lời gọi.
        unsafe {
            // Gọi lần hai trên cùng luồng thì vô hại.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (adapter, output) = find_screen(area)?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (Some(device), Some(context)) = (device, context) else {
                return Err(Stop::Failed(t!("could not open the graphics card").into()));
            };
            // Bộ nén dùng chung card này từ luồng của nó.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            hurry(&device);
            let copy = output.DuplicateOutput(&device).map_err(|e| match e.code() {
                // Đang ở màn hình khoá hoặc hộp thoại quyền quản trị.
                E_ACCESSDENIED | DXGI_ERROR_ACCESS_LOST | DXGI_ERROR_SESSION_DISCONNECTED => Stop::Again,
                _ => Stop::from(e),
            })?;
            let mode = copy.GetDesc().ModeDesc;
            let from = (mode.Width, mode.Height);
            let to = fit(from.0, from.1, widest);
            let latest = texture(
                &device,
                from,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
            )?;
            let painter = Painter::new(&device, &context, &latest, from, to)?;
            let encoder = Encoder::open(&device, to)?;
            Ok(Self { context, copy, latest, filled: false, painter, encoder })
        }
    }

    pub fn name(&self) -> &str {
        &self.encoder.name
    }
}

impl Painter {
    fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        from: &ID3D11Texture2D,
        (w, h): (u32, u32),
        to: (u32, u32),
    ) -> Result<Self, Stop> {
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: w,
            InputHeight: h,
            OutputFrameRate: rate,
            OutputWidth: to.0,
            OutputHeight: to.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: như `Gpu::open`.
        unsafe {
            let video: ID3D11VideoDevice = device.cast()?;
            let context: ID3D11VideoContext = context.cast()?;
            let kinds = video.CreateVideoProcessorEnumerator(&desc)?;
            let processor = video.CreateVideoProcessor(&kinds, 0)?;
            let view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
                },
            };
            let mut input = None;
            video.CreateVideoProcessorInputView(from, &kinds, &view, Some(&mut input))?;
            let mut outputs = Vec::new();
            for _ in 0..RING {
                let made = texture(device, to, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET)?;
                let view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                    },
                };
                let mut output = None;
                video.CreateVideoProcessorOutputView(&made, &kinds, &view, Some(&mut output))?;
                outputs.extend(output.map(|o| (made, o)));
            }
            let Some(input) = input.filter(|_| outputs.len() == RING) else {
                return Err(Stop::Failed(t!("the graphics card could not convert colors").into()));
            };
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            // Vào: RGB đủ dải. Ra: YUV theo BT.601, dải 16–235; máy xem đổi ngược lại đúng công thức này.
            let full = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 };
            let studio = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 4 };
            context.VideoProcessorSetStreamColorSpace(&processor, 0, &full);
            context.VideoProcessorSetOutputColorSpace(&processor, &studio);
            Ok(Self { context, processor, input, outputs, turn: 0 })
        }
    }

    fn paint(&mut self) -> Result<&ID3D11Texture2D, Stop> {
        self.turn = (self.turn + 1) % self.outputs.len();
        let (made, view) = &self.outputs[self.turn];
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.input.clone())),
            ..Default::default()
        };
        // SAFETY: `stream` sống qua lời gọi; bản sao tham chiếu trong đó được trả lại ngay sau.
        unsafe {
            let done =
                self.context.VideoProcessorBlt(&self.processor, view, 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            done?;
        }
        Ok(made)
    }
}

impl Source for Gpu {
    /// 60 hình một giây, trừ hao một chút cho đồng hồ.
    const GAP: Duration = Duration::from_micros(15_800);

    fn next(&mut self, wait: Duration) -> Result<bool, Stop> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // Làm tròn lên, kẻo chờ 0 ms rồi quay vòng liên tục.
        let wait = wait.as_micros().div_ceil(1000) as u32;
        // SAFETY: mỗi lần lấy được hình đều trả lại bằng `ReleaseFrame`.
        unsafe {
            match self.copy.AcquireNextFrame(wait, &mut info, &mut resource) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                // Đổi cỡ, khoá máy, trò chơi chiếm màn hình: mở lại từ đầu.
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Err(Stop::Again),
                Err(e) => return Err(e.into()),
            }
            // Bằng 0 là chỉ có con trỏ nhúc nhích.
            let fresh = info.LastPresentTime != 0 || !self.filled;
            let copied = match resource {
                Some(resource) if fresh => resource.cast::<ID3D11Texture2D>().map(|picture| {
                    self.context.CopyResource(&self.latest, &picture);
                    true
                }),
                _ => Ok(false),
            };
            let _ = self.copy.ReleaseFrame();
            let copied = copied?;
            self.filled |= copied;
            Ok(copied)
        }
    }

    fn encode(&mut self, rate: u32, whole: bool) -> Result<Vec<Picture>, Stop> {
        if !self.filled {
            return Ok(Vec::new());
        }
        let picture = self.painter.paint()?;
        self.encoder.encode(picture, rate, whole)
    }
}
