# Changelog

Notable changes to X Agents. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.1.9] - 2026-12-30

### Added

- **Bots**: agents with a name, a memory and a job, listed at the top left. Each has a main chat, a list of items, automations and settings, and runs on your own Claude, Codex or Cursor. When a bot needs a decision it asks with buttons; *Everything that needs you* (`Cmd+Shift+I`, `Ctrl+Shift+I`) shows the questions and permission requests of all bots in one place. 25 templates to start from. Nothing runs on a schedule until you turn it on.
- **Workers**: a bot, a chat or a terminal agent hands a task to another agent with `x-agents worker start`, in its own worktree if needed, and gets the report back by itself. Tasks can wait for each other, and four run at a time unless you change it.
- **Automations**: on a schedule, at a time, when something happens on GitHub (15 events, through your own `gh`), or when a program calls a local address. They ask an agent, run a plain command without one, or send you a message. A run is skipped when the last one is still going, or when your check command says there is nothing to do. Also for projects, without a bot: `x-agents auto`.
- **Groups**: talk to several bots in one place. `@Name` asks one, and they can call each other in.
- Write to a bot from Telegram, directly from this machine. Nobody else gets an answer until you allow them.
- A bot can look around on a schedule and suggest what to do next, tidy its memory at night, and have MCP tools of its own. These are off until you turn them on.
- When a bot's chat stops at the usage limit, it goes on by itself once the limit resets. Or at once, with another account or agent you list in the bot's settings: another account keeps the whole conversation, another agent gets a written handover. `x-agents bot move` does it by hand.
- **Workers on another machine**: turn a machine on under *Other machines* in the bots overview, and bots can start workers there. They work in their own worktrees and report back, also while the window is closed or after the connection drops. A machine only takes tasks once you allow it.
- Threads in groups: reply to one message without mixing it into the rest.
- Bring a bot over from OpenClaw, Hermes or any folder with a `SOUL.md`. You see what comes over first, schedules arrive switched off, and files that look like they hold a key stay behind.
- Use your own picture for a bot.
- **Disk, large files by app**: every file over 50 MB says which app, game or project it belongs to, whether it is safe to delete, and the right way to remove it. Files that are part of an app or of the system are shown but cannot be ticked. They can also be grouped by type or by size.
- **Disk remembers the last scan**: open it again and the figures are there at once, while X Agents looks only at what changed since. The lists of apps and projects are kept too.
- **Accounts** (Settings › Accounts): every GitHub and GitLab account signed in on each machine. Add another, change the default, sign out, and choose the account of each project. Its terminals, chats, bots and git over https then use that account, while other projects keep theirs. `gh` and `glab` still hold the sign-ins; X Agents stores no token. Also `x-agents account`.
- Settings › Agents shows the version of Git, GitHub CLI, GitLab CLI, Claude, Codex and Cursor, and updates the ones that have a newer release. It can install GitLab CLI too.
- **Uninstall without a window on Windows**: the Disk page runs an app's uninstaller silently when it has a way to do that. Apps that insist on their own window are marked before you choose them. Apps installed for the whole machine still bring up the Windows permission prompt, unless you turn on *Do not ask for permission* on that machine (Settings › Remote machines, off by default). Steam games are removed without a question.
- **Permissions** (Settings › Permissions, macOS): what X Agents may do, what each permission is for, and a button to the right page of System Settings. When macOS blocks a folder, the error says so.
- **See the agent work in the browser**: while an agent drives a page, its edge glows and a pointer flies to what it clicks. The same pointer sits on the icon of its tab. If you are watching, the click waits for the pointer to land (a quarter of a second); if not, the agent is not slowed down. Works for pages on a paired machine too.
- **Chat commands**: `/usage`, `/context`, `/status`, `/mcp` and `/help` open a panel above the message box: plan limits with the time left and the pace, cost and tokens per model, what fills the context and when it will be summarized, MCP servers and their state. They also work while the agent is busy.
- `/model`, `/effort`, `/permissions`, `/plan`, `/clear`, `/resume`, `/rewind`, `/rename`, `/diff`, `/copy`, `/export`, `/memory`, `/login` and `/terminal` work in every chat. A command that only exists on the agent's own screen says so and opens it in a terminal, with the same account. A mistyped command suggests the right one instead of going to the agent.
- **Files a turn changed** are listed at the end of the turn, with the lines added and removed. Choose a name to open the file at the first change, a row to see the diff in place, or *All changes*. File names on the agent's steps open the same way.
- Pictures the agent reads show in the chat.
- Folders under *Elsewhere* (open tabs outside your projects) have two buttons: add the folder to projects, or close everything in it.
- Settings › Agents shows which programs are missing (Git, GitHub CLI, Claude, Codex, Cursor) and installs or signs in to them with the official command, in a terminal you can watch.
- An Office plugin shows Word, Excel and PowerPoint files, on this machine or a paired one, without Office installed. Documents and slides open as pages you can zoom, search and copy from; workbooks open as tables, one tab per sheet. It is for reading: use *Open in the default app* to edit, and the view follows the file.
- Find works in tables, ignoring case and accents.
- Codex and Cursor can learn the `x-agents` command, so they open other agents, make worktrees and use the browser the right way. Settings › Agents shows the file for each and writes it only when you choose *Install*; it is kept up to date from then on, left alone if you change it, and removed with *Remove*. Also `x-agents guide install codex`. Claude already knew.
- `.` stands for the project you are in: `x-agents wt new . fix/login`.

### Changed

- Chat no longer has a bar at the top. The model is only in the box you type in, where you choose it; next to the send button a ring shows how full the context is, and `…` holds usage, all changes, copy, start over and continue in terminal.
- The app is called X Agents wherever its name is shown. The command, the files and the folders are still `x-agents`.
- Agents are told when a worktree is worth making, and to use `x-agents wt new` for it.
- Zooming works on what you are using: the terminal, a file or chat, a web page, a PDF or picture, or the whole app when none of them has the keyboard. *Zoom in the app* has its own shortcut, and terminal text no longer changes with it. Settings › Appearance has the three sizes.

### Fixed

- After choosing another model in a chat, the old name stayed on screen until the next answer.
- Chat shows the pictures in an answer, from this machine or a paired one, instead of `[image: …]`. Choose a picture to open it. Pictures on the web are not loaded by themselves; choose the link to open one.
- macOS: programs in a terminal that ask for the microphone, camera, calendars, contacts, Bluetooth or the local network get the macOS question. Before, macOS refused them or closed them at once.
- Windows: uninstalling an app whose uninstall command has a quoted path followed by options failed.
- Signing in from a chat uses the account of that chat instead of the default one.
- Usage limits lists every Claude and Codex account you have a command for or an agent running on, including ones you start by typing the command. X Agents asks Claude itself for the figures, which uses none of your limit; an account without figures says why.
- Apps being uninstalled stay ticked and dimmed until they are gone, and say what they wait for. On Windows the app's own uninstaller may ask a question on that machine: a button opens its screen. Closing the page or looking at another machine no longer loses track.
- The icons and names in the left column line up.
- A new worktree no longer gets copies of the worktrees inside the project, such as those Claude makes in `.claude/worktrees`, when `.worktreeinclude` names their folder. The copies shared their branch with the original.
- Confirmation boxes open in the middle: of the terminal when closing one, of the window for everything else.

## [0.1.8] - 2026-12-29

### Added

- When the connection to another machine drops, everything on screen stays exactly as it was: terminals, the place you were reading, open files, chat drafts. A card says what happened, counts down to the next try and has *Reconnect now*.
- *Preview the page* for HTML files, on this machine or a paired one, from a terminal link, the file tree or an open file. Styles, pictures and scripts next to the page load too.
- The preview reloads by itself when the page, or a style, script or picture it uses, changes.
- More files open inside x-agents, on this machine or a paired one: PDF (zoom, select and copy text, find, open with a password), CSV and TSV as a table, Jupyter notebooks, Mermaid diagrams (also inside Markdown), AVIF pictures, and video and audio through the browser plugin. Pictures and diagrams can be zoomed.
- The new tab page lists the pages running in this project and on the same machine, the sites you visit often and your history.
- When a new version is ready, a card in the corner says so, with a link to what's new and a button to restart into it. Closing the card keeps the reminder in the status bar.
- Clicking a notification opens the agent it is about.
- *Send a test notification* in Settings, with a hint when macOS has not allowed notifications.

### Changed

- The x-agents logo sits next to the name at the top left.
- Files, pictures and pages from another machine open their tab at once and show how much has arrived: percent and size. A picture from the terminal shows right away while its original loads. Downloads show their progress too.
- Files from another machine arrive faster on slow or distant connections, and one you just looked at opens again without loading.
- The label of the machine you work on is down to its icon and delay, so tabs get more room. Hovering it draws the last minute as a chart and shows if the two machines talk directly or through a relay.
- Reconnecting starts after a quarter of a second instead of a second, and right away when you come back to the app. A machine that goes silent is redialed after 12 seconds instead of waiting for the network to give up.

### Fixed

- Opening a file, page or picture side by side keeps the tab you were on at the left. It used to jump to another tab.
- A terminal takes its new size at once when a pane opens next to it, instead of a moment later.
- Opening a link no longer leaves an empty browser tab in front of the page.
- Keys typed while disconnected are dropped instead of arriving much later.
- Two unreachable machines no longer freeze the clocks and lists of the app.
- Notifications now carry the x-agents name and icon on macOS, Windows and Linux. On macOS they used to show the Script Editor icon.
- A browser that was left running and had to be closed by force no longer stops the next one from opening.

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

[Unreleased]: https://github.com/toantranmei/x-agents/compare/v0.1.9...HEAD
[0.1.9]: https://github.com/toantranmei/x-agents/compare/v0.1.8...v0.1.9
[0.1.8]: https://github.com/toantranmei/x-agents/compare/v0.1.7...v0.1.8
[0.1.7]: https://github.com/toantranmei/x-agents/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/toantranmei/x-agents/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/toantranmei/x-agents/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/toantranmei/x-agents/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/toantranmei/x-agents/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/toantranmei/x-agents/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/toantranmei/x-agents/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/toantranmei/x-agents/releases/tag/v0.1.0
