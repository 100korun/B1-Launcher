#!/usr/bin/env bash
# Builds `B1 Launcher.app` around a release binary and zips it.
# Usage: packaging/macos/bundle.sh <path-to-binary> <output.zip>
set -euo pipefail
bin="$1"
out="$2"
app="B1 Launcher.app"
rm -rf "$app" icon.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" icon.iconset
cp "$bin" "$app/Contents/MacOS/b1-launcher"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" assets/icon-1024.png --out "icon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon-1024.png --out "icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns icon.iconset -o "$app/Contents/Resources/AppIcon.icns"
version=$(grep -m1 '^version' Cargo.toml | cut -d '"' -f2)
sed "s/__VERSION__/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
# Ad-hoc signature: Apple Silicon refuses to run unsigned code.
codesign --force --deep --sign - "$app"
ditto -c -k --keepParent "$app" "$out"
