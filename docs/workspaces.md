---
title: Workspaces, tabs, and panes
description: Learn how Symbiote organizes local shells, SSH-backed remote spaces, and shared terminal state.
permalink: /workspaces/
---

# Workspaces, tabs, and panes

Symbiote separates the workspace model from the window that displays it:

- A **space** represents a project or work context.
- A **tab** groups related terminal work inside a space.
- A **pane** is a terminal surface with its own PTY, working directory, and shell process.
- The **daemon** (`symd`) owns those spaces, tabs, panes, and PTYs.

The desktop UI is a client of the daemon. The `sym` command-line client and coding agents connect through the same protocol. The shared workspace can outlive a window, while a second client can inspect or control authorized panes.

## Local panes

Each local pane runs a real pseudo-terminal (PTY). It receives input from the shell and streams terminal output back to the UI. Pane splits start another shell; tabs and spaces help separate tasks without discarding the state of existing panes.

Symbiote tracks the pane's current working directory and Git branch when available. Automatic tab titles follow the active pane's OSC title, or its directory and branch when the shell has not set a title. A user or agent can set a persistent title with `tab.rename`; an explicit title stops automatic updates for that tab.

## Remote Boxes

A Remote Box is an SSH host registered with Symbiote. Connecting opens an SSH-backed space; new tabs and panes in that space inherit the SSH connection. The remote shell still provides its own completion and environment.

```sh
sym box.add --name build-host --host build.example.com --port 22
sym box.list
sym box.connect --box_id box-1
```

Use the ID returned by `sym box.list`, not the example ID above. To disconnect or remove a registered box:

```sh
sym box.disconnect --box_id box-1
sym box.remove --box_id box-1
```

Remote Boxes use SSH for the shell connection. They do not currently forward the local Symbiote daemon socket to the remote host.

## Workspace recipes (`.symbiote.toml`)

Drop a `.symbiote.toml` file in a repository to define a reusable space layout:

```toml
name = "api-dev"

[[tabs]]
title = "backend"
layout = "main-left"

[[tabs.panes]]
cmd = "cargo watch -x run"

[[tabs.panes]]
dir = "right"
cmd = "cargo test"
```

Reconstruct the entire space on a local or remote daemon with:

```sh
sym space.up --path .symbiote.toml
```

## Layouts, broadcast input, and monitoring

- **Layouts & rotation:** `sym tab.layout --preset tiled|even-h|even-v|main-left|equalize` and `sym tab.rotate --dir forward|backward`.
- **Break & join:** `sym pane.break --pane pane-2` promotes a split into its own tab; `sym pane.join --pane pane-2 --target pane-1 --dir right` merges it back.
- **Broadcast input:** toggle `SYNC ON` in the status bar or run `sym tab.sync_panes --enabled true` to mirror keystrokes across every pane in the active tab, or use `sym pane.broadcast --text "uptime\n"`.
- **Remain on exit & respawn:** pass `--remain_on_exit true` to `pane.split` or `tab.new` to keep exited panes open with their exit code and a **Respawn** button (`sym pane.respawn`).
- **Activity monitoring & piping:** `sym pane.monitor --pane pane-2 --activity true --silence_ms 30000` flags background output, and `sym pane.pipe --pane pane-2 --path /tmp/build.log` streams raw PTY bytes to disk.
- **Diff-aware badges & OSC 133:** the status bar displays modified file counts (`±N files`) for panes inside Git repos alongside the latest OSC 133 command summary (`cmd · ok` / `exit N`).

## Session boundaries

Closing the UI window does not kill a shell. The daemon is local to the current user and exposes a local socket. Symbiote does not create a remote host-wide agent service or grant an agent access beyond the commands and panes available through the protocol.
