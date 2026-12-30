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
  <key>CFBundleName</key><string>X Agents</string>
  <key>CFBundleDisplayName</key><string>X Agents</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleExecutable</key><string>x-agents-app</string>
  <key>CFBundleIconFile</key><string>x-agents</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>A program running in X Agents wants to use the microphone.</string>
  <key>NSCameraUsageDescription</key><string>A program running in X Agents wants to use the camera.</string>
  <key>NSCalendarsUsageDescription</key><string>A program running in X Agents wants to use your calendars.</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>A program running in X Agents wants to use your calendars.</string>
  <key>NSRemindersUsageDescription</key><string>A program running in X Agents wants to use your reminders.</string>
  <key>NSRemindersFullAccessUsageDescription</key><string>A program running in X Agents wants to use your reminders.</string>
  <key>NSContactsUsageDescription</key><string>A program running in X Agents wants to use your contacts.</string>
  <key>NSPhotoLibraryUsageDescription</key><string>A program running in X Agents wants to use your photos.</string>
  <key>NSBluetoothAlwaysUsageDescription</key><string>A program running in X Agents wants to use Bluetooth.</string>
  <key>NSLocationUsageDescription</key><string>A program running in X Agents wants to use your location.</string>
  <key>NSLocationWhenInUseUsageDescription</key><string>A program running in X Agents wants to use your location.</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>A program running in X Agents wants to use speech recognition.</string>
  <key>NSAudioCaptureUsageDescription</key><string>A program running in X Agents wants to use the sound of this Mac.</string>
  <key>NSDesktopFolderUsageDescription</key><string>A program running in X Agents wants to use files on your Desktop.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>A program running in X Agents wants to use files in Documents.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>A program running in X Agents wants to use files in Downloads.</string>
  <key>NSRemovableVolumesUsageDescription</key><string>A program running in X Agents wants to use files on an external drive.</string>
  <key>NSNetworkVolumesUsageDescription</key><string>A program running in X Agents wants to use files on a network drive.</string>
  <key>NSAppleEventsUsageDescription</key><string>A program running in X Agents wants to control another app.</string>
  <key>NSLocalNetworkUsageDescription</key><string>X Agents reaches your other machines directly at home, and lets programs in its terminals open devices on your network.</string>
  <key>NSAppDataUsageDescription</key><string>A program running in X Agents wants to use files of another app.</string>
  <key>NSSystemAdministrationUsageDescription</key><string>A program running in X Agents wants to change how this Mac is set up.</string>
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
