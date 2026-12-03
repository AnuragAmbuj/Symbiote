---
title: Install Symbiote
description: Download and run the macOS or Ubuntu release build, or build Symbiote from source.
permalink: /installation/
---

# Install Symbiote

When a matching version tag is published, packages will be attached to [GitHub Releases](https://github.com/AnuragAmbuj/Symbiote/releases) for Apple Silicon macOS, Intel macOS, Ubuntu x86-64, and Ubuntu ARM64.

| Platform | Release asset pattern |
| --- | --- |
| macOS, Apple Silicon | `symbiote-<version>-macos-aarch64-apple-darwin.zip` |
| macOS, Intel | `symbiote-<version>-macos-x86_64-apple-darwin.zip` |
| Ubuntu, x86-64 | `symbiote-<version>-linux-x86_64-unknown-linux-gnu.tar.gz` |
| Ubuntu, ARM64 | `symbiote-<version>-linux-aarch64-unknown-linux-gnu.tar.gz` |

Use the package matching both your operating system and processor. The app requires macOS 13 or newer. Linux builds target Ubuntu 22.04 and newer and require an X11 or Wayland desktop.

## macOS

1. Download the matching `.zip` from the latest release and unzip it.
2. Move `Symbiote.app` into `/Applications` or another trusted app folder.
3. Open Symbiote from Finder or Spotlight.

The public macOS bundles are currently unsigned and not notarized. macOS may show its standard unidentified-developer warning. The release does not install a signing certificate or bypass Gatekeeper; review the source and release before deciding whether to allow the app to open.

## Ubuntu

Install the system libraries used by the desktop renderer and terminal:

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

## Build from source

Install Rust 1.85 or newer, a C compiler, `pkg-config`, and the platform development libraries used by the [CI workflow](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/.github/workflows/ci.yml). Then:

```sh
git clone https://github.com/AnuragAmbuj/Symbiote.git
cd Symbiote
cargo build --workspace --release
```

The executables are `target/release/sym-ui`, `target/release/symd`, and `target/release/sym`. To assemble a local app or tarball, run `scripts/bundle-macos.sh` or `scripts/bundle-linux.sh`.
