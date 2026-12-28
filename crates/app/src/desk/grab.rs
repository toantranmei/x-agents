//! Lấy những phím macOS vốn giữ cho mình, như ⌘Tab, để đưa sang máy kia khi đang toàn màn hình.
//!
//! Cần quyền Trợ năng (Accessibility). Chỉ chặn đúng vài phím dưới đây, phím khác đi đường thường.

/// Một phím vừa bị chặn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caught {
    /// Mã phím ảo của Windows.
    pub code: u16,
    pub down: bool,
    /// Đang giữ ⌘.
    pub command: bool,
}

/// Phím này có phải phím macOS sẽ giữ lại không. `key` là mã phím của Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn wanted(key: i64, command: bool, control: bool) -> Option<u16> {
    match (key, command, control) {
        (48, true, _) => Some(0x09),
        (49, true, _) | (49, _, true) => Some(0x20),
        (123, _, true) => Some(0x25),
        (126, _, true) => Some(0x26),
        (124, _, true) => Some(0x27),
        (125, _, true) => Some(0x28),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
mod real {
    use super::{Caught, wanted};
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, kCFBooleanTrue};
    use std::ffi::c_void;
    use std::ptr::{NonNull, null, null_mut};

    type Ref = *mut c_void;
    type Tap = unsafe extern "C" fn(Ref, u32, Ref, Ref) -> Ref;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
        static kAXTrustedCheckOptionPrompt: &'static CFString;
        fn CGEventTapCreate(tap: u32, place: u32, options: u32, events: u64, call: Tap, own: Ref) -> Ref;
        fn CGEventTapEnable(tap: Ref, on: bool);
        fn CGEventGetFlags(event: Ref) -> u64;
        fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFMachPortCreateRunLoopSource(of: *const c_void, port: Ref, order: isize) -> Ref;
        fn CFMachPortInvalidate(port: Ref);
        fn CFRunLoopGetMain() -> Ref;
        fn CFRunLoopAddSource(to: Ref, source: Ref, mode: *const c_void);
        fn CFRunLoopRemoveSource(from: Ref, source: Ref, mode: *const c_void);
        fn CFRelease(what: Ref);
        static kCFRunLoopCommonModes: *const c_void;
    }

    const KEY_DOWN: u32 = 10;
    const KEY_UP: u32 = 11;
    /// macOS tự tắt nếu hàm trả lời chậm, và báo bằng một trong hai số này.
    const TURNED_OFF: [u32; 2] = [0xffff_fffe, 0xffff_ffff];
    const COMMAND: u64 = 0x10_0000;
    const CONTROL: u64 = 0x4_0000;

    struct Own {
        port: Ref,
        on: Box<dyn Fn(Caught)>,
    }

    /// Bỏ đi là thôi chặn. Chỉ tạo và bỏ ở luồng chính, cũng là luồng nhận phím.
    pub struct Grab {
        source: Ref,
        own: *mut Own,
    }

    unsafe extern "C" fn caught(_: Ref, kind: u32, event: Ref, own: Ref) -> Ref {
        // SAFETY: `own` sống tới khi `Grab` bị bỏ, mà lúc đó hàm này không còn được gọi. Cùng một luồng.
        unsafe {
            let own = &*own.cast::<Own>();
            if TURNED_OFF.contains(&kind) {
                CGEventTapEnable(own.port, true);
                return event;
            }
            let flags = CGEventGetFlags(event);
            let (command, control) = (flags & COMMAND != 0, flags & CONTROL != 0);
            // 9 là ô chứa mã phím.
            let Some(code) = wanted(CGEventGetIntegerValueField(event, 9), command, control) else {
                return event;
            };
            (own.on)(Caught { code, down: kind == KEY_DOWN, command });
            null_mut()
        }
    }

    pub fn allowed() -> bool {
        // SAFETY: hàm chỉ hỏi.
        unsafe { AXIsProcessTrusted() != 0 }
    }

    /// Hiện hộp thoại của macOS nếu chưa có quyền.
    pub fn ask() {
        // SAFETY: bảng lựa chọn sống qua lời gọi.
        unsafe {
            let Some(yes) = kCFBooleanTrue else { return };
            let options =
                CFDictionary::<CFString, CFBoolean>::from_slices(&[kAXTrustedCheckOptionPrompt], &[yes]);
            AXIsProcessTrustedWithOptions((&raw const *options).cast());
        }
    }

    impl Grab {
        pub fn new(on: impl Fn(Caught) + 'static) -> Option<Self> {
            if !allowed() {
                return None;
            }
            let own = Box::into_raw(Box::new(Own { port: null_mut(), on: Box::new(on) }));
            // SAFETY: `own` nằm yên một chỗ tới khi `drop`; mọi thứ tạo ra ở đây được trả lại trong đó.
            unsafe {
                let events = 1 << KEY_DOWN | 1 << KEY_UP;
                let port = CGEventTapCreate(1, 0, 0, events, caught, own.cast());
                let source = NonNull::new(port)
                    .map_or(null_mut(), |port| CFMachPortCreateRunLoopSource(null(), port.as_ptr(), 0));
                if source.is_null() {
                    if !port.is_null() {
                        CFRelease(port);
                    }
                    drop(Box::from_raw(own));
                    return None;
                }
                (*own).port = port;
                CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
                CGEventTapEnable(port, true);
                Some(Self { source, own })
            }
        }
    }

    impl Drop for Grab {
        fn drop(&mut self) {
            // SAFETY: xem `new`. Gỡ khỏi vòng chạy trước rồi mới trả bộ nhớ.
            unsafe {
                let port = (*self.own).port;
                CGEventTapEnable(port, false);
                CFRunLoopRemoveSource(CFRunLoopGetMain(), self.source, kCFRunLoopCommonModes);
                CFMachPortInvalidate(port);
                CFRelease(self.source);
                CFRelease(port);
                drop(Box::from_raw(self.own));
            }
        }
    }
}

/// Chỗ khác thì không có gì để chặn.
#[cfg(not(target_os = "macos"))]
mod real {
    use super::Caught;

    pub struct Grab;

    pub fn allowed() -> bool {
        true
    }

    pub fn ask() {}

    impl Grab {
        pub fn new(_: impl Fn(Caught) + 'static) -> Option<Self> {
            None
        }
    }
}

pub use real::{Grab, allowed, ask};

#[cfg(test)]
mod tests {
    use super::wanted;

    #[test]
    fn takes_only_what_macos_would_keep() {
        assert_eq!(wanted(48, true, false), Some(0x09));
        assert_eq!(wanted(123, false, true), Some(0x25));
        // Tab trần, ⌘C và mũi tên trần đi đường thường.
        assert_eq!([wanted(48, false, false), wanted(8, true, false), wanted(123, false, false)], [None; 3]);
    }
}
