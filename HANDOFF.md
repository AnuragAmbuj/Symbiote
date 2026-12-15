# Symbiote — Engineering Status & Agent Handoff

> **UI maturity pass (2026-12):** The default `symbiote-night` theme now uses a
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
> monitor (60 Hz or 120 Hz) instead of a free-running timer. The outline is
> four lines plus four arcs instead of a sampled polyline so a frame stays
> cheap, and reduced motion freezes it at a calm hairline.
> The sidebar Spaces/Agents/Remote Boxes sections remain resizable. Remote-box
> rows are vertically centered. Tracked screenshots in `assets/screenshots`
> were regenerated from `scripts/visual-gallery.sh`.
>
> **Manual agent launches (2026-12):** `symd` watches the descendants of each
> pane shell for `claude`, `opencode`, `agy`/`antigravity`, `gemini`,
> `codex`, and `cursor-agent`/`cursor`, so an agent typed directly into a
> terminal shows as working before its hook integration loads. Explicit hook
> reports always win, and detection clears only the state it set. Startup now
> refreshes the installed hook, skill files, and OpenCode plugin so an app
> update cannot leave a stale `~/.config/opencode/plugins/symbiote.js`.
>
> **Visual gallery (2026-12):** `scripts/visual-gallery.sh` renders every shell
> surface through the real Metal/WGPU renderer into
> `target/visual-gallery/index.html`: workspace (dark and day), collapsed
> sidebar, pane context menu, command palette (empty and filtered), new-space
> prompt, add-remote-box form (empty and filled), attention inbox, all six
> Settings tabs, server profile editor, first run, splits, zoom, collapsed tab
> group, remote space, narrow window and an optional live daemon snapshot. The
> run also exposed two small visual defects, now fixed: the new-space prompt
> had no dimmed backdrop like the other modal forms, and a first-run workspace
> with zero spaces told the user to press ⌘T for a tab instead of ⌘N for a
> space.
>
> **Remote daemon milestone (2026-12):** Remote `symd` access is now implemented
> as an opt-in SSH Unix-socket forward shared through `sym-protocol::Client`.
> Set `SYMBIOTE_SSH_HOST` and `SYMBIOTE_REMOTE_SOCKET` on local CLI/MCP/GUI
> processes; optional `SYMBIOTE_SSH_PORT` and `SYMBIOTE_SSH_IDENTITY_FILE` map
> to OpenSSH `-p`/`-i`. `SYMBIOTE_SOCKET` / `--socket` keep selecting a local
> socket. The GUI's subscription stream uses the same remote target and shows
> the remote host in its connection status. Server-side agents connect directly
> with `SYMBIOTE_SOCKET` set to the server daemon's socket. See README's “Remote
> daemon and remote agents” and `docs/remote-boxes.md` for setup/security.
>
> **Saved profiles, in-app picker, and remote agents (implemented):**
> `sym remote setup --host HOST` uploads matching `symd` and `sym` binaries to
> `~/.local/bin`, installs a systemd user unit (Linux) or launchd LaunchAgent
> (macOS) that supervises the daemon at `~/.symbiote/symd.sock`, verifies the
> daemon with a `Hello` handshake, and saves a named profile to
> `~/.config/symbiote/remote.json` (mode `0600`). Profiles are managed with
> `sym remote list`, `sym remote use NAME`, `sym remote remove NAME`, and
> `sym remote use local`; `--name` sets the profile name and `--box ID` reuses a
> Remote Box's SSH details. The desktop app lists, adds, edits, selects, and
> removes installed profiles in **Settings → Servers**, warns when an
> environment variable overrides the saved selection, and reconnects as soon as
> the active profile changes. `sym remote setup --with-agent` writes the
> server-side env file, MCP config, lifecycle hook, and generated skill.
> `sym remote start`, `sym remote stop`, `sym remote restart`, and
> `sym remote logs` manage the supervised daemon; `sym remote status` handshakes
> with the active profile. Setup refuses local OpenSSH older than 6.7 (the first
> version with stream-local forwarding) before uploading anything. The command
> stays local to `sym` (it is not in the daemon manifest) because it uploads and
> starts a binary on another machine. The tunnel runs with OpenSSH keepalives
> (`ServerAliveInterval=15`, `ServerAliveCountMax=3`), and clients report a
> dropped tunnel separately from a daemon that stopped answering.
> `scripts/test-ssh-tunnel.sh` covers the transport, and
> `scripts/test-remote-setup.sh` covers installation, supervision, profiles, and
> `--with-agent` against a throwaway local `sshd`.
>
> **Known next steps:** the forwarding still requires an absolute remote socket
> path without whitespace or `:` and existing non-interactive OpenSSH
> authentication plus a verified host key. The GUI installs and manages
> profiles but does not upload binaries or provision agents; use the CLI for
> first install and upgrades. Keepalive values are fixed and not yet
> per-endpoint configurable.

This document captures the current state of the **Symbiote** workspace, observed build/test status, known bugs, and architectural gaps so another agent (or developer) can take over immediately without re-auditing the repository.

---

## 1. Project Vision & Core Architecture

Symbiote is an **agentic terminal and multiplexer** for macOS and Linux (Rust edition 2024, `portable-pty` `0.9`, currently prototyped in `sym-ui` with GPUI Kit `0.11.0`, though the UI stack is open to GPUI Kit, Rune, or any GPU-driven native desktop framework), built around four design principles:

1. **Daemon-owned workspace (`symd`)**: Spaces, tab groups, tabs, binary split [`Layout`](crates/sym-protocol/src/snapshot.rs) trees, terminal grids, and OS PTYs live inside a single-threaded daemon event loop over a Unix domain socket (`$SYMBIOTE_SOCKET`, `$XDG_RUNTIME_DIR/symbiote/symd.sock`, or `~/.symbiote/symd.sock`). UI windows and CLI calls are clients.
2. **Structural human/agent parity (`manifest/v1`)**: Every action — including full multiplexing workflows (spaces, tabs, tab groups, pane splits, moves, reordering, renaming, zooming) — is declared in [`COMMANDS`](crates/sym-protocol/src/manifest.rs) (currently 25 commands) and validated as an [`Invocation`](crates/sym-protocol/src/invocation.rs). There is no private UI path; the desktop shell (`sym-ui`), CLI (`sym`), and future MCP/hook integrations drive the exact same protocol so both users and agents can do everything identically.
3. **Agent attention model (`agent.status`)**: Each pane tracks `AgentState` (`Idle`, `Working`, `NeedsInput`, `Done`, `Failed`) and `agent_detail`, surfaced as attention counts/indicators in the sidebar and status bar.
4. **Data-driven theming (`theme/v1`)**: Terminal cells store `ColorSpec::Index` (palette indices) or explicit `ColorSpec::Rgb`, resolved at paint time against a Ghostty-compatible theme with `[ui]` and `[terminal]` sections. Unknown theme keys are rejected so untrusted theme files cannot execute commands or reference paths.

---

## 2. Repository & Crate Inventory

| Crate | Path | Est. Maturity | Summary of What Exists |
| --- | --- | --- | --- |
| `sym-protocol` | `crates/sym-protocol/` | ~80% | Wire framing (`MAX_FRAME = 8 MiB`), `Request`/`Response` enums, `manifest/v1` (25 commands), `Invocation` validation/normalization, `WorkspaceSnapshot`/`Layout`/`Cell`/`Attrs` types, `theme/v1` parser + WCAG contrast checks, blocking Unix-socket `Client`. |
| `symd` | `crates/symd/` | ~55% | Single-owner `Workspace` model + event loop, `portable-pty` spawner (`PtySpawn`/`Host` abstraction), all 25 manifest commands implemented, named-key encoder (`keys.rs`), basic VT parser + scrollback (`term.rs`), Unix-socket server. |
| `sym-cli` | `crates/sym-cli/` | ~90% | Thin CLI (`sym`) mapping dotted/spaced subcommands (`sym pane split` == `sym pane.split`) to validated `Invocation`s, plus built-in stdio MCP server (`sym mcp`) and generated skill doc (`sym skill`). |
| `sym-ui` | `crates/sym-ui/` | ~75% | GPUI desktop shell: space sidebar, Chrome-like tab groups, 4-way `Cmd+Arrow` / `Ctrl+Shift+Arrow` splits, mouse reporting, Settings/Theme/Font picker, `cwd`/`git_branch` tracking, OSC 52/color queries. |

### Key Files
- `crates/sym-protocol/src/lib.rs` — `Request` (`Hello`, `Invoke`, `Snapshot`, `Shutdown`) and `Response` (`Welcome`, `Ok`, `Json`, `Snapshot`, `Error`).
- `crates/sym-protocol/src/framing.rs` — 4-byte big-endian length-prefixed JSON frames (`MAX_FRAME = 8 * 1024 * 1024`).
- `crates/sym-protocol/src/manifest.rs` — `COMMANDS` registry (`agent.status`, `box.{add,connect,disconnect,list,remove}`, `commands`, `list`, `pane.{close,dump,focus,rename,resize,scroll,send,send_keys,split}`, `session.snapshot`, `space.{close,focus,new,rename}`, `tab.{close,focus,new}`, `theme.{font,get,import,list,set}`).
- **Remote Boxes (`box.{add,connect,disconnect,list,remove}`)**: `symd` persists `boxes` in `PersistedState` and `remote_box` on `PersistedSpace`/`SpaceSnapshot`. `box.add` accepts `identity_file` and `ssh_config`; `box.connect` creates or focuses an SSH-backed space (`ssh -tt [-p port] [-i key] [-F config] <host>`), and `pane.split` / `tab.new` inside a remote-box space inherit the box's SSH spawn spec. `sym remote setup --box ID` reuses the same record for a remote-daemon profile.
- `crates/sym-protocol/src/invocation.rs` — Strict validation against `ArgKind` (`Text`, `Number`, `Id`, `Enum`) and default injection.
- `crates/sym-protocol/src/snapshot.rs` — `Layout::{Leaf, Split { dir, ratio, first, second }}`, `Cell`, `Attrs`, `CursorShape`, `AgentState`, `WorkspaceSnapshot`.
- `crates/sym-protocol/src/theme.rs` — Ghostty theme parser, `Palette` (256 entries), `symbiote-night` default, WCAG contrast warnings.
- `crates/sym-protocol/src/client.rs` — Blocking `UnixStream` `Client`.
- `crates/symd/src/server.rs` — Socket bind/takeover (`--yes`), acceptor thread + per-client reader threads forwarding `Event`s into `serve_loop`.
- `crates/symd/src/model.rs` — `Workspace`, `Space`, `Tab`, `Pane`, `Host`/`SystemHost`, built-in `symbiote-day` theme, `dispatch_builtin`.
- `crates/symd/src/pty.rs` — `portable-pty` `SystemSpawner`.
- `crates/symd/src/term.rs` — Custom VT state machine (`Ground`, `Escape`, `Csi`, `Osc`), UTF-8 decoding, wide char widths, scrollback ring, `SGR` 16/256/truecolor, basic `CSI` cursor/erase/scroll.
- `crates/symd/src/keys.rs` — Encodes `enter`, `tab`, `esc`, arrows, `home`/`end`/`page-up`/`page-down`, `ctrl-*`, `alt-*`.
- `crates/symd/tests/session.rs` — Socket-level integration tests using a pipe-backed `FakeHost`.
- `crates/sym-cli/src/main.rs` — `sym` binary.
- `crates/sym-ui/src/main.rs` — `sym-ui` GPUI `Shell`.
- `assets/app/` — Planar app icons rasterized from `symbiote.svg` (`Symbiote.icns` for macOS, `symbiote-{128,256,512,1024}.png` for desktop/Linux).
- `assets/icons/` — Planar vector SVG app mark (`symbiote.svg`) and multiplexer/agent UI icons (`split-right.svg`, `split-down.svg`, `terminal.svg`, `tab-add.svg`, `tab-group.svg`, `space.svg`, `theme.svg`, `zoom.svg`, `swap.svg`, `plus.svg`, `chevron-right.svg`, `chevron-down.svg`, `bell.svg`, `close.svg`, `agent-{working,needs-input,done,failed}.svg`).

---

## 3. Baseline Verification Status (Observed)

- **`cargo test --workspace`**: **187 tests pass**, 0 failed:
  - `sym-protocol`: 65 unit tests
  - `symd`: 33 unit tests + `tests/real_pty.rs` (1) + `tests/session.rs` (7)
  - `sym-cli`: 25 unit tests + 13 CLI tests (`tests/cli.rs`)
  - `sym-ui`: 43 unit tests; `tests/visual_snapshot.rs` renders the offscreen
    Metal gallery (workspace, overlays, settings, first run, day theme)
  - Doc-tests: 0
- **`cargo clippy --workspace --all-targets -- -D warnings`**: clean.
- **`cargo fmt --all -- --check`**: clean.
- **Visual gallery**: `scripts/visual-gallery.sh` writes 19 PNGs and
  `target/visual-gallery/index.html` from the same source, with no live daemon.

---

## 4. Immediate Bugs & Rough Edges in Existing Code

1. **Live PTY output does not trigger UI redraws (Critical bug)**:
   - `Workspace::feed` and `Workspace::mark_exited` in `crates/symd/src/model.rs` update the pane grid/status **without calling `self.touch()`** to increment `self.revision`.
   - `Shell::refresh` in `crates/sym-ui/src/main.rs` returns `false` whenever `snapshot.revision == self.snapshot.revision`. As a result, new shell output never refreshes the UI unless some command separately increments `revision`.
2. **`sym-cli` `--json` flag is partially wired**:
   - `crates/sym-cli/src/main.rs` parses `--json`, uses it only for `commands`, and ignores it for all other commands.
3. **Unused UI actions & client metadata**:
   - `ScrollUp` and `ScrollDown` are declared in `actions!(symbiote, [...])` in `crates/sym-ui/src/main.rs` but have no keybindings or `.on_action` handlers.
   - `TapHello` in `crates/symd/src/model.rs` discards `client` (`let _ = client;`) with no session tracking or audit log.
4. **CI**:
   - `.github/workflows/` now runs workspace build, test, fmt, and clippy checks.

---

## 5. Architectural Gaps for UI Multiplexing (High Priority)

The user's primary requirement is **multiplexing through the UI** (spaces, tabs, and split panes driven interactively in `sym-ui`, alongside CLI/agent parity). While `symd` + `manifest/v1` is the right conceptual split, five structural issues in the current implementation need to be addressed before building out UI chrome:

### A. Transport: Full-workspace polling (`250ms` JSON) vs. Push/Dirty updates
- `sym-ui` currently polls `Request::Snapshot` every `250ms` on a blocking `UnixStream` on the GPUI main thread.
- `Workspace::snapshot()` serializes **every pane in every tab in every space** (`cols * rows` JSON `Cell` objects).
- **Why this breaks**:
  - `250ms` polling caps responsiveness at ~4 FPS.
  - At ~25–35 panes, full-workspace JSON snapshots will exceed `MAX_FRAME` (`8 MiB`) and fail.
- **Target design**:
  - Move UI updates to a push/subscription channel (or background async reader) that notifies the UI when revisions/panes change.
  - Separate lightweight **workspace/layout metadata** from **visible/dirty pane grids** (and consider compact/binary row encoding if frame size/serialization CPU becomes a bottleneck).

### B. Focus Model: Global focus collides between UI windows and agents
- `Workspace` stores a single global `active_space` and `focused_pane`.
- `pane.focus` and `space.focus` overwrite that global state — meaning an agent focusing a pane (or a second GUI window) steals the user's active viewport in `sym-ui`.
- **Target design**: Separate **per-client/UI viewport focus** (what space/tab/pane a window displays and routes keyboard input to) from **daemon/agent target state**, or scope focus per client ID while keeping an explicit "follow/jump to pane" action in the UI.

### C. Layout, Tabs, Tab Groups & Geometry: Missing multiplexer primitives
- **Tabs & Tab Groups (human + agent parity)**: Currently `SpaceSnapshot` holds only a flat `Vec<TabSnapshot>`, and `manifest/v1` only has `tab.new`, `tab.close`, and `tab.focus`. Planned scope requires **first-class tabs and tab groups** controllable identically from the UI and by agents via `manifest/v1`:
  - Tab groups (`tab_group.new`, `tab_group.rename`, `tab_group.color`/`badge`, `tab_group.collapse`, `tab_group.close`, `tab_group.move`, plus adding/removing tabs in groups)
  - Full tab operations (`tab.rename`, `tab.reorder`/`tab.move` across groups and spaces, `tab.duplicate`)
- `symd` hardcodes `DEFAULT_COLS = 100` and `DEFAULT_ROWS = 30`, and `sym-ui` never measures pane pixel bounds to resize PTYs on window resize or pane split.
- `Layout::Split` includes `ratio: f32`, **but `manifest/v1` has no commands** for:
  - adjusting split ratios (e.g., dragging a divider or keyboard resizing),
  - swapping or moving panes across splits/tabs/tab groups/spaces,
  - toggling pane zoom/maximize,
  - batch-resizing visible panes in a tab (avoiding N sequential round-trips per resize).
- `pane.split` and `tab.new` do not automatically inherit the active pane's working directory (`cwd`) when omitted.

### D. Rendering: `div`-per-run DOM vs. GPU Terminal Grid Surface
- **UI stack note**: `sym-ui` currently uses `gpui-kit` `0.11.0`, **but the UI framework is not locked in** — it can remain GPUI Kit, switch to Rune, or use any GPU-driven native desktop framework, since `symd` and `sym-protocol` own all workspace and terminal state.
- `row_element` in `crates/sym-ui/src/main.rs` constructs nested GPUI `div`s for every color/bold run per row across all visible panes, and `layout_element` lacks `size_full()`/`min_w_0`/clipping guards.
- Missing visual primitives in `sym-ui`:
  - **Cursor rendering** (`cursor_col`, `cursor_row`, `cursor_visible`, `cursor_shape` are unused).
  - **Cell styling**: ignores `cell.bg`, `ITALIC`, `UNDERLINE`, `INVERSE`, `DIM`, `STRIKETHROUGH`, and `theme.fonts.mono_size` (hardcoded `px(13.0)`).
  - **UI controls**: no buttons/modals/menus for creating/closing/renaming spaces or tabs, theme switching/importing, or displaying `pane.agent_detail`.
- **Target design**: Regardless of the GPU framework chosen (custom GPUI `Element`/`canvas`, Rune, etc.), render terminal panes on a direct GPU text/quad surface that computes cell `(width, height)` metrics from the configured monospace font, draws background rects + shaped text runs + cursor directly, clips cleanly to split bounds, and maps `(x, y)` coordinates back to `(col, row)` for mouse interactions.

### E. Input & Mouse Multiplexing
- `on_key_down` in `crates/sym-ui/src/main.rs` makes a synchronous blocking `pane.send` / `pane.send_keys` call per keypress on the UI thread, misses several key mappings (`page-up`, `page-down`, function keys, `alt-*`, IME composition), and has no mouse routing.
- Missing UI multiplexer interactions: click pane to focus, drag split borders to resize, mouse wheel to scroll the hovered pane (`pane.scroll`), text selection + clipboard copy/paste, and mouse reporting forwarding to TUI apps.

### F. Visual & UX Quality Bar ("Beautiful UI") & Built-in Themes
The desktop shell must feel like a cohesive, high-craft native macOS/Linux app (comparable to Ghostty, Warp, or Zed), not a bare debug layout:
- **Theme-driven polish**: Respect every `theme/v1` `[ui]` and `[terminal]` token (`surface`, `raised`, `border`, `text`, `muted`, `accent`, `on-accent`, `attention`, `radius`, `padding`, `fonts.ui`, `fonts.mono`, `fonts.mono_size`) with crisp contrast across all themes.
- **Various built-in themes**: Currently `crates/symd/src/model.rs` only ships `symbiote-night` and `symbiote-day`. Expand the built-in preset catalog in `symd` (accessible via `theme.list`, `theme.set`, and an interactive UI theme switcher/preview) with a rich set of curated dark and light themes (e.g., Catppuccin Mocha/Latte, Tokyo Night, Gruvbox Dark/Light, Nord, Dracula, Rosé Pine, Solarized Dark/Light, One Dark), all verified against `Theme::parse` and `contrast_warnings()`.
- **Planar vector iconography**: Prefer crisp, flat/planar geometric SVG icons (matching `assets/icons/`) over 3D/skeuomorphic or glowing raster art across all UI controls, tabs, tab groups, agent states, and app marks. Keep new UI icons strictly coherent with the existing set (`24x24` `viewBox`, `stroke="currentColor"`, `stroke-width="1.75"`, rounded caps/joins, `18x16` `rx="2.5"` pane/window frame silhouette, `r="9"` circular badge silhouette).
- **Pane & split craft**: Generous inner terminal padding (`terminal.padding`), subtle hairlines between splits with interactive hover/drag dividers, clear active/focused pane highlight without visual clutter, and clean pane headers/overlays only when useful (title, agent badge/detail, zoom/close actions).
- **Sidebar, tabs & tab groups**: Clean vertical space rail/sidebar with inline attention badges and agent status icons (`assets/icons/agent-*.svg`), refined tab strip with collapsible/color-coded **tab groups** (`tab-group.svg`, `chevron-*.svg`), hover close buttons (`assets/icons/close.svg`), and `+` / split / theme actions (`tab-add.svg`, `split-right.svg`, `split-down.svg`, `theme.svg`, `zoom.svg`, `swap.svg`).
- **Status & empty states**: Replace raw debug strings (e.g., `"rev 1 · 1 panes"`, `"bell 0"`) with tasteful status pills, subtle connection/daemon indicators, command palette / theme switcher affordances, and crisp typography.

---

## 6. Terminal Emulator & Ecosystem Gaps

### VT Parser (`crates/symd/src/term.rs`)
Currently handles basic text, UTF-8, wide characters, scrollback, `SGR` colors/attrs, `OSC 0/2` titles, and basic `CSI` cursor/erase (`H/f`, `A/B/C/D/G/d`, `K`, `J`, `?25h/l`, `S`). Missing for full-screen TUIs (`vim`, `less`, `htop`, TUI agents):
- Alternate screen buffer (`CSI ?1049h` / `?1049l` and `?47h`/`l`)
- Scroll regions (`DECSTBM` `CSI r`) and reverse scroll / `IL` / `DL` / `ICH` / `DCH`
- Bracketed paste (`?2004h/l`), application cursor keys (`?1h/l`), mouse tracking modes (`?1000`/`?1002`/`?1006`)
- Cursor shape sequences (`DECSCUSR` `CSI Ps SP q`)
- Line-wrap reflow on `resize` (currently keeps tail rows and truncates/pads)

### Agent Ecosystem & Persistence
- **Not yet created** (referenced in `manifest.rs` / `README.md` comments):
  - MCP server projecting `COMMANDS` as MCP tools
  - Generated skill documentation from `COMMANDS`
  - Hook scripts for coding agents (e.g., Claude Code) to call `agent.status`
  - Blocking/streaming wait primitive (e.g., `pane.wait` / event watch) so agents don't have to poll `pane.dump`
- **Daemon lifecycle & persistence**:
  - Auto-launching `symd` when `sym` or `sym-ui` starts if no daemon is running
  - Persisting/restoring spaces, tabs, layouts, and themes across daemon restarts
  - Proper client identification & audit logging on `Request::Hello`

---

## 7. Recommended Takeover Sequence

1. **Quick hygiene & immediate bugfix**:
   - Call `self.touch()` in `Workspace::feed` and `Workspace::mark_exited` (`crates/symd/src/model.rs`) and add a regression test in `tests/session.rs` verifying `revision` increments on PTY output/exit.
   - Fix `cargo fmt` in `crates/sym-ui/src/main.rs`, clean unused imports, and remove unused `libc` from `crates/sym-cli/Cargo.toml`.
2. **Design the UI multiplexing protocol updates (`sym-protocol` + `symd`)**:
   - Add push/subscription or dirty-pane incremental snapshot fetching so `sym-ui` doesn't pull full-workspace JSON every `250ms`.
   - Separate per-client UI viewport focus from agent focus.
   - Model **tab groups** in `sym-protocol` + `symd` and add `manifest/v1` commands for full human/agent parity: `tab.{rename,move,reorder}`, `tab_group.{new,rename,collapse,close,move}`, split ratio adjustment (`pane.resize_split`), pane swap/move/zoom, and batched viewport resizing.
3. **Upgrade (or swap) `sym-ui` renderer & interactions**:
   - Keep GPUI Kit, migrate to Rune, or adopt another GPU-driven native desktop framework; replace `div`-per-run rendering with a direct GPU terminal grid surface supporting bg colors, all `Attrs`, cursor shapes, selection, copy/paste, click-to-focus, wheel scroll, and pixel-to-cell resize calculation.
   - Move socket I/O off the UI main thread (async/pipelined writes + push/background reader).
   - Add UI controls and polished visual chrome (using `assets/icons/` and `theme/v1` tokens) for spaces, tabs, tab groups (create/group/collapse/reorder/rename), interactive split dividers, built-in theme switching/previewing (expanding `symd`'s built-in theme presets beyond `symbiote-night`/`symbiote-day`), command palette, and `agent_detail` visibility — all invoking the same `manifest/v1` commands agents use.
4. **Harden `term.rs` & test on real PTYs**:
   - Add alternate screen buffer, `DECSTBM`, `IL`/`DL`/`ICH`/`DCH`, bracketed paste, and mouse modes; verify `symd` + `sym-ui` interactively on macOS/Linux outside the sandbox.
5. **Build agent surface**:
   - Add MCP server, skill generator, and hook examples projected from `COMMANDS`.
