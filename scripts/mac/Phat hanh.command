#!/bin/bash
# Bấm đúp để phát hành một bản mới lên GitHub. GitHub Actions dựng app cho Mac và Windows (khoảng 20 tới 40 phút),
# rồi mọi máy đang cài x-agents tự lên bản đó.
#
# Lần đầu nó tạo kho trên GitHub và hai chìa khoá, gửi vào phần bí mật của kho; các lần sau chỉ dùng bản trên GitHub.
# ~/.x-agents-khoa là bản dự phòng vì GitHub không cho đọc bí mật ra lại. Cất nó vào trình quản lý mật khẩu rồi xoá khỏi
# máy cũng được. Mất cả hai nơi là các máy đã cài không nhận bản mới được nữa.
cd "$(dirname "$0")/../.." || exit 1
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
# Đặt sẵn X_AGENTS_PHAT=c thì không hỏi gì, câu nào cũng lấy câu trả lời mặc định; BAN và GHI_CHU là số và dòng "có gì mới".
auto=${X_AGENTS_PHAT:-}
stop() { echo; echo "$1"; [ -n "$auto" ] || read -r -p "Bấm Enter để đóng."; exit 1; }
yes() { [ -n "$auto" ] && return 0; read -r -p "$1 [c/K] " said; [ "$said" = c ]; }
ask() { said=; [ -n "$auto" ] || read -r -p "$1" said; }

command -v git >/dev/null || stop "Thiếu git. Chạy: xcode-select --install"
command -v cargo >/dev/null || stop "Chưa thấy Rust (cargo) trên máy."
command -v gh >/dev/null || stop "Thiếu công cụ của GitHub. Chạy: brew install gh, rồi mở lại file này."
gh auth status >/dev/null 2>&1 || gh auth login --hostname github.com --git-protocol https --web || stop "Chưa đăng nhập GitHub."
# Đẩy file của GitHub Actions lên cần thêm quyền này.
gh auth status 2>&1 | grep -q workflow || gh auth refresh --hostname github.com --scopes workflow || stop "GitHub chưa cho quyền workflow."

vault="$HOME/.x-agents-khoa"
public=crates/update/khoa-cong-khai
# Khoá đã nằm trong phần bí mật của kho thì máy này không cần giữ bản nào.
kept=
if git remote get-url origin >/dev/null 2>&1 && [ -s "$public" ]; then
  [ "$(gh secret list 2>/dev/null | grep -cE '^X_AGENTS_(KHOA|KY)[[:space:]]')" = 2 ] && kept=c
fi
if [ -z "$kept" ]; then
  if [ ! -f "$vault/khoa" ]; then
    [ -s "$public" ] && stop "Mã nguồn đã có khoá công khai nhưng máy này không giữ khoá riêng ($vault/khoa). Chép nó từ máy từng phát hành sang."
    echo "Đang tạo khoá phát hành (dựng công cụ mất vài phút)…"
    mkdir -p "$vault" && chmod 700 "$vault"
    cargo run --release -q -p x-agents-update --features pack --bin x-agents-dong-goi -- khoa "$vault/khoa" > "$public.moi" || stop "Không tạo được khoá."
    mv "$public.moi" "$public"
    cp "$public" "$vault/khoa-cong-khai"
  fi
  # Chép mã nguồn mới về có thể đè mất file này.
  [ -s "$public" ] || cp "$vault/khoa-cong-khai" "$public"
  cmp -s "$public" "$vault/khoa-cong-khai" || stop "Khoá công khai trong mã nguồn khác khoá ở $vault. Dừng lại vì phát hành thế này thì không máy nào nhận."
  if [ ! -f "$vault/ky.pem" ]; then
    # Chứng chỉ tự tạo: macOS nhận ra các bản sau là cùng một app nên không bắt cấp lại quyền.
    printf '%s\n' '[req]' 'distinguished_name=ten' 'x509_extensions=dung' 'prompt=no' '[ten]' 'CN=x-agents' '[dung]' \
      'basicConstraints=critical,CA:false' 'keyUsage=critical,digitalSignature' 'extendedKeyUsage=critical,codeSigning' > "$vault/k.cnf"
    (umask 077; openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 7300 -config "$vault/k.cnf" \
      -keyout "$vault/k.pem" -out "$vault/c.pem" 2>/dev/null &&
      cat "$vault/k.pem" "$vault/c.pem" > "$vault/ky.pem") || stop "Không tạo được chứng chỉ ký."
    rm -f "$vault/k.pem" "$vault/c.pem" "$vault/k.cnf"
  fi
fi

[ -d .git ] || git init -q -b main
# Kho công khai: chỉ dùng địa chỉ thư ẩn danh của GitHub. Mọi thứ đặt riêng cho kho này, không đụng cấu hình git chung.
git config --local user.email >/dev/null ||
  git config --local user.email "$(gh api user -q '.id')+$(gh api user -q .login)@users.noreply.github.com"
git config --local user.name >/dev/null || git config --local user.name "$(git config user.name || gh api user -q .login)"
if ! git config --local --get-all credential.https://github.com.helper >/dev/null; then
  git config --local credential.https://github.com.helper ''
  git config --local --add credential.https://github.com.helper "!$(command -v gh) auth git-credential"
fi
place=crates/update/noi-phat-hanh
if ! git remote get-url origin >/dev/null 2>&1; then
  me=$(gh api user -q .login) || stop "Không hỏi được GitHub."
  echo
  echo "Chưa có kho. Kho phải CÔNG KHAI thì các máy mới tải được bản cập nhật mà không cần đăng nhập,"
  echo "nghĩa là ai cũng xem được mã nguồn."
  ask "Tên kho [x-agents]: "; name=${said:-x-agents}
  yes "Tạo kho công khai $me/$name?" || stop "Chưa tạo gì."
  echo "$me/$name" > "$place"
  git add -A && git commit -qm "feat: initial import" || true
  gh repo create "$me/$name" --public --description "A light, native workspace for running coding agents side by side" ||
    stop "Không tạo được kho."
  git remote add origin "https://github.com/$me/$name.git"
else
  gh repo view --json nameWithOwner -q .nameWithOwner > "$place"
fi
where=$(cat "$place")
[ -n "$kept" ] || { gh secret set X_AGENTS_KHOA < "$vault/khoa" && gh secret set X_AGENTS_KY < "$vault/ky.pem" || stop "Không gửi được khoá lên phần bí mật của kho."; }

git fetch -q --tags origin 2>/dev/null
now=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if git rev-parse -q --verify "refs/tags/v$now" >/dev/null; then
  next=$(echo "$now" | awk -F. '{print $1"."$2"."$3+1}')
else
  next=$now
fi
echo
ask "Số phiên bản [$next]: "; ban=${said:-${BAN:-$next}}
echo "$ban" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || stop "Số phiên bản phải có dạng 0.2.0"
git rev-parse -q --verify "refs/tags/v$ban" >/dev/null && stop "Bản $ban đã phát hành rồi."
ask "Có gì mới, một dòng tiếng Anh (Enter: lấy từ CHANGELOG.md và các commit feat, fix): "; note=${said:-${GHI_CHU:-}}
python3 scripts/new-release.py "$ban" "$note" || stop "Chưa viết được CHANGELOG.md."
sed -i '' "1,/^version = /s/^version = .*/version = \"$ban\"/" Cargo.toml
cargo update -q --workspace || stop "Không cập nhật được Cargo.lock."
git add -A; git commit --allow-empty -qm "chore(release): v$ban"
echo; git --no-pager show --stat --oneline HEAD | tail -5
yes "Đẩy bản $ban lên $where và phát hành?" || stop "Chưa đẩy gì lên."
git push -u origin main || stop "Không đẩy lên được."
echo; echo "GitHub đang dựng. Đóng cửa sổ này cũng không sao."
[ -n "$auto" ] && exit 0
sleep 8
run=$(gh run list --workflow release.yml --commit "$(git rev-parse HEAD)" --limit 1 --json databaseId -q '.[0].databaseId')
if gh run watch "$run" --exit-status --interval 20; then
  open "https://github.com/$where/releases/latest"
else
  stop "Có bước hỏng, xem ở https://github.com/$where/actions"
fi
