#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

PROFILE="${1:-debug}"

pkill -x sym-ui 2>/dev/null || true
pkill -x symd 2>/dev/null || true
sleep 0.2

if [[ "$(uname -s)" == "Darwin" ]]; then
  ./scripts/bundle-macos.sh "$PROFILE"
  open target/Symbiote.app
else
  if [[ "$PROFILE" == "release" ]]; then
    cargo build --workspace --release
    exec ./target/release/sym-ui
  else
    cargo build --workspace
    exec ./target/debug/sym-ui
  fi
fi
