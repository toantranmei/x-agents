# Security

## Reporting a problem

Please [report it privately on GitHub](https://github.com/toantranmei/x-agents/security/advisories/new), in English or Vietnamese. Do not open a public issue.

Include the version (*Cài đặt › Phiên bản*, or `x-agents --version`), your system, the steps to reproduce it and what an attacker could do. This is a small project run in spare time, so replies are best effort.

Only the latest release gets fixes. Installed copies update themselves.

## What X Agents trusts

Knowing this helps you judge whether something is a vulnerability:

- **A paired machine has full control.** It can run commands and, on Windows, see and control the screen. Pairing codes work once and expire after 10 minutes.
- **Agents run as you.** X Agents does not sandbox them. Their own permission settings decide what they may do.
- **Updates must be signed.** The app installs a release only if its ed25519 signature and every SHA-256 match.
- **No credentials are stored by x-agents.** Claude, Codex and Cursor keep their own sign-in. Websites you sign in to through the browser plugin keep their cookies in `~/.x-agents/plugins/data`.

Good examples to report: connecting without a valid pairing, installing an unsigned update, a web page that reaches the app or your files, or a local user gaining system rights through the Windows service.
