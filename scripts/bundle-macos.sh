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

APP_DIR="target/Symbiote.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_DIR/sym-ui" "$APP_DIR/Contents/MacOS/sym-ui"
cp "$BIN_DIR/symd" "$APP_DIR/Contents/MacOS/symd"
cp "$BIN_DIR/sym" "$APP_DIR/Contents/MacOS/sym"
cp "assets/app/Symbiote.icns" "$APP_DIR/Contents/Resources/Symbiote.icns"

cat > "$APP_DIR/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Symbiote</string>
  <key>CFBundleDisplayName</key><string>Symbiote</string>
  <key>CFBundleIdentifier</key><string>dev.symbiote.terminal</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleExecutable</key><string>sym-ui</string>
  <key>CFBundleIconFile</key><string>Symbiote</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

echo "Bundled $APP_DIR ($PROFILE)"
