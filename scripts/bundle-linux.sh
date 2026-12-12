#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
case "$PROFILE" in
  release|debug) ;;
  *) echo "Usage: $0 [release|debug]" >&2; exit 2 ;;
esac

TARGET_TRIPLE="${TARGET_TRIPLE:-$(rustc -vV | sed -n 's/^host: //p')}"
VERSION="${SYMBIOTE_VERSION:-$(cargo pkgid -p sym-ui | sed 's/.*[#@]//')}"
if [[ "$PROFILE" == "release" ]]; then
  cargo build --locked --workspace --release --target "$TARGET_TRIPLE"
else
  cargo build --locked --workspace --target "$TARGET_TRIPLE"
fi
BIN_DIR="target/$TARGET_TRIPLE/$PROFILE"

OUT_DIR="target/symbiote-linux-$TARGET_TRIPLE"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR/bin" "$OUT_DIR/share/applications"

cp "$BIN_DIR/sym-ui" "$OUT_DIR/bin/sym-ui"
cp "$BIN_DIR/symd" "$OUT_DIR/bin/symd"
cp "$BIN_DIR/sym" "$OUT_DIR/bin/sym"

for size in 128 256 512 1024; do
  icon_dir="$OUT_DIR/share/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$icon_dir"
  cp "assets/app/symbiote-${size}.png" "$icon_dir/symbiote.png"
done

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

cat > "$OUT_DIR/share/applications/sym-ui.desktop" <<'EOF'
[Desktop Entry]
Name=Symbiote
Comment=Agentic terminal multiplexer for macOS and Linux
Exec=sym-ui
Icon=symbiote
Terminal=false
Type=Application
NoDisplay=true
StartupWMClass=sym-ui
EOF

cp "scripts/install-linux.sh" "$OUT_DIR/install.sh"
chmod 755 "$OUT_DIR/install.sh"

PROFILE_SUFFIX=""
if [[ "$PROFILE" == "debug" ]]; then
  PROFILE_SUFFIX="-debug"
fi
ARCHIVE="target/symbiote-${VERSION}${PROFILE_SUFFIX}-linux-${TARGET_TRIPLE}.tar.gz"
tar -C target -czf "$ARCHIVE" "$(basename "$OUT_DIR")"
tar -tzf "$ARCHIVE" >/dev/null
echo "Packaged $ARCHIVE ($PROFILE)"
