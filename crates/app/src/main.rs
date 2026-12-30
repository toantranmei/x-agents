//! Cửa sổ của x-agents. Mọi thứ sống lâu nằm ở daemon; đóng app không dừng việc gì.

// Không kéo theo cửa sổ lệnh đen trên Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ask;
mod bell;
mod code;
mod desk;
mod diff;
mod frames;
mod fresh;
mod guess;
mod highlight;
mod keys;
mod launcher;
mod layout;
mod links;
mod markdown;
mod office;
#[cfg(target_os = "macos")]
mod permits;
mod pictures;
mod plugins;
mod root;
mod serve;
mod shortcuts;
mod signal;
mod syntax;
mod talk;
mod theme;
mod ui;

use gpui::*;
use root::*;
use ui::atoms::{icon, input};
use x_agents_core::daemon;
use x_agents_core::paths::Paths;
use x_agents_lang::t;

/// Biểu tượng của app, đủ màu.
pub const LOGO: &[u8] = include_bytes!("../bieu-tuong/x-agents.png");

x_agents_lang::watch!();

fn main() {
    fresh::own_exe();
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };
    x_agents_lang::load(&paths.home);
    // Cùng một file chạy được cả hai vai, nên app luôn tự mở được daemon đúng bản của nó.
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let Some(done) = daemon::by_words(&paths, &words) {
        if let Err(e) = done {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(unix)]
    if let Some(done) = x_agents_meet::control::by_words(&paths, &words) {
        if let Err(e) = done {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(done) = x_agents_meet::by_words(&paths, &words) {
        if let Err(e) = done {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if words.first().is_some_and(|w| w == fresh::WAIT) {
        fresh::wait_for_the_old_one();
    }
    // Bản vừa cài mà mở mấy lần vẫn không trụ nổi thì bản cũ đã được trả về chỗ, mở nó lên.
    if x_agents_update::note_start(&paths.home) == x_agents_update::Start::PutBack {
        let _ = std::process::Command::new(fresh::own_exe()).spawn();
        return;
    }
    note_crashes(paths.home.join("loi.txt"));
    gpui_platform::application().with_assets(icon::Icons).run(move |cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &HideApp, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.set_global(desk::choice::Choices::load(paths.home.join("ghep/lua-chon.json")));
        shortcuts::set_changed(load_keys(&paths));
        bind_all(cx);
        #[cfg(unix)]
        cx.background_spawn(async { x_agents_meet::control::tend() }).detach();
        fresh::start(paths.home.clone(), cx);
        plugins::start(paths.clone(), cx);
        cx.on_window_closed(|cx, id| {
            root::windows::closed(id, cx);
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        serve::start(&paths.home);
        if let Err(e) = root::windows::open(paths, None, cx) {
            eprintln!("{e}");
            return cx.quit();
        }
        bell::start(cx);
        cx.activate(true);
    });
}

/// Mở app bằng cách bấm đúp thì không ai thấy chữ in ra, nên lý do sập phải nằm trong file.
fn note_crashes(file: std::path::PathBuf) {
    let show = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let trace = std::backtrace::Backtrace::force_capture();
        let text = format!(
            "[{}] x-agents {}\n{info}\n{trace}\n\n",
            x_agents_core::status::now(),
            x_agents_core::BUILD
        );
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
            let _ = file.write_all(text.as_bytes());
        }
        show(info);
    }));
}

fn load_keys(paths: &Paths) -> std::collections::BTreeMap<String, String> {
    std::fs::read(paths.keys()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Gắn lại toàn bộ phím. Menu của macOS đọc phím từ đây nên cũng phải đặt lại.
pub fn bind_all(cx: &mut App) {
    cx.clear_key_bindings();
    cx.bind_keys(input::bindings());
    let own = shortcuts::bindings(cx);
    cx.bind_keys(own);
    cx.bind_keys(bindings());
    cx.set_menus(menus());
}

/// Phím cố định: những phím đi theo thói quen chung, hoặc chỉ có nghĩa trong một ô.
fn bindings() -> Vec<KeyBinding> {
    let mac = cfg!(target_os = "macos");
    let mut all = vec![
        KeyBinding::new(if mac { "cmd-c" } else { "ctrl-shift-c" }, Copy, Some("Terminal")),
        KeyBinding::new(if mac { "cmd-v" } else { "ctrl-shift-v" }, Paste, Some("Terminal")),
        KeyBinding::new(if mac { "cmd-a" } else { "ctrl-alt-shift-a" }, SelectAll, Some("Terminal")),
        // Shift+= và phím + bên bàn phím số.
        KeyBinding::new(if mac { "cmd-+" } else { "ctrl-+" }, ScaleUp, None),
        KeyBinding::new(if mac { "cmd-]" } else { "alt-right" }, NextPane, Some("Terminal")),
        KeyBinding::new(if mac { "cmd-[" } else { "alt-left" }, PreviousPane, Some("Terminal")),
        KeyBinding::new("cmd-}", NextTab, None),
        KeyBinding::new("cmd-{", PreviousTab, None),
        KeyBinding::new("escape", Cancel, Some("Dialog")),
        KeyBinding::new(if mac { "cmd-g" } else { "f3" }, FindNext, Some("Find")),
        KeyBinding::new(if mac { "cmd-shift-g" } else { "shift-f3" }, FindPrevious, Some("Find")),
        KeyBinding::new(if mac { "cmd-enter" } else { "ctrl-enter" }, Confirm, Some("Commit")),
        KeyBinding::new("escape", Cancel, Some("Commit")),
        KeyBinding::new("enter", Confirm, Some("Address")),
        KeyBinding::new("escape", Cancel, Some("Address")),
        KeyBinding::new("down", MenuDown, Some("Address")),
        KeyBinding::new("up", MenuUp, Some("Address")),
        KeyBinding::new(if mac { "cmd-c" } else { "ctrl-c" }, Copy, Some("Web")),
        KeyBinding::new(if mac { "cmd-v" } else { "ctrl-v" }, Paste, Some("Web")),
        KeyBinding::new("escape", Cancel, Some("Find")),
        KeyBinding::new("enter", FindPrevious, Some("Find")),
        KeyBinding::new("shift-enter", FindNext, Some("Find")),
        KeyBinding::new(if mac { "cmd-c" } else { "ctrl-c" }, Copy, Some("Code")),
        KeyBinding::new(if mac { "cmd-a" } else { "ctrl-a" }, SelectAll, Some("Code")),
        KeyBinding::new("escape", Cancel, Some("Chat")),
        KeyBinding::new(if mac { "cmd-enter" } else { "ctrl-enter" }, Confirm, Some("Chat")),
        KeyBinding::new("up", MenuUp, Some("ChatPopup > TextArea")),
        KeyBinding::new("down", MenuDown, Some("ChatPopup > TextArea")),
        KeyBinding::new("tab", NextField, Some("ChatPopup > TextArea")),
        KeyBinding::new("escape", Cancel, Some("FindFile")),
        KeyBinding::new("enter", FindNext, Some("FindFile")),
        KeyBinding::new("shift-enter", FindPrevious, Some("FindFile")),
        KeyBinding::new(if mac { "cmd-g" } else { "f3" }, FindNext, Some("Code")),
        KeyBinding::new(if mac { "cmd-shift-g" } else { "shift-f3" }, FindPrevious, Some("FindFile")),
        KeyBinding::new("escape", Cancel, Some("Rename")),
        KeyBinding::new("enter", Confirm, Some("Rename")),
        KeyBinding::new("escape", Cancel, Some("Settings")),
        KeyBinding::new("tab", NextField, Some("Settings")),
        KeyBinding::new("up", MenuUp, Some("Grep")),
        KeyBinding::new("down", MenuDown, Some("Grep")),
        KeyBinding::new("enter", Confirm, Some("Grep")),
        KeyBinding::new("up", MenuUp, Some("Changes")),
        KeyBinding::new("down", MenuDown, Some("Changes")),
        KeyBinding::new("space", ToggleItem, Some("Changes")),
        KeyBinding::new("escape", Cancel, Some("ContextMenu")),
        KeyBinding::new("enter", Confirm, Some("ContextMenu")),
        KeyBinding::new("up", MenuUp, Some("ContextMenu")),
        KeyBinding::new("down", MenuDown, Some("ContextMenu")),
        KeyBinding::new("escape", Cancel, Some("TabMenu")),
        KeyBinding::new("enter", Confirm, Some("TabMenu")),
        KeyBinding::new("up", MenuUp, Some("Starter")),
        KeyBinding::new("down", MenuDown, Some("Starter")),
        KeyBinding::new("enter", Confirm, Some("Starter")),
        KeyBinding::new("enter", Confirm, Some("Welcome")),
        KeyBinding::new("escape", Cancel, Some("Welcome")),
        KeyBinding::new("up", MenuUp, Some("TabMenu")),
        KeyBinding::new("down", MenuDown, Some("TabMenu")),
        KeyBinding::new("tab", NextField, Some("TabMenu")),
        KeyBinding::new("escape", Cancel, Some("Search")),
        KeyBinding::new("enter", Confirm, Some("Search")),
        KeyBinding::new("enter", Confirm, Some("Dialog")),
        KeyBinding::new("tab", NextField, Some("Dialog")),
        KeyBinding::new(if mac { "cmd-q" } else { "ctrl-shift-q" }, Quit, None),
    ];
    let mac_keys = ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9"];
    let other_keys =
        ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9"];
    if mac {
        all.push(KeyBinding::new("cmd-m", Minimize, None));
        all.push(KeyBinding::new("cmd-h", HideApp, None));
        all.push(KeyBinding::new("cmd-alt-h", HideOthers, None));
    } else {
        // Hai phím quen tay từ thời DOS, terminal nào trên Windows cũng nhận.
        all.push(KeyBinding::new("shift-insert", Paste, Some("Terminal")));
        all.push(KeyBinding::new("ctrl-insert", Copy, Some("Terminal")));
    }
    for (index, keys) in if mac { mac_keys } else { other_keys }.into_iter().enumerate() {
        all.push(KeyBinding::new(keys, GoToTab { index }, None));
    }
    all
}

fn menus() -> Vec<Menu> {
    vec![
        Menu::new("x-agents").items([
            MenuItem::action(t!("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(t!("Hide X Agents"), HideApp),
            MenuItem::action(t!("Hide Others"), HideOthers),
            MenuItem::separator(),
            MenuItem::action(t!("Quit X Agents"), Quit),
        ]),
        Menu::new(t!("File")).items([
            MenuItem::action(t!("Add project…"), AddProject),
            MenuItem::action(t!("New worktree…"), NewWorktree),
            MenuItem::action(t!("Bots"), ShowBots),
            MenuItem::action(t!("Disk…"), CleanUp),
            MenuItem::separator(),
            MenuItem::action(t!("Move worktree to a new window"), NewWindow),
            MenuItem::separator(),
            MenuItem::action(t!("New tab"), NewTab),
            MenuItem::action(t!("Open agent"), NewAgent),
            MenuItem::action(t!("Reopen closed tab"), ReopenTab),
            MenuItem::action(t!("Rename tab"), RenameTab),
            MenuItem::action(t!("Split right"), SplitRight),
            MenuItem::action(t!("Split down"), SplitDown),
            MenuItem::action(t!("Close terminal"), CloseTerminal),
        ]),
        Menu::new(t!("Edit")).items([
            MenuItem::action(t!("Copy"), Copy),
            MenuItem::action(t!("Paste"), Paste),
            MenuItem::action(t!("Select all"), SelectAll),
            MenuItem::action(t!("Clear terminal"), ClearTerminal),
            MenuItem::action(t!("Find…"), FindText),
            MenuItem::action(t!("Search the project…"), FindInFiles),
        ]),
        Menu::new(t!("View")).items([
            MenuItem::action(t!("Jump to…"), Jump),
            MenuItem::separator(),
            MenuItem::action(t!("Show or hide the project sidebar"), ToggleSidebar),
            MenuItem::action(t!("File tree"), ToggleTree),
            MenuItem::action(t!("Zoom the selected pane"), ZoomPane),
            MenuItem::action(t!("Changes and commit"), ShowChanges),
            MenuItem::action(t!("Commit history"), ShowHistory),
            MenuItem::action(t!("Switch branch…"), SwitchBranch),
            MenuItem::action(t!("Browser"), ShowWeb),
            MenuItem::separator(),
            MenuItem::action(t!("Zoom in where you are"), ScaleUp),
            MenuItem::action(t!("Zoom out where you are"), ScaleDown),
            MenuItem::action(t!("Reset the zoom where you are"), ScaleReset),
            MenuItem::separator(),
            MenuItem::action(t!("Zoom in the app"), ZoomIn),
            MenuItem::action(t!("Zoom out the app"), ZoomOut),
            MenuItem::action(t!("Reset app zoom"), ZoomReset),
        ]),
        Menu::new(t!("Window")).items([
            MenuItem::action(t!("Minimize"), Minimize),
            MenuItem::action(t!("Full screen"), FullScreen),
        ]),
    ]
}
