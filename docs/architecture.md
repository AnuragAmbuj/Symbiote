---
title: How Symbiote works
description: Understand Symbiote's daemon-owned workspaces, real PTYs, clients, protocol, and persistence model.
permalink: /architecture/
section: product architecture
---

# How Symbiote works

Symbiote is organized around one rule: the terminal workspace belongs to a background daemon, not to a particular application window. The desktop app is a client of that workspace, as are the `sym` command-line tool and integrations such as MCP.

<div class="diagram" role="img" aria-label="Desktop app, CLI, and agents connect through a shared protocol to symd, which owns workspaces and pseudo-terminals">
  <div class="diagram-clients"><span>Desktop UI</span><span><code>sym</code> CLI</span><span>Agents / MCP</span></div>
  <div class="diagram-wire"><span>manifest/v1 · local socket or SSH-forwarded Unix socket</span></div>
  <div class="diagram-daemon"><strong><code>symd</code></strong><span>spaces · tabs · panes · state</span></div>
  <div class="diagram-wire"><span>one real PTY per local pane</span></div>
  <div class="diagram-clients diagram-shells"><span>your shell</span><span>your tools</span><span>SSH process</span></div>
</div>

## The daemon owns the session

`symd` owns workspace state, terminal grids, and the pseudo-terminal (PTY) process for each local pane. The app paints terminal snapshots and sends input or commands. The daemon continues running when the UI window closes, and a later client can reconnect to the same workspace.

The default socket is `$XDG_RUNTIME_DIR/symbiote/symd.sock` when `XDG_RUNTIME_DIR` is set, otherwise `~/.symbiote/symd.sock`. Set `SYMBIOTE_SOCKET` to use a different local socket path. Symbiote does not expose a network listener for this protocol. A client can instead opt into SSH forwarding by setting `SYMBIOTE_SSH_HOST` and `SYMBIOTE_REMOTE_SOCKET`; it uses OpenSSH to map a private local Unix socket to the remote daemon socket.

## One protocol, several clients

The versioned `manifest/v1` command list is the shared vocabulary for the desktop UI, CLI, and MCP tools. A client sends an invocation to the daemon; the daemon validates the command and its arguments against the manifest before applying it. `sym commands --json` exposes the machine-readable form.

This design avoids a separate privileged interface for an agent. If a capability is not represented by a manifest command, a client cannot ask the daemon to do it through this protocol. Shell commands still run inside a pane with the operating-system permissions of the user who launched Symbiote.

## Terminal data and themes

Each local pane has a real PTY, so its program sees terminal input and output rather than a simulated command interface. The daemon interprets terminal output into a grid and snapshot for the UI. Palette colors are represented by indices where possible; switching a theme can repaint existing terminal content without starting a new shell.

Themes use a Ghostty-compatible configuration format with Symbiote-specific `[ui]`, `[ui.fonts]`, and `[terminal]` sections. Values and keys are validated. Read more in [Settings and themes]({{ '/settings/' | relative_url }}).

## What persists—and what does not

Workspace state is saved locally and restored at daemon startup. By default the state file is `~/.symbiote/state.json`; `SYMBIOTE_STATE` can override it. Live PTY processes exist for the lifetime of the daemon and operating-system session. A machine restart ends those processes; persistence does not turn a local shell into a remote job runner.

Remote Boxes use SSH to start a remote shell process, but the controlling workspace daemon remains local. Remote daemon mode is distinct: `symd` runs on the server, local clients reach it over SSH, and server-side agents can use their local `sym`/MCP client against the same daemon socket. See [Remote Boxes]({{ '/remote-boxes/' | relative_url }}) for setup and security details.

## Project modules

| Crate | Responsibility |
| --- | --- |
| `sym-protocol` | Command manifest, request framing, snapshots, themes, and shared client |
| `symd` | Workspace model, PTYs, persistence, and local socket server |
| `sym-cli` | `sym` command-line client and stdio MCP server |
| `sym-ui` | Desktop interface, terminal rendering, settings, and input routing |

For source-level details, browse the [repository](https://github.com/AnuragAmbuj/Symbiote) or the [command reference]({{ '/commands/' | relative_url }}).
