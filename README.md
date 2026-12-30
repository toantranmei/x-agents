<div align="center">

<img src="crates/app/bieu-tuong/x-agents.png" width="96" height="96" alt="X Agents logo">

# X Agents

**A light, native workspace for running coding agents side by side.**<br>
Git worktrees, terminals that outlive the window, and your other machine, in one Rust app.

[![Release](https://img.shields.io/github/v/release/toantranmei/x-agents?label=release&color=3f7f5b)](https://github.com/toantranmei/x-agents/releases/latest)
[![CI](https://github.com/toantranmei/x-agents/actions/workflows/ci.yml/badge.svg)](https://github.com/toantranmei/x-agents/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-3f7f5b)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-5a6b61)

[Install](#install) · [Features](#features) · [Build](#build-from-source) · [Contributing](CONTRIBUTING.md) · [Tiếng Việt](README.vi.md)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/anh/tong-quan-sang.webp">
  <img src="docs/anh/tong-quan-toi.webp" alt="The X Agents window: projects and running agents on the left, a Claude Code terminal in the middle, the shop it is editing open in the browser on the right">
</picture>

</div>

## Install

**Windows 10, 11** (x64), in PowerShell:

```powershell
irm https://github.com/toantranmei/x-agents/releases/latest/download/install.ps1 | iex
```

**macOS** (Apple silicon), in Terminal:

```sh
curl -fsSL https://github.com/toantranmei/x-agents/releases/latest/download/install.sh | sh
```

On Linux and Intel Macs, [build from source](#build-from-source).

You install once. After that X Agents looks for a new version every six hours, downloads only what changed, and installs it without stopping your terminals.

<details>
<summary>Prefer to download a file?</summary>
<br>

The app does not carry a paid Microsoft or Apple certificate yet, so files downloaded in a browser show a warning the first time. The commands above avoid it. Every update is still checked against an ed25519 signature before it is installed.

- **Windows:** open [x-agents-setup.exe](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-setup.exe). In the blue SmartScreen box, choose *More info*, then *Run anyway*.
- **macOS:** open the [.dmg](https://github.com/toantranmei/x-agents/releases/latest/download/x-agents-mac-arm64.dmg), then go to *System Settings › Privacy & Security* and choose *Open Anyway*.

If Windows 11 has **Smart App Control** turned on, it blocks every unsigned app, whichever way you install.

</details>

## Features

<table>
<tr>
<td width="42%" valign="top"><img src="docs/anh/agent.webp" alt="Sidebar listing agents, their sub-agents and a second machine"></td>
<td valign="top">

### See what every agent is doing

Each agent has its own line under its worktree: the task you gave it, what it is doing now, and whether it needs you. Sub-agents sit underneath. Click a line to jump to its terminal.

Claude Code reports its state directly. Codex and Cursor don't offer that, so their state is inferred.

### Terminals that stay alive

A background process owns the terminals. Close the window, update the app or lose the connection, and they keep running. After a reboot your tabs come back, and Claude and Codex resume the same conversation.

### Your other machine, in the same sidebar

Pair Mac, Windows and Linux machines with a short code. No VPN, no open ports. The other machine's projects, terminals, diffs and local web ports appear next to your own. If it runs Windows, you can also take over its whole screen.

</td>
</tr>
</table>

### Point at the page instead of describing it

<table>
<tr>
<td valign="top">

The browser is an optional plugin that you and the agent share. Click part of a page or draw on it, write what you want, and send it.

The agent receives your note, the selector, a screenshot and, when the page exposes them, the React or Vue component and source file.

Agents can drive the same browser from the command line with `x-agents web`, or over MCP with `x-agents mcp`.

</td>
<td width="52%" valign="top"><img width="440" src="docs/anh/chi-cho-agent.webp" alt="A button on a web page is selected and a note to the agent is being written"></td>
</tr>
</table>

### Review and commit without leaving

<img src="docs/anh/thay-doi.webp" alt="Changed files on the left, a syntax-coloured diff on the right">

Syntax-coloured diffs, history, push and pull. X Agents never force pushes, keeps a copy of discarded changes for 30 days, and leaves files that look like secrets unselected.

### Bots that work while you are away

Give an agent a name and a job: watch the checks, review pull requests, sum up the week. It remembers what you told it, hands coding to workers in their own worktrees, on this machine or your other one, and asks you with buttons when a decision is yours. Start it from a schedule, a GitHub event, a local web call, or from your phone through Telegram. It all runs on your machine with your own agents; there is no account and no server in between.

### Know when you will hit the limit

<table>
<tr>
<td width="46%" valign="top"><img width="400" src="docs/anh/han-muc.webp" alt="Usage panel with five-hour and weekly bars for two accounts"></td>
<td valign="top">

Usage for every Claude and Codex account, with the time each window resets and when you will run out at the current pace.

**Several accounts work side by side.** Give each one a shell alias and it shows up in the menu:

```sh
alias claude-work='CLAUDE_CONFIG_DIR=~/.claude-work claude'
```

X Agents never reads or stores your passwords or tokens.

</td>
</tr>
</table>

**Also included:** a chat view for Claude, Codex and Cursor, split panes and separate windows, jump-to-anything (<kbd>⌘J</kbd> / <kbd>Ctrl+P</kbd>), search across a project, memory and CPU per project, and a disk cleaner for old worktrees, caches and agent sessions.

See the [user guide](docs/guide.md) for shortcuts and setup, and the [changelog](CHANGELOG.md) for what is new.

## How light is it?

Measured on the same two-core Linux machine against the background service of [Orca](https://github.com/stablyai/orca) 1.4.214, the project that inspired this one.

| | Orca | X Agents |
|---|---:|---:|
| Background service memory, no terminals | 262 MB | about 7 MB |
| Background service start | 3,653 ms | 3.1 ms |
| One CLI command | 199 ms | 2.5 ms |
| Printing 30 MB in a terminal | 1,347–2,462 ms | 398–495 ms |
| Opening a terminal | 60 ms | 37 ms |

Orca's service does more (accounts, cloud connectors), so its memory and start time are not a like-for-like comparison. Method and the remaining numbers: [benchmarks](docs/vi/toc-do.md) (in Vietnamese).

## Build from source

You need Rust 1.95 or newer. On macOS, use the latest stable Rust (`rustup update stable`) and run `xcode-select --install`. For Linux packages, see [CONTRIBUTING.md](CONTRIBUTING.md#set-up).

```sh
git clone https://github.com/toantranmei/x-agents
cd x-agents
cargo run --release -p x-agents-app   # open the app
cargo install --path crates/cli       # install the x-agents command
```

The first build takes several minutes because it compiles the GPUI interface library. Builds you make yourself do not update themselves.

## How it fits together

```text
 app (window) ────┐
                  ├──▶ core (background process) ◀── SSH or direct link ──▶ core on your other machine
 x-agents (CLI) ──┘      terminals, git, projects, chat
```

The window is only a client. Everything that must survive lives in the background process, and a remote machine speaks the same protocol. More in [docs/architecture.md](docs/architecture.md).

## Current limits

- Codex and Cursor status is a best guess, because they have no hooks to report it.
- Files open read-only. Editing is left to the agent or your editor.
- Restarting the machine stops commands such as `npm run dev`. The tab returns, but the command is not run again.
- Chat with Cursor has only been tested against a simulated agent.

## Contributing

The interface follows your system language, in English or Vietnamese so far; [one JSON file](CONTRIBUTING.md#translations) adds another. Bug reports, fixes and translations are welcome, in English or Vietnamese. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and report security problems [privately](SECURITY.md).

## License

[MIT](LICENSE). Parts by others keep their own licenses, listed in [THIRD-PARTY.md](THIRD-PARTY.md). The terminal core comes from Orca (MIT); the rest was written for this project.

Claude, Codex and Cursor are trademarks of their owners. X Agents is not affiliated with them.
