#!/bin/bash
# Build FlatterScan for Linux, on a Mac or on Linux:
#   target/linux/FlatterScan-linux-x86_64.tar.gz   ordinary PCs
#   target/linux/FlatterScan-linux-arm64.tar.gz    Raspberry Pi and the like (64-bit)
# ./make-linux.sh x86_64   or   ./make-linux.sh arm64   makes only that one.
# Needs Python 3, and once:
#   rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
# Zig, which does the linking, goes in target/zig (nothing is installed elsewhere).
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if [ ! -x target/zig/bin/cargo-zigbuild ]; then
    mkdir -p target
    python3 -m venv target/zig
    target/zig/bin/pip install -q ziglang==0.13.0 cargo-zigbuild
fi
export PATH="$PWD/target/zig/bin:$PATH"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
OUT="$PWD/target/linux"
mkdir -p "$OUT"
for ARCH in ${1:-x86_64 arm64}; do
    case "$ARCH" in arm64) CPU=aarch64 ;; *) CPU=$ARCH ;; esac
    echo "Building FlatterScan $VERSION for Linux ($ARCH)..."
    # Against an old C library (2018), so it also runs on older systems.
    RUSTFLAGS="-C strip=symbols" cargo zigbuild --release --target "$CPU-unknown-linux-gnu.2.28" -p flatterscan-app
    rm -rf "$OUT/FlatterScan"; mkdir "$OUT/FlatterScan"
    cp "target/$CPU-unknown-linux-gnu/release/flatterscan-app" app/packaging/linux/install.sh app/packaging/linux/README.txt "$OUT/FlatterScan/"
    cp app/packaging/icon-512.png "$OUT/FlatterScan/flatterscan.png"
    chmod 755 "$OUT/FlatterScan/install.sh" "$OUT/FlatterScan/flatterscan-app"
    COPYFILE_DISABLE=1 tar --no-xattrs -czf "$OUT/FlatterScan-linux-$ARCH.tar.gz" -C "$OUT" FlatterScan
    rm -rf "$OUT/FlatterScan"
done
ls -lh "$OUT"
