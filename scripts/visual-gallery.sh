#!/usr/bin/env bash
# Render every shell surface to PNG through the real Metal/WGPU renderer and
# write a contact sheet. No live daemon or window is needed.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

OUT="${1:-$ROOT_DIR/target/visual-gallery}"
mkdir -p "$OUT"
rm -f "$OUT"/*.png "$OUT/index.html"

SYMBIOTE_SNAPSHOT_DIR="$OUT" \
  cargo test -p sym-ui --test visual_snapshot -- --nocapture

echo "Gallery: $OUT/index.html"
