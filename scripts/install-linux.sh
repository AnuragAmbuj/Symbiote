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

install -d "$BIN_DIR" "$DATA_DIR/applications" "$(dirname "$ICON_PATH")"
for executable in sym-ui symd sym; do
  install -m 755 "$ROOT_DIR/bin/$executable" "$BIN_DIR/$executable"
done
install -m 644 "$ROOT_DIR/share/icons/hicolor/256x256/apps/symbiote.png" "$ICON_PATH"

desktop_exec="${BIN_DIR}/sym-ui"
desktop_exec="${desktop_exec//\\/\\\\}"
desktop_exec="${desktop_exec//\"/\\\"}"
desktop_exec="${desktop_exec//%/%%}"
cat > "$DATA_DIR/applications/symbiote.desktop" <<DESKTOP
[Desktop Entry]
Name=Symbiote
Comment=Agentic terminal multiplexer for Linux
Exec="$desktop_exec"
Icon=$ICON_PATH
Terminal=false
Type=Application
Categories=System;TerminalEmulator;Development;
StartupWMClass=sym-ui
DESKTOP

printf 'Installed Symbiote in %s. Launch it from your app menu or run %s/sym-ui.\n' "$BIN_DIR" "$BIN_DIR"
