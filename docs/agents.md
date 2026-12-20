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
| OpenCode | Lifecycle hooks, generated skill |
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

## Agents launched by hand

Hooks only report after an agent has loaded its integration. If you type `claude`, `opencode`, `agy`, `gemini`, `codex`, or `cursor-agent` directly into a pane, Symbiote's daemon also watches the processes below each pane shell. A detected agent shows as **Working** with a `<name> running` detail, so the sidebar and pane header stay useful immediately.

An explicit hook report always wins over process detection. Detection only fills in a pane that has not reported anything, and it clears only the state it set itself when the process exits. Remote panes see the local `ssh` process, not the remote agent, so agents on remote boxes still need the hook installed on the server.

## Lifecycle hooks

The shared `sym-agent-hook.sh` translates supported lifecycle events into `agent.status` updates. For example, tool activity maps to `working`, permission prompts to `needs-input`, and session completion to `done` or `failed`. Outside Symbiote, or when its daemon is unavailable, the hook exits successfully without interrupting the agent.

OpenCode uses the [`opencode-plugin.js`](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/opencode-plugin.js) adapter instead of hook settings. The one-click setup copies it to `~/.config/opencode/plugins/symbiote.js`, where OpenCode loads it automatically; the copy for a single project is `.opencode/plugins/symbiote.js`. The adapter supports OpenCode 1.18.29+ and OpenCode 2, reports tool activity, permission prompts, idle sessions, and session errors, and accepts `pane`, `socket`, and `hookScript` plugin options when OpenCode does not inherit `SYMBIOTE_PANE_ID` or `SYMBIOTE_SOCKET`. Add `sym mcp` as an OpenCode MCP server separately, because the MCP shape differs between OpenCode 1 (`mcp.<name>`) and OpenCode 2 (`mcp.servers.<name>`).

The source repository contains [Claude Code example settings](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/claude-code-settings.example.json), [Gemini CLI example settings](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/gemini-cli-settings.example.json), and a more detailed [hook guide](https://github.com/AnuragAmbuj/Symbiote/blob/mainline/hooks/README.md). If configuring manually, replace the example checkout path and ensure the hook script is executable.

## Generated skill

Run `sym skill` to print a Markdown skill generated from the same manifest as the CLI and MCP tools. The in-app setup installs it at `~/.agents/skills/symbiote-terminal/SKILL.md`.

## Agent Action Policy & Approval Gates

Because every agent action flows through `manifest/v1`, Symbiote can enforce human-in-the-loop approval at the protocol layer uniformly across all coding agents:

```sh
sym approval.policy --enabled true
sym approval.list
sym approval.approve --id apr-1
sym approval.deny --id apr-1
```

When enabled, destructive `pane.send` commands (such as `rm -rf`, `git push --force`, `git reset --hard`, or `drop table`), `pane.close`, and `box.connect` queue into the Attention Inbox for one-click **Approve** / **Deny** before executing. Read commands (`list`, `pane.dump`, `pane.search`) are never blocked. Policy gating defaults to `false` so existing workflows remain uninterrupted until opted in.

## Cross-agent orchestration, worktrees, and handoff

Spawn isolated Git worktree spaces, launch agents in parallel panes, arrange them cleanly, and pass structured output between panes:

```sh
sym space.new --name feat-auth --worktree feat/auth
sym pane.split --dir right --cmd "claude" --remain_on_exit true
sym tab.layout --preset main-left
sym pane.handoff --from pane-1 --to pane-2 --lines 60 --prefix "Review these test failures:"
```

Use named buffers (`sym buffer.set`, `buffer.get`, `buffer.list`, `buffer.paste`, `buffer.delete`) to share diffs or stack traces between humans and agents without overwriting the OS clipboard.

## Lifecycle hooks and client audit

Register automated shell triggers for daemon events (`on-pane-exited`, `on-agent-needs-input`, `on-pane-activity`) and audit attached subscribers:

```sh
sym hook.add --event on-agent-needs-input --command 'notify-send "Symbiote" "Pane $SYMBIOTE_PANE_ID needs input"'
sym hook.list
sym client.list
sym client.detach --id sub-2
```

## Troubleshooting integration

1. Confirm the agent runs as the same user as `symd`.
2. Check that `sym` is on that process's `PATH` or use an absolute executable path.
3. Run `sym list` from the agent's environment and confirm it can reach the daemon.
4. Check `SYMBIOTE_SOCKET` and `XDG_RUNTIME_DIR` if the process uses a non-default socket.
5. Inspect the merged agent config and verify that the lifecycle hook or MCP server is enabled by that agent.

For a remote workspace, run the agent and its `sym`/MCP integration on the
server with `SYMBIOTE_SOCKET` set to that server's `symd` socket. The local GUI
can connect to that same daemon through a saved remote profile (see
[Remote daemon]({{ '/remote-daemon/' | relative_url }})); do not set the
forwarding variables on the server, where the socket is already directly
reachable. Both clients then share the same workspace, but shell commands run
with the remote account's permissions.

`sym remote setup --with-agent` provisions the server side for you when it
installs the daemon:

```sh
sym remote setup --host build.example.com --with-agent
```

It uploads the `sym` CLI and writes:

- `~/.symbiote/agent-env.sh` — `export SYMBIOTE_SOCKET='<server socket>'`.
- `~/.symbiote/agent-mcp.json` — an MCP entry that runs the installed `sym mcp`
  with that socket in its environment. Merge it into your agent's config.
- `~/.symbiote/hooks/sym-agent-hook.sh` — the shared lifecycle hook, executable.
- `~/.agents/skills/symbiote-terminal/SKILL.md` — the generated skill.

The command prints the four paths when it finishes. It never overwrites an
unknown agent configuration file on the server; merge the MCP entry manually.

See the [security model]({{ '/security/' | relative_url }}) before connecting an untrusted agent: command validation does not sandbox shell input.
