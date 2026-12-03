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
2024, so Rust 1.85 or newer; developed on 1.100). Windows is out of scope.

## Install a release

The [v0.1.0 GitHub Release](https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.1.0)
includes Apple Silicon and Intel macOS app bundles plus Ubuntu x86-64 and ARM64
tarballs. Ubuntu archives include a per-user installer for the binaries,
desktop entry, and icon. macOS bundles are currently unsigned and not
notarized. New packages are not published automatically; the bundle scripts
can create them locally, and release assets must be uploaded manually.

See the [installation guide](docs/installation.md) for platform requirements
and installation steps.

## Documentation

Detailed guides live in [`docs/`](docs/). GitHub Pages is configured to build
Jekyll directly from the `mainline` branch's `/docs` directory, without a
publishing workflow. The site URL is
<https://anuragambuj.github.io/Symbiote/>; it is not live yet (the URL still
returns 404 while GitHub's first branch build is pending). The site uses Jekyll
and Markdown with no paid service or theme dependency. Preview it locally with
`jekyll serve --source docs --baseurl ''`.

## Build and test

    cargo build --workspace
    cargo test --workspace
    cargo fmt --check && cargo clippy --workspace --all-targets

The binaries land in `target/debug`: `symd`, `sym` and `sym-ui`.

## Run it

Start the daemon. It listens on `$XDG_RUNTIME_DIR/symbiote/symd.sock`, or on
`~/.symbiote/symd.sock` when no runtime directory is set.

    cargo run -p symd

Then talk to it from anywhere:

    sym list                       # spaces, tabs, panes and agent states
    sym split --dir down           # split the focused pane (up/down/left/right)
    sym send --pane pane-2 "cargo test"
    sym send_keys --pane pane-2 enter
    sym wait --pane pane-2 --idle-ms 500 --timeout-ms 10000
    sym dump --pane pane-2         # read the screen back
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
Settings and the status bar.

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

- `box.add` (`--name`, `--host`, optional `--port`, default `"22"`): register a remote SSH host.
- `box.connect` (`--box_id`): open or focus an SSH-backed space for that box (`ssh -tt [-p port] <host>`). Any `pane.split` or `tab.new` inside a remote-box space automatically inherits the box's SSH spawn spec.
- `box.disconnect` (`--box_id`): mark the box disconnected.
- `box.list`: list registered remote boxes and their connection status (`Disconnected`, `Connecting`, `Connected`, `Error`).
- `box.remove` (`--box_id`): remove a registered remote box.

Example:

    sym box.add --name prod --host prod.example.com --port 2222
    sym box.list
    sym box.connect --box_id box-1

## TODO

- [x] Wire raw PTY `BEL` (`\x07`) events into `PaneSnapshot.bell_count`
- [x] Add macOS (`scripts/bundle-macos.sh`) and Linux `.desktop` / tarball (`scripts/bundle-linux.sh`) packaging scripts
- [ ] Live interactive desktop verification (`Tab` autocomplete, drag-reorder tabs/spaces/groups, split divider dragging, `⌘←/→/↑/↓` & Linux `Ctrl+Shift+Arrows`, live SSH Remote Boxes)
- [ ] Verify `.github/workflows/ci.yml` on Ubuntu and macOS
- [ ] Optional remote `symd` socket forwarding (`ssh -L`) for Remote Boxes
- [ ] Signed/notarized macOS packages and Homebrew distribution
