#!/bin/bash
# Làm zsh mở nhanh khi có nvm. Thay vì nạp nvm mỗi lần mở terminal, đưa thẳng bản Node mặc định vào PATH,
# và chỉ nạp nvm khi bạn gõ `nvm`. Vì Node nằm sẵn trong PATH nên claude, codex, npx… vẫn dùng được ngay.
#
#   scripts/nvm-nhanh.sh          xem sẽ đổi gì, thử trước, rồi hỏi
#   scripts/nvm-nhanh.sh --undo   trả lại như cũ
#
# Trước khi ghi, bản mới được chạy thử ở một thư mục tạm: phải ra đúng bản Node cũ và `nvm` vẫn chạy.

dir="${ZDOTDIR:-$HOME}"
begin="# >>> nvm nhanh >>>"
end="# <<< nvm nhanh <<<"
backup=".truoc-khi-sua-nvm"

if [ "$1" = --undo ]; then
  for f in "$dir/.zshrc" "$dir/.zprofile"; do
    [ -f "$f$backup" ] && grep -qF "$begin" "$f" 2>/dev/null && cat "$f$backup" > "$f" && echo "Đã trả lại $f"
  done
  exit 0
fi

# Dòng nạp nvm viết kiểu chuẩn, chưa bị tắt, và chưa có --no-use.
is_load='^[[:space:]]*[^#[:space:]].*nvm\.sh'
file=
for f in "$dir/.zshrc" "$dir/.zprofile"; do
  [ -f "$f" ] || continue
  grep -qF "$begin" "$f" && { [ "$1" = --quiet ] || echo "nvm đã được sửa từ trước trong $f."; exit 0; }
  if [ -z "$file" ] && grep -E "$is_load" "$f" | grep -qv -- --no-use; then file="$f"; fi
done
if [ -z "$file" ]; then
  [ "$1" = --quiet ] || echo "Không thấy dòng nạp nvm kiểu chuẩn, không có gì để sửa."
  exit 0
fi

try=$(mktemp -d "${TMPDIR:-/tmp}/nvm-nhanh.XXXXXX") || exit 1
trap 'rm -rf "$try"' EXIT
for f in .zshenv .zprofile .zshrc .zlogin; do [ -f "$dir/$f" ] && cp "$dir/$f" "$try/$f"; done
new="$try/$(basename "$file")"

awk -v begin="$begin" -v end="$end" '
  /^[[:space:]]*[^#[:space:]].*nvm\.sh/ || /^[[:space:]]*[^#[:space:]].*nvm.*bash_completion/ {
    keep = keep "  " $0 "\n"; if (!at) at = NR; next
  }
  { line[NR] = $0 }
  END {
    for (i = 1; i <= NR; i++) {
      if (i == at) {
        print begin
        print "# Node mặc định vào PATH ngay; nvm chỉ nạp khi gõ `nvm`. Trả lại như cũ: scripts/nvm-nhanh.sh --undo"
        print "export NVM_DIR=\"${NVM_DIR:-$HOME/.nvm}\""
        print "nvm() {"
        print "  unfunction nvm"
        printf "%s", keep
        print "  nvm \"$@\""
        print "}"
        print "() {"
        print "  emulate -L zsh -o extended_glob -o null_glob"
        print "  local want=default found i"
        print "  # Tên có thể trỏ vòng qua tên khác: default → lts/* → lts/jod → v22.11.0."
        print "  for i in 1 2 3 4 5; do"
        print "    [[ -f $NVM_DIR/alias/$want ]] || break"
        print "    want=$(<\"$NVM_DIR/alias/$want\")"
        print "  done"
        print "  case $want in"
        print "    default|system|\"\") return ;;"
        print "    node|stable) want= ;;"
        print "  esac"
        print "  want=${want#v}"
        print "  # Số có thể viết tắt (22) thì lấy bản mới nhất khớp."
        print "  found=($NVM_DIR/versions/node/v${want}(|.*)(/nOn)) "
        print "  [[ -z $want ]] && found=($NVM_DIR/versions/node/v*(/nOn))"
        print "  [[ -x $found[1]/bin/node ]] || return"
        print "  export NVM_BIN=$found[1]/bin NVM_INC=$found[1]/include/node"
        print "  path=($NVM_BIN $path)"
        print "}"
        print end
      }
      if (i in line) print line[i]
    }
  }' "$file" > "$new.moi" && mv "$new.moi" "$new"
sed -i.x 's/local want=default found i$/local want=default i; local -a found/' "$new"; rm -f "$new.x"

stop() { [ "$quiet" ] || echo "$1"; exit 1; }
zsh -n "$new" 2>/dev/null || stop "Dòng nạp nvm nằm trong một khối lệnh phức tạp, nên không tự sửa. Chưa đổi gì."

# Chạy đúng cách terminal mở zsh, bằng cấu hình ở thư mục cho sẵn.
ask() { ZDOTDIR="$1" zsh -l -i -c "$2" 2>/dev/null </dev/null | tail -1; }
pace() {
  local a b
  a=$(perl -MTime::HiRes=time -e 'printf "%.0f", time*1000')
  ZDOTDIR="$1" zsh -l -i -c exit >/dev/null 2>&1 </dev/null
  b=$(perl -MTime::HiRes=time -e 'printf "%.0f", time*1000')
  echo $((b - a))
}
echo "Đang thử bản mới, chưa đổi gì của bạn…"
which_node='print -r -- "$(command -v node) $(node -v)"'
was=$(ask "$dir" "$which_node"); now=$(ask "$try" "$which_node")
[ "$was" = "$now" ] || stop "Bản mới ra Node khác ($now) với bản cũ ($was), nên không sửa. Chưa đổi gì."
ask "$try" 'nvm --version' | grep -qE '^[0-9]+\.' || stop "Bản mới không gọi được nvm, nên không sửa. Chưa đổi gì."
before=$(pace "$dir"); after=$(pace "$try")
[ "$after" -lt "$before" ] || stop "Bản mới không nhanh hơn ($before ms → $after ms), nên không sửa. Chưa đổi gì."

echo
echo "zsh của bạn mở mất $before ms, sửa xong còn $after ms. Node vẫn là: ${now:-chưa có}"
echo "Sẽ đổi trong $file (bản cũ giữ ở $file$backup):"
diff "$file" "$new" | grep '^[<>]' | sed 's/^</  bỏ  /; s/^>/  thêm/'
echo
read -r -p "Sửa luôn? [c/K] " yes
[ "$yes" = c ] || { echo "Chưa đổi gì."; exit 0; }
cp -p "$file" "$file$backup" && cat "$new" > "$file" && echo "Đã sửa. Terminal mở từ giờ sẽ nhanh."
