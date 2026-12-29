# Changes to avif-decode 3.0.0

The source files are unmodified. Only `Cargo.toml` is ours:

- No minimum Rust version. Upstream asks for 1.98, x-agents still builds with 1.95.
- `rav1d` without its assembly on every machine. Upstream turns it on for x86, and that needs `nasm` to build. A still picture decodes fast enough without it.
- The command line tool and the PNG writer are left out.
