#!/usr/bin/env bash
# Smoke test for hooks/sym-agent-hook.sh using a temporary Unix socket and mock `sym`.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HOOK="${SCRIPT_DIR}/sym-agent-hook.sh"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/sym-hook-smoke.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

LOG_FILE="${TMP_DIR}/sym_calls.log"
MOCK_SYM="${TMP_DIR}/sym"
SOCK_PATH="${TMP_DIR}/symd.sock"

cat >"$MOCK_SYM" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "${MOCK_SYM_LOG:?}"
EOF
chmod +x "$MOCK_SYM"

SOCK_PID=""
cleanup() {
  if [ -n "$SOCK_PID" ]; then
    kill "$SOCK_PID" 2>/dev/null || true
    wait "$SOCK_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

# Create a real Unix domain socket so `-S "$SOCK_PATH"` succeeds.
python3 - "$SOCK_PATH" <<'PY' &
import socket, sys, time
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.bind(sys.argv[1])
s.listen(4)
time.sleep(10)
PY
SOCK_PID=$!

for _ in $(seq 1 50); do
  [ -S "$SOCK_PATH" ] && break
  sleep 0.05
done
[ -S "$SOCK_PATH" ]

# 1. Outside Symbiote (no env vars, no explicit flags): must no-op cleanly.
env -u SYMBIOTE_PANE_ID -u SYMBIOTE_SOCKET -u TERM_PROGRAM \
  SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
  "$HOOK" --state working --detail "ignored" </dev/null
if [ -s "$LOG_FILE" ]; then
  echo "FAIL: expected no-op outside Symbiote, got: $(cat "$LOG_FILE")" >&2
  exit 1
fi

# 2. Claude Code PreToolUse JSON payload with SYMBIOTE_PANE_ID + SYMBIOTE_SOCKET.
printf '%s' '{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"cargo test -p sym-cli"}}' \
  | SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
    SYMBIOTE_SOCKET="$SOCK_PATH" SYMBIOTE_PANE_ID="pane-7" \
    "$HOOK"

# 3. Gemini CLI Notification JSON payload (focused pane fallback when SYMBIOTE_PANE_ID unset).
printf '%s' '{"hook_event_name":"Notification","message":"Approve editing Cargo.toml?"}' \
  | env -u SYMBIOTE_PANE_ID \
    SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
    SYMBIOTE_SOCKET="$SOCK_PATH" TERM_PROGRAM="Symbiote" \
    "$HOOK"

# 4. Stop payload -> done.
printf '%s' '{"hook_event_name":"Stop"}' \
  | SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
    SYMBIOTE_SOCKET="$SOCK_PATH" SYMBIOTE_PANE_ID="pane-7" \
    "$HOOK"

# 5. PostToolUseFailure payload -> failed.
printf '%s' '{"hook_event_name":"PostToolUseFailure","tool_name":"Bash","error":"exit status 1"}' \
  | SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
    SYMBIOTE_SOCKET="$SOCK_PATH" SYMBIOTE_PANE_ID="pane-7" \
    "$HOOK"

# 6. Explicit CLI flags.
SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
  "$HOOK" --socket "$SOCK_PATH" --pane pane-3 --state idle --detail "ready" </dev/null

# Verify recorded invocations.
grep -F -- "--socket ${SOCK_PATH} agent.status --pane pane-7 --state working --detail Bash: cargo test -p sym-cli" "$LOG_FILE" >/dev/null
grep -F -- "--socket ${SOCK_PATH} agent.status --pane  --state needs-input --detail Approve editing Cargo.toml?" "$LOG_FILE" >/dev/null
grep -F -- "--socket ${SOCK_PATH} agent.status --pane pane-7 --state done --detail finished" "$LOG_FILE" >/dev/null
grep -F -- "--socket ${SOCK_PATH} agent.status --pane pane-7 --state failed --detail Bash: exit status 1" "$LOG_FILE" >/dev/null
grep -F -- "--socket ${SOCK_PATH} agent.status --pane pane-3 --state idle --detail ready" "$LOG_FILE" >/dev/null

# 7. Missing socket must exit 0 cleanly.
SYM_BIN="$MOCK_SYM" MOCK_SYM_LOG="$LOG_FILE" \
  "$HOOK" --socket "${TMP_DIR}/missing.sock" --state working </dev/null

echo "hook_smoke: all checks passed"
cat "$LOG_FILE"
