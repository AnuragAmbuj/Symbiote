#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ${1:-} == --docker ]]; then
  # Copy the working sources, never the host's target tree or home directory.
  name="symbiote-ci-$$"
  docker run -d --name "$name" ubuntu:24.04 sleep infinity >/dev/null
  trap 'docker rm -f "$name" >/dev/null' EXIT
  docker exec "$name" apt-get update -qq
  docker exec -e DEBIAN_FRONTEND=noninteractive "$name" apt-get install -y --no-install-recommends \
    ca-certificates build-essential rustup pkg-config libfontconfig1-dev libfreetype-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libxcb-render0-dev \
    libxcb-shape0-dev libxcb-xfixes0-dev libx11-xcb-dev libvulkan-dev mesa-vulkan-drivers \
    fonts-dejavu-core xvfb xauth openssh-server openssh-client nodejs python3 git curl libssl-dev
  docker exec "$name" mkdir -p /run/sshd
  run=(docker exec -u ubuntu -w /home/ubuntu "$name")
  "${run[@]}" rustup toolchain install stable --profile minimal --component rustfmt,clippy
  "${run[@]}" rustup default stable
  COPYFILE_DISABLE=1 tar cf - Cargo.toml Cargo.lock rustfmt.toml crates assets hooks scripts README.md |
    docker exec -i -u ubuntu -w /home/ubuntu "$name" tar xf -
  "${run[@]}" env CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 bash scripts/ci-local.sh
  exit 0
fi
[[ $# == 0 ]] || { echo 'Usage: scripts/ci-local.sh [--docker]' >&2; exit 2; }

tmp=$(mktemp -d /tmp/sym-ci.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
unset SYMBIOTE_SOCKET SYMBIOTE_SSH_HOST SYMBIOTE_REMOTE_SOCKET SYMBIOTE_STATE SYMBIOTE_CONFIG
export SYMBIOTE_REMOTE_CONFIG="$tmp/remote.json"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
case $(uname -s) in
  Darwin) cargo test --workspace --locked ;;
  Linux) xvfb-run -a cargo test --workspace --locked ;;
  *) exit 2 ;;
esac
REQUIRE_SSH_TUNNEL=1 ./scripts/test-ssh-tunnel.sh
for hook in hooks/*.sh; do bash -n "$hook"; done
for file in hooks/*-settings.example.json; do python3 -m json.tool "$file" >/dev/null; done
node --input-type=module --check < hooks/opencode-plugin.js
./hooks/hook_smoke.sh
mkdir -p "$tmp/home"
if [[ $(uname -s) == Darwin ]]; then
  ./scripts/bundle-macos.sh debug
  bin=target/Symbiote.app/Contents/MacOS
else
  ./scripts/bundle-linux.sh debug
  triple=$(rustc -vV | sed -n 's/^host: //p')
  HOME="$tmp/home" XDG_DATA_HOME="$tmp/data" "target/symbiote-linux-$triple/install.sh"
  bin="$tmp/home/.local/bin"
  grep -F "Exec=\"$bin/sym-ui\"" "$tmp/data/applications/symbiote.desktop"
fi
for exe in sym-ui symd sym; do test -x "$bin/$exe"; done
python3 scripts/qa-blackbox.py
HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/home/.config" TMPDIR="$tmp" ./scripts/test-cli-all.sh
echo "Local CI passed on $(uname -sm)"
