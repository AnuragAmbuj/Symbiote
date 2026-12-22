#!/usr/bin/env bash
set -euo pipefail

# Generate Casks/symbiote.rb from built macOS release zips in target/.
#
# Usage:
#   ./scripts/update-cask.sh [version]

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-${SYMBIOTE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)}}"
ARM_ZIP="target/symbiote-${VERSION}-macos-aarch64-apple-darwin.zip"
INTEL_ZIP="target/symbiote-${VERSION}-macos-x86_64-apple-darwin.zip"

for f in "$ARM_ZIP" "$INTEL_ZIP"; do
  if [[ ! -f "$f" ]]; then
    echo "Missing release archive: $f" >&2
    exit 1
  fi
done

REPO_URL="$(git remote get-url origin | sed -e 's/\.git$//' -e 's|^git@github.com:|https://github.com/|')"
HOMEPAGE="https://anuragambuj.github.io/Symbiote/"
ARM_SHA="$(shasum -a 256 "$ARM_ZIP" | awk '{print $1}')"
INTEL_SHA="$(shasum -a 256 "$INTEL_ZIP" | awk '{print $1}')"

mkdir -p Casks
cat > Casks/symbiote.rb <<EOF
cask "symbiote" do
  arch arm: "aarch64", intel: "x86_64"

  version "${VERSION}"
  sha256 arm:   "${ARM_SHA}",
         intel: "${INTEL_SHA}"

  url "${REPO_URL}/releases/download/v#{version}/symbiote-#{version}-macos-#{arch}-apple-darwin.zip"
  name "Symbiote"
  desc "Agentic terminal and multiplexer for macOS and Linux"
  homepage "${HOMEPAGE}"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Symbiote.app"
  binary "#{appdir}/Symbiote.app/Contents/MacOS/sym"
  binary "#{appdir}/Symbiote.app/Contents/MacOS/symd"

  caveats <<~EOS
    Symbiote is ad-hoc signed and not notarised by Apple.
    On first launch, approve it in System Settings -> Privacy & Security -> Open Anyway,
    or reinstall with --no-quarantine.
  EOS

  zap trash: [
    "~/.symbiote",
    "~/Library/Application Support/dev.symbiote.terminal",
    "~/Library/Caches/dev.symbiote.terminal",
    "~/Library/Preferences/dev.symbiote.terminal.plist",
  ]
end
EOF

echo "Updated Casks/symbiote.rb for v${VERSION}"
echo "  arm64:  ${ARM_SHA}"
echo "  x86_64: ${INTEL_SHA}"
