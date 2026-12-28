# Changelog

Notable changes to x-agents. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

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
