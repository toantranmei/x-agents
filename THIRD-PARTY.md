# Third-party work

Code and files by others that are stored in this repository:

| What | Where | Source | License |
|---|---|---|---|
| Terminal core | `crates/pty` | [stablyai/orca](https://github.com/stablyai/orca) | MIT, see [LICENSE-ORCA](crates/pty/LICENSE-ORCA) |
| GPUI for Windows, patched | `vendor/gpui-pre-windows` | GPUI, from [Zed](https://github.com/zed-industries/zed) | Apache 2.0, see [LICENSE-APACHE](vendor/gpui-pre-windows/LICENSE-APACHE) and [the changes](vendor/gpui-pre-windows/X-AGENTS.md) |
| Virtual Display Driver 25.7.23, unmodified | `crates/may-nha/man-hinh-ao` | [VirtualDrivers](https://github.com/VirtualDrivers/Virtual-Display-Driver) | MIT, see [LICENSE.txt](crates/may-nha/man-hinh-ao/LICENSE.txt) |
| AVIF decoder 3.0.0, code unmodified, built without assembly | `vendor/avif-decode` | [avif-decode](https://github.com/kornelski/avif-decode) | BSD 3-Clause, see [LICENSE](vendor/avif-decode/LICENSE) and [the changes](vendor/avif-decode/X-AGENTS.md) |
| Windows console host 1.23.251008001 (`conpty.dll`, `OpenConsole.exe`), unmodified, gzipped | `vendor/conpty` | [microsoft/terminal](https://github.com/microsoft/terminal), taken from [node-pty](https://github.com/microsoft/node-pty) 1.1.0 | MIT, see [LICENSE](vendor/conpty/LICENSE) |
| Agent logos | `crates/app/bieu-tuong/hang` | [`@lobehub/icons-static-svg`](https://github.com/lobehub/lobe-icons) 1.107.0 | MIT files; the marks belong to Anthropic, OpenAI and Anysphere |

Downloaded while the app runs, and not stored here:

| What | When | Source |
|---|---|---|
| Electron | You install the browser plugin | [electron/electron](https://github.com/electron/electron), MIT |
| EasyList, EasyPrivacy, ABPVN | Weekly, while the plugin's ad blocking is on | [easylist.to](https://easylist.to), [abpvn.com](https://abpvn.com) |

Rust libraries are listed with exact versions in [Cargo.lock](Cargo.lock). To see their licenses: `cargo install cargo-license && cargo license`.
