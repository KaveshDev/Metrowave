#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
VERSION="${METRO_VERSION:-0.1.0}"
TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/metrowave-linux-target}"
BIN_PATH="$TARGET_DIR/release/metrowave"

if [[ ! -x "$BIN_PATH" ]]; then
  echo "Building release binary at $BIN_PATH..."
  (cd "$REPO_ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --bin metrowave)
fi

mkdir -p "$REPO_ROOT/dist"

# 1. Standalone Linux binary + portable tarball
STAGING_TAR="$(mktemp -d)"
PKG_DIR="$STAGING_TAR/metrowave-$VERSION-linux-x86_64"
mkdir -p "$PKG_DIR"
cp "$BIN_PATH" "$PKG_DIR/metrowave"
cp "$REPO_ROOT/assets/metrowave-logo.png" "$PKG_DIR/metrowave.png"
cp "$SCRIPT_DIR/metrowave.desktop" "$PKG_DIR/metrowave.desktop"
cp "$SCRIPT_DIR/install.sh" "$PKG_DIR/install.sh"
cp "$SCRIPT_DIR/uninstall.sh" "$PKG_DIR/uninstall.sh"
chmod +x "$PKG_DIR/metrowave" "$PKG_DIR/install.sh" "$PKG_DIR/uninstall.sh"

tar -C "$STAGING_TAR" -czf "$REPO_ROOT/dist/metrowave-$VERSION-linux-x86_64.tar.gz" "metrowave-$VERSION-linux-x86_64"
cp "$BIN_PATH" "$REPO_ROOT/dist/metrowave"
chmod +x "$REPO_ROOT/dist/metrowave"
rm -rf "$STAGING_TAR"

# 2. Debian / Ubuntu .deb package
STAGING_DEB="$(mktemp -d)"
mkdir -p \
  "$STAGING_DEB/DEBIAN" \
  "$STAGING_DEB/usr/bin" \
  "$STAGING_DEB/usr/share/applications" \
  "$STAGING_DEB/usr/share/icons/hicolor/256x256/apps"

cp "$BIN_PATH" "$STAGING_DEB/usr/bin/metrowave"
chmod 0755 "$STAGING_DEB/usr/bin/metrowave"

sed 's|^Exec=.*|Exec=/usr/bin/metrowave %u|' "$SCRIPT_DIR/metrowave.desktop" \
  > "$STAGING_DEB/usr/share/applications/com.kavesh.metrowave.desktop"
chmod 0644 "$STAGING_DEB/usr/share/applications/com.kavesh.metrowave.desktop"

cp "$REPO_ROOT/assets/metrowave-logo.png" \
  "$STAGING_DEB/usr/share/icons/hicolor/256x256/apps/com.kavesh.metrowave.png"
chmod 0644 "$STAGING_DEB/usr/share/icons/hicolor/256x256/apps/com.kavesh.metrowave.png"

INSTALLED_KB="$(du -sk "$STAGING_DEB/usr" | awk '{print $1}')"
cat > "$STAGING_DEB/DEBIAN/control" <<EOF
Package: metrowave
Version: $VERSION
Section: sound
Priority: optional
Architecture: amd64
Installed-Size: $INSTALLED_KB
Maintainer: Kavesh <kavesh@metrowave.app>
Depends: libgtk-3-0t64 | libgtk-3-0, libwebkit2gtk-4.1-0, libasound2t64 | libasound2, libayatana-appindicator3-1, libxdo3, libssl3t64 | libssl3
Description: Metrowave YouTube Music and local audio desktop client
 Native pure-Rust desktop client powered by iced + wgpu GPU shaders,
 Symphonia pure-Rust audio decoding, 12-band RBJ parametric equalize
 with AutoEq, WebKitGTK BotGuard/login, MPRIS2, tray controls, and SQLite parity.
EOF

cat > "$STAGING_DEB/DEBIAN/postinst" <<'EOF'
#!/usr/bin/env sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
EOF
chmod 0755 "$STAGING_DEB/DEBIAN/postinst"

dpkg-deb --build --root-owner-group "$STAGING_DEB" "$REPO_ROOT/dist/metrowave_${VERSION}_amd64.deb"
rm -rf "$STAGING_DEB"

ls -lh "$REPO_ROOT/dist/metrowave" "$REPO_ROOT/dist/metrowave-$VERSION-linux-x86_64.tar.gz" "$REPO_ROOT/dist/metrowave_${VERSION}_amd64.deb"
