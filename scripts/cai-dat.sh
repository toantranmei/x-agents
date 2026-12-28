#!/bin/sh
# Cài x-agents trên Mac:
#   curl -fsSL https://github.com/@NOI@/releases/latest/download/cai-dat.sh | sh
#
# App chưa có chữ ký trả phí của Apple. Tải bằng trình duyệt thì macOS đánh dấu và chặn lần mở đầu; tải bằng lệnh này
# thì không bị đánh dấu. Từ đó về sau app tự cập nhật.
set -eu
from=${X_AGENTS_NOI_TAI:-https://github.com/@NOI@/releases}
case "$(uname -s) $(uname -m)" in
  "Darwin arm64") ;;
  "Darwin x86_64") echo "Bản này chỉ chạy trên Mac chip M."; exit 1 ;;
  *) echo "Lệnh này dành cho Mac. Windows thì tải x-agents-setup.exe ở $from/latest"; exit 1 ;;
esac
to=/Applications
[ -w "$to" ] || { to=$HOME/Applications; mkdir -p "$to"; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Đang tải x-agents…"
curl -fL --progress-bar --retry 5 --retry-delay 2 -o "$tmp/x.tgz" "$from/latest/download/x-agents-mac-arm64.tar.gz"
tar -xzf "$tmp/x.tgz" -C "$tmp"
codesign --verify --deep --strict "$tmp/x-agents.app" || { echo "File tải về bị hỏng, hãy chạy lại."; exit 1; }
if [ -d "$to/x-agents.app" ]; then mv "$to/x-agents.app" "$tmp/cu.app"; fi
mv "$tmp/x-agents.app" "$to/"
echo "Đã cài vào $to/x-agents.app"
open "$to/x-agents.app"
