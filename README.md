<div align="center">
  <img src="assets/app/symbiote-256.png" width="144" height="144" alt="Symbiote App Icon" />
  <h1>Symbiote</h1>
  <p><strong>An agentic terminal for macOS and Linux.</strong> Panes live in a daemon; the desktop window, the <code>sym</code> CLI, and any agent driving the terminal all speak one protocol.</p>
</div>

## Screenshots

| Workspace & Safari-Style Pill Tabs | Full-Width Terminal (Collapsed Sidebar) |
| --- | --- |
| ![Workspace](assets/screenshots/workspace.png) | ![Collapsed Sidebar Workspace](assets/screenshots/workspace-collapsed.png) |

| Settings · Appearance | Settings · Typography |
| --- | --- |
| ![Settings Appearance](assets/screenshots/settings-appearance.png) | ![Settings Typography](assets/screenshots/settings-typography.png) |

| Settings · Terminal | Settings · Agents |
| --- | --- |
| ![Settings Terminal](assets/screenshots/settings-terminal.png) | ![Settings Agents](assets/screenshots/settings-agents.png) |

| Settings · Shortcuts |
| --- |
| ![Settings Shortcuts](assets/screenshots/settings-shortcuts.png) |

## Why it is shaped this way

- **The daemon owns the panes.** `symd` holds spaces, tabs and panes and runs a
  real pty per pane. The UI is a client that paints snapshots and sends
  commands. Closing the window does not kill your shells, and two clients (the
  window and an agent) see the same workspace.
- **One command manifest.** `manifest/v1` in `crates/sym-protocol/src/manifest.rs`
  is the complete list of things that can happen. The UI has no private path to
  the daemon, and neither does an agent: every action is an `Invocation` of a
  manifest command, validated against the manifest before it touches anything.
- **Appearance is data.** Cells carry palette *indices*, never resolved colours,
  so switching a theme repaints existing rows instead of re-parsing them. Themes
  are Ghostty-compatible documents (`theme/v1`) with `[ui]` and `[terminal]`
  extensions; unknown keys are rejected, so a theme can never name a command or
  a path.

| Crate | What it is |
| --- | --- |
| `crates/sym-protocol` | Wire protocol: manifest, framing, snapshots, theme, client |
| `crates/symd` | The daemon: workspace model, real ptys, Unix-socket server |
| `crates/sym-cli` | The `sym` client: one subcommand per manifest command |
| `crates/sym-ui` | The desktop shell (GPUI Kit) |

## Requirements

macOS 13 or newer, or Linux with X11/Wayland, plus a Rust toolchain (edition
2024, so Rust 1.85 or newer; developed on 1.100). Windows support is planned for a future release.

## Official builds

Official release builds are currently available for **macOS** (Apple Silicon and Intel) and **Linux** (Ubuntu x86-64 and ARM64). Windows builds are not yet available.

## Install a release

The [v0.2.1 GitHub Release](https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.2.1)
includes Apple Silicon and Intel macOS app bundles plus Ubuntu x86-64 and ARM64
tarballs. Ubuntu archives include a per-user installer for the binaries,
desktop entry, and icon. macOS bundles are currently unsigned and not
notarized. New packages are not published automatically; the bundle scripts
can create them locally, and release assets must be uploaded manually.

See the [installation guide](docs/installation.md) for platform requirements
and installation steps.

## Documentation

Detailed guides live in [`docs/`](docs/). The product site and full documentation
are live at <https://anuragambuj.github.io/Symbiote/>, published with GitHub Pages
from the `packaging-pages-followup` branch's `/docs` folder (Jekyll; no publishing
workflow, paid theme, or external service). Preview it locally with
`jekyll serve --source docs --baseurl ''`.

## Build and test

    cargo build --workspace
    cargo test --workspace
    cargo fmt --check && cargo clippy --workspace --all-targets

The binaries land in `target/debug`: `symd`, `sym` and `sym-ui`.

Run the CI checks locally without GitHub Actions:

    ./scripts/ci-local.sh            # native macOS or Linux
    ./scripts/ci-local.sh --docker   # Ubuntu 24.04 in a disposable Docker container

Both run formatting, strict Clippy, workspace tests, a real SSH tunnel,
hook checks, platform packaging, black-box QA and CLI flows. The native run
requires Rust with rustfmt and Clippy, Node, Python 3, OpenSSH including
`sshd`, and the platform build dependencies. Docker installs its dependencies
inside the container, copies the working sources and runs tests as `ubuntu`.
It uses Xvfb and software graphics. Run the native macOS checks for Metal and
the `.app` bundle; launchd supervision is tested separately with
`./scripts/test-remote-setup.sh`.

To review every shell surface without launching the app, render the visual
gallery through the real Metal/WGPU renderer:

    ./scripts/visual-gallery.sh

It writes `target/visual-gallery/index.html` plus PNGs for the workspace
(splits, zoomed pane, collapsed tab group, remote-box space), every overlay,
all six Settings tabs, first run, a narrow window, a live daemon snapshot, and
the dark and day themes.

## Run it

Start the daemon. It listens on `$XDG_RUNTIME_DIR/symbiote/symd.sock`, or on
`~/.symbiote/symd.sock` when no runtime directory is set.

    cargo run -p symd

Then talk to it from anywhere:

    sym list                       # spaces, tabs, panes and agent states
    sym pane.split --dir down      # split the focused pane (up/down/left/right)
    sym pane.send --pane pane-2 --text "cargo test"
    sym pane.send_keys --pane pane-2 --keys enter
    sym pane.wait --pane pane-2 --pattern "test result" --timeout_ms 60000
    sym pane.dump --pane pane-2    # read the screen back
    sym commands --json            # the whole manifest, for an agent or a script
    sym mcp                        # stdio JSON-RPC 2.0 MCP server (sym_<cmd> tools)
    sym skill                      # print generated Markdown skill reference

`cargo run -p sym-ui` opens the desktop window with Liquid Glass translucency,
macOS/Safari-style solid pill-track tab groups (with color picker and random
default colors), 4-way `Cmd+Arrow` / `Ctrl+Shift+Arrow` splits, mouse reporting,
a native Settings window (Appearance, Typography, Terminal, Agents, Shortcuts),
macOS & Ubuntu OS menu bar integration, OSC 52 clipboard & color queries, and
live `cwd`/`git_branch` tracking.

## Terminal completion and configuration

Press **Tab** to request completion from the shell running in the focused pane.
Symbiote sends the key through the PTY unchanged; completion suggestions and
shortcuts therefore depend on the configured shell and its completion plugins.
Symbiote does not parse command lines or replace shell-native completion.

Settings exposes the terminal options the renderer and daemon currently support:
cursor shape, pane padding, minimum contrast, scrollback limit, and monospace
font. The scrollback limit is applied to new panes. Presets and imported themes
serve as appearance profiles; a separate terminal-profile layer is not needed.

For advanced appearance settings, import a Ghostty-compatible `.conf` theme
from **Settings → Appearance → Import Theme**. In addition to Ghostty palette
keys, Symbiote accepts `[ui]`, `[ui.fonts]`, and `[terminal]` sections; the
supported keys and renderer-supported numeric ranges are validated, and
unknown keys are rejected.
For example:

```conf
background = #16161e
foreground = #c0caf5

[ui]
accent = #7aa2f7
on-accent = #16161e

[terminal]
cursor-style = bar
padding = 12
min-contrast = 4.5
scrollback = 25000
```

Imported themes are saved under `$XDG_CONFIG_HOME/symbiote/themes/` (or
`~/.config/symbiote/themes/`). Settings edits update the active imported theme
file for font and terminal options; built-in themes stay read-only. The current
full workspace state, including the resolved theme, is saved to
`~/.symbiote/state.json` (or `$SYMBIOTE_STATE`) and restored at startup, taking
precedence over the imported theme defaults. Importing or selecting another
theme replaces the current theme.
Tab titles follow the active pane's OSC title, or its working directory and
Git branch when no title is supplied. A user or agent can set a persistent
title with the existing `tab.rename` command.

The **Connect Detected Agents** action installs the shared hook and skill,
updates detected agent configurations, and reports progress and errors in
Settings and the status bar. Symbiote also refreshes the installed hook, skill,
and OpenCode plugin on startup after setup, so app updates don't leave a stale
integration behind.

If you launch `claude`, `opencode`, `agy`, `gemini`, `codex`, or
`cursor-agent` by typing it into a pane, the daemon detects the process under
the pane shell and shows the pane as working. An explicit hook report always
takes precedence over that detection.

## Agents in panes

An agent reports itself with `agent.status`, which is what the sidebar and the
attention badge read:

    sym agent.status --pane pane-3 --state needs-input --detail "may I run the migration?"

Because that is an ordinary manifest command, the same call works from a hook
script inside Claude Code, from an MCP tool, or from the UI. Every key a human
can press is the same `pane.send_keys` command an agent would send.

## Remote Boxes

Symbiote supports SSH-backed remote workspaces ("Remote Boxes") with full CLI,
MCP, and UI parity:

- `box.add` (`--name`, `--host`, optional `--port`, optional `--identity_file`, optional `--ssh_config`): register a remote SSH host.
- `box.connect` (`--box_id`): open or focus an SSH-backed space for that box (`ssh -tt [-p port] [-F config] <host>`). Any `pane.split` or `tab.new` inside a remote-box space automatically inherits the box's SSH spawn spec.
- `box.disconnect` (`--box_id`): mark the box disconnected.
- `box.list`: list registered remote boxes and their connection status (`Disconnected`, `Connecting`, `Connected`, `Error`).
- `box.remove` (`--box_id`): remove a registered remote box.

Example:

    sym box.add --name prod --host prod.example.com --port 2222
    sym box.list
    sym box.connect --box_id box-1

## Remote daemon and remote agents

Remote daemon mode lets the local desktop app, CLI, and MCP server connect over
SSH to a `symd` that runs on another machine. The remote daemon owns the
workspace and starts its pane shells on that server. This is separate from
[Remote Boxes](docs/remote-boxes.md), which run SSH shells under a local daemon.

Install and start `symd` on the server from the local machine with one command:

    sym remote setup --host build.example.com --name build

This uploads matching `symd` and `sym` binaries to `~/.local/bin`, installs a
systemd user unit (Linux) or launchd LaunchAgent (macOS) that starts and
supervises the daemon at `~/.symbiote/symd.sock`, verifies it through OpenSSH,
and saves it as a named profile that becomes the active target for `sym`,
`sym mcp`, and the desktop app. Use `--binary PATH`/`--sym-binary PATH` to
install cross-built binaries, `--box ID` to reuse a saved Remote Box's SSH
details, `--with-agent` to write server-side agent files, `--no-start` to
upload only, and `--no-select` to leave the active target unchanged.

Manage profiles with `sym remote list`, `sym remote use NAME`,
`sym remote remove NAME`, and `sym remote use local`. The desktop app mirrors
the list in **Settings → Servers** and reconnects as soon as the active profile
changes. `sym remote start`, `sym remote stop`, `sym remote restart`, and
`sym remote logs` manage the supervised daemon; `sym remote status` handshakes
with the active profile.

The endpoint can also come from the environment for one process:

    export SYMBIOTE_SSH_HOST=build.example.com
    export SYMBIOTE_REMOTE_SOCKET=/home/me/.symbiote/symd.sock
    sym list
    cargo run -p sym-ui

OpenSSH uses your normal host-key verification and SSH config. Verify the host
key and configure non-interactive key/agent authentication before launching the
GUI or `sym mcp`. The remote socket path must be absolute and cannot contain
whitespace or `:`. Optional overrides are `SYMBIOTE_SSH_PORT` and
`SYMBIOTE_SSH_IDENTITY_FILE`; SSH aliases and other settings can live in your
OpenSSH config. `SYMBIOTE_SOCKET` takes precedence and selects a local socket;
the CLI's explicit `--socket PATH` also selects a local socket.

An agent running on the server uses its local CLI/MCP against the same daemon:

    export SYMBIOTE_SOCKET=/home/me/.symbiote/symd.sock
    sym mcp

Thus a local GUI and server-side agent share the remote daemon's panes and
workspace. Remote shells run with the remote daemon account's permissions; use
an unprivileged account and review [the security model](docs/security.md).

Profiles live in `~/.config/symbiote/remote.json` (mode `0600`), and Settings →
Servers can add, edit, select, and remove installed profiles. The daemon is
supervised by the server's systemd user manager or launchd, and the uploaded
binary must match the server's OS and architecture. See the
[remote daemon guide](docs/remote-daemon.md) for setup, the profile format, and
scope. `scripts/test-ssh-tunnel.sh` covers the SSH transport and
`scripts/test-remote-setup.sh` exercises installation, supervision, profiles,
and `--with-agent` against a throwaway local `sshd`.

## TODO

- [x] Wire raw PTY `BEL` (`\x07`) events into `PaneSnapshot.bell_count`
- [x] Add macOS (`scripts/bundle-macos.sh`) and Linux `.desktop` / tarball (`scripts/bundle-linux.sh`) packaging scripts
- [ ] Live interactive desktop verification (`Tab` autocomplete, drag-reorder tabs/spaces/groups, split divider dragging, `⌘←/→/↑/↓` & Linux `Ctrl+Shift+Arrows`, live SSH Remote Boxes)
- [ ] Verify `.github/workflows/ci.yml` on Ubuntu and macOS
- [x] Saved remote-daemon profiles and a UI endpoint picker
- [x] Supervised remote `symd` lifecycle (systemd user unit / launchd) with stop, restart, and logs
- [x] Live SSH integration coverage and broader OpenSSH/socket-path testing
- [x] Guided server-side agent setup for CLI, MCP, and hooks
- [ ] Signed/notarized macOS packages and Homebrew distribution
- [ ] Windows support (ConPTY transport and official Windows builds)
