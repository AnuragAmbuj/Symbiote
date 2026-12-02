#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
if [[ "$PROFILE" == "release" ]]; then
  cargo build --workspace --release
  BIN_DIR="target/release"
else
  cargo build --workspace
  BIN_DIR="target/debug"
fi

OUT_DIR="target/symbiote-linux"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR/bin" "$OUT_DIR/share/applications" "$OUT_DIR/share/icons/hicolor/256x256/apps"

cp "$BIN_DIR/sym-ui" "$OUT_DIR/bin/sym-ui"
cp "$BIN_DIR/symd" "$OUT_DIR/bin/symd"
cp "$BIN_DIR/sym" "$OUT_DIR/bin/sym"
cp "assets/app/symbiote-256.png" "$OUT_DIR/share/icons/hicolor/256x256/apps/symbiote.png"

cat > "$OUT_DIR/share/applications/symbiote.desktop" <<'EOF'
[Desktop Entry]
Name=Symbiote
Comment=Agentic terminal multiplexer for macOS and Linux
Exec=sym-ui
Icon=symbiote
Terminal=false
Type=Application
Categories=System;TerminalEmulator;Development;
StartupWMClass=sym-ui
EOF

tar -C target -czf "target/symbiote-linux-${PROFILE}.tar.gz" symbiote-linux
echo "Packaged target/symbiote-linux-${PROFILE}.tar.gz"
