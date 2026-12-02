# Symbiote Agent Hooks

`sym-agent-hook.sh` connects coding agents running inside Symbiote panes (Claude Code, Gemini CLI, or custom wrappers) to Symbiote's sidebar attention model via `sym agent.status`.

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

## Installation

1. Ensure `sym` is built and on your `PATH` (for example `cargo install --path crates/sym-cli`):
   ```sh
   cargo build --release -p sym-cli
   ```
2. Copy or merge the hook block into your agent's settings, replacing `/path/to/Symbiote` with your local checkout path:
   - **Claude Code**: merge [claude-code-settings.example.json](./claude-code-settings.example.json) into `~/.claude/settings.json` (or `.claude/settings.json`).
   - **Gemini CLI**: merge [gemini-cli-settings.example.json](./gemini-cli-settings.example.json) into `~/.gemini/settings.json` (or `.gemini/settings.json`).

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
