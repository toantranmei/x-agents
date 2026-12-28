#!/bin/bash
# Bấm đúp khi Orca và x-agents đang cùng mở: so dung lượng, bộ nhớ và CPU lúc để yên. Chỉ đọc, không đổi gì.
cd "$(dirname "$0")/../.." || exit 1
mkdir -p target
orca=$(ls -d /Applications/Orca.app "$HOME/Applications/Orca.app" 2>/dev/null | head -1)
seconds=20

# Mọi tiến trình có đường dẫn chứa mẫu này, cùng con cháu của chúng trừ những gì chạy trong terminal.
pids() { ps -axo pid=,command= | awk -v want="$1" 'index($0, want) && !index($0, "awk") { print $1 }'; }

measure() { # tên, đường dẫn app, mẫu tìm tiến trình
  local all args=() line
  all=$(pids "$3")
  if [ -z "$all" ]; then echo "$1: chưa mở, bỏ qua"; return; fi
  for p in $all; do args+=(-pid "$p"); done
  line=$(top -l 2 -s "$seconds" -stats pid,cpu,mem "${args[@]}" 2>/dev/null | awk '
    /^PID/ { round++; next }
    round == 2 && $1 ~ /^[0-9]+/ {
      m = $3; unit = m; gsub(/[^0-9.]/, "", m); gsub(/[^KMGB]/, "", unit)
      if (unit ~ /^K/) m /= 1024; else if (unit ~ /^G/) m *= 1024; else if (unit ~ /^B/) m /= 1048576
      cpu += $2; mem += m; n++
    }
    END { printf "%d tiến trình · bộ nhớ %.0f MB · CPU lúc để yên %.1f%%", n, mem, cpu }')
  echo "$1: $line · dung lượng $(du -sm "$2" 2>/dev/null | cut -f1) MB"
}

{
  date
  echo "Đang đo, mỗi app $seconds giây. Đừng đụng vào hai app."
  measure Orca "${orca:-/Applications/Orca.app}" "/Orca.app/"
  measure x-agents target/x-agents.app "/x-agents.app/"
} | tee target/so-toc-do.log
echo; read -r -p "Kết quả đã lưu ở target/so-toc-do.log. Bấm Enter để đóng."
