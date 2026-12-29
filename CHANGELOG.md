# Changelog

Notable changes to x-agents. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.1.7] - 2026-12-29

### Added

- When a terminal is open on two machines, a small label shows that it is sized for the other window. *Fit here* brings it back to this window, and *Fit all* does so for every open terminal. Typing, switching to the terminal or resizing the window also brings it back.
- A terminal sized for a larger window shrinks its text, so the whole screen stays visible.
- When a paired machine runs an older version, x-agents says so and can update it from here.
- Web pages of a project on a paired machine now open in the browser of the machine you sit at, sharp and without lag. x-agents brings the port over, along with the other ports of that project, so `localhost` links just work even when the other machine has no working browser. *Browser on that machine* is still one click away.
- When the browser cannot open, the message gives its exit code and says if the disk is full.

### Changed

- Terminals wait until the window stops moving before they change size, so agents redraw once instead of many times.

### Fixed

- On Windows, Chrome no longer quits right after opening when x-agents runs as administrator. It used to restart itself outside x-agents, so the pane said "Chrome was closed" and the page opened in a separate window.
- A terminal no longer stays small after the other window closes, disconnects or detaches.

## [0.1.6] - 2026-12-29

### Fixed

- An agent is only marked as done, and only sends a notification, when nothing it started is still running. While background commands, subagents or timers are left, its tab shows the same blue mark as the sidebar.

## [0.1.5] - 2026-12-29

### Added

- Pictures that agents print now show in the terminal, on this machine and on paired ones. Click a picture to open the original side by side, copy it or save it. Kitty, iTerm2 and Sixel graphics are supported.
- Clicking a link or a file path in a terminal shows where it can open: the system browser, the x-agents browser, next to the terminal or in the default app. Links that wrap over several lines are recognised. Settings › Terminal can open links right away instead.
- Projects can use folders outside of them. Agents opened in the project get access to them, and they show up in the file tree, in *Jump to anything* and in search. Right-click a project, or run `x-agents link <project> <folder>`.
- Drop files from Finder or Explorer into the file tree to copy them in, also on a paired machine, and drag files inside the tree to move them.
- The terminal font can be chosen in Settings › Appearance.
- Files on a paired machine can be downloaded from their right-click menu.

### Changed

- Scrolling in terminals follows the wheel and trackpad more closely and no longer jumps. Its speed can be changed in Settings › Terminal.
- The **+** menu names running websites by their page title and leaves out ports that agents open for themselves.
- Web pages from the **+** menu open inside the app.
- Without the browser plugin, words typed in the address bar are searched inside the pane with DuckDuckGo. Google keeps asking that browser for a CAPTCHA.
- File names with numbers sort by value, so `9` comes before `10`.

### Fixed

- The browser pane no longer reports that Chrome was closed while the page opens in a separate window. This happened when an earlier Chrome was still running.
- Text is no longer scrambled when a terminal wakes up in a window of another size.
- Web pages in the Chrome pane are sharp on high-density screens, and the pane no longer stays empty now and then.
- The Chrome pane returns to its page after the app restarts.
- Back and forward are dimmed when there is nowhere to go, a two-finger swipe goes back and forward, and long addresses scroll.
- On Windows, terminals use the current Microsoft console host. The one in older Windows versions dropped picture data and left empty frames.

## [0.1.4] - 2026-12-29

### Added

- The app, the command line and the installer speak English and Vietnamese. They follow the system language; change it in Settings › Appearance. More languages can be added with one file.
- Macs and Linux machines can also show a pairing code and accept connections, so any two machines can work together. Watching and controlling the screen still needs Windows on the other side.

### Changed

- Everything about other machines is on one page, *Remote machines*, which also has its own entry at the top of the sidebar.

## [0.1.3] - 2026-12-28

### Added

- <kbd>F11</kbd> on Windows and Linux and <kbd>⌃⌘F</kbd> on macOS switch to full screen.
- <kbd>Ctrl+C</kbd> copies the selected text in a terminal on Windows and Linux, and still interrupts when nothing is selected. <kbd>Ctrl+V</kbd> pastes.
- The standard macOS shortcuts to minimize the window, hide the app and hide the others.

### Changed

- <kbd>Ctrl</kbd> or <kbd>⌘</kbd> with <kbd>+</kbd>, <kbd>-</kbd> and <kbd>0</kbd> now zoom the whole app. Add <kbd>Alt</kbd> or <kbd>⌥</kbd> to change only the text size.
- Shortcuts on Windows and Linux use <kbd>Ctrl</kbd> instead of <kbd>Alt</kbd> and <kbd>Ctrl+Alt</kbd>, for example <kbd>Ctrl+1</kbd> to <kbd>Ctrl+9</kbd> for tabs, <kbd>Ctrl+T</kbd> and <kbd>Ctrl+P</kbd>. Shortcuts you changed yourself are kept.
- The file tree and old sessions panels no longer have their own close button under the window's close button. Their button in the title bar lights up while they are open, and closes them.
- Settings for remote control only list the Mac modifier keys on a Mac.

### Fixed

- The minimize, maximize and close buttons are handled by the app itself on Windows, and work in full screen.

## [0.1.2] - 2026-12-28

### Added

- Install on Windows with one PowerShell command, without the SmartScreen warning.

### Fixed

- The Windows app and its installer crashed as soon as they started. Versions 0.1.0 and 0.1.1 do not run on Windows.

## [0.1.1] - 2026-12-28

### Changed

- The usage bar at the bottom of the window is easier to read.

### Fixed

- The app is no longer removed when it crashes a few times right after the first install.

## [0.1.0] - 2026-12-28

First public release.

### Added

- Projects, Git worktrees and terminals that keep running after the window closes.
- Live status for Claude Code, Codex and Cursor, including sub-agents and several accounts.
- Projects and terminals on other machines, and remote control of Windows machines.
- Browser plugin shared by you and your agents.
- Signed automatic updates for Windows and macOS.

[Unreleased]: https://github.com/toantranmei/x-agents/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/toantranmei/x-agents/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/toantranmei/x-agents/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/toantranmei/x-agents/releases/tag/v0.1.0
