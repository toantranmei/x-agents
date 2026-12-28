#!/bin/bash
# Đo cửa sổ trên Linux không cần màn hình: thời gian dựng khung hình ở từng thao tác, lúc mở app, CPU và RAM.
#   scripts/do-cua-so.sh THƯ_MỤC_CHỨA_BẢN_DỰNG [TÊN]     đo rồi ghi target/do/TÊN.txt (mặc định: moi)
#   scripts/do-cua-so.sh --so CŨ MỚI                    so hai lần đo, báo lỗi nếu có mục chậm đi quá 15%
#   scripts/do-cua-so.sh --dung                         dựng bản để đo, in ra thư mục chứa nó
# Cần: Xvfb, xdotool, git, python3. Máy ảo không có card đồ hoạ thì phần "gửi hình" chạy bằng CPU và lấn át mọi thứ
# khác, nên bản để đo được chèn đồng hồ vào GPUI để chỉ tính phần app tự làm: dựng cây, xếp chỗ, sơn.
set -u
goc=$(cd "$(dirname "$0")/.." && pwd); ra=${DO_RA:-$goc/target/do}; mkdir -p "$ra"

if [ "${1:-}" = --so ]; then
  exec python3 - "$ra/$2.txt" "$ra/$3.txt" <<'P'
import sys
doc = lambda p: dict((l.split('\t')[0], float(l.split('\t')[1])) for l in open(p) if '\t' in l)
cu, moi = map(doc, sys.argv[1:]); xau = []
print(f"{'việc':<34}{'trước':>9}{'sau':>9}   đổi")
for k, m in moi.items():
    c = cu.get(k)
    if c is None: print(f"{k:<34}{'':>9}{m:>9.2f}"); continue
    d = (m - c) / c * 100 if c else 0
    # Chênh nhỏ hơn mức máy đo phân biệt được thì không tính.
    nen = 40 if k.startswith(("mở app", "CPU")) else 0.1
    if d > 15 and m - c > nen: xau.append(k)
    print(f"{k:<34}{c:>9.2f}{m:>9.2f}   {d:+.0f}%")
if xau: sys.exit("CHẬM ĐI: " + ", ".join(xau))
P
fi

if [ "${1:-}" = --dung ]; then
  set -e; cd "$goc"
  nguon=$(cargo metadata --format-version 1 | python3 -c '
import json,sys
print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "gpui-pre")[:-len("/Cargo.toml")])')
  rm -rf "$ra/gpui"; cp -r "$nguon" "$ra/gpui"
  python3 - "$ra/gpui/src/window.rs" <<'P'
import sys
p = sys.argv[1]; s = open(p).read()
def chen(a, b):
    global s
    assert s.count(a) >= 1, a
    s = s.replace(a, b, 1)
chen("            self.draw_roots(cx);\n", """            let bat_dau = std::time::Instant::now();
            self.draw_roots(cx);
            eprintln!("ve: {:?}", bat_dau.elapsed());
""")
open(p, "w").write(s)
P
  cp Cargo.lock "$ra/Cargo.lock"
  cargo build --profile do -p x-agents-app -p x-agents-cli --config "patch.crates-io.gpui-pre.path=\"$ra/gpui\"" >&2 || { cp "$ra/Cargo.lock" Cargo.lock; exit 1; }
  cp "$ra/Cargo.lock" Cargo.lock
  echo "${CARGO_TARGET_DIR:-$goc/target}/do"; exit
fi

ban=${1:?thư mục chứa x-agents-app và x-agents}; ten=${2:-moi}
nha=$(mktemp -d); export HOME=$nha X_AGENTS_HOME=$nha/.x-agents SHELL=/bin/bash LC_ALL=C.UTF-8 DISPLAY=:78 ZED_MEASUREMENTS=1
don(){ pkill -P $$ ; for p in $(pgrep -x 'x-agents|x-agents-app'); do tr '\0' '\n' < /proc/$p/environ 2>/dev/null | grep -qx "HOME=$nha" && kill -9 "$p"; done; sleep .3; rm -rf "$nha"; }
trap don EXIT
Xvfb :78 -screen 0 1400x900x24 >/dev/null 2>&1 & sleep 1
printf "PS1='\$ '\n" > "$nha/.bashrc"; printf '. ~/.bashrc\n' > "$nha/.bash_profile"; printf '[user]\nname=a\nemail=a@a\n' > "$nha/.gitconfig"
mkdir -p "$X_AGENTS_HOME"; echo '{"welcomed":true}' > "$X_AGENTS_HOME/layout.json"
for d in mot hai; do mkdir -p "$nha/$d"; (cd "$nha/$d"; git init -qb main; seq 300 > a; git add .; git commit -qm a; "$ban/x-agents" add . >/dev/null); done
cat > "$nha/ve.sh" <<'V'
i=0; while :; do printf '\e[H'; for r in {1..20}; do printf '\e[3%dmdong %d buoc %d \e[1mchu dam\e[0m %d%d%d\e[K\n' $((r%7+1)) $r $i $i $i $i; done; i=$((i+1)); sleep 0.033; done
V
log=$nha/khung.log
phim(){ xdotool key --clearmodifiers "$@"; }
# Số giữa và mức 95% của các khung hình sinh ra trong lúc chạy một việc.
do_khung(){ local viec=$1 tu; shift; tu=$(wc -l < "$log"); "$@"; sleep .3
  tail -n +$((tu+1)) "$log" | python3 -c '
import re,sys
a=[]
for l in sys.stdin:
    m=re.match(r"ve: ([\d.]+)(µs|ms|s)$",l.strip())
    if m: a.append(float(m[1])*{"µs":.001,"ms":1,"s":1000}[m[2]])
a.sort()
if a: print("%s, giữa\t%.3f\n%s, 95%%\t%.3f" % (sys.argv[1],a[len(a)//2],sys.argv[1],a[int(len(a)*.95)]))
else: print("# %s: không có khung nào" % sys.argv[1])' "$viec"; }
mo(){ "$ban/x-agents-app" > /dev/null 2> "$log" & app=$!; }
{
# Mở app: từ lúc gọi tới khung hình đầu tiên, năm lần.
for _ in 1 2 3 4 5; do t=$(date +%s%N); mo; while ! grep -q '^frame duration' "$log"; do sleep .002; done
  echo $(( ($(date +%s%N) - t) / 10000 )); kill $app; wait $app 2>/dev/null; sleep .4; done | sort -n | awk 'NR==3 { printf "mở app tới hình đầu (ms)\t%.2f\n", $1/100 }'
mo; sleep 3; xdotool windowfocus "$(xdotool search --onlyvisible --name '' | tail -1)"; sleep .5
for _ in 1 2 3 4 5 6 7 8; do phim ctrl+shift+t; sleep .6; done
xdotool type --delay 5 "bash ~/ve.sh"; phim Return; sleep 2
do_khung "terminal vẽ 30 lần/giây" sleep 6
phim ctrl+c; sleep .5
doi_tab(){ for _ in $(seq 40); do phim ctrl+Page_Up; sleep .04; done; }
do_khung "đổi tab" doi_tab
go(){ xdotool type --delay 30 "echo mot hai ba bon nam sau bay tam chin muoi"; }
do_khung "gõ phím" go; phim ctrl+c
phim ctrl+shift+d; sleep .8; phim ctrl+shift+e; sleep .8
# Vạch giữa hai ô, tính theo cửa sổ 1200×780 nằm giữa màn hình ảo.
keo(){ xdotool mousemove 842 300 mousedown 1; for i in $(seq 60); do xdotool mousemove $((842 - i * 3)) 300; sleep .02; done; xdotool mouseup 1; }
do_khung "kéo vạch chia" keo
menu(){ for _ in $(seq 10); do phim ctrl+shift+j; sleep .12; phim Escape; sleep .08; done; }
do_khung "mở bảng nhảy nhanh" menu
sleep 3; dem(){ awk '{ print $14 + $15 }' /proc/$1/stat; }; nen=$(pgrep -f "$X_AGENTS_HOME|x-agents.*daemon" | head -20 | while read -r p; do [ "$(cat /proc/$p/comm 2>/dev/null)" = x-agents ] && echo $p; done | head -1)
a=$(dem $app); b=$(dem $nen); sleep 20
printf 'CPU cửa sổ lúc yên (ms/phút)\t%d\n' $(( ($(dem $app) - a) * 30 )); printf 'CPU phần nền lúc yên (ms/phút)\t%d\n' $(( ($(dem $nen) - b) * 30 ))
ram(){ awk '/^Pss:/ { print $2 / 1024 }' /proc/$1/smaps_rollup; }
printf 'RAM cửa sổ (MB)\t%.1f\nRAM phần nền (MB)\t%.1f\n' "$(ram $app)" "$(ram $nen)"
} | tee "$ra/$ten.txt"
