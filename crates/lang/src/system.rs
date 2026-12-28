//! The languages the user prefers, best first, as the system names them.

#[cfg(target_os = "macos")]
pub fn tags() -> Vec<String> {
    use std::ffi::{c_char, c_void};
    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyPreferredLanguages() -> Ref;
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
        fn CFStringGetCString(text: Ref, to: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(what: Ref);
    }
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: the array is ours to release; its strings live as long as it does and are copied out before that.
    unsafe {
        let all = CFLocaleCopyPreferredLanguages();
        if all.is_null() {
            return Vec::new();
        }
        let one = |i| {
            let mut room = [0 as c_char; 64];
            let text = CFArrayGetValueAtIndex(all, i);
            let read = CFStringGetCString(text, room.as_mut_ptr(), room.len() as isize, UTF8) != 0;
            read.then(|| std::ffi::CStr::from_ptr(room.as_ptr()).to_string_lossy().into_owned())
        };
        let tags = (0..CFArrayGetCount(all)).filter_map(one).collect();
        CFRelease(all);
        tags
    }
}

#[cfg(windows)]
pub fn tags() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn LCIDToLocaleName(id: u32, to: *mut u16, size: i32, flags: u32) -> i32;
    }
    let mut room = [0u16; 85];
    // SAFETY: the buffer is as long as stated and the call writes at most that much.
    let length = unsafe {
        LCIDToLocaleName(GetUserDefaultUILanguage().into(), room.as_mut_ptr(), room.len() as i32, 0)
    };
    // The length counts the closing zero.
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    vec![String::from_utf16_lossy(&room[..length])]
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn tags() -> Vec<String> {
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // LANGUAGE is a list, best first; the others hold one locale and are asked in this order.
    let list = set("LANGUAGE").unwrap_or_default();
    let one = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set);
    list.split(':').filter(|t| !t.is_empty()).map(str::to_owned).chain(one).collect()
}
