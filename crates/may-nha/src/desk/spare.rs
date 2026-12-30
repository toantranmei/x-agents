//! Màn hình ảo, cho lúc máy không có màn hình thật nào đang bật.
//!
//! Nhiều màn hình khi tắt nguồn thì máy coi như bị rút dây. Không còn màn hình nào thì Windows thôi vẽ, và không
//! có gì để chụp. Driver màn hình ảo nằm sẵn trong máy nhưng luôn ở trạng thái tắt; chỉ bật lúc cần và tắt
//! ngay khi người điều khiển rời đi, nên người ngồi trước máy không bao giờ gặp một màn hình thừa.

use super::displays::Area;
use super::modes::{self, Device};
use crate::place::{why, wide};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use x_agents_lang::t;

type Res<T> = Result<T, String>;

const KIND: &str = r"Root\MttVDD";
/// Nơi driver tìm xem file cài đặt của nó nằm ở đâu.
const KEY: &str = r"SOFTWARE\MikeTheTech\VirtualDisplayDriver";
const SETTINGS: &str = "vdd_settings.xml";
const INF: &str = "MttVDD.inf";
const FILES: [(&str, &[u8]); 4] = [
    (INF, include_bytes!("../../man-hinh-ao/MttVDD.inf")),
    ("MttVDD.dll", include_bytes!("../../man-hinh-ao/MttVDD.dll")),
    ("mttvdd.cat", include_bytes!("../../man-hinh-ao/mttvdd.cat")),
    ("LICENSE.txt", include_bytes!("../../man-hinh-ao/LICENSE.txt")),
];

/// Danh sách thiết bị của Windows, tự trả lại.
struct Devices(HDEVINFO);

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: mỗi danh sách chỉ có một chủ.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn blank() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
}

/// Màn hình ảo trong danh sách thiết bị, kể cả khi đang tắt.
fn find() -> Option<(Devices, SP_DEVINFO_DATA)> {
    // SAFETY: các vùng nhớ khai đúng cỡ và sống qua lời gọi.
    unsafe {
        let all = SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), null_mut(), 0);
        if all == INVALID_HANDLE_VALUE as HDEVINFO {
            return None;
        }
        let all = Devices(all);
        for i in 0.. {
            let mut one = blank();
            if SetupDiEnumDeviceInfo(all.0, i, &mut one) == 0 {
                return None;
            }
            let mut text = [0u16; 256];
            let (room, size) = (text.as_mut_ptr().cast(), size_of_val(&text) as u32);
            SetupDiGetDeviceRegistryPropertyW(
                all.0,
                &one,
                SPDRP_HARDWAREID,
                null_mut(),
                room,
                size,
                null_mut(),
            );
            let names = String::from_utf16_lossy(&text);
            if names.split('\0').any(|name| name.eq_ignore_ascii_case(KIND)) {
                return Some((all, one));
            }
        }
    }
    None
}

/// File cài đặt cho driver: những cỡ thường gặp, thêm đúng cỡ người xem muốn.
fn settings(want: Option<(u32, u32)>) -> String {
    let usual =
        [(1920, 1080), (1920, 1200), (1680, 1050), (1600, 900), (1440, 900), (1280, 800), (1280, 720)];
    let more = [(2560, 1600), (2560, 1440)];
    let mut sizes: Vec<_> = usual.into_iter().chain(more).collect();
    // Bộ nén cần cạnh chẵn, và lớn quá thì card nào cũng ì.
    let want = want.map(|(w, h)| (w & !1, h & !1));
    sizes.extend(want.filter(|(w, h)| (640..=3840).contains(w) && (480..=2400).contains(h)));
    sizes.sort_unstable();
    sizes.dedup();
    let each = |(w, h): &(u32, u32)| {
        format!(
            "<resolution><width>{w}</width><height>{h}</height><refresh_rate>60</refresh_rate></resolution>"
        )
    };
    let sizes: String = sizes.iter().map(each).collect();
    format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<vdd_settings><monitors><count>1</count></monitors>\
         <gpu><friendlyname>default</friendlyname></gpu><resolutions>{sizes}</resolutions>\
         <options><CustomEdid>false</CustomEdid><HardwareCursor>true</HardwareCursor>\
         <SDR10bit>false</SDR10bit><HDRPlus>false</HDRPlus><logging>false</logging>\
         <debuglogging>false</debuglogging></options></vdd_settings>\n"
    )
}

pub fn is_installed(folder: &Path) -> bool {
    folder.join(INF).is_file()
}

/// Cần quyền quản trị. Windows sẽ tự hỏi người dùng có tin nhà phát hành của driver không.
pub fn install(folder: &Path) -> Res<()> {
    if is_installed(folder) && find().is_some() {
        return Ok(());
    }
    if find().is_some() {
        return Err(t!("This machine already has a Virtual Display Driver from another program, \
             so X Agents leaves it alone. Remove it and try again.")
        .into());
    }
    let done = put_in(folder);
    if done.is_err() {
        let _ = remove(folder);
    }
    done
}

fn put_in(folder: &Path) -> Res<()> {
    let fail = |e: std::io::Error| t!("Could not copy the virtual display driver: {e}");
    std::fs::create_dir_all(folder).map_err(fail)?;
    for (name, bytes) in FILES {
        std::fs::write(folder.join(name), bytes).map_err(fail)?;
    }
    std::fs::write(folder.join(SETTINGS), settings(None)).map_err(fail)?;
    let place = wide(&folder.to_string_lossy());
    let inf = wide(&folder.join(INF).to_string_lossy());
    let kind = wide(KIND);
    // Danh sách tên phần cứng kết thúc bằng hai số 0.
    let kinds: Vec<u16> = kind.iter().copied().chain([0]).collect();
    // SAFETY: mọi chuỗi và cấu trúc sống qua lời gọi, cỡ khai đúng.
    unsafe {
        let size = size_of_val(&place[..]) as u32;
        let (key, name) = (wide(KEY), wide("VDDPATH"));
        let set = RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            place.as_ptr().cast(),
            size,
        );
        if set != ERROR_SUCCESS {
            return Err(t!("Could not write the virtual display settings (code {set})."));
        }
        let all = SetupDiCreateDeviceInfoList(&GUID_DEVCLASS_DISPLAY, null_mut());
        if all == INVALID_HANDLE_VALUE as HDEVINFO {
            return Err(why(t!("Could not add the device")));
        }
        let all = Devices(all);
        let mut one = blank();
        let class = wide("Display");
        let made = SetupDiCreateDeviceInfoW(
            all.0,
            class.as_ptr(),
            &GUID_DEVCLASS_DISPLAY,
            null(),
            null_mut(),
            DICD_GENERATE_ID,
            &mut one,
        ) != 0
            && SetupDiSetDeviceRegistryPropertyW(
                all.0,
                &mut one,
                SPDRP_HARDWAREID,
                kinds.as_ptr().cast(),
                size_of_val(&kinds[..]) as u32,
            ) != 0
            && SetupDiCallClassInstaller(DIF_REGISTERDEVICE, all.0, &one) != 0;
        if !made {
            return Err(why(t!("Could not add the device")));
        }
        let mut again = 0;
        let done = UpdateDriverForPlugAndPlayDevicesW(
            null_mut(),
            kind.as_ptr(),
            inf.as_ptr(),
            INSTALLFLAG_FORCE,
            &mut again,
        );
        if done == 0 {
            return Err(why(t!("Windows did not accept the virtual display driver")));
        }
    }
    // Vừa cài xong là nó bật ngay; tắt đi, để dành.
    switch(false)
}

/// Gỡ sạch. Không có thì thôi.
pub fn remove(folder: &Path) -> Res<()> {
    if !folder.exists() {
        return Ok(());
    }
    let mut again = 0;
    // SAFETY: tay nắm và chuỗi sống qua lời gọi.
    unsafe {
        if let Some((all, one)) = find()
            && DiUninstallDevice(null_mut(), all.0, &one, 0, &mut again) == 0
        {
            return Err(why(t!("Could not remove the virtual display")));
        }
        // Lấy driver ra khỏi kho của Windows. Không được thì nó cũng chỉ nằm đó.
        let inf = wide(&folder.join(INF).to_string_lossy());
        if DiUninstallDriverW(null_mut(), inf.as_ptr(), 0, &mut again) == 0 {
            crate::log(&why(t!("virtual display: could not take the driver out of the store")));
        }
        RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, wide(KEY).as_ptr(), wide("VDDPATH").as_ptr());
    }
    std::fs::remove_dir_all(folder).map_err(|e| t!("Could not delete {}: {e}", folder.display()))
}

fn switch(on: bool) -> Res<()> {
    let Some((_all, one)) = find() else {
        return Err(t!("There is no virtual display on this machine.").into());
    };
    // SAFETY: `one` là thiết bị vừa tìm thấy.
    let done = unsafe {
        if on {
            CM_Enable_DevNode(one.DevInst, 0)
        } else {
            CM_Disable_DevNode(one.DevInst, CM_DISABLE_PERSIST)
        }
    };
    let what = if on { t!("turn on") } else { t!("turn off") };
    crate::log(&format!("virtual display: {what}: {done}"));
    if done == CR_SUCCESS { Ok(()) } else { Err(t!("Could not {what} the virtual display (code {done}).")) }
}

fn has_name(device: &Device, name: &str) -> bool {
    let end = device.iter().position(|c| *c == 0).unwrap_or(device.len());
    String::from_utf16_lossy(&device[..end]).eq_ignore_ascii_case(name)
}

/// Tên của Windows cho màn hình ảo, nếu nó đang hiện.
fn shown() -> Option<Device> {
    // SAFETY: cấu trúc khai đúng cỡ và sống qua lời gọi.
    unsafe {
        for i in 0.. {
            let mut one: DISPLAY_DEVICEW = std::mem::zeroed();
            one.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut one, 0) == 0 {
                return None;
            }
            let id = String::from_utf16_lossy(&one.DeviceID);
            let ours = id.trim_end_matches('\0').eq_ignore_ascii_case(KIND);
            if ours && one.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0 {
                return Some(one.DeviceName);
            }
        }
    }
    None
}

/// Có màn hình thật nào đang cắm và bật không. Không hỏi được thì coi như có.
pub fn has_real() -> bool {
    let ours = shown().map(|d| String::from_utf16_lossy(&d).trim_end_matches('\0').to_owned());
    // SAFETY: hai mảng đúng số phần tử đã khai; mọi thứ sống qua lời gọi.
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != ERROR_SUCCESS {
            return true;
        }
        let mut all: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); paths as usize + 4];
        let mut sizes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); modes as usize + 8];
        (paths, modes) = (all.len() as u32, sizes.len() as u32);
        let asked = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            all.as_mut_ptr(),
            &mut modes,
            sizes.as_mut_ptr(),
            null_mut(),
        );
        if asked != ERROR_SUCCESS {
            return true;
        }
        all.iter().take(paths as usize).any(|path| {
            let mut name: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            name.header.adapterId = path.sourceInfo.adapterId;
            name.header.id = path.sourceInfo.id;
            DisplayConfigGetDeviceInfo(&mut name.header);
            let is_ours = ours.as_ref().is_some_and(|o| has_name(&name.viewGdiDeviceName, o));
            path.targetInfo.targetAvailable != 0 && !is_ours
        })
    }
}

/// Việc nên làm trước khi chụp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Go,
    Plug,
    Unplug,
    /// Chụp bằng GDI: khi không còn màn hình nào, đôi lúc cách này vẫn ra hình.
    Plain,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// Có màn hình thật.
    pub real: bool,
    /// Đã lâu mà không ra được hình nào.
    pub dark: bool,
    /// Có màn hình ảo để dùng, và lần này chưa thử hỏng.
    pub ready: bool,
    pub plugged: bool,
    /// Phải bật màn hình ảo dù Windows bảo có màn hình thật: nó có đó mà không ra hình.
    pub forced: bool,
    pub plain: bool,
}

pub fn step(s: Scene) -> Step {
    if s.plugged && s.real && !s.forced {
        return Step::Unplug;
    }
    if !s.plugged && s.ready && (!s.real || s.dark) {
        return Step::Plug;
    }
    if s.dark && !s.plain { Step::Plain } else { Step::Go }
}

#[derive(Default)]
pub struct Spare {
    plugged: bool,
    pub forced: bool,
}

impl Spare {
    /// Lần trước tắt ngang thì màn hình ảo có thể còn bật.
    pub fn new() -> Self {
        if crate::service::is_hand() && is_installed(&crate::service::spare_folder()) && shown().is_some() {
            let _ = switch(false);
        }
        Self::default()
    }

    /// Bật tắt thiết bị cần quyền hệ thống, tức là phải chạy trong dịch vụ.
    pub fn is_ready() -> bool {
        crate::service::is_hand() && is_installed(&crate::service::spare_folder())
    }

    pub fn is_plugged(&self) -> bool {
        self.plugged
    }

    /// Bật, chờ tới khi nó hiện ra, và để nó làm màn hình chính.
    pub fn plug(&mut self, want: Option<(u32, u32)>, forced: bool) -> Res<()> {
        let file = crate::service::spare_folder().join(SETTINGS);
        std::fs::write(file, settings(want)).map_err(|e| e.to_string())?;
        switch(true)?;
        (self.plugged, self.forced) = (true, forced);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            if let Some(device) = shown() {
                modes::make_main(&device);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.unplug();
        Err(t!("The virtual display is on, but Windows does not show it.").into())
    }

    pub fn unplug(&mut self) {
        if std::mem::take(&mut self.plugged)
            && let Err(e) = switch(false)
        {
            crate::log(&format!("virtual display: {e}"));
        }
        self.forced = false;
    }

    /// Màn hình ảo nằm thứ mấy trong danh sách.
    pub fn place(&self, all: &[Area]) -> Option<usize> {
        let device = self.plugged.then(shown)??;
        all.iter().position(|a| a.device == device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_screen_brings_the_spare_and_a_live_one_sends_it_away() {
        let ready = Scene { ready: true, ..Scene::default() };
        assert_eq!(step(Scene { real: true, ..ready }), Step::Go);
        assert_eq!(step(ready), Step::Plug);
        // Windows bảo có màn hình mà mãi không ra hình.
        assert_eq!(step(Scene { real: true, dark: true, ..ready }), Step::Plug);
        let on = Scene { plugged: true, ..ready };
        assert_eq!(step(on), Step::Go);
        assert_eq!(step(Scene { real: true, ..on }), Step::Unplug);
        assert_eq!(step(Scene { real: true, forced: true, ..on }), Step::Go);
    }

    #[test]
    fn without_a_spare_it_still_tries_the_plain_way_once() {
        let bare = Scene::default();
        assert_eq!(step(bare), Step::Go);
        assert_eq!(step(Scene { dark: true, ..bare }), Step::Plain);
        assert_eq!(step(Scene { dark: true, plain: true, ..bare }), Step::Go);
    }

    #[test]
    fn the_driver_is_told_the_size_the_viewer_wants() {
        let text = settings(Some((2561, 1664)));
        assert!(text.contains("<width>2560</width><height>1664</height>"));
        assert_eq!(settings(Some((1920, 1080))), settings(None));
        assert_eq!(settings(Some((9000, 10))), settings(None));
    }
}
