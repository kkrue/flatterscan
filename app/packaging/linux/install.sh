#!/bin/sh
# Puts FlatterScan in your applications menu, just for you. No sudo needed.
#   ./install.sh            install, or put this version in place of another
#   ./install.sh --remove   take it out again (your scans and settings stay)
set -eu
[ "$(id -u)" = 0 ] && { echo "Run this as yourself, without sudo." >&2; exit 1; }
cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
APP="$DATA/applications/flatterscan.desktop"
ICON="$DATA/icons/hicolor/512x512/apps/flatterscan.png"

if [ "${1:-}" = "--remove" ]; then
    rm -f "$BIN/flatterscan-app" "$APP" "$ICON"
    echo "FlatterScan is removed. Your scans and settings are still in $DATA/FlatterScan."
    exit 0
fi

# Would it start here at all?
if ! ./flatterscan-app --version >/dev/null 2>&1; then
    echo "This copy doesn't run on this computer. There are two: x86_64 for ordinary PCs and arm64" >&2
    echo "for the Raspberry Pi. This computer is $(uname -m), with $(getconf LONG_BIT)-bit Linux." >&2
    exit 1
fi
mkdir -p "$BIN" "$(dirname "$APP")" "$(dirname "$ICON")"
# A new file, so a copy that's running isn't disturbed.
cp flatterscan-app "$BIN/.flatterscan-app.new"
chmod 755 "$BIN/.flatterscan-app.new"
mv -f "$BIN/.flatterscan-app.new" "$BIN/flatterscan-app"
cp flatterscan.png "$ICON"
cat > "$APP" <<END
[Desktop Entry]
Type=Application
Name=FlatterScan
Comment=Scan, straighten and save
Exec="$BIN/flatterscan-app"
Icon=$ICON
Terminal=false
Categories=Graphics;Scanning;
StartupWMClass=flatterscan
END
update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
echo "Installed. FlatterScan is in the menu, under Graphics."
