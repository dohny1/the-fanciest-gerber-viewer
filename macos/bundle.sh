#!/bin/sh
# Builds "target/macos/Gerber Viewer.app". With `dmg` as argument also a disk image to pass on.
#
# SIGN="Developer ID Application: ..." signs it for other computers. Without, it is signed for
# this one only, and others have to allow it in the settings under Privacy & Security.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="target/macos/Gerber Viewer.app"

cargo build --release -p gerber-viewer

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/gerber-viewer "$app/Contents/MacOS/"
cp crates/app/assets/icon.icns "$app/Contents/Resources/"
sed "s/VERSION/$version/" macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"

if [ -n "${SIGN:-}" ]; then
    codesign --force --options runtime --timestamp --sign "$SIGN" "$app"
else
    codesign --force --sign - "$app"
fi
echo "Built $app"

if [ "${1:-}" = dmg ]; then
    image="target/macos/Gerber Viewer $version.dmg"
    content=$(mktemp -d)
    trap 'rm -rf "$content"' EXIT
    cp -R "$app" "$content/"
    ln -s /Applications "$content/Applications"
    hdiutil create -quiet -ov -volname "Gerber Viewer" -srcfolder "$content" -format UDZO "$image"
    echo "Built $image"
fi
