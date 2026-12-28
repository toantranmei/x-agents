#!/bin/sh
# Writes install.sh and install.ps1 for one release next to its x-agents-setup.exe.
# Usage: fill-installers.sh <owner/repo> <version> <folder holding x-agents-setup.exe>
set -eu
here=$(dirname "$0")
exe=$3/x-agents-setup.exe
sum=$(openssl dgst -sha256 -r "$exe" | cut -d' ' -f1)
mb=$(($(wc -c < "$exe") / 1048576))
sed "s|@NOI@|$1|g" "$here/install.sh" > "$3/install.sh"
sed "s|@NOI@|$1|g; s|@BAN@|$2|g; s|@SHA@|$sum|g; s|@MB@|$mb|g" "$here/install.ps1" > "$3/install.ps1"
