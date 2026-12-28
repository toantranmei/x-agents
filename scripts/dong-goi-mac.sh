#!/bin/sh
# Tạo x-agents.app trong target/, kèm lệnh `x-agents` bên trong.
#
# Khi phát hành, GitHub Actions đặt thêm:
#   X_AGENTS_BAN  số phiên bản; có nó thì app mới tự cập nhật
#   X_AGENTS_KY   file pem chứa chứng chỉ và khoá riêng để ký; không có thì ký tạm cho riêng máy này
set -eu
cd "$(dirname "$0")/.."
# X_AGENTS_DICH: dựng cho chip khác với máy đang chạy, ví dụ aarch64-apple-darwin trên máy Intel.
out=target/${X_AGENTS_DICH:+$X_AGENTS_DICH/}release
cargo build --release -p x-agents-app -p x-agents-cli ${X_AGENTS_DICH:+--target "$X_AGENTS_DICH"}
app=target/x-agents.app
id=local.x-agents
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# Xoá trước rồi mới chép: ghi đè lên file đang chạy thì macOS giết luôn daemon và mọi terminal.
rm -f "$app/Contents/MacOS/x-agents-app" "$app/Contents/MacOS/x-agents"
cp "$out/x-agents-app" "$out/x-agents" "$app/Contents/MacOS/"
# Lệnh `x-agents` cho máy hệ khác (nếu có), để app tự chép sang khi nối tới máy đó.
rm -f "$app"/Contents/Resources/*
for f in may-khac/x-agents-linux-*; do if [ -f "$f" ]; then cp "$f" "$app/Contents/Resources/"; fi; done
cp crates/app/bieu-tuong/x-agents.icns "$app/Contents/Resources/"
if [ -n "${X_AGENTS_BAN:-}" ]; then echo "$X_AGENTS_BAN" > "$app/Contents/Resources/ban.txt"; fi
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>x-agents</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleExecutable</key><string>x-agents-app</string>
  <key>CFBundleIconFile</key><string>x-agents</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
if [ -n "${X_AGENTS_KY:-}" ]; then
  python3 scripts/yeu-cau-ky.py "$X_AGENTS_KY" "$id" target/yeu-cau-ky.bin
  rcodesign sign --pem-file "$X_AGENTS_KY" --timestamp-url none --code-requirements-file target/yeu-cau-ky.bin "$app"
  codesign --verify --deep --strict --verbose=2 "$app"
else
  codesign --force --sign - "$app"
fi
echo "Xong: $app"
