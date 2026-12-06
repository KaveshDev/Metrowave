#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
VERSION="${METRO_VERSION:-0.1.0}"
ARCH_LABEL="${METRO_MAC_ARCH:-universal}"
BIN_PATH="${1:-$REPO_ROOT/target/release/metrowave}"

if [[ ! -f "$BIN_PATH" ]]; then
  echo "Error: metrowave macOS binary not found at $BIN_PATH" >&2
  exit 1
fi

mkdir -p "$REPO_ROOT/dist"
APP_BUNDLE="$REPO_ROOT/dist/Metrowave.app"
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/metrowave"
chmod +x "$APP_BUNDLE/Contents/MacOS/metrowave"
cp "$SCRIPT_DIR/Info.plist" "$APP_BUNDLE/Contents/Info.plist"

ICONSET_DIR="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"
SRC_PNG="$REPO_ROOT/assets/metrowave-logo.png"

for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$SRC_PNG" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
  dbl=$((sz * 2))
  sips -z "$dbl" "$dbl" "$SRC_PNG" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
done

iconutil -c icns "$ICONSET_DIR" -o "$APP_BUNDLE/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$ICONSET_DIR")"

# Ad-hoc signature so Apple Silicon systems allow running the local/universal bundle.
codesign --force --deep --sign - "$APP_BUNDLE"

DMG_STAGE="$(mktemp -d)"
cp -R "$APP_BUNDLE" "$DMG_STAGE/Metrowave.app"
ln -s /Applications "$DMG_STAGE/Applications"

DMG_OUT="$REPO_ROOT/dist/Metrowave-${VERSION}-macOS-${ARCH_LABEL}.dmg"
rm -f "$DMG_OUT"
hdiutil create \
  -volname "Metrowave" \
  -srcfolder "$DMG_STAGE" \
  -ov \
  -format UDZO \
  "$DMG_OUT"

rm -rf "$DMG_STAGE"
ditto -c -k --keepParent "$APP_BUNDLE" "$REPO_ROOT/dist/Metrowave-${VERSION}-macOS-${ARCH_LABEL}.app.zip"

ls -lh "$DMG_OUT" "$REPO_ROOT/dist/Metrowave-${VERSION}-macOS-${ARCH_LABEL}.app.zip"
