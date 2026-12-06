#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

BIN_SRC=""
for candidate in \
  "$SCRIPT_DIR/metrowave" \
  "$REPO_ROOT/dist/metrowave" \
  "$REPO_ROOT/target/release/metrowave"; do
  if [[ -f "$candidate" ]]; then
    BIN_SRC="$candidate"
    break
  fi
done

if [[ -z "$BIN_SRC" ]]; then
  echo "Error: metrowave binary not found next to install.sh or in dist/." >&2
  exit 1
fi

ICON_SRC=""
for candidate in \
  "$SCRIPT_DIR/metrowave.png" \
  "$REPO_ROOT/assets/metrowave-logo.png"; do
  if [[ -f "$candidate" ]]; then
    ICON_SRC="$candidate"
    break
  fi
done

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/256x256/apps"

mkdir -p "$BIN_DIR" "$APPS_DIR" "$ICON_DIR"

install -m 0755 "$BIN_SRC" "$BIN_DIR/metrowave"
if [[ -n "$ICON_SRC" ]]; then
  install -m 0644 "$ICON_SRC" "$ICON_DIR/com.kavesh.metrowave.png"
fi

sed "s|^Exec=.*|Exec=\"$BIN_DIR/metrowave\" %u|" \
  "$SCRIPT_DIR/metrowave.desktop" > "$APPS_DIR/com.kavesh.metrowave.desktop"
chmod 0644 "$APPS_DIR/com.kavesh.metrowave.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v xdg-mime >/dev/null 2>&1; then
  xdg-mime default com.kavesh.metrowave.desktop x-scheme-handler/metrolist >/dev/null 2>&1 || true
  xdg-mime default com.kavesh.metrowave.desktop x-scheme-handler/metrolist-auth >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Metrowave installed to $BIN_DIR/metrowave"
echo "Desktop entry installed to $APPS_DIR/com.kavesh.metrowave.desktop"
