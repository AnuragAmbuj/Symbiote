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

APP_DIR="target/Symbiote.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_DIR/sym-ui" "$APP_DIR/Contents/MacOS/sym-ui"
cp "$BIN_DIR/symd" "$APP_DIR/Contents/MacOS/symd"
cp "$BIN_DIR/sym" "$APP_DIR/Contents/MacOS/sym"
cp "assets/app/Symbiote.icns" "$APP_DIR/Contents/Resources/Symbiote.icns"

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Symbiote</string>
  <key>CFBundleDisplayName</key><string>Symbiote</string>
  <key>CFBundleIdentifier</key><string>dev.symbiote.terminal</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>sym-ui</string>
  <key>CFBundleIconFile</key><string>Symbiote</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
CODESIGN_ARGS=(--force --sign "$CODESIGN_IDENTITY")
if [[ "$CODESIGN_IDENTITY" != "-" ]]; then
  CODESIGN_ARGS+=(--options runtime --timestamp)
fi
for bin in sym symd sym-ui; do
  codesign "${CODESIGN_ARGS[@]}" "$APP_DIR/Contents/MacOS/$bin"
done
codesign "${CODESIGN_ARGS[@]}" "$APP_DIR"

PROFILE_SUFFIX=""
if [[ "$PROFILE" == "debug" ]]; then
  PROFILE_SUFFIX="-debug"
fi
ARCHIVE="target/symbiote-${VERSION}${PROFILE_SUFFIX}-macos-${TARGET_TRIPLE}.zip"
ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ARCHIVE"
unzip -t "$ARCHIVE" >/dev/null
plutil -lint "$APP_DIR/Contents/Info.plist"
echo "Packaged $ARCHIVE ($PROFILE)"
