---
title: Install Symbiote
description: Download and run the macOS or Ubuntu release build, or build Symbiote from source.
permalink: /installation/
---

# Install Symbiote

The [v0.3.0 GitHub Release](https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0)
includes packages for Apple Silicon macOS, Intel macOS, Ubuntu x86-64, and
Ubuntu ARM64. Check the [releases page](https://github.com/AnuragAmbuj/Symbiote/releases)
for newer assets. The release includes unsigned macOS app bundles and Linux
tarballs with a user-level installer. New packages are built locally and
uploaded to GitHub Releases manually; there is no automatic release workflow.

| Platform | Release asset pattern |
| --- | --- |
| macOS, Apple Silicon | `symbiote-<version>-macos-aarch64-apple-darwin.zip` |
| macOS, Intel | `symbiote-<version>-macos-x86_64-apple-darwin.zip` |
| Ubuntu, x86-64 | `symbiote-<version>-linux-x86_64-unknown-linux-gnu.tar.gz` |
| Ubuntu, ARM64 | `symbiote-<version>-linux-aarch64-unknown-linux-gnu.tar.gz` |

Use the package matching both your operating system and processor. The app requires macOS 13 or newer. Linux builds target Ubuntu 22.04 and newer and require an X11 or Wayland desktop. Windows builds are not available yet: the daemon transport and PTY implementation use Unix-domain sockets.

## Homebrew (macOS & Linux)

Install via the [`AnuragAmbuj/homebrew-tap`](https://github.com/AnuragAmbuj/homebrew-tap) tap:

```sh
# macOS (Symbiote.app + sym and symd on PATH; app is not Apple-notarised)
brew install --cask --no-quarantine anuragambuj/tap/symbiote

# Linux (sym-ui, symd, and sym)
brew install anuragambuj/tap/symbiote
```

On macOS, public bundles are ad-hoc signed and **not notarised by Apple**. Passing `--no-quarantine` avoids the Gatekeeper block on first launch; if you install without it, either approve Symbiote once under **System Settings → Privacy & Security → Open Anyway** or run:

```sh
xattr -dr com.apple.quarantine /Applications/Symbiote.app
```

On Ubuntu/Debian, install the desktop runtime libraries listed below if launching `sym-ui`.

## macOS

1. Download the matching `.zip` from the [releases page](https://github.com/AnuragAmbuj/Symbiote/releases) and unzip it.
2. Move `Symbiote.app` into `/Applications` or another trusted app folder.
3. Because the app is **not notarised by Apple**, clear macOS's quarantine flag before launching (or open it once and approve it in **System Settings → Privacy & Security → Open Anyway**):
   ```sh
   xattr -dr com.apple.quarantine /Applications/Symbiote.app
   ```
4. Open Symbiote from Finder or Spotlight.

The public macOS bundles are ad-hoc signed and not notarised. The release does not install a signing certificate or silently bypass Gatekeeper; review the source and release before deciding whether to allow the app to open. The zip contains `Symbiote.app` with `sym-ui`, `symd`, and `sym` in `Contents/MacOS`.

## Ubuntu

The Linux packages target Ubuntu 22.04 or newer. Install the runtime libraries used by the desktop renderer and terminal:

```sh
sudo apt update
sudo apt install \
  libfontconfig1 libfreetype6 libxkbcommon0 libxkbcommon-x11-0 \
  libwayland-client0 libxcb1 libxcb-render0 libxcb-shape0 \
  libxcb-xfixes0 libx11-6 libx11-xcb1 libvulkan1 mesa-vulkan-drivers
```

Download the matching `.tar.gz`, then extract and install it for your user:

```sh
tar -xzf symbiote-<version>-linux-x86_64-unknown-linux-gnu.tar.gz
cd symbiote-linux-x86_64-unknown-linux-gnu
./install.sh
```

Replace the example asset and folder names with the ARM64 names when using an ARM64 machine. The installer places `sym-ui`, `symd`, and `sym` in `~/.local/bin`, the launcher in `~/.local/share/applications`, and the icon in the matching XDG data directory. It does not require `sudo`. Launch Symbiote from your desktop app menu or run `~/.local/bin/sym-ui`.

To remove a user installation, delete those three executables, `~/.local/share/applications/symbiote.desktop`, and `~/.local/share/icons/hicolor/256x256/apps/symbiote.png`.

The archive contains `bin/sym-ui`, `bin/symd`, `bin/sym`, the application icon,
desktop entry, and `install.sh`. The installer copies files into your home
directory and does not need `sudo`. If you prefer not to install, run
`bin/sym-ui` directly from the extracted folder (the adjacent `symd` binary is
found next to the UI executable).

If the app menu does not show Symbiote immediately, sign out and back in or
launch `~/.local/bin/sym-ui` directly. Make sure `~/.local/bin` is on your
shell's `PATH` to use the `sym` command by name. The app and CLI must run as the
same user to connect to that user's local daemon socket.

## Build from source

Install Rust 1.85 or newer, a C compiler, `pkg-config`, and the platform development libraries used by the [CI workflow](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/.github/workflows/ci.yml). Then:

```sh
git clone https://github.com/AnuragAmbuj/Symbiote.git
cd Symbiote
cargo build --workspace --release
```

To verify a checkout locally, run `./scripts/ci-local.sh` on the host or
`./scripts/ci-local.sh --docker` for Ubuntu 24.04. Docker downloads the build
dependencies and tests a copy of the sources in a disposable container.
The checks include a private SSH tunnel, headless rendering, and a package
smoke test. Run the native command on a Mac to verify the macOS bundle.

The executables are `target/release/sym-ui`, `target/release/symd`, and `target/release/sym`. To assemble a local app or tarball:

```sh
# On macOS
./scripts/bundle-macos.sh release

# On Ubuntu / Linux
./scripts/bundle-linux.sh release
```

The packaging script targets the current Rust host by default. `TARGET_TRIPLE`
can select another supported target, but cross-compilation requires that target's
Rust standard library and native dependencies. The scripts write versioned
archives under `target/`; release maintainers can upload these to a GitHub
Release. Linux runtime dependencies are installed by the user from their system
package manager; they are not bundled into the archive.
