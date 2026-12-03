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

## Session boundaries

Closing the UI window does not kill a shell. The daemon is local to the current user and exposes a local socket. Symbiote does not create a remote host-wide agent service or grant an agent access beyond the commands and panes available through the protocol.
