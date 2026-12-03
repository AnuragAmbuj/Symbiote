---
title: Agent integration
description: Connect coding agents to Symbiote panes and understand the shared command and hook model.
permalink: /agents/
---

# Agent integration

Symbiote lets a coding agent work in a terminal pane while you keep the same workspace visible. The agent uses the `sym` CLI or MCP server, and its activity can appear in the sidebar and attention badge.

## Connect detected agents

Open **Settings → Agents** and choose **Connect Detected Agents**. Symbiote detects supported local agent configurations, installs the shared hook and skill, and reports progress and errors in Settings and the status bar. Review the displayed result if a configuration cannot be written; the app does not silently claim that a failed setup succeeded.

The shared hook currently supports Claude Code and Gemini CLI configuration examples. It reports states such as working, needs input, done, failed, and idle to the Symbiote daemon. Outside a Symbiote pane, the hook exits without affecting the agent session.

## What the agent can do

The UI, CLI, and agent use the same versioned command manifest. Commands are validated before the daemon executes them. An agent can read pane output, send input, split a pane, set its status, or rename a tab using the available commands. For example:

```sh
sym list
sym dump --pane pane-3
sym send --pane pane-3 "cargo test"
sym send_keys --pane pane-3 enter
sym agent.status --pane pane-3 --state working --detail "running tests"
```

The IDs are examples; obtain current IDs with `sym list`. The agent does not get a separate hidden control channel or host-wide shell access from the integration. Shell commands still run with the operating-system permissions of the user who launched Symbiote.

## Hook configuration

The repository includes example hook settings for Claude Code and Gemini CLI in `hooks/`. The `sym-agent-hook.sh` script maps the agents' lifecycle events to `agent.status`; it does not change the agents' own approval or permission settings.

For a manual integration, keep the `sym` executable available on the agent's `PATH` and call `sym agent.status` with the pane and state you want to report. See the [hook guide](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/README.md) for event mappings and examples.

## MCP and generated skill

Run `sym mcp` to start the stdio JSON-RPC MCP server. Run `sym skill` to print the generated Markdown reference for agents. The command list comes from the same manifest as the UI and CLI, so those entry points stay aligned.
