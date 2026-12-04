---
title: CLI and commands
description: Use the sym CLI, discover available commands, and connect clients through MCP.
permalink: /commands/
---

# CLI and command reference

The `sym` executable is a client for the local Symbiote daemon. It can inspect the workspace, send shell input, manage spaces and panes, configure appearance, and provide the same command surface to scripts or agents.

## Start here

```sh
sym --help
sym --version
sym list
sym commands
sym commands --json
```

The `manifest/v1` JSON output describes every command, argument, default, and summary. Use it as the machine-readable source of truth; commands shown below are grouped for people. Most commands accept either dotted names (`sym pane.split`) or space-separated names (`sym pane split`). Arguments use `--name value` flags. Add global `--socket PATH` to select a non-default daemon socket and `--json` for structured output where supported.

Use IDs returned by `sym list` or `sym box.list`, not the illustrative IDs in these examples. Some pane commands accept the special ID `focused`; otherwise provide the required identifier.

## Workspace and spaces

| Command | Arguments | Purpose |
| --- | --- | --- |
| `list` | — | Print spaces, tabs, panes, and agent states. |
| `session.snapshot` | — | Return the whole workspace state. |
| `space.new` | `--name TEXT` · `--shell true\|false` | Create a space, with a shell by default. |
| `space.rename` | `--space ID --name TEXT` | Rename a space. |
| `space.focus` | `--space ID` | Focus a space. |
| `space.cycle` | `--dir next\|prev` | Move to the next or previous space. |
| `space.move` | `--space ID --index N` | Reorder a space; `-1` moves it to the end. |
| `space.close` | `--space ID` | Close a space and all its panes. |

## Tabs and tab groups

| Command | Arguments | Purpose |
| --- | --- | --- |
| `tab.new` | `--space ID --cwd PATH --group ID` | Add a shell tab. All arguments are optional; defaults to the focused space and current directory. |
| `tab.focus` | `--tab ID` | Focus a tab. |
| `tab.cycle` | `--dir next\|prev --space ID` | Cycle through tabs; `--space` defaults to the active space. |
| `tab.rename` | `--tab ID --title TEXT` | Set an explicit tab title. |
| `tab.duplicate` | `--tab ID` | Create a new shell tab from the selected tab; defaults to active tab. |
| `tab.move` | `--tab ID --space ID --index N` | Move or reorder a tab; optional destination and position. |
| `tab.layout_resize` | `--sizes 'pane-1:100x30,pane-2:80x30'` | Batch-resize panes from measured viewport sizes. |
| `tab.close` | `--tab ID` | Close a tab and its panes. |
| `tab_group.new` | `--name TEXT --space ID --color COLOR --tab ID` | Create a group and optionally add a tab. |
| `tab_group.add` | `--group ID --tab ID` | Add a tab to a group. |
| `tab_group.remove` | `--tab ID` | Remove a tab from its group. |
| `tab_group.rename` | `--group ID --name TEXT` | Rename a group. |
| `tab_group.color` | `--group ID --color COLOR` | Set a named or `#rrggbb` color. |
| `tab_group.collapse` | `--group ID --collapsed toggle\|true\|false` | Collapse or expand a group; defaults to toggle. |
| `tab_group.move` | `--group ID --index N` | Reorder a group. |
| `tab_group.close` | `--group ID --keep_tabs true\|false` | Close a group; defaults to keeping tabs ungrouped. |

## Panes and terminal I/O

| Command | Arguments | Purpose |
| --- | --- | --- |
| `pane.split` | `--pane ID --dir left\|right\|up\|down --cwd PATH` | Split a pane and start a shell; `--cwd` is optional. |
| `pane.close` | `--pane ID` | Close a pane; closing a tab's final pane removes that tab. |
| `pane.focus` | `--pane ID` | Focus a pane and its containing tab and space. |
| `pane.focus_dir` | `--pane ID --dir left\|right\|up\|down\|next\|prev` | Focus a geometric neighbor or cycle panes. |
| `pane.move` | `--pane ID --tab ID --dir right\|down` | Move a pane into another tab. |
| `pane.swap` | `--pane ID --other ID` | Swap two panes in a tab. |
| `pane.rename` | `--pane ID --title TEXT` | Rename a pane. |
| `pane.resize` | `--pane ID --cols N --rows N` | Force the pane grid dimensions. |
| `pane.resize_split` | `--pane ID --percent 15..85` | Set the containing split's first-child size. |
| `pane.zoom` | `--pane ID` | Toggle pane zoom. |
| `pane.scroll` | `--pane ID --lines N` | Scroll; positive values go up and negative go down. |
| `pane.clear` | `--pane ID` | Clear visible screen and scrollback. |
| `pane.send` | `--pane ID --text TEXT` | Send literal text to the pane's PTY. |
| `pane.send_keys` | `--pane ID --keys 'enter'` | Send named keys; key names can be space-separated. |
| `pane.dump` | `--pane ID --format text\|json --lines N` | Read visible text or a tail of scrollback; defaults to visible text. |
| `pane.wait` | `--pane ID --pattern TEXT --state STATE --timeout_ms N` | Wait for visible text, an agent state, or an update; defaults to 30 seconds. |

Example shell interaction:

```sh
sym pane.split --pane pane-1 --dir down
sym list
sym pane.send --pane pane-1 --text 'cargo test'
sym pane.send_keys --pane pane-1 --keys enter
sym pane.wait --pane pane-1 --pattern 'test result' --timeout_ms 60000
sym pane.dump --pane pane-1 --lines 40
```

Text is sent as shell input, not executed in a sandbox. Quote arguments for your shell and review what you send.

## Agent status and clipboard

| Command | Arguments | Purpose |
| --- | --- | --- |
| `agent.status` | `--pane ID --state idle\|working\|waiting\|needs-input\|done\|failed --detail TEXT` | Report an agent's state in the sidebar. |
| `clipboard.get` | — | Read the workspace clipboard buffer. |
| `clipboard.set` | `--text TEXT` | Set clipboard content; synchronized with UI and OSC 52. |

```sh
sym agent.status --pane pane-1 --state needs-input --detail 'Review the proposed migration'
```

## Themes and terminal settings

| Command | Arguments | Purpose |
| --- | --- | --- |
| `theme.list` | — | List installed themes. |
| `theme.get` | — | Print the active resolved theme. |
| `theme.set` | `--name NAME` | Activate an installed theme. |
| `theme.import` | `--path ABSOLUTE_PATH` | Import a Ghostty-compatible theme file. |
| `theme.font` | `--family NAME --size POINTS` | Set monospace family and size; size defaults to 13. |
| `theme.terminal.set` | `--key cursor-style\|padding\|min-contrast\|scrollback --value VALUE` | Change supported terminal appearance or behavior. |

## Remote Boxes

| Command | Arguments | Purpose |
| --- | --- | --- |
| `box.add` | `--name TEXT --host HOST --port PORT --identity_file PATH --password TEXT --auto_reconnect true\|false` | Register an SSH connection; only name and host are required. |
| `box.list` | — | List boxes and connection status. |
| `box.connect` | `--box_id ID` | Connect and focus its SSH-backed space. |
| `box.disconnect` | `--box_id ID` | Mark a box disconnected. |
| `box.remove` | `--box_id ID` | Remove the saved box configuration. |

Prefer SSH keys over passwords. Avoid secrets in command-line arguments because shells and agent logs may retain them. See [Remote Boxes]({{ '/remote-boxes/' | relative_url }}).

## JSON, MCP, and agent discovery

```sh
sym commands --json
sym pane.dump --pane pane-1 --json
sym mcp
sym skill
```

`sym mcp` runs a stdio JSON-RPC 2.0 server whose tools are generated from the command manifest. Configure an MCP host to launch the installed `sym` executable with argument `mcp`. The daemon must be available on the selected socket. `sym skill` prints a generated Markdown guide for agent clients.

## Errors and safety

The CLI rejects unknown command names, missing required arguments, unknown flags, and invalid values before sending an invocation. Use `sym commands --json` to inspect current accepted names, enum values, defaults, and whether a command mutates workspace state. The manifest is validation—not a shell sandbox: commands such as `pane.send` intentionally type into the current user's shell.
