#!/usr/bin/env bash
set -euo pipefail

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"

rm -f "$BIN_DIR/metrowave" \
  "$DATA_HOME/applications/com.kavesh.metrowave.desktop" \
  "$DATA_HOME/icons/hicolor/256x256/apps/com.kavesh.metrowave.png"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$DATA_HOME/applications" >/dev/null 2>&1 || true
fi

echo "Metrowave removed from $BIN_DIR"
