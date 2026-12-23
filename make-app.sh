#!/bin/bash
# Build FlatterScan.app (the scanner window) and install it in /Applications.
#   ./make-app.sh               build + install
#   ./make-app.sh --no-install  build only (leaves the app in target/)
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

cargo build --release -p flatterscan-app

APP="target/FlatterScan.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/flatterscan-app "$APP/Contents/MacOS/"
cp app/packaging/Info.plist "$APP/Contents/Info.plist"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$VERSION" "$APP/Contents/Info.plist"

ICONSET="target/AppIcon.iconset"
rm -rf "$ICONSET"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s app/packaging/icon-1024.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) app/packaging/icon-1024.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

# A lasting certificate, if there is one, so macOS remembers its permissions between builds.
IDENTITY="${SIGN_IDENTITY:-Recipe Box Developer}"
if security find-identity -p codesigning 2>/dev/null | grep -q "\"$IDENTITY\""; then
  codesign --force --deep --sign "$IDENTITY" "$APP" >/dev/null
else
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true
fi
echo "Built $APP"

if [ "${1:-}" != "--no-install" ]; then
  pkill -f /Applications/FlatterScan.app/Contents/MacOS/flatterscan-app 2>/dev/null && sleep 1 || true
  rm -rf /Applications/FlatterScan.app
  cp -R "$APP" /Applications/
  echo "Installed to /Applications/FlatterScan.app"
fi
