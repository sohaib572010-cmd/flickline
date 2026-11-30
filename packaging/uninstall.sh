#!/usr/bin/env bash
# Removes user-installed Flickline binaries, fonts, and desktop launcher from ~/.local.
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
rm -f "$PREFIX/bin/flickline" "$PREFIX/bin/flickline-cli"
rm -f "$PREFIX/share/applications/flickline.desktop"
rm -f "$PREFIX/share/icons/hicolor/512x512/apps/flickline.png"
rm -rf "$PREFIX/share/flickline"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true
echo "Flickline removed from $PREFIX."
