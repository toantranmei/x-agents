#!/bin/bash
# Để chạy qua đêm: mỗi khi có mã mới (target/yeu-cau-build đổi nội dung) thì build, test, đóng gói
# và ghi kết quả vào target/canh-build.log. Chỉ làm đúng các việc đó. Ctrl+C để dừng.
cd "$(dirname "$0")/../.." || exit 1
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
command -v cargo >/dev/null || { echo "Chưa thấy Rust (cargo) trên máy."; exit 1; }
mkdir -p target
# Giữ máy không ngủ khi script còn chạy.
command -v caffeinate >/dev/null && caffeinate -i -w $$ &
last=""
echo "Đang canh. Cứ để cửa sổ này mở."
while :; do
  date +%s > target/canh-build.song
  now=$(cat target/yeu-cau-build 2>/dev/null)
  if [ -n "$now" ] && [ "$now" != "$last" ]; then
    last=$now
    echo "$(date '+%H:%M:%S') build $now"
    {
      echo "== $now bắt đầu $(date '+%H:%M:%S')"
      if cargo test --release --workspace 2>&1; then echo "== TEST OK"; else echo "== TEST LOI"; fi
      if ./scripts/dong-goi-mac.sh 2>&1; then echo "== BUILD OK"; else echo "== BUILD LOI"; fi
      echo "== $now xong $(date '+%H:%M:%S')"
    } > target/canh-build.tmp
    mv target/canh-build.tmp target/canh-build.log
    grep '^== ' target/canh-build.log
  fi
  sleep 5
done
