# Contributing to X Agents

Thanks for helping. Issues and pull requests are welcome in English or Vietnamese. [Bản tiếng Việt](docs/vi/dong-gop.md).

## Before you start

- **Small fix:** open a pull request directly.
- **New feature or a change in behaviour:** open an issue first. X Agents stays small on purpose, and it is better to agree on the idea before you spend time on it.
- **Security problem:** do not open an issue. Follow [SECURITY.md](SECURITY.md).

Out of scope for now: editing files inside the app, bots, scheduled automation, GitHub and Linear integrations, mobile apps and cloud accounts.

## Set up

You need [Rust](https://rustup.rs) 1.95 or newer and Git.

<details>
<summary>Linux packages (Debian, Ubuntu)</summary>

```sh
sudo apt-get install -y build-essential clang pkg-config libssl-dev \
  libfontconfig-dev libfreetype-dev libvulkan-dev libwayland-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libxcb-render0-dev libxcb-shm0-dev libxcb-xkb-dev
```

</details>

<details>
<summary>macOS</summary>

```sh
xcode-select --install
rustup update stable   # GPUI on macOS needs a recent Rust
```

</details>

<details>
<summary>Windows program, built from Linux or macOS</summary>

Install `mingw-w64`, then:

```sh
rustup target add x86_64-pc-windows-gnu
CXXSTDLIB_x86_64_pc_windows_gnu= cargo build --release \
  -p x-agents-app -p x-agents-cli -p may-nha --target x86_64-pc-windows-gnu
```

This is how the released Windows version is built. Use Rust 1.97: with newer versions, mingw writes files that crash on real Windows. `python3 scripts/check-relocs.py <file.exe>` tells you whether a file is affected.

</details>

Run the app with its own data folder, so your work does not touch the copy you use every day:

```sh
X_AGENTS_HOME=/tmp/x-agents-dev cargo run -p x-agents-app
```

## Before you open a pull request

CI runs these same checks:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

If you changed the interface, also run `scripts/do-cua-so.sh`. It opens the real app, switches tabs, types and resizes panes, then reports anything slower than the previous run.

## Translations

Text people read goes through `t!`, with English in the source:

```rust
t!("Close")                 // &'static str
t!("Close {name}")          // String, like format!
```

The English text is the key into `locales/*.json`. A placeholder that differs from the English text does not compile, and `cargo test -p x-agents-lang` lists texts that are missing or no longer used.

To add a language, copy `locales/vi.json` to `locales/<code>.json`, set `@name` to the language's own name and translate the values. It then appears in Settings › Appearance. The key `.` is the decimal point. Logs and messages for developers stay in English without `t!`.

## How the code is organised

| Folder | Contents |
|---|---|
| `crates/app` | The window, drawn with GPUI |
| `crates/core` | Background process: terminals, projects, git, chat |
| `crates/cli` | The `x-agents` command |
| `crates/pty` | Terminal core, from Orca (MIT) |
| `crates/link`, `crates/meet` | Connections between machines |
| `crates/lang`, `locales` | Interface languages |
| `crates/may-nha` | Windows service for remote control |
| `crates/update`, `crates/setup` | Updates and the Windows installer |
| `plugins/trinh-duyet` | Browser plugin (Electron) |

The reasoning behind this split is in [docs/architecture.md](docs/architecture.md). Many existing code comments are in Vietnamese. Write new ones in English.

## Conventions

**Interface.** `crates/app/src/ui` follows atomic design: `tokens` → `atoms` → `molecules` → `organisms`. A layer never imports from the one above it. State and actions live in `src/root`.

**Colour.** Use the names in `ui/tokens.rs` (`hover`, `chosen`, `line`…). Do not mix your own colour or opacity in a component. A test checks both this and the layer order.

**Speed.** Being light is the point of the project. Avoid work on every frame, polling and new dependencies when the standard library is enough. If you add a dependency, say why in the pull request.

**Every system.** A change to `core` or `app` must build on Linux, macOS and Windows, and should also work when the project is on another machine.

**Other people's code.** Do not paste code from projects under the GPL or AGPL. Anything copied from an MIT, BSD or Apache project goes in [THIRD-PARTY.md](THIRD-PARTY.md) with its license.

**AI help is fine.** You are responsible for the result: read it, run it and be able to explain it.

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), in English:

```text
<type>(<optional scope>): <summary>
```

- **Types:** `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `revert`.
- **Scope:** the part you changed, such as `app`, `core`, `cli`, `browser`, `remote` or `update`.
- **Summary:** imperative, lower case, no full stop, 72 characters at most for the whole line.
- **Breaking change:** add `!` before the colon and explain it in the body.

```text
feat(browser): add device emulation
fix(core): keep scrollback after a reconnect
docs: explain how to pair two machines
```

Pull requests are squashed into one commit whose message is the pull request title, so CI checks the title. Commits inside your branch can be as rough as you like.

## Pull requests

1. Branch from `main` and keep one topic per pull request.
2. Describe the problem, then the change. Add before and after images for anything visible.
3. Add a test when you fix a bug, if it can be tested.
4. Add a line under **Unreleased** in [CHANGELOG.md](CHANGELOG.md) if users will notice the change.
5. Leave the version number in `Cargo.toml` alone. Raising it on `main` publishes a release, so maintainers do that. The same goes for plugin versions in `plugins/plugins.json`.

By contributing you agree that your work is released under the [MIT license](LICENSE), and to follow our [code of conduct](CODE_OF_CONDUCT.md).
