#!/bin/bash
# Publish a new version of FlatterScan on GitHub, for the built-in updater.
#   1. Raise "version" in app/Cargo.toml (e.g. 0.1.0 -> 0.2.0), commit and push.
#   2. ./make-release.sh "What's new in this version"
#      ./make-release.sh --dry-run    only makes the files, in target/release-files
# The GitHub release v<version> gets:
#   FlatterScan-mac.zip             the Mac app (Apple chips), for new users and the updater
#   FlatterScan-Setup-<version>.exe  the Windows installer, for new users
#   FlatterScan-windows.exe          the Windows program on its own, for the updater
#   FlatterScan-linux-x86_64.tar.gz, FlatterScan-linux-arm64.tar.gz
#                               Linux, for new users and the updater
#   checksums.txt               their SHA-256 fingerprints, checked before installing
# Needs: gh (signed in), and everything make-app.sh, make-windows.sh and make-linux.sh need.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

REPO=$(sed -n 's/^pub const REPO: &str = "\(.*\)";/\1/p' app/src/update.rs)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
TAG="v$VERSION"
DRY=""; NOTES="${1:-}"
[ "$NOTES" = "--dry-run" ] && DRY=1

if [ -z "$DRY" ]; then
    if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
        echo "$TAG is already released. Raise the version in app/Cargo.toml first." >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain)" ]; then
        echo "There are changes that aren't committed yet. Commit and push them first." >&2
        exit 1
    fi
fi

./make-app.sh --no-install
./make-windows.sh
./make-linux.sh

OUT=target/release-files
rm -rf "$OUT"; mkdir -p "$OUT"
ditto -c -k --keepParent target/FlatterScan.app "$OUT/FlatterScan-mac.zip"
cp "target/windows/FlatterScan.exe" "$OUT/FlatterScan-windows.exe"
cp "target/windows/FlatterScan Setup $VERSION.exe" "$OUT/FlatterScan-Setup-$VERSION.exe"
cp target/linux/FlatterScan-linux-*.tar.gz "$OUT/"
(cd "$OUT" && shasum -a 256 FlatterScan-mac.zip FlatterScan-windows.exe "FlatterScan-Setup-$VERSION.exe" FlatterScan-linux-*.tar.gz > checksums.txt)
if [ -n "$DRY" ]; then
    echo "Made $OUT for $TAG. Nothing was published."
    exit 0
fi

# Goes above the notes, since the list of files doesn't explain itself.
WHICH="**Which file do I need?**
- **Windows:** \`FlatterScan-Setup-$VERSION.exe\`, the installer.
- **Mac** (Apple chips): \`FlatterScan-mac.zip\`. Unzip it and drag FlatterScan into Applications.
- **Linux PC:** \`FlatterScan-linux-x86_64.tar.gz\`. Unpack it and run \`./install.sh\` in its folder.
- **Raspberry Pi** (64-bit): \`FlatterScan-linux-arm64.tar.gz\`, the same way.

You can ignore the others. \`FlatterScan-windows.exe\` is the program without its installer, and \`checksums.txt\` is for checking downloads. FlatterScan uses them to update itself."

gh release create "$TAG" --repo "$REPO" --title "FlatterScan $VERSION" --notes "$WHICH

${NOTES:-FlatterScan $VERSION}" "$OUT/FlatterScan-mac.zip" "$OUT/FlatterScan-windows.exe" "$OUT/FlatterScan-Setup-$VERSION.exe" "$OUT"/FlatterScan-linux-*.tar.gz "$OUT/checksums.txt"
echo "Released $TAG. Copies of FlatterScan will offer it the next time they start."
