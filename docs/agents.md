---
title: Agent integration
description: Connect coding agents to Symbiote panes and understand the shared command and hook model.
permalink: /agents/
---

# Agents and MCP

Symbiote is designed so that a coding agent can work in a terminal pane while you keep that same workspace visible. The agent can use the `sym` CLI, the stdio MCP server, lifecycle hooks, or a generated skill. All routes speak the same command manifest as the desktop app.

## One-click setup

Open **Settings → Agents** and choose **Connect Detected Agents**. Symbiote detects known agent installations, installs its shared hook and skill, and merges integration settings into detected configuration files. Current integrations are:

| Agent | Integration |
| --- | --- |
| Claude Code | MCP server, lifecycle hooks, generated skill |
| Gemini CLI | MCP server, lifecycle hooks, generated skill |
| Antigravity | MCP server and generated skill |
| Cursor | MCP server and generated skill |
| Codex CLI | Generated skill |

Setup is idempotent and preserves unrelated configuration. Settings reports progress and errors. Review changed files if you maintain custom configuration or policy.

## What agents can do

Agents use the same commands a human can use through the CLI: inspect workspace state, read pane text, send input to a shell, split or focus panes, manage tabs, set theme options, and report agent status. Example:

```sh
sym list
sym pane.dump --pane pane-3 --lines 60
sym pane.send --pane pane-3 --text 'cargo test'
sym pane.send_keys --pane pane-3 --keys enter
sym pane.wait --pane pane-3 --pattern 'test result' --timeout_ms 60000
sym agent.status --pane pane-3 --state working --detail 'running tests'
```

Use IDs from `sym list`. If an agent is running inside a Symbiote pane, `$SYMBIOTE_PANE_ID` identifies that pane; otherwise use an explicit `--pane` ID. Shell commands still run with the operating-system permissions of the user who launched Symbiote.

## MCP

`sym mcp` starts a stdio JSON-RPC 2.0 MCP server. Configure the MCP client to launch the installed `sym` executable with `mcp` as its argument. A typical configuration shape is:

```json
{
  "mcpServers": {
    "symbiote": {
      "command": "/absolute/path/to/sym",
      "args": ["mcp"]
    }
  }
}
```

Use the actual path to the binary and follow your agent's instructions for where this JSON belongs. The daemon must be available on the selected socket. Tool names are generated from the manifest, commonly as `sym_<command>`.

## Lifecycle hooks

The shared `sym-agent-hook.sh` translates supported lifecycle events into `agent.status` updates. For example, tool activity maps to `working`, permission prompts to `needs-input`, and session completion to `done` or `failed`. Outside Symbiote, or when its daemon is unavailable, the hook exits successfully without interrupting the agent.

The source repository contains [Claude Code example settings](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/claude-code-settings.example.json), [Gemini CLI example settings](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/gemini-cli-settings.example.json), and a more detailed [hook guide](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/README.md). If configuring manually, replace the example checkout path and ensure the hook script is executable.

## Generated skill

Run `sym skill` to print a Markdown skill generated from the same manifest as the CLI and MCP tools. The in-app setup installs it at `~/.agents/skills/symbiote-terminal/SKILL.md`.

## Troubleshooting integration

1. Confirm the agent runs as the same user as `symd`.
2. Check that `sym` is on that process's `PATH` or use an absolute executable path.
3. Run `sym list` from the agent's environment and confirm it can reach the daemon.
4. Check `SYMBIOTE_SOCKET` and `XDG_RUNTIME_DIR` if the process uses a non-default socket.
5. Inspect the merged agent config and verify that the lifecycle hook or MCP server is enabled by that agent.

See the [security model]({{ '/security/' | relative_url }}) before connecting an untrusted agent: command validation does not sandbox shell input.
