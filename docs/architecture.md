# Architecture

The background process (`crates/core`) owns everything that has to outlive the window: terminals, projects, git and chat. The app and the `x-agents` command are only clients. A remote machine speaks the same protocol they do.

## Crates

| Path | What it does |
|---|---|
| `crates/pty` | Terminal core, taken from Orca (MIT). See `crates/pty/LICENSE-ORCA`. |
| `crates/core` | The background process: terminals and their screens, the project list, git, and the protocol clients use. |
| `crates/core/src/chat` | Chat. `claude.rs`, `codex.rs` and `cursor.rs` turn three protocols into one shared log, `host.rs` keeps the agent process, `keep.rs` saves it to disk. |
| `crates/core/src/scope.rs` | Adds a machine name to every id and path, so projects from several machines can sit side by side. |
| `crates/link` | A fast QUIC link. It is separate so the background process does not pull in tokio. |
| `crates/meet` | Pairs two machines with a code, connects them directly over the Internet (iroh), and carries the remote screen (`src/desk`). |
| `crates/may-nha` | The Windows service other machines connect to: pairing, screen capture and encoding, mouse and keyboard. |
| `crates/update` | Updates: signed release sheet, patches, swapping versions, rolling back. |
| `crates/setup` | `x-agents-setup.exe`. |
| `crates/cli` | The `x-agents` command. |
| `crates/app` | The window, drawn with GPUI. |
| `plugins/trinh-duyet` | The browser plugin, a separate Electron program. Versions are in `plugins/plugins.json`. |
| `vendor/gpui-pre-windows` | GPUI for Windows, patched so it can be built from Linux. |

## The interface

What you see lives in `crates/app/src/ui` and follows atomic design: `tokens` → `atoms` → `molecules` → `organisms`. A layer never knows about the one above it. State and actions live in `crates/app/src/root`.

## Data

Everything is stored in `~/.x-agents`, or wherever `X_AGENTS_HOME` points. New worktrees go to `~/.x-agents/worktrees/<project>/`.

## Read more

- [Releasing](releasing.md): publishing, signatures and updates
- In Vietnamese: [remote screen](vi/man-hinh-tu-xa.md), [benchmarks](vi/toc-do.md), [colours](vi/mau.md), [older research notes](vi/nghien-cuu)
