# Symbiote — Engineering Status & Agent Handoff

> **UI maturity pass (2026-12):** The default `symbiote-night` theme uses a
> near-black surface with a mint accent, and the chrome follows the Zenterm /
> OpenCode language: a flat tab bar with quiet group labels, one filled active
> tab, an inline braille working spinner, rectangular tab containers, a crisp
> 2px focus border, tighter sidebar and status-bar geometry, and a compact
> working indicator inside the pane header instead of a second full-width rule.
> A working agent's sidebar card is outlined by a thin glowing line around the
> whole rounded border, with a travelling highlight tinted to the agent (Claude,
> OpenCode, Antigravity, Codex, Gemini, Cursor, or the theme accent). The orbit
> runs at display refresh (up to 120 Hz) while an agent is working, driven by
> GPUI frame callbacks with a wall-clock phase, so the pace matches the
> monitor (60 Hz or 120 Hz) instead of a free-running timer.
>
> **Manual agent launches (2026-12):** `symd` watches the descendants of each
> pane shell for `claude`, `opencode`, `agy`/`antigravity`, `gemini`,
> `codex`, and `cursor-agent`/`cursor`, so an agent typed directly into a
> terminal shows as working before its hook integration loads. Explicit hook
> reports always win, and detection clears only the state it set. Startup
> refreshes the installed hook, skill files, and OpenCode plugin so an app
> update cannot leave a stale `~/.config/opencode/plugins/symbiote.js`.
>
> **Visual gallery (2026-12):** `scripts/visual-gallery.sh` renders every shell
> surface through the real Metal/WGPU renderer into
> `target/visual-gallery/index.html` with no live daemon required.
>
> **Remote daemon & saved profiles (2026-12):** Remote `symd` access runs over
> an opt-in OpenSSH Unix-socket forward shared through `sym-protocol::Client`.
> `sym remote setup --host HOST` uploads matching `symd` and `sym` binaries to
> `~/.local/bin`, installs a systemd user unit (Linux) or launchd LaunchAgent
> (macOS) supervising `~/.symbiote/symd.sock`, verifies the daemon with a
> `Hello` handshake, and saves a named profile in
> `~/.config/symbiote/remote.json` (mode `0600`). Profiles are managed via
> `sym remote {list,use,remove,start,stop,restart,logs,status}` and mirrored in
> **Settings → Servers**. `sym remote setup --with-agent` writes server-side
> env, MCP config, lifecycle hook, and generated skill files.

This document captures the verified state of the **Symbiote** workspace (`v0.2.1`, branch `ui/mature-shell-agent-detection`, 4 commits ahead of `mainline`), remaining release/engineering work, and known functional gaps.

---

## 1. Project Vision & Core Architecture

Symbiote is an **agentic terminal and multiplexer** for macOS and Linux (Rust edition 2024, `portable-pty` `0.9`, `alacritty_terminal`, `gpui-kit` `0.11.0`), built around four design principles:

1. **Daemon-owned workspace (`symd`)**: Spaces, tab groups, tabs, binary split [`Layout`](crates/sym-protocol/src/snapshot.rs) trees, terminal grids, and OS PTYs live inside a single-threaded daemon event loop over a Unix domain socket (`$SYMBIOTE_SOCKET`, `$XDG_RUNTIME_DIR/symbiote/symd.sock`, or `~/.symbiote/symd.sock`). UI windows, the CLI, and agents are all clients.
2. **Structural human/agent parity (`manifest/v1`)**: Every workspace action is declared in [`COMMANDS`](crates/sym-protocol/src/manifest.rs) (**58 commands**) and validated as an [`Invocation`](crates/sym-protocol/src/invocation.rs). There is no private UI path; the desktop shell (`sym-ui`), CLI (`sym`), stdio MCP server (`sym mcp`), and generated skill (`sym skill`) all drive the exact same protocol.
3. **Agent attention model (`agent.status`, `agent.history`, `agent.resume`)**: Each pane tracks `AgentState` (`Idle`, `Working`, `NeedsInput`, `Done`, `Failed`), `agent_detail`, and optional `PaneAgentSession`, backed by both explicit hooks/plugins and automatic process-tree detection for hand-launched agents.
4. **Data-driven theming (`theme/v1`)**: Terminal cells carry palette indices or explicit RGB, resolved at paint time against Ghostty-compatible themes with `[ui]`, `[ui.fonts]`, and `[terminal]` extensions. Unknown keys are rejected.

---

## 2. Repository & Crate Inventory

| Crate | Path | Est. Maturity | Summary of What Is Implemented |
| --- | --- | --- | --- |
| `sym-protocol` | `crates/sym-protocol/` | ~95% | Length-prefixed JSON framing (`MAX_FRAME = 8 MiB`), `Request` (`Hello`, `Invoke`, `Snapshot`, `ViewportSnapshot`, `Subscribe`, `SetSubscriptionTab`, `Shutdown`), `manifest/v1` (58 commands), `Invocation` validation, `WorkspaceSnapshot`, `theme/v1` + WCAG contrast checks, `config.toml`, mandatory crash reports, Unix-socket & SSH-forwarded `Client` + saved remote endpoint profiles. |
| `symd` | `crates/symd/` | ~95% | Single-owner `Workspace` event loop, `portable-pty`, `alacritty_terminal`-backed VT emulator (alt screen, mouse reporting, bracketed paste, OSC 7 CWD + Git branch tracking, OSC 52 clipboard, `BEL` counter), all 58 manifest commands, async `pane.wait`, push subscribers with viewport-scoped snapshots, workspace & Remote Box persistence (`state.json`, OS keyring, SSH ControlMaster), 12 built-in themes, agent history discovery, process-tree agent detection. |
| `sym-cli` | `crates/sym-cli/` | ~95% | Thin CLI (`sym`) with `--json` support across responses, built-in stdio JSON-RPC 2.0 MCP server (`sym mcp`), generated Markdown skill (`sym skill`), and local `sym remote` installer/supervisor/profile manager. |
| `sym-ui` | `crates/sym-ui/` | ~90% | GPUI desktop shell: direct GPU canvas grid (`grid.rs`) with cursor shapes, text selection, copy/paste, mouse reporting, and cell-metric PTY auto-resizing (`tab.layout_resize`); background worker + push subscription (`client.rs`); per-window viewport focus; drag-reorder tabs/spaces/groups; split dividers; command palette; 6-tab native Settings window (Appearance, Typography, Terminal, Agents, Servers, Shortcuts); Attention Inbox with Approve/Reject; Session History & resume popover; crash-report GitHub issue dialog. |

### Supporting Directories
- `hooks/` — Shared `sym-agent-hook.sh`, `opencode-plugin.js`, Claude Code & Gemini CLI example settings, and `hook_smoke.sh`.
- `scripts/` — `ci-local.sh` (native + Docker Ubuntu), `visual-gallery.sh`, `qa-blackbox.py`, `test-cli-all.sh`, `test-ssh-tunnel.sh`, `test-remote-setup.sh`, `bundle-macos.sh`, `bundle-linux.sh`, `install-linux.sh`, `release.sh`.
- `docs/` — Product site and user guides published via GitHub Pages.
- `.github/workflows/ci.yml` — Ubuntu + macOS CI (fmt, clippy, tests, SSH tunnel, hooks, bundle smoke tests).

---

## 3. Verification Status

- **Test suite**: **214** `#[test]` functions across the 4 crates (`sym-protocol`, `symd`, `sym-cli`, `sym-ui`), plus `scripts/qa-blackbox.py`, `scripts/test-cli-all.sh`, `scripts/test-ssh-tunnel.sh`, `scripts/test-remote-setup.sh`, `hooks/hook_smoke.sh`, and `scripts/visual-gallery.sh`.
- **Code hygiene**: Zero `TODO`, `FIXME`, `todo!`, or `unimplemented!` markers in `crates/`.
- **Branch state**: `ui/mature-shell-agent-detection` is **4 commits ahead of `mainline`** (`8e86a2a`, `c72dd75`, `19067a7`, `d65222f`) and needs merging before cutting the next release after `v0.2.1`.

---

## 4. Remaining Release & Roadmap Work

1. **Merge & release**: Merge `ui/mature-shell-agent-detection` into `mainline`, verify `.github/workflows/ci.yml` passes on both Ubuntu and macOS runners, and cut the next release tag.
2. **Live interactive desktop QA**: Verify `Tab` shell completion, drag-reorder of tabs/spaces/groups, split divider dragging, `⌘←/→/↑/↓` & Linux `Ctrl+Shift+Arrows`, and live SSH Remote Boxes interactively on macOS and Linux.
3. **macOS signing & distribution**: Sign and notarize `.app` bundles, automate release uploads, and publish a Homebrew cask/tap.
4. **Windows support**: ConPTY PTY backend, Windows IPC transport (named pipes / local TCP), and official Windows release builds.
5. **Remote-daemon UX**:
   - First-time remote binary upload/upgrades and `--with-agent` provisioning are currently CLI-only (`sym remote setup`), not yet driven from **Settings → Servers**.
   - SSH keepalive parameters (`ServerAliveInterval=15`, `ServerAliveCountMax=3`) are fixed rather than per-endpoint configurable.
   - Forwarding requires an absolute remote socket path (no whitespace or `:`) plus pre-verified host keys and non-interactive SSH auth.

---

## 5. Known Missing Terminal Basics (Audit Findings)

- **In-pane scrollback search (`Cmd+F` / `Ctrl+Shift+F`)**: Not yet implemented in `sym-ui` or `symd`.
- **Clickable URLs & OSC 8 hyperlinks (`Cmd+Click`)**: Not yet detected or clickable in `grid.rs` / `lib.rs`.
- **Double-click (word) & triple-click (line) selection**: Left-click drag selection works, but multi-click word/line selection is not wired in `handle_pane_mouse_down`.
- **`bell_mode` / `bell_count` UI feedback**: `symd` increments `bell_count` and Settings edits `bell_mode`, but `sym-ui` does not yet render a tab badge, flash, or alert when `bell_count` changes.
- **Native OS desktop notifications**: No macOS/Linux OS notification or dock badge when an agent transitions to `NeedsInput`, `Done`, or `Failed` while Symbiote is unfocused.
- **Auto-scroll to bottom on keystroke**: Typing while `scrolled_up > 0` does not automatically snap the viewport back to the live bottom.
- **Multi-window support**: `sym-ui` supports one workspace window (+ Settings); no `Cmd+N` New Window action yet even though `symd` supports multiple concurrent subscribers.
- **External file drag-and-drop**: Dropping files/folders from Finder/file manager into a pane to insert shell-escaped paths is not wired.
- **IME / dead-key composition & Kitty keyboard protocol (`CSI u`)**: `sym-ui` reads `KeyDownEvent` directly without GPUI `InputHandler` (limiting accented/CJK composition), and `keys.rs` does not yet encode `CSI u` / `Shift+Enter` disambiguation for multi-line TUI agent prompts.

---

## 6. Missing `tmux` Features (Agentic / `manifest/v1` Roadmap)

Symbiote already covers core `tmux` primitives (daemon persistence, spaces/tabs/panes, 4-way splits, ratio resizing, zoom, swap, move, directional focus, multi-client subscriptions, and remote daemon over SSH). The remaining high-value `tmux` capabilities below are not yet supported and should be built directly into `manifest/v1` so humans and agents share them identically:

1. **Direct command spawn, `remain-on-exit` & `pane.respawn`** (`split-window <cmd>`, `remain-on-exit`, `respawn-pane`):
   - *Current gap*: `space.new` / `tab.new` / `pane.split` always launch an interactive shell, and `Workspace::mark_exited` immediately closes panes on exit.
   - *Agentic version*: Add `--cmd`, `--env`, and `--remain-on-exit` to spawn commands plus `pane.respawn` and structured `exit_code` on `PaneSnapshot`. Agents can run one-shot jobs without shell prompt-timing races, read final output/exit codes after exit, and re-run in place.
2. **Scrollback search & keyboard Copy Mode** (`copy-mode`, regex search):
   - *Current gap*: `pane.dump` only returns the visible screen or tail N lines; no Vi/Emacs copy mode or search in `sym-ui`.
   - *Agentic version*: Add `pane.search` (regex/substring + context lines + line numbers across scrollback) so agents can query 50k-line logs without burning tokens, paired with keyboard Copy Mode in `sym-ui`.
3. **Live output piping & reactive pattern triggers** (`pipe-pane`):
   - *Current gap*: No streaming output capture or daemon-side output watchers beyond blocking `pane.wait`.
   - *Agentic version*: `pane.pipe` / `pane.unpipe` to stream pane bytes/lines to a file or subscriber, plus non-blocking output triggers that emit events into the Attention Inbox or MCP notifications.
4. **Synchronize panes / broadcast input** (`setw synchronize-panes`):
   - *Current gap*: Input targets one pane at a time.
   - *Agentic version*: `tab.sync_panes` and `pane.broadcast` so humans or agents can execute commands simultaneously across multiple Remote Boxes or parallel agent panes.
5. **Named layouts, equalization & rotation** (`select-layout`, `rotate-window`):
   - *Current gap*: Manual binary split ratios only.
   - *Agentic version*: `tab.layout` (`even-h`, `even-v`, `main-left`, `main-top`, `tiled`, `equalize`) and `tab.rotate` so an orchestrator agent can spawn N worker panes and arrange them in one call.
6. **Break pane & join pane** (`break-pane`, `join-pane`):
   - *Current gap*: `pane.move` only moves a pane into an existing tab.
   - *Agentic version*: `pane.break` (promote a split into its own tab) and `pane.join` (pull a tab/pane into the current split at a chosen direction/ratio).
7. **Floating popup panes** (`display-popup`):
   - *Current gap*: No ephemeral floating terminal overlay.
   - *Agentic version*: `popup.open` / `popup.close` for temporary interactive overlays (`lazygit`, diff review, approval REPLs) that dismiss cleanly without disturbing split layouts.
8. **Activity & silence monitors** (`monitor-activity`, `monitor-silence`):
   - *Current gap*: Only `agent.status` and `BEL` surface attention.
   - *Agentic version*: `pane.monitor` (`activity`, `silence_ms`) to route ordinary long-running builds/deploys into the same Attention Inbox and `pane.wait` model.
9. **Named paste buffer stack** (`set-buffer`, `list-buffers`, `paste-buffer`):
   - *Current gap*: Single `clipboard.get` / `clipboard.set` slot.
   - *Agentic version*: `buffer.{set,get,list,paste,delete}` as a shared human/agent scratchpad of named snippets (diffs, stack traces, queries) that does not clobber the OS clipboard.
10. **Client inventory, read-only attach & daemon lifecycle hooks** (`list-clients`, `detach-client`, `set-hook`):
    - *Current gap*: `Hello` only logs client names to stderr; no client registry, read-only mode, or daemon-level event hooks.
    - *Agentic version*: `client.{list,detach}` with read-only/scoped agent attachments for auditing and safety, plus `hook.{add,list,remove}` (`on-pane-exited`, `on-agent-needs-input`, `on-space-created`) to automate workspace workflows.
