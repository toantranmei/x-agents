#!/bin/bash
# Bấm đúp trong Finder: build (lần đầu lâu) rồi mở x-agents.app.
cd "$(dirname "$0")/../.." || exit 1
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
stop() { echo; echo "$1"; echo "$1" >> target/build.log; read -r -p "Bấm Enter để đóng."; exit 1; }
mkdir -p target; : > target/build.log
xcode-select -p >/dev/null 2>&1 || stop "Thiếu Command Line Tools. Chạy: xcode-select --install"
command -v cargo >/dev/null || stop "Chưa thấy Rust (cargo) trên máy."
minor=$(rustc --version | sed -E 's/^rustc 1\.([0-9]+).*/\1/')
rustc --version | tee -a target/build.log
if [ "$minor" -lt 95 ] 2>/dev/null; then
  read -r -p "Cần Rust 1.95 trở lên. Cập nhật bằng rustup bây giờ? [c/K] " yes
  [ "$yes" = c ] || stop "Chưa cập nhật Rust nên dừng lại."
  rustup update stable 2>&1 | tee -a target/build.log
fi
echo "Đang build, lần đầu có thể mất hơn 10 phút…"
set -o pipefail
./scripts/dong-goi-mac.sh 2>&1 | tee -a target/build.log || stop "Build lỗi. Chi tiết nằm trong target/build.log"
# Đóng cửa sổ cũ để thấy bản mới. Daemon có thêm chữ "daemon" ở cuối nên không bị đụng tới.
pkill -f "Contents/MacOS/(x-agents|xuong)-app$" && sleep 1
# Daemon cũ vẫn chạy code cũ: bảo nó đổi sang bản mới, terminal không mất. Bản quá cũ chưa biết cách đổi thì tắt; nó
# còn giữ terminal thì hỏi.
tool=target/x-agents.app/Contents/MacOS/x-agents
if ! "$tool" upgrade 2>/dev/null && ! "$tool" stop 2>/dev/null; then
  echo
  echo "Đang có terminal chạy trong x-agents. Phần chạy nền cần khởi động lại để dùng bản mới,"
  read -r -p "và việc đó sẽ DỪNG các terminal này. Làm luôn? [c/K] " yes
  [ "$yes" = c ] && "$tool" stop --force
fi
# nvm làm mỗi terminal mở chậm hơn một giây. Chỉ hỏi một lần; muốn sửa sau thì tự chạy script này.
if [ ! -f target/da-hoi-nvm ]; then
  ./scripts/nvm-nhanh.sh --quiet; touch target/da-hoi-nvm
fi
open target/x-agents.app
echo; echo "App đã mở. Đang đo tốc độ mở terminal (khoảng nửa phút, đóng cửa sổ này cũng không sao)…"
"$tool" time 2>&1 | tee target/do-terminal.log
