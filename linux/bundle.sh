#!/bin/sh
# Builds "target/linux/gerber-viewer-<version>-<machine>.tar.gz". To install it for yourself:
#
#     tar -xzf gerber-viewer-*.tar.gz -C ~/.local
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
id=io.github.kamtar.gerber-viewer
tree=target/linux/tree
out="target/linux/gerber-viewer-$version-$(uname -m).tar.gz"

cargo build --release -p gerber-viewer

rm -rf "$tree"
install -Dm755 target/release/gerber-viewer "$tree/bin/gerber-viewer"
install -Dm644 "linux/$id.desktop" "$tree/share/applications/$id.desktop"
install -Dm644 crates/app/assets/icon.png "$tree/share/icons/hicolor/256x256/apps/$id.png"
tar -C "$tree" --owner=0 --group=0 -czf "$out" bin share
echo "Built $out"
