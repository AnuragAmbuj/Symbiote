#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}"
ICON_PATH="${DATA_DIR}/icons/hicolor/256x256/apps/symbiote.png"

# Validate the extracted package before changing the user's installation.
for executable in sym-ui symd sym; do
  if [[ ! -f "$ROOT_DIR/bin/$executable" || ! -x "$ROOT_DIR/bin/$executable" ]]; then
    printf 'Package is missing executable bin/%s; extract the complete archive first.\n' "$executable" >&2
    exit 1
  fi
done
if [[ ! -f "$ROOT_DIR/share/icons/hicolor/256x256/apps/symbiote.png" ]]; then
  printf 'Package is missing the Symbiote application icon.\n' >&2
  exit 1
fi

install -d "$BIN_DIR" "$DATA_DIR/applications"
for executable in sym-ui symd sym; do
  install -m 755 "$ROOT_DIR/bin/$executable" "$BIN_DIR/$executable"
done
for size in 128 256 512 1024; do
  src_icon="$ROOT_DIR/share/icons/hicolor/${size}x${size}/apps/symbiote.png"
  if [[ -f "$src_icon" ]]; then
    dest_dir="$DATA_DIR/icons/hicolor/${size}x${size}/apps"
    install -d "$dest_dir"
    install -m 644 "$src_icon" "$dest_dir/symbiote.png"
  fi
done

desktop_exec="${BIN_DIR}/sym-ui"
desktop_exec="${desktop_exec//\\/\\\\}"
desktop_exec="${desktop_exec//\"/\\\"}"
desktop_exec="${desktop_exec//%/%%}"
cat > "$DATA_DIR/applications/symbiote.desktop" <<DESKTOP
[Desktop Entry]
Name=Symbiote
Comment=Agentic terminal multiplexer for Linux
Exec="$desktop_exec"
Icon=symbiote
Terminal=false
Type=Application
Categories=System;TerminalEmulator;Development;
StartupWMClass=sym-ui
DESKTOP

cat > "$DATA_DIR/applications/sym-ui.desktop" <<DESKTOP
[Desktop Entry]
Name=Symbiote
Comment=Agentic terminal multiplexer for Linux
Exec="$desktop_exec"
Icon=symbiote
Terminal=false
Type=Application
NoDisplay=true
StartupWMClass=sym-ui
DESKTOP

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi

printf 'Installed Symbiote in %s. Launch it from your app menu or run %s/sym-ui.\n' "$BIN_DIR" "$BIN_DIR"
