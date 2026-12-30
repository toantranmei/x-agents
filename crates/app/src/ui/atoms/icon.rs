//! Biểu tượng nét mảnh vẽ riêng cho app, nhúng thẳng vào file chạy.

use crate::ui::tokens::px;
use gpui::{AssetSource, Hsla, Img, Pixels, Result, SharedString, Styled, Svg, img, svg};
use std::borrow::Cow;

macro_rules! icons {
    ($($name:ident = $file:literal, $body:literal;)*) => {
        // Vài hình chỉ một hệ máy dùng tới.
        $(#[allow(dead_code)] pub const $name: &str = $file;)*
        const ALL: &[(&str, &str)] = &[$(($file, concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">"##,
            $body, "</svg>"
        ))),*];
    };
}

icons! {
    SIDEBAR = "sidebar.svg", r#"<rect x="1.8" y="3" width="12.4" height="10" rx="2"/><path d="M6 3v10"/>"#;
    CHAT = "chat.svg", r#"<path d="M3.800 2.800h8.400c.9 0 1.600.7 1.600 1.600v5.200c0 .9-.7 1.600-1.600 1.600H7.400L4.400 13.600v-2.400h-.6c-.9 0-1.600-.7-1.600-1.600V4.400c0-.9.7-1.600 1.600-1.600zM5.200 5.900h5.600M5.200 8.200h3.400"/>"#;
    SEND = "send.svg", r#"<path d="M8 13V3.400M3.900 7.300L8 3.200l4.100 4.100" stroke-width="1.700"/>"#;
    STOP = "stop.svg", r##"<rect x="4.600" y="4.600" width="6.800" height="6.800" rx="1.300" fill="#000"/>"##;
    PLUS = "plus.svg", r#"<path d="M8 3.2v9.6M3.2 8h9.6"/>"#;
    CLOSE = "close.svg", r#"<path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/>"#;
    MINIMIZE = "minimize.svg", r#"<path d="M3.5 8h9"/>"#;
    MAXIMIZE = "maximize.svg", r#"<rect x="3.7" y="3.7" width="8.6" height="8.6" rx="1.5"/>"#;
    GLOBE = "globe.svg", r#"<circle cx="8" cy="8" r="5.8"/><path d="M2.2 8h11.6M8 2.2c4 3.6 4 8 0 11.6M8 2.2c-4 3.6-4 8 0 11.6"/>"#;
    SOUND = "sound.svg", r#"<path d="M2.6 6.2v3.600h2.200L8 12.600V3.400L4.800 6.200zM10.300 5.900c1.200 1.200 1.200 3 0 4.200M12 4.200c2.100 2.100 2.100 5.500 0 7.600"/>"#;
    MUTED = "muted.svg", r#"<path d="M2.6 6.2v3.600h2.200L8 12.600V3.400L4.800 6.200zM10.600 6.400l3.200 3.200M13.800 6.400l-3.200 3.200"/>"#;
    POINT = "point.svg", r#"<path d="M13.600 6.400V3.600c0-.7-.5-1.200-1.200-1.200H3.600c-.7 0-1.200.5-1.200 1.200v8.800c0 .7.5 1.200 1.200 1.200h2.800"/><path d="M7.600 7.600l6.400 2.500-2.700 1.200-1.200 2.700z"/>"#;
    ARROW = "arrow.svg", r##"<path d="M3 1.800v11.400l3.100-2.700 1.900 4.200 2.300-1-1.900-4.100 4.200-.3z" fill="#000" stroke-width="1"/>"##;
    HAND = "hand.svg", r#"<path d="M4.600 8.800V4.400a.95.95 0 0 1 1.900 0v3.200M6.500 7.200V3a.95.95 0 0 1 1.900 0v4.200M8.400 7.200V3.700a.95.95 0 0 1 1.900 0v4M10.300 7.700V5.600a.95.95 0 0 1 1.900 0v4.200c0 2.500-1.500 4.200-3.900 4.200-1.700 0-2.700-.7-3.500-2.100L2.900 8.900c-.4-.8.700-1.500 1.300-.8l.9 1.100"/>"#;
    BLOCK = "block.svg", r#"<circle cx="8" cy="8" r="5.6"/><path d="M4.100 4.100l7.800 7.800"/>"#;
    NOTE = "note.svg", r#"<path d="M9.2 1.9H4.6c-.6 0-1.1.5-1.1 1.1v10c0 .6.5 1.1 1.1 1.1h6.8c.6 0 1.1-.5 1.1-1.1V5.2z"/><path d="M8 7v4.4M5.8 9.2h4.4"/>"#;
    DOC = "doc.svg", r#"<path d="M9.2 1.9H4.6c-.6 0-1.1.5-1.1 1.1v10c0 .6.5 1.1 1.1 1.1h6.800c.6 0 1.100-.5 1.100-1.100V5.200zM9.200 1.900v3.300h3.300"/><path d="M5.900 8.200h4.200M5.900 10.800h2.800"/>"#;
    PHONE = "phone.svg", r#"<rect x="4.2" y="1.8" width="7.6" height="12.4" rx="1.6"/><path d="M7.2 12h1.6"/>"#;
    GEAR = "gear.svg", r#"<path d="M12.49 6.61L14.09 6.83L14.09 9.17L12.49 9.39L12.16 10.19L13.13 11.48L11.48 13.13L10.19 12.16L9.39 12.49L9.17 14.09L6.83 14.09L6.61 12.49L5.81 12.16L4.52 13.13L2.87 11.48L3.84 10.19L3.51 9.39L1.91 9.17L1.91 6.83L3.51 6.61L3.84 5.81L2.87 4.52L4.52 2.87L5.81 3.84L6.61 3.51L6.83 1.91L9.17 1.91L9.39 3.51L10.19 3.84L11.48 2.87L13.13 4.52L12.16 5.81z"/><circle cx="8" cy="8" r="2.1"/>"#;
    HOME = "home.svg", r#"<path d="M2.6 7.6L8 3l5.400 4.600M4.200 6.400v6.400h7.600V6.400M6.800 12.800V9.400h2.400v3.400"/>"#;
    MORE = "more.svg", r#"<path d="M3.600 8v.1M8 8v.1M12.400 8v.1" stroke-width="2"/>"#;
    CHEVRON = "chevron.svg", r#"<path d="M6.2 4l4 4-4 4"/>"#;
    SEARCH = "search.svg", r#"<circle cx="7" cy="7" r="4.3"/><path d="M10.2 10.2l3.2 3.2"/>"#;
    TERMINAL = "terminal.svg", r#"<path d="M3 4.5L6.5 8 3 11.5M8.5 11.8H13"/>"#;
    SPLIT_RIGHT = "split-right.svg", r#"<rect x="1.8" y="3" width="12.4" height="10" rx="2"/><path d="M8 3v10"/>"#;
    SPLIT_DOWN = "split-down.svg", r#"<rect x="1.8" y="3" width="12.4" height="10" rx="2"/><path d="M1.8 8h12.4"/>"#;
    BRANCH = "branch.svg", r#"<circle cx="4.5" cy="3.7" r="1.7"/><circle cx="4.5" cy="12.3" r="1.7"/><circle cx="11.5" cy="5" r="1.7"/><path d="M4.5 5.4v5.2M11.5 6.7c0 2.6-7 1.2-7 3.9"/>"#;
    PIN = "pin.svg", r#"<path d="M5.6 2.2h4.8M6.4 2.2v4L4.2 9h7.6L9.6 6.2v-4M8 9v4.8"/>"#;
    UP = "up.svg", r#"<path d="M4 10l4-4 4 4"/>"#;
    DOWN = "down.svg", r#"<path d="M4 6l4 4 4-4"/>"#;
    EXPAND = "expand.svg", r#"<path d="M9.5 2.8h3.7v3.7M6.5 13.2H2.8V9.5M13 3L9.2 6.8M3 13l3.8-3.8"/>"#;
    BOLT = "bolt.svg", r#"<path d="M8.8 1.8L3.6 9h3.8l-.4 5.2L12.4 7H8.6z"/>"#;
    UNDO = "undo.svg", r#"<path d="M5.4 3.200L2.600 6l2.800 2.800M2.800 6h6.400a3.700 3.700 0 0 1 0 7.400H6"/>"#;
    RELOAD = "reload.svg", r#"<path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.6v2.6h-2.6"/>"#;
    BACK = "back.svg", r#"<path d="M9.8 4l-4 4 4 4"/>"#;
    CHECK = "check.svg", r#"<path d="M3.8 8.4l2.8 2.8 5.6-6"/>"#;
    EXTERNAL = "external.svg", r#"<path d="M8.8 3.2h4v4M12.6 3.4L7.4 8.6M6.6 4.2H4.4c-.7 0-1.2.5-1.2 1.2v6.2c0 .7.5 1.2 1.2 1.2h6.2c.7 0 1.2-.5 1.2-1.2V9.4"/>"#;
    DIFF = "diff.svg", r#"<path d="M9.300 1.900H4.600c-.6 0-1.100.5-1.100 1.100v10c0 .6.5 1.100 1.100 1.100h6.800c.6 0 1.100-.5 1.100-1.100V5.100zM8 5.200v3.600M6.200 7h3.600M6.200 11.300h3.600"/>"#;
    RING = "ring.svg", r#"<circle cx="8" cy="8" r="5.4" stroke-opacity="0.28" stroke-width="2"/><path d="M8 2.6a5.4 5.4 0 0 1 5.4 5.4" stroke-width="2"/>"#;
    PLUG = "plug.svg", r#"<path d="M5.800 2.200v3M10.200 2.200v3M4 5.200h8v2.300a4 4 0 0 1-8 0zM8 11.500v2.700"/>"#;
    PULSE = "pulse.svg", r#"<path d="M1.6 8.4h2.6l2-5.2 3.4 9.6 1.9-4.4h2.9" stroke-width="1.6"/>"#;
    STOPPED = "stopped.svg", r#"<circle cx="8" cy="8" r="6"/><rect x="5.9" y="5.9" width="4.2" height="4.2" rx=".6"/>"#;
    FAILED = "failed.svg", r#"<circle cx="8" cy="8" r="6"/><path d="M8 4.9v3.7M8 11v.1"/>"#;
    ASK = "ask.svg", r#"<circle cx="8" cy="8" r="6"/><path d="M6.2 6.3c.2-1 1-1.6 1.9-1.6 1 0 1.8.6 1.8 1.6 0 1.3-1.8 1.4-1.8 2.7M8.1 11.2v.1"/>"#;
    DONE = "done.svg", r#"<circle cx="8" cy="8" r="6"/><path d="M5.4 8.2l1.8 1.8 3.4-3.8"/>"#;
    IDLE = "idle.svg", r#"<circle cx="8" cy="8" r="5.6" stroke-dasharray="1.6 2.2"/>"#;
    TREE = "tree.svg", r#"<path d="M1.800 12V4.600c0-.7.5-1.200 1.200-1.200h3l1.600 1.800H13c.7 0 1.200.5 1.200 1.200V12c0 .7-.5 1.200-1.200 1.200H3c-.7 0-1.200-.5-1.200-1.200zM5 8.200h6M5 10.600h3.600"/>"#;
    DISK = "disk.svg", r#"<path d="M2 9.200h12M4.400 3.400h7.200c.5 0 .9.300 1.100.8L14 9.200V12c0 .7-.6 1.300-1.300 1.300H3.300C2.600 13.300 2 12.700 2 12V9.200l1.300-5c.2-.5.600-.8 1.100-.8zM4.700 11.300v.1M7 11.300v.1"/>"#;
    PALETTE = "palette.svg", r#"<path d="M8 2.2a5.8 5.8 0 1 0 0 11.6c1 0 1.5-.7 1.5-1.4 0-1-.9-1.1-.9-2 0-.7.6-1.1 1.3-1.100h1.700c1.3 0 2.2-.9 2.2-2.200C13.8 4.2 11.2 2.2 8 2.200z"/><path d="M5.2 7.900v.1M6.8 5.300v.1M9.8 5.200v.1"/>"#;
    BELL = "bell.svg", r#"<path d="M4.2 10.800V7a3.8 3.8 0 0 1 7.6 0v3.800l1 1.200H3.200zM6.8 13.800h2.4"/>"#;
    KEYBOARD = "keyboard.svg", r#"<rect x="1.8" y="4" width="12.4" height="8" rx="1.6"/><path d="M4.5 6.700v.1M7 6.700v.1M9.3 6.700v.1M11.6 6.700v.1M5.2 9.500h5.6"/>"#;
    SLIDERS = "sliders.svg", r#"<path d="M2.4 5h6.200M12.200 5h1.400M2.400 11h1.400M7.400 11h6.200"/><circle cx="10.400" cy="5" r="1.800"/><circle cx="5.600" cy="11" r="1.800"/>"#;
    LAPTOP = "laptop.svg", r#"<rect x="3" y="3.2" width="10" height="7" rx="1.2"/><path d="M1.6 12.800h12.8"/>"#;
    SCREEN = "screen.svg", r#"<rect x="1.8" y="2.8" width="12.4" height="8.2" rx="1.5"/><path d="M5.5 13.500h5M8 11v2.5"/>"#;
    COPY = "copy.svg", r#"<rect x="5.6" y="5.6" width="8" height="8" rx="1.5"/><path d="M10.4 5.400V3.900c0-.8-.7-1.500-1.500-1.500h-5c-.8 0-1.500.7-1.500 1.500v5c0 .8.7 1.500 1.500 1.500h1.500"/>"#;
    CLIPBOARD = "clipboard.svg", r#"<rect x="3.2" y="3.2" width="9.6" height="10.8" rx="1.500"/><path d="M6 3.200c0-.8.600-1.400 1.400-1.400h1.200c.8 0 1.400.6 1.400 1.400v1H6z"/>"#;
    SELECT = "select.svg", r#"<rect x="2.4" y="2.400" width="11.2" height="11.2" rx="2" stroke-dasharray="2 1.700"/><path d="M5.5 6.600h5M5.500 9.400h3.200"/>"#;
    PENCIL = "pencil.svg", r#"<path d="M3 13l.7-3L10.600 3.100a1.300 1.300 0 0 1 1.900 0l.4.400a1.300 1.300 0 0 1 0 1.900L6 12.300z"/>"#;
    ERASER = "eraser.svg", r#"<path d="M6.200 13.200L2.700 9.700a1.200 1.200 0 0 1 0-1.700l5.100-5.100a1.200 1.200 0 0 1 1.700 0l3.600 3.600a1.200 1.200 0 0 1 0 1.700l-5 5zM5.200 5.500l5.300 5.300M6 13.200h7.400"/>"#;
    EVEN = "even.svg", r#"<rect x="1.8" y="3" width="12.4" height="10" rx="2"/><path d="M6 3v10M10 3v10"/>"#;
    LINK = "link.svg", r#"<path d="M6.700 9.300l2.600-2.600M7.300 4.800l1.300-1.300a2.700 2.700 0 0 1 3.900 3.900L11.200 8.700M8.700 11.200l-1.300 1.300a2.700 2.700 0 0 1-3.900-3.900L4.800 7.300"/>"#;
    EYE = "eye.svg", r#"<path d="M1.800 8S4 3.800 8 3.800 14.200 8 14.200 8 12 12.200 8 12.200 1.800 8 1.800 8z"/><circle cx="8" cy="8" r="1.900"/>"#;
    FOLDER_NEW = "folder-new.svg", r#"<path d="M1.8 12V4.6c0-.7.5-1.2 1.2-1.2h3l1.6 1.8H13c.7 0 1.2.5 1.2 1.2V12c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2zM8 7.300v3.600M6.200 9.100h3.600"/>"#;
    PAST = "past.svg", r#"<path d="M3.200 5.200A5.800 5.800 0 1 1 2.200 8.400M2.600 2.600v2.900h2.900M8 5v3.200l2.200 1.300"/>"#;
    LOCK = "lock.svg", r#"<rect x="3.2" y="7" width="9.600" height="6.400" rx="1.400"/><path d="M5.300 7V5a2.700 2.700 0 0 1 5.400 0v2"/>"#;
    CLOCK = "clock.svg", r#"<circle cx="8" cy="8" r="5.8"/><path d="M8 4.700V8l2.300 1.500"/>"#;
    TRASH = "trash.svg", r#"<path d="M2.800 4.300h10.400M6.200 4.300V2.800h3.600v1.500M4.200 4.300l.6 8.200c0 .6.5 1 1.100 1h4.200c.6 0 1.100-.4 1.100-1l.6-8.200M6.800 7v3.700M9.200 7v3.700"/>"#;
    CLOUD = "cloud.svg", r#"<path d="M5.200 11.200H4.600a2.900 2.900 0 0 1-.3-5.800 3.900 3.900 0 0 1 7.500.7 2.600 2.600 0 0 1-.2 5.100h-.8M8 7.800v5.400M6 11.400l2 2 2-2"/>"#;
    WORKTREE = "worktree.svg", r#"<circle cx="4.500" cy="3.700" r="1.700"/><circle cx="4.500" cy="12.300" r="1.700"/><path d="M4.500 5.400v5.200M4.500 9.200c0-2 1.200-2.900 3.300-2.900M11.300 3.900v4.800M8.900 6.300h4.800"/>"#;
    BOT = "bot.svg", r#"<rect x="2.6" y="5" width="10.8" height="8" rx="2.4"/><path d="M8 5V2.600M6 8.400v1M10 8.400v1M6.400 11.100h3.200"/>"#;
    PEOPLE = "people.svg", r#"<circle cx="6" cy="5.600" r="2.200"/><path d="M1.900 12.800c.3-2.300 1.900-3.600 4.100-3.600s3.800 1.300 4.100 3.600M10.200 3.600a2.200 2.200 0 0 1 0 4.100M11.700 9.600c1.300.5 2.200 1.600 2.400 3.200"/>"#;
    PAUSE = "pause.svg", r#"<path d="M5.800 4v8M10.200 4v8" stroke-width="1.700"/>"#;
    PLAY = "play.svg", r##"<path d="M5.200 3.600v8.800L12.200 8z" fill="#000"/>"##;
    SPARK = "spark.svg", r#"<path d="M8 2.200l1.400 4.400L13.800 8l-4.400 1.400L8 13.800 6.600 9.400 2.200 8l4.400-1.400z"/>"#;
    FACE_SMILE = "face-smile.svg", r#"<path d="M5.400 6.300v.8M10.600 6.300v.8" stroke-width="1.900"/><path d="M5.200 10c1.600 1.600 4 1.600 5.600 0"/>"#;
    FACE_CALM = "face-calm.svg", r#"<path d="M4.300 7.100c.6-.8 1.600-.8 2.200 0M9.500 7.100c.6-.8 1.600-.8 2.200 0M6.200 10.500h3.600"/>"#;
    FACE_GLASSES = "face-glasses.svg", r#"<circle cx="5.200" cy="7" r="1.900"/><circle cx="10.800" cy="7" r="1.900"/><path d="M7.100 7h1.800M6.400 11.200h3.200"/>"#;
    FACE_ONE = "face-one.svg", r##"<circle cx="8" cy="7" r="2.700"/><circle cx="8" cy="7" r=".6" fill="#000"/><path d="M5.800 11.700h4.400"/>"##;
    FACE_CAT = "face-cat.svg", r#"<path d="M3.400 5.400L4.400 2.600l2 1.600h3.200l2-1.600 1 2.800"/><path d="M5.600 7.200v.6M10.400 7.200v.6" stroke-width="1.800"/><path d="M5.800 10.500c.7.900 1.700.9 2.200 0 .5.9 1.500.9 2.200 0"/>"#;
    FACE_ROBOT = "face-robot.svg", r#"<path d="M8 4.200V2.400M3.600 4.200h8.800v7.600H3.600z"/><path d="M6 7v.8M10 7v.8" stroke-width="1.700"/><path d="M6.200 10h3.600"/>"#;
    FACE_WINK = "face-wink.svg", r#"<path d="M5.400 6.300v.8" stroke-width="1.900"/><path d="M9.300 6.800h2.600M5.400 9.900c1.300 2 3.900 2 5.200 0z"/>"#;
    FACE_GHOST = "face-ghost.svg", r#"<path d="M3.800 13V7a4.200 4.200 0 0 1 8.400 0v6l-1.700-1.300L8.800 13 8 12.200 7.200 13l-1.700-1.300z"/><path d="M6.300 7v.6M9.700 7v.6" stroke-width="1.700"/>"#;
    FOLDER = "folder.svg", r#"<path d="M1.8 12V4.6c0-.7.5-1.2 1.2-1.2h3l1.6 1.8H13c.7 0 1.2.5 1.2 1.2V12c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2z"/>"#;
}

/// Dấu hiệu thật của từng hãng, xem `bieu-tuong/hang/NGUON.md`.
pub const CLAUDE: &str = "hang/claude.svg";
pub const CODEX: &str = "hang/codex.svg";
pub const CURSOR: &str = "hang/cursor.svg";
const BRANDS: &[(&str, &str)] = &[
    (CLAUDE, include_str!("../../../bieu-tuong/hang/claude.svg")),
    (CODEX, include_str!("../../../bieu-tuong/hang/codex.svg")),
    (CURSOR, include_str!("../../../bieu-tuong/hang/cursor.svg")),
];

pub struct Icons;

const LOGO: &str = "logo.svg";

/// Dấu hiệu của x-agents, có màu riêng nên không đi theo màu chữ.
pub fn logo(size: Pixels) -> Img {
    img(LOGO).flex_none().size(size)
}

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            // Bỏ lề của biểu tượng app, và vẽ nhỏ thôi: để cỡ gốc 1024 thì tốn mười mấy MB cho một hình bé xíu.
            let whole = include_str!("../../../bieu-tuong/x-agents.svg");
            let small = r#"width="64" height="64" viewBox="100 100 824 824""#;
            return Ok(Some(whole.replacen(r#"viewBox="0 0 1024 1024""#, small, 1).into_bytes().into()));
        }
        Ok(ALL
            .iter()
            .chain(BRANDS)
            .find(|(name, _)| *name == path)
            .map(|(_, body)| Cow::Borrowed(body.as_bytes())))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ALL.iter().chain(BRANDS).map(|(name, _)| (*name).into()).collect())
    }
}

pub fn glyph(name: &'static str, tint: Hsla) -> Svg {
    svg().path(name).flex_none().size(px(14.)).text_color(tint)
}
