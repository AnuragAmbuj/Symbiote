# Symbiote Agent Hooks

`sym-agent-hook.sh` connects coding agents running inside Symbiote panes (Claude Code, Gemini CLI, OpenCode, or custom wrappers) to Symbiote's sidebar attention model via `sym agent.status`.

## How it works

1. **Zero interference outside Symbiote**: If the hook runs outside a Symbiote pane (neither `$SYMBIOTE_PANE_ID`, `$SYMBIOTE_SOCKET`, nor `TERM_PROGRAM=Symbiote` is set, and `--socket`/`--pane` are not passed), or if the daemon socket does not exist, `sym-agent-hook.sh` exits `0` immediately.
2. **Pane targeting**: Uses `$SYMBIOTE_PANE_ID` (or `--pane <id>`) when set, and passes `--pane ""` otherwise so `symd` updates the focused pane.
3. **Payload parsing**: Reads Claude Code / Gemini CLI hook JSON from `stdin` (using `jq` when available, falling back to `python3`), extracts the event, tool name, and command/file/message summary (truncated to 60 characters), and maps it to `agent.status`:
   - `PreToolUse` / `BeforeTool` / `BeforeModel` / `BeforeAgent` / `UserPromptSubmit` -> `working`
   - `PostToolUse` / `AfterTool` / `AfterModel` -> `working` (or `failed` on tool error)
   - `PostToolUseFailure` -> `failed`
   - `Notification` / `PermissionRequest` -> `needs-input`
   - `Stop` / `AfterAgent` / `SubagentStop` -> `done` (or `failed` if `error` is present)
   - `SessionStart` / `SessionEnd` -> `idle`
4. **OpenCode adapter**: `opencode-plugin.js` runs inside OpenCode and calls `sym-agent-hook.sh` with an explicit `--state`/`--detail`, so no JSON parsing is involved:
   - tool start / tool completion -> `working` (`failed` when the tool reports an error)
   - user message submitted -> `working` (`thinking`)
   - `permission.asked` / `permission.updated` / `permission.ask` -> `needs-input`
   - `session.idle` or `session.status` `idle` -> `done`
   - `session.error` -> `failed`
   - `session.created` -> `idle`

## Installation

1. Ensure `sym` is built and on your `PATH` (for example `cargo install --path crates/sym-cli`):
   ```sh
   cargo build --release -p sym-cli
   ```
2. Copy or merge the hook block into your agent's settings, replacing `/path/to/Symbiote` with your local checkout path:
   - **Claude Code**: merge [claude-code-settings.example.json](./claude-code-settings.example.json) into `~/.claude/settings.json` (or `.claude/settings.json`).
   - **Gemini CLI**: merge [gemini-cli-settings.example.json](./gemini-cli-settings.example.json) into `~/.gemini/settings.json` (or `.gemini/settings.json`).
   - **OpenCode**: copy [opencode-plugin.js](./opencode-plugin.js) to `~/.config/opencode/plugins/symbiote.js` (or `./.opencode/plugins/symbiote.js` for one project). OpenCode loads `.js` and `.ts` files from those directories automatically, so no `opencode.json` change is needed. **Connect Detected Agents** installs the same file. The adapter supports OpenCode 1.18.29+ (object plugin entrypoint) and OpenCode 2.

OpenCode's MCP configuration differs between versions. Add `sym mcp` manually with `"mcp": { "symbiote": { "type": "local", "command": ["/absolute/path/to/sym", "mcp"], "enabled": true } }` in `opencode.json` (OpenCode 1), or under `"mcp": { "servers": { "symbiote": { ... } } }` (OpenCode 2).

The OpenCode adapter reads pane and socket from `SYMBIOTE_PANE_ID` and `SYMBIOTE_SOCKET` in the OpenCode process environment. If OpenCode runs outside the pane (for example from a desktop launcher), set those variables in the environment that starts OpenCode, or load the plugin through a `plugins` entry and pass options (`pane`, `socket`, `hookScript`):

```jsonc
{
  "plugins": [
    { "package": "./path/to/plugin-directory", "options": { "pane": "pane-3" } },
  ],
}
```

`SYMBIOTE_HOOK_SCRIPT` overrides the hook path; it defaults to `~/.symbiote/hooks/sym-agent-hook.sh`.

## Manual launches and process detection

A hook cannot report before the agent has loaded its integration. When you type an agent command into a pane by hand, `symd` watches the descendants of the pane shell and recognizes `claude`, `opencode`, `agy`/`antigravity`, `gemini`, `codex`, and `cursor-agent`/`cursor`. The pane shows **Working** with a `<name> running` detail, and detection clears only the state it set when the process exits. A real hook report always takes precedence.

On startup, Symbiote also refreshes its installed hook script, skill files, and the generated `~/.config/opencode/plugins/symbiote.js` copy when setup has already completed. That keeps an old plugin from silently missing new event mappings after an app update.

## Manual / Wrapper Usage

You can also call `sym-agent-hook.sh` directly in scripts:

```sh
./hooks/sym-agent-hook.sh --state working --detail "running tests"
./hooks/sym-agent-hook.sh --state needs-input --detail "approve migration?"
./hooks/sym-agent-hook.sh --state done --detail "all checks passed"
```

## Smoke Testing

Run the included smoke test (no running daemon required):

```sh
./hooks/hook_smoke.sh
```
