# Releasing

For maintainers. Contributors do not need to change version numbers.

## Publish a version

1. Move the entries under **Unreleased** in [CHANGELOG.md](../CHANGELOG.md) to a new `## [x.y.z]` section.
2. Raise `version` in `Cargo.toml` and run `cargo update --workspace`.
3. Commit as `chore(release): vx.y.z` and push to `main`.

On a Mac, double-clicking `scripts/mac/Phat hanh.command` does all three.

[`release.yml`](../.github/workflows/release.yml) then takes 20 to 40 minutes:

1. Builds the Windows programs and the Linux command on Linux.
2. Starts the Windows programs on a real Windows machine, and builds, signs and starts the Mac app on macOS.
3. Makes patches from the five previous versions and signs the release sheet.
4. Uploads everything to a draft and publishes it last, so no one sees a release with files missing.
5. Installs the new release on Windows and macOS the way a user would.

If the version in `Cargo.toml` was already released, nothing is published.

### Publish only a plugin

Raise that plugin's `version` in `plugins/plugins.json` and leave `Cargo.toml` alone. The plugin is added to the latest release within a few minutes. If it needs a newer app, set `needs` to that app version.

## Keys

| Secret | Signs | If it is lost |
|---|---|---|
| `X_AGENTS_KHOA` | The release sheet (ed25519) | Installed copies stop accepting updates and must be reinstalled by hand |
| `X_AGENTS_KY` | The Mac app (self-made certificate) | macOS asks for permissions again |

Both live in GitHub Secrets. GitHub cannot show a secret again, so keep a copy in a password manager.

## What an installed copy does

1. Downloads `ban-moi.json` from the latest release and checks its signature.
2. Compares the SHA-256 of each file, then downloads patches, or whole files when no patch fits. Interrupted downloads resume.
3. Builds the new files separately, checks them and starts each program once. If anything is wrong it stops, and the current version is untouched.
4. Swaps the new version in. On macOS the two app bundles trade places in one step.
5. Hands every open terminal to the new background process. Shells do not notice.
6. If the new version crashes three times in a row at start, the old one comes back and the bad version is not installed again.

The Windows service runs with system rights while the app sits in a folder the user can change. The service therefore trusts no file there: it checks the signature and hash of `may-nha.exe` itself before copying it.

There is no paid Apple or Microsoft certificate yet. Files downloaded in a browser therefore show a warning at the first install. `scripts/install.ps1` and `scripts/install.sh` avoid it, because files fetched from the command line are not marked as coming from the web. Windows machines with Smart App Control turned on still refuse the app.
