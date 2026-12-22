<div align="center">
  <img src="assets/app/symbiote-256.png" width="144" height="144" alt="Symbiote App Icon" />
  <h1>Symbiote</h1>
  <p><strong>An agentic terminal for macOS and Linux.</strong> Panes live in a daemon (<code>symd</code>); the desktop window, <code>sym</code> CLI, and every coding agent share one <code>manifest/v1</code> protocol.</p>
  <p><a href="https://anuragambuj.github.io/Symbiote/">Website &amp; Docs</a> · <a href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0">Download v0.3.0</a> · <a href="docs/commands.md">CLI Reference</a> · <a href="docs/keyboard-shortcuts.md">Shortcuts</a></p>
</div>

## Screenshots

| Workspace & Pill Tabs | Full-Width Terminal |
| --- | --- |
| ![Workspace](assets/screenshots/workspace.png) | ![Collapsed Sidebar Workspace](assets/screenshots/workspace-collapsed.png) |

| Settings · Appearance | Settings · Agents |
| --- | --- |
| ![Settings Appearance](assets/screenshots/settings-appearance.png) | ![Settings Agents](assets/screenshots/settings-agents.png) |

## Highlights

- **Daemon-owned workspace:** Closing the window never kills your shells. `symd` persists state and serves the UI, CLI, and MCP agents over one socket.
- **Full daily-driver terminal:** In-pane scrollback search (`⌘F` / `Ctrl+Shift+F`), clickable URLs/file paths/OSC 8 hyperlinks, double/triple-click selection, auto-scroll on typing, `bell_mode` flash/audio & OS notifications, Kitty CSI u keys (`Shift+Enter`), GPUI IME composition, external file drag-and-drop, and multi-window support (`⌘⇧N` / `Ctrl+Shift+N`).
- **Agentic control plane:** Protocol-level approval gates (`approval.*`), cross-agent pane handoff (`pane.handoff`), Git worktree spaces (`space.new --worktree`), OSC 133 command blocks, `.symbiote.toml` recipes (`space.up`), broadcast input (`tab.sync_panes`), and dirty-file Git badges.
- **tmux-style `manifest/v1` parity:** Direct exec with `--cmd` / `--env` / `--remain_on_exit`, `pane.respawn`, `pane.search` (with context lines), `pane.pipe`, `pane.monitor`, `pane.break`/`join`, `tab.layout`/`rotate`, `popup.open`/`close`, named `buffer.*` stack, `client.*`, and `hook.*`.
- **Remote daemons & Remote Boxes:** Provision and supervise `symd` + agent tooling over SSH (`sym remote setup --with-agent`), or click **Setup Agent** in **Settings → Servers**.

| Crate | Purpose |
| --- | --- |
| `crates/sym-protocol` | Wire protocol: `manifest/v1`, framing, snapshots, themes, SSH client |
| `crates/symd` | Daemon: workspace model, PTYs, OSC 7/52/133, hooks, approval policy |
| `crates/sym-cli` | `sym` CLI, stdio MCP server (`sym mcp`), `sym skill`, `sym remote` |
| `crates/sym-ui` | Native GPUI desktop shell (macOS & Linux) |

## Install

**Homebrew (macOS & Linux):**

> **Note (macOS):** Symbiote is ad-hoc signed and **not notarised by Apple**. Pass `--no-quarantine` to avoid Gatekeeper blocking first launch, or approve it once under **System Settings → Privacy & Security → Open Anyway**.

```sh
# macOS (Symbiote.app + sym & symd CLIs)
brew install --cask --no-quarantine anuragambuj/tap/symbiote

# Linux (sym-ui, symd, & sym)
brew install anuragambuj/tap/symbiote
```

If you already installed without `--no-quarantine` (or via the `.zip` download), clear the quarantine attribute with:

```sh
xattr -dr com.apple.quarantine /Applications/Symbiote.app
```

Or download [v0.3.0](https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0) directly for **macOS** (Apple Silicon & Intel) or **Ubuntu** (`x86-64` & `ARM64`). See the [installation guide](docs/installation.md) for setup details and runtime libraries.

## Quick Start

```sh
cargo run -p symd              # start daemon
cargo run -p sym-ui            # open desktop window

sym list                       # inspect spaces, tabs, panes, and agents
sym pane.split --dir right --cmd "cargo test" --remain_on_exit true
sym pane.search --pane pane-1 --query "error" --context 2
sym space.up --path .symbiote.toml
sym mcp                        # stdio MCP server for coding agents
```

## Build & Verify

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --check && cargo clippy --workspace --all-targets
./scripts/ci-local.sh --docker # Ubuntu 24.04 verification in Docker
```

## Documentation

Full guides live in [`docs/`](docs/) and at <https://anuragambuj.github.io/Symbiote/>:
- [Installation](docs/installation.md) · [First Session](docs/first-session.md) · [Workspaces & Recipes](docs/workspaces.md)
- [Agents, MCP & Approval Gates](docs/agents.md) · [CLI Reference](docs/commands.md) · [Keyboard Shortcuts](docs/keyboard-shortcuts.md)
- [Remote Boxes](docs/remote-boxes.md) · [Remote Daemon](docs/remote-daemon.md) · [Settings](docs/settings.md) · [Security](docs/security.md) · [Troubleshooting](docs/troubleshooting.md)
