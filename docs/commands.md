---
title: CLI and commands
description: Use the sym CLI, discover available commands, and connect clients through MCP.
permalink: /commands/
---

# CLI and commands

The `sym` executable is the command-line client for the Symbiote daemon. It can inspect workspaces, send input to panes, wait for terminal activity, and discover the full command manifest.

## Start with discovery

```sh
sym commands
sym commands --json
sym list
```

`sym commands --json` prints the machine-readable manifest. The same manifest defines actions exposed through the UI and MCP server.

## Common terminal operations

```sh
sym split --dir down
sym send --pane pane-2 "cargo test"
sym send_keys --pane pane-2 enter
sym wait --pane pane-2 --idle-ms 500 --timeout-ms 10000
sym dump --pane pane-2
```

Replace example pane IDs with the IDs returned by `sym list`. `sym send` types text into the pane; `sym send_keys` sends a key such as `enter` or `tab`. Terminal input goes to the shell through the PTY.

## Agent and tab actions

Use `agent.status` to report an agent's activity and `tab.rename` to set a persistent title. Both are normal manifest commands:

```sh
sym agent.status --pane pane-2 --state needs-input --detail "approve the migration?"
sym tab.rename --tab tab-1 --title "Reviewing API changes"
```

Check `sym commands` for the current arguments accepted by each command.

## MCP server

Run:

```sh
sym mcp
```

The process speaks stdio JSON-RPC 2.0 and exposes manifest commands as MCP tools. Configure your MCP client to launch the `sym` executable with the `mcp` argument. The daemon must be running or discoverable through its default local socket.

## Scripting safely

Use `sym commands --json` to discover available operations instead of inventing command names. The daemon validates every invocation against the manifest. Avoid passing secrets in command arguments if they would be recorded by your shell history or agent logs.
