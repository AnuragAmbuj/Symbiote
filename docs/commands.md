---
title: CLI reference
description: "Search the versioned command manifest and inspect arguments, defaults, and invocation patterns."
permalink: /commands/
section: reference
---

# CLI reference

Every capability in Symbiote—desktop clicks, shortcuts, `sym` subcommands, and MCP tools—shares the same versioned `manifest/v1` protocol. Press <kbd>/</kbd> anywhere on this page to focus command search.

<div class="command-explorer" data-command-explorer>
  <div class="cmd-toolbar">
    <input type="search" class="cmd-search" placeholder="Search commands… (press /)" data-command-search aria-label="Search commands">
    <span class="cmd-count" data-command-count></span>
  </div>
  <div class="cmd-cats" data-command-cats role="group" aria-label="Filter by category"></div>
  <div class="cmd-body">
    <div class="cmd-list" data-command-list role="list"></div>
    <div class="cmd-detail" data-command-detail aria-live="polite"></div>
  </div>
</div>

The explorer above loads `commands.json`, generated directly from `sym commands --json`, so command names, argument kinds, defaults, and enum values stay exact.

## Core commands

| Command | Purpose |
| --- | --- |
| `sym list` | Print the workspace tree: spaces, tabs, panes, and agent attention badges. |
| `sym session.snapshot` | Emit the workspace snapshot for scripts and automation. |
| `sym pane.dump` | Read recent output from a pane's terminal buffer (`--format text\|json`). |
| `sym pane.search` | Search full scrollback and viewport text (`--query`, `--case_sensitive`, `--limit`, `--context`). |
| `sym pane.send` | Send raw text or commands to a pane's PTY (broadcasts when `tab.sync_panes` is enabled). |
| `sym pane.send_keys` | Send named keys or chords, including Kitty CSI u sequences (`shift-enter`, `ctrl-enter`, `shift-space`, `shift-backspace`). |
| `sym pane.wait` | Block until pane output matches a regex pattern or timeout expires. |
| `sym pane.split` | Split a pane `left`, `right`, `up`, or `down` (supports `--cmd`, `--env`, `--remain_on_exit`). |
| `sym pane.respawn` | Restart a pane's process in place (optionally with a new `--cmd`). |
| `sym pane.break` / `pane.join` | Promote a split into its own tab or join a pane beside another target pane. |
| `sym pane.broadcast` | Send text to multiple panes simultaneously (comma-separated ids or active tab panes). |
| `sym pane.handoff` | Copy tail output (with optional `--prefix`) from one pane into another for cross-agent handoff. |
| `sym pane.pipe` / `pane.unpipe` | Stream live PTY output from a pane to a file path, or stop streaming. |
| `sym pane.monitor` | Configure `--activity` and `--silence_ms` monitoring on a pane. |
| `sym pane.close` | Close a pane and stop its PTY. |

## Workspaces, tabs, layouts, and recipes

| Command | Purpose |
| --- | --- |
| `sym space.new` | Create a new space (supports `--cwd`, `--worktree <branch>`, `--shell false`). |
| `sym space.up` | Reconstruct a space layout from a declarative `.symbiote.toml` recipe file. |
| `sym space.rename` | Rename an existing space. |
| `sym tab.new` | Create a tab inside a space (supports `--cwd`, `--group`, `--cmd`, `--env`, `--remain_on_exit`). |
| `sym tab.close` | Close a tab and its panes. |
| `sym tab.rename` | Set a persistent title on a tab. |
| `sym tab.move` | Reorder or move a tab between spaces. |
| `sym tab.layout` | Rearrange panes in a tab (`tiled`, `even-h`, `even-v`, `main-left`, `equalize`). |
| `sym tab.rotate` | Rotate pane positions through the existing layout tree (`forward`/`backward`). |
| `sym tab.sync_panes` | Toggle synchronized/broadcast typing across all panes in a tab. |
| `sym tab_group.new` | Create a color-coded tab group (`blue`, `emerald`, `amber`, `rose`, `violet`, `cyan`, `#rrggbb`). |
| `sym tab_group.color` | Change a tab group's accent color. |

## Approval gates, buffers, popups, clients, and hooks

| Command | Purpose |
| --- | --- |
| `sym approval.policy` | Enable or disable daemon-level approval gating (`--enabled true\|false`). |
| `sym approval.list` | List pending policy-gated agent actions (`pane.send`, `pane.close`, `box.connect`). |
| `sym approval.approve` / `approval.deny` | Approve (and execute) or deny a pending approval request by `--id`. |
| `sym buffer.set` / `get` / `list` / `paste` / `delete` | Named human/agent snippet stack separate from the OS clipboard. |
| `sym popup.open` / `popup.close` | Open or dismiss an ephemeral floating overlay without altering splits. |
| `sym client.list` / `client.detach` | Audit or detach connected subscriber clients by id. |
| `sym hook.add` / `list` / `remove` | Register shell hooks for `on-pane-exited`, `on-agent-needs-input`, and `on-pane-activity`. |

## Agents & MCP

| Command | Purpose |
| --- | --- |
| `sym agent.status` | Report `idle`, `working`, `waiting`, `needs-input`, `done`, or `failed` for a pane. |
| `sym agent.clear` | Clear an agent status badge. |
| `sym mcp` | Run the stdio MCP server over the active Symbiote daemon. |

## Remote daemon & Remote Boxes

| Command | Purpose |
| --- | --- |
| `sym remote setup` | Stage and supervise `symd` on a remote host over OpenSSH. |
| `sym remote list` | List saved remote profiles and mark the active one. |
| `sym remote use NAME` | Switch to a saved profile, or `local` for the local daemon. |
| `sym remote remove NAME` | Delete a saved remote profile. |
| `sym remote status` | Inspect the active remote endpoint and daemon health. |
| `sym remote start` / `stop` / `restart` | Control the supervised remote daemon. |
| `sym remote logs` | Stream recent logs from the remote daemon. |
| `sym remote local` | Switch local CLI/UI commands back to the local daemon. |
| `sym box.add` / `box.connect` / `box.disconnect` / `box.remove` | Manage SSH-backed Remote Boxes in the workspace. |

## Themes & configuration

| Command | Purpose |
| --- | --- |
| `sym theme.list` | List bundled and imported Ghostty themes. |
| `sym theme.set` | Switch the active theme across all panes and UI chrome. |
| `sym theme.font` | Update monospace family and point size (integer or decimal). |
| `sym theme.terminal.set` | Update runtime terminal settings (`cursor-style`, `background-opacity`, `bold-is-bright`, etc.). |
| `sym config.reload` | Reload `~/.config/symbiote/config.toml` into the running daemon. |
