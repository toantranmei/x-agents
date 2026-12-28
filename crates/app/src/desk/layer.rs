//! Đưa hình vừa giải nén thẳng cho macOS ghép lên màn hình, ngay từ luồng giải nén. Bớt được một lượt chờ giao diện
//! vẽ lại. Lớp này nằm trên giao diện, nên chỉ hiện khi không có gì cần đè lên hình.

#[cfg(target_os = "macos")]
mod real {
    use crate::desk::decode::Frame;
    use gpui::{Bounds, Pixels, Window};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize};
    use objc2_core_video::*;
    use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[derive(Clone)]
    pub struct Layer(Retained<CALayer>);

    // SAFETY: Core Animation cho đổi thuộc tính của lớp từ luồng khác, miễn là trong một `CATransaction` của chính
    // luồng đó; mọi hàm ở đây đều làm vậy.
    unsafe impl Send for Layer {}
    // SAFETY: như trên.
    unsafe impl Sync for Layer {}

    /// Đổi mà không có hiệu ứng, và có hiệu lực ngay.
    fn now(f: impl FnOnce()) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        f();
        CATransaction::commit();
        CATransaction::flush();
    }

    impl Layer {
        pub fn new(window: &Window) -> Option<Self> {
            let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
            else {
                return None;
            };
            // SAFETY: khung nhìn sống cùng cửa sổ, mà cửa sổ đang có đây.
            let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
            let parent = view.layer()?;
            let own = CALayer::new();
            now(|| {
                own.setHidden(true);
                own.setOpaque(true);
                // SAFETY: hằng số của hệ thống.
                own.setContentsGravity(unsafe { kCAGravityResize });
                parent.addSublayer(&own);
            });
            Some(Self(own))
        }

        /// `at` tính từ góc trên bên trái của cửa sổ.
        pub fn place(&self, at: Bounds<Pixels>, tall: Pixels, shown: bool) {
            let flipped = self.0.superlayer().is_some_and(|p| p.isGeometryFlipped());
            let y = if flipped { at.origin.y } else { tall - at.origin.y - at.size.height };
            let part = |p: Pixels| f64::from(f32::from(p));
            let frame = CGRect {
                origin: CGPoint { x: part(at.origin.x), y: part(y) },
                size: CGSize { width: part(at.size.width), height: part(at.size.height) },
            };
            now(|| {
                self.0.setFrame(frame);
                self.0.setHidden(!shown);
            });
        }

        pub fn show(&self, frame: &Frame) {
            // SAFETY: các hằng số của hệ thống; vùng nhớ hình là một đối tượng, lớp tự giữ nó tới hình sau.
            unsafe {
                // Đúng công thức màu mà máy nhà đã dùng lúc nén, kẻo màu lệch so với khi giao diện tự vẽ.
                let marks = [
                    (kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_601_4),
                    (kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2),
                    (kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_sRGB),
                ];
                for (key, value) in marks {
                    let value: &CFType = value.as_ref();
                    frame.0.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
                }
                let Some(surface) = CVPixelBufferGetIOSurface(Some(&frame.0)) else { return };
                let raw = CFRetained::as_ptr(&surface).cast::<AnyObject>();
                now(|| self.0.setContents(Some(raw.as_ref())));
            }
        }
    }

    /// Bỏ khỏi cửa sổ.
    pub fn remove(layer: &Layer) {
        now(|| layer.0.removeFromSuperlayer());
    }
}

/// Chỗ khác chưa có đường này.
#[cfg(not(target_os = "macos"))]
mod real {
    use crate::desk::decode::Frame;
    use gpui::{Bounds, Pixels, Window};

    #[derive(Clone)]
    pub struct Layer;

    impl Layer {
        pub fn new(_: &Window) -> Option<Self> {
            None
        }

        pub fn place(&self, _: Bounds<Pixels>, _: Pixels, _: bool) {}

        pub fn show(&self, _: &Frame) {}
    }

    pub fn remove(_: &Layer) {}
}

pub use real::{Layer, remove};
