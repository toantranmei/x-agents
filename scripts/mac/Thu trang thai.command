#!/bin/bash
# Mở nhiều Claude thật cùng lúc trong một dự án nháp, mỗi phiên rơi vào một trạng thái, rồi tự đối chiếu.
# Dùng model nhỏ (haiku) cho rẻ; đổi bằng: MODEL=sonnet bash "scripts/mac/Thu trang thai.command"
cd "$(dirname "$0")/../.." || exit 1
tool=${X_AGENTS_TOOL:-target/x-agents.app/Contents/MacOS/x-agents}
model=${MODEL:-haiku}
dir=${X_AGENTS_THU:-$HOME/x-agents-thu}
limit=${LIMIT:-120}
log=target/thu-trang-thai.log
[ -x "$tool" ] || { echo "Chưa có bản build. Chạy \"scripts/mac/Mo x-agents.command\" trước."; exit 1; }
"$tool" agents >/dev/null 2>&1 || { echo "Phần chạy nền là bản cũ. Chạy \"scripts/mac/Mo x-agents.command\" và đồng ý khởi động lại nó."; exit 1; }
mkdir -p "$dir" target; : > "$log"
[ -d "$dir/.git" ] || git -C "$dir" init -q
printf '#!/bin/sh\nsleep "${1:-300}"\n' > "$dir/cham.sh"; chmod +x "$dir/cham.sh"
"$tool" add "$dir" >/dev/null 2>&1

field() { "$tool" agents | awk -F '\t' -v id="$1" -v n="$2" '$1 == id { print $n }'; }
claude() { "$tool" run -C "$dir" "${CLAUDE:-claude} --model ${2:-$model} --permission-mode default --allowedTools 'Bash(./cham.sh:*)' ${1:+-- '$1'}"; }
# Chờ tới khi một điều đúng: chờ <giây> <lệnh...>
until_ok() { local end=$((SECONDS + $1)); shift; until "$@"; do [ $SECONDS -ge $end ] && return 1; sleep 0.5; done; }
is() { [ "$(field "$1" 3)" = "$2" ]; }

echo "Dự án nháp: $dir"
first=$(claude)
# Thư mục mới thì Claude hỏi có tin thư mục này không. Câu đó để bạn tự trả lời, một lần duy nhất.
hooked() { [ "$(field "$first" 7)" = told ]; }
if ! until_ok 8 hooked; then
  echo "→ Mở x-agents, vào dự án x-agents-thu và trả lời câu hỏi của Claude (tin thư mục này). Đang chờ bạn…"
  until_ok 300 hooked || { echo "Claude chưa sẵn sàng. Màn hình của nó:"; "$tool" text "$first" 40; exit 1; }
fi

ids=(); names=(); wants=(); got=(); at=()
add() { names+=("$1"); wants+=("$2"); ids+=("$3"); got+=(""); at+=(""); }
add "Mới mở, đang rảnh"          "ready"           "$first"
add "Đang làm"                   "running"         "$(claude 'Dùng Bash chạy đúng lệnh ./cham.sh ở tiền cảnh, đừng chạy nền.')"
add "Chờ bạn cho phép"           "waiting"         "$(claude 'Dùng Bash chạy đúng lệnh: touch can-xin-phep.txt')"
add "Chờ bạn trả lời"            "waiting"         "$(claude 'Dùng công cụ AskUserQuestion hỏi tôi thích màu xanh hay đỏ.')"
add "Canh việc chạy nền"         "monitoring"      "$(claude 'Dùng Bash với run_in_background để chạy ./cham.sh 600, rồi trả lời ngay một chữ: rồi.')"
add "Việc nền xong thì về xong"  "monitoring done" "$(claude 'Dùng Bash với run_in_background để chạy ./cham.sh 15, rồi trả lời ngay một chữ: rồi.')"
add "Lỗi (model không có thật)"  "failed"          "$(claude 'Chào' khong-co-model-nay)"
add "Bị bấm dừng (Esc)"          "running interrupted" "$(claude 'Dùng Bash chạy đúng lệnh ./cham.sh 200 ở tiền cảnh, đừng chạy nền.')"
add "Có agent con"               "child"           "$(claude 'Giao cho đúng một agent con việc: dùng Bash chạy ./cham.sh 100 ở tiền cảnh.')"
add "Trả lời xong"               "done"            "$(claude 'Trả lời đúng một chữ: xong. Không dùng công cụ nào.')"
add "Thoát thì mất khỏi danh sách" "ready gone"    "$(claude)"

begin=$SECONDS
echo "Đã mở ${#ids[@]} phiên Claude ($model). Đang đối chiếu, tối đa $limit giây…"
while [ $((SECONDS - begin)) -lt "$limit" ]; do
  left=0
  table=$("$tool" agents)
  for i in "${!ids[@]}"; do
    [ -z "${wants[$i]}" ] && continue
    left=$((left + 1))
    want=${wants[$i]%% *}
    row=$(printf '%s\n' "$table" | awk -F '\t' -v id="${ids[$i]}" '$1 == id')
    state=$(printf '%s' "$row" | cut -f3); kids=$(printf '%s' "$row" | cut -f4)
    [ -z "$row" ] && state=gone
    # Ghi lại mọi lần đổi trạng thái để xem khi có gì sai.
    if [ "${got[$i]##* }" != "$state" ]; then
      got[$i]="${got[$i]} $state"
      echo "$((SECONDS - begin))s  #${ids[$i]}  ${names[$i]}: $state  $(printf '%s' "$row" | cut -f6)" >> "$log"
    fi
    [ "$want" = child ] && [ "${kids:-0}" -gt 0 ] && state=child
    [ "$state" = "$want" ] || continue
    rest=${wants[$i]#"$want"}; wants[$i]=${rest# }; at[$i]=$((SECONDS - begin))
    if [ "${wants[$i]}" = interrupted ]; then sleep 2; "$tool" key "${ids[$i]}" esc; fi
    if [ "${wants[$i]}" = gone ]; then sleep 1; "$tool" send "${ids[$i]}" /exit; fi
  done
  [ $left = 0 ] && break
  sleep 0.5
done

echo
bad=0
for i in "${!ids[@]}"; do
  if [ -z "${wants[$i]}" ]; then
    echo "  ĐẠT    ${names[$i]}  (${at[$i]} giây)"
  else
    bad=$((bad + 1))
    echo "  TRƯỢT  ${names[$i]}: chờ \"${wants[$i]}\", đã thấy:${got[$i]}"
    { echo; echo "=== #${ids[$i]} ${names[$i]}"; "$tool" text "${ids[$i]}" 60; } >> "$log" 2>&1
  fi
done
echo
[ $bad = 0 ] && echo "Tất cả đều đạt." || echo "$bad mục trượt. Diễn biến và màn hình của chúng nằm trong $log"
echo "Các phiên vẫn mở để bạn nhìn tận mắt trong x-agents."
read -r -p "Bấm Enter để đóng hết các phiên thử. "
for id in "${ids[@]}"; do "$tool" close "$id" >/dev/null 2>&1; done
"$tool" forget "$(basename "$dir")" >/dev/null 2>&1
