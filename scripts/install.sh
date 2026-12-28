#!/bin/sh
# Installs x-agents on a Mac:
#   curl -fsSL https://github.com/@NOI@/releases/latest/download/install.sh | sh
#
# The app has no paid Apple certificate yet. macOS blocks the first launch of files downloaded in a browser, but not
# files downloaded with this command. After that, the app updates itself.
set -eu
from=${X_AGENTS_NOI_TAI:-https://github.com/@NOI@/releases}
case "$(uname -s) $(uname -m)" in
  "Darwin arm64") ;;
  "Darwin x86_64") echo "This version needs a Mac with Apple silicon."; exit 1 ;;
  *) echo "This command is for macOS. On Windows, download x-agents-setup.exe from $from/latest"; exit 1 ;;
esac
to=/Applications
[ -w "$to" ] || { to=$HOME/Applications; mkdir -p "$to"; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading x-agents…"
curl -fL --progress-bar --retry 5 --retry-delay 2 -o "$tmp/x.tgz" "$from/latest/download/x-agents-mac-arm64.tar.gz"
tar -xzf "$tmp/x.tgz" -C "$tmp"
codesign --verify --deep --strict "$tmp/x-agents.app" || { echo "The download is damaged. Please run the command again."; exit 1; }
if [ -d "$to/x-agents.app" ]; then mv "$to/x-agents.app" "$tmp/old.app"; fi
mv "$tmp/x-agents.app" "$to/"
echo "Installed to $to/x-agents.app"
open "$to/x-agents.app"
