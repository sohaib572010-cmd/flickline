#!/usr/bin/env bash
# Installs Flickline (GUI + CLI + bundled fonts + desktop launcher) into ~/.local.
# No root permissions required. Works on any x86_64 Linux distribution.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
SHARE_DIR="$PREFIX/share"
APP_DIR="$SHARE_DIR/applications"
ICON_DIR="$SHARE_DIR/icons/hicolor/512x512/apps"
FONT_DIR="$SHARE_DIR/flickline/fonts"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$FONT_DIR"

install -m 755 "$SCRIPT_DIR/flickline" "$BIN_DIR/flickline"
if [[ -f "$SCRIPT_DIR/flickline-cli" ]]; then
  install -m 755 "$SCRIPT_DIR/flickline-cli" "$BIN_DIR/flickline-cli"
fi

if [[ -d "$SCRIPT_DIR/fonts" ]]; then
  cp -a "$SCRIPT_DIR/fonts/." "$FONT_DIR/"
fi

if [[ -f "$SCRIPT_DIR/flickline.png" ]]; then
  install -m 644 "$SCRIPT_DIR/flickline.png" "$ICON_DIR/flickline.png"
fi

if [[ -f "$SCRIPT_DIR/flickline.desktop" ]]; then
  sed "s|^Exec=flickline|Exec=$BIN_DIR/flickline|" "$SCRIPT_DIR/flickline.desktop" > "$APP_DIR/flickline.desktop"
  chmod 644 "$APP_DIR/flickline.desktop"
fi

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$SHARE_DIR/icons/hicolor" 2>/dev/null || true

echo "Flickline installed to $BIN_DIR/flickline"
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
  echo "Note: add $BIN_DIR to your PATH to launch 'flickline' or 'flickline-cli' from a terminal."
fi
if ! command -v ffmpeg >/dev/null 2>&1; then
  echo ""
  echo "Warning: 'ffmpeg' was not found on PATH. Install ffmpeg using your package manager:"
  echo "  Debian/Ubuntu: sudo apt install ffmpeg"
  echo "  Fedora:        sudo dnf install ffmpeg-free   (or ffmpeg)"
  echo "  Arch Linux:    sudo pacman -S ffmpeg"
  echo "  openSUSE:      sudo zypper install ffmpeg"
fi
