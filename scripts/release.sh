#!/usr/bin/env bash
set -euo pipefail

# Build macOS (local) + Linux (local Docker) release archives and publish a GitHub Release.
#
# Usage:
#   ./scripts/release.sh [options]
#
# Options:
#   --profile <release|debug>   Build profile (default: release)
#   --macos-only                Build only macOS archives
#   --linux-only                Build only Linux archives via Docker
#   --build-only                Build archives without tagging or publishing
#   --publish-only              Skip builds and publish existing target/ archives
#   --draft                     Create GitHub Release as a draft
#   --notes-file <path>         Use custom release notes file instead of --generate-notes
#   -h, --help                  Show this help

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

PROFILE="release"
DO_MACOS=1
DO_LINUX=1
DO_PUBLISH=1
DRAFT_FLAG=""
NOTES_FILE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --profile)
      PROFILE="${2:?--profile requires release or debug}"
      shift 2
      ;;
    --macos-only)
      DO_LINUX=0
      shift
      ;;
    --linux-only)
      DO_MACOS=0
      shift
      ;;
    --build-only)
      DO_PUBLISH=0
      shift
      ;;
    --publish-only)
      DO_MACOS=0
      DO_LINUX=0
      shift
      ;;
    --draft)
      DRAFT_FLAG="--draft"
      shift
      ;;
    --notes-file)
      NOTES_FILE="${2:?--notes-file requires a path}"
      shift 2
      ;;
    -h|--help)
      sed -n '3,20p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

case "$PROFILE" in
  release|debug) ;;
  *) echo "Invalid --profile '$PROFILE' (expected release or debug)" >&2; exit 2 ;;
esac

VERSION="$(cargo pkgid -p sym-ui | sed 's/.*[#@]//')"
TAG="v${VERSION}"
PROFILE_SUFFIX=""
if [[ "$PROFILE" == "debug" ]]; then
  PROFILE_SUFFIX="-debug"
fi

echo "==> Symbiote release ${TAG} (profile: ${PROFILE})"

build_macos() {
  if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "Skipping macOS builds (host is not Darwin)." >&2
    return 0
  fi
  local installed
  installed="$(rustup target list --installed)"
  for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    if grep -qx "$triple" <<<"$installed"; then
      echo "==> Building macOS (${triple})..."
      TARGET_TRIPLE="$triple" SYMBIOTE_VERSION="$VERSION" ./scripts/bundle-macos.sh "$PROFILE"
    else
      echo "Skipping macOS ${triple} (not installed; run: rustup target add ${triple})" >&2
    fi
  done
}

build_linux_arch() {
  local platform="$1"
  local docker_cfg="$2"
  echo "==> Building Linux (${platform}) in Docker..."
  DOCKER_CONFIG="$docker_cfg" docker run --rm --platform "$platform" \
    -v "${ROOT_DIR}:/work" \
    -v "symbiote-cargo-registry:/usr/local/cargo/registry" \
    -w /work \
    ubuntu:24.04 bash -lc "
      set -euo pipefail
      export DEBIAN_FRONTEND=noninteractive
      apt-get update -qq
      apt-get install -y -qq --no-install-recommends \
        ca-certificates curl build-essential pkg-config \
        libfontconfig1-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
        libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev \
        libxcb-xfixes0-dev libx11-xcb-dev libvulkan-dev >/dev/null
      export RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:\$PATH
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal >/dev/null
      SYMBIOTE_VERSION='${VERSION}' ./scripts/bundle-linux.sh '${PROFILE}'
    "
}

build_linux() {
  if ! command -v docker >/dev/null 2>&1; then
    echo "docker CLI not found in PATH." >&2
    exit 1
  fi
  if [[ -z "${DOCKER_HOST:-}" ]]; then
    local ctx_host
    ctx_host="$(docker context inspect --format '{{.Endpoints.docker.Host}}' 2>/dev/null || true)"
    if [[ -n "$ctx_host" ]]; then
      export DOCKER_HOST="$ctx_host"
    fi
  fi
  local docker_cfg_tmp=""
  local docker_cfg="${DOCKER_CONFIG:-}"
  if [[ -z "$docker_cfg" ]] && ! command -v docker-credential-osxkeychain >/dev/null 2>&1; then
    docker_cfg_tmp="$(mktemp -d)"
    printf '{}' > "${docker_cfg_tmp}/config.json"
    docker_cfg="$docker_cfg_tmp"
  fi
  trap 'if [[ -n "${docker_cfg_tmp:-}" ]]; then rm -rf "${docker_cfg_tmp}"; fi' RETURN

  build_linux_arch "linux/arm64" "$docker_cfg"
  build_linux_arch "linux/amd64" "$docker_cfg"
}

if [[ "$DO_MACOS" -eq 1 ]]; then
  build_macos
fi

if [[ "$DO_LINUX" -eq 1 ]]; then
  build_linux
fi

ASSETS=()
for candidate in \
  "target/symbiote-${VERSION}${PROFILE_SUFFIX}-macos-aarch64-apple-darwin.zip" \
  "target/symbiote-${VERSION}${PROFILE_SUFFIX}-macos-x86_64-apple-darwin.zip" \
  "target/symbiote-${VERSION}${PROFILE_SUFFIX}-linux-aarch64-unknown-linux-gnu.tar.gz" \
  "target/symbiote-${VERSION}${PROFILE_SUFFIX}-linux-x86_64-unknown-linux-gnu.tar.gz"
do
  if [[ -f "$candidate" ]]; then
    ASSETS+=("$candidate")
  fi
done

if [[ "${#ASSETS[@]}" -eq 0 ]]; then
  echo "No release archives found in target/ for ${VERSION} (${PROFILE})." >&2
  exit 1
fi

echo "==> Release archives ready:"
ls -lh "${ASSETS[@]}"

if [[ "$DO_PUBLISH" -eq 0 ]]; then
  echo "==> --build-only set; skipping tag and GitHub Release upload."
  exit 0
fi

if ! command -v gh >/dev/null 2>&1; then
  echo "gh CLI not found in PATH." >&2
  exit 1
fi

if ! git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
  git tag -a "$TAG" -m "Symbiote ${TAG}"
fi
git push origin "refs/tags/${TAG}"

if gh release view "$TAG" >/dev/null 2>&1; then
  echo "==> Updating existing GitHub Release ${TAG}..."
  gh release upload "$TAG" "${ASSETS[@]}" --clobber
else
  echo "==> Creating GitHub Release ${TAG}..."
  if [[ -n "$NOTES_FILE" ]]; then
    gh release create "$TAG" "${ASSETS[@]}" --title "Symbiote ${TAG}" --notes-file "$NOTES_FILE" $DRAFT_FLAG
  else
    gh release create "$TAG" "${ASSETS[@]}" --title "Symbiote ${TAG}" --generate-notes $DRAFT_FLAG
  fi
fi

echo "==> Published ${TAG}: $(gh release view "$TAG" --json url --jq .url)"
