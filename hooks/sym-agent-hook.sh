#!/usr/bin/env bash
# Unified Symbiote agent status hook for coding agents (Claude Code, Gemini CLI,
# or custom scripts) running inside Symbiote panes.
#
# Reads either:
#   - Hook JSON payload on stdin (Claude Code / Gemini CLI format), or
#   - Explicit flags: --state <state> [--detail <text>] [--pane <id>] [--socket <path>] [--event <name>]
#
# Gracefully no-ops (exits 0) when executed outside Symbiote or when `sym` / the
# daemon socket is unavailable so hooks never break normal shell sessions.

set -u

STATE_ARG=""
DETAIL_ARG=""
TITLE_ARG=""
PANE_ARG="${SYMBIOTE_PANE_ID:-}"
SOCKET_ARG=""
EVENT_ARG=""
EXPLICIT_TARGET=0

usage() {
  cat <<'EOF'
Usage: sym-agent-hook.sh [OPTIONS]

Report coding agent status to the Symbiote daemon (`agent.status`).
Reads hook JSON from stdin when piped (Claude Code / Gemini CLI payloads).

Options:
  --state <state>    idle | working | waiting | needs-input | done | failed
  --detail <text>    Short detail shown next to the state (<= 60 chars)
  --event <name>     Hook event name (PreToolUse, PostToolUse, Notification, Stop, ...)
  --pane <pane-id>   Target pane id (defaults to $SYMBIOTE_PANE_ID, or focused pane)
  --socket <path>    Symbiote daemon socket path (defaults to $SYMBIOTE_SOCKET)
  -h, --help         Show this help
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --state)
      STATE_ARG="${2:-}"
      shift 2
      ;;
    --state=*)
      STATE_ARG="${1#--state=}"
      shift
      ;;
    --detail)
      DETAIL_ARG="${2:-}"
      shift 2
      ;;
    --detail=*)
      DETAIL_ARG="${1#--detail=}"
      shift
      ;;
    --title)
      TITLE_ARG="${2:-}"
      shift 2
      ;;
    --title=*)
      TITLE_ARG="${1#--title=}"
      shift
      ;;
    --event)
      EVENT_ARG="${2:-}"
      shift 2
      ;;
    --event=*)
      EVENT_ARG="${1#--event=}"
      shift
      ;;
    --pane)
      PANE_ARG="${2:-}"
      EXPLICIT_TARGET=1
      shift 2
      ;;
    --pane=*)
      PANE_ARG="${1#--pane=}"
      EXPLICIT_TARGET=1
      shift
      ;;
    --socket)
      SOCKET_ARG="${2:-}"
      EXPLICIT_TARGET=1
      shift 2
      ;;
    --socket=*)
      SOCKET_ARG="${1#--socket=}"
      EXPLICIT_TARGET=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      shift
      ;;
  esac
done

# Resolve daemon socket path following sym-protocol's `default_socket_path`.
resolve_socket() {
  if [ -n "$SOCKET_ARG" ]; then
    printf '%s\n' "$SOCKET_ARG"
  elif [ -n "${SYMBIOTE_SOCKET:-}" ]; then
    printf '%s\n' "$SYMBIOTE_SOCKET"
  elif [ -n "${XDG_RUNTIME_DIR:-}" ]; then
    printf '%s\n' "${XDG_RUNTIME_DIR}/symbiote/symd.sock"
  else
    printf '%s\n' "${HOME:-.}/.symbiote/symd.sock"
  fi
}

# Only talk to Symbiote when we're actually inside a Symbiote pane or explicitly targeted.
in_symbiote() {
  if [ "$EXPLICIT_TARGET" -eq 1 ]; then
    return 0
  fi
  if [ -n "${SYMBIOTE_PANE_ID:-}" ] || [ -n "${SYMBIOTE_SOCKET:-}" ]; then
    return 0
  fi
  if [ "${TERM_PROGRAM:-}" = "Symbiote" ]; then
    return 0
  fi
  return 1
}

if ! in_symbiote; then
  exit 0
fi

SOCKET_PATH="$(resolve_socket)"
if [ ! -S "$SOCKET_PATH" ]; then
  exit 0
fi

find_sym() {
  if [ -n "${SYM_BIN:-}" ] && [ -x "${SYM_BIN}" ]; then
    printf '%s\n' "$SYM_BIN"
    return 0
  fi
  local script_dir repo_root candidate saved_bin
  script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  if [ -f "${script_dir}/sym-bin" ]; then
    saved_bin="$(head -n 1 "${script_dir}/sym-bin" 2>/dev/null || true)"
    if [ -n "$saved_bin" ] && [ -x "$saved_bin" ]; then
      printf '%s\n' "$saved_bin"
      return 0
    fi
  fi
  if command -v sym >/dev/null 2>&1; then
    command -v sym
    return 0
  fi
  repo_root="$(cd "${script_dir}/.." && pwd)"
  for candidate in \
    "${HOME:-}/.local/bin/sym" \
    "${HOME:-}/.cargo/bin/sym" \
    "/usr/local/bin/sym" \
    "/opt/homebrew/bin/sym" \
    "/Applications/Symbiote.app/Contents/MacOS/sym" \
    "${repo_root}/target/debug/sym" \
    "${repo_root}/target/release/sym"
  do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

SYM_CMD="$(find_sym)" || exit 0

STDIN_PAYLOAD=""
if [ ! -t 0 ]; then
  STDIN_PAYLOAD="$(cat 2>/dev/null || true)"
fi

truncate_detail() {
  local raw="${1:-}"
  # Collapse newlines/tabs/repeated whitespace into single spaces.
  raw="$(printf '%s' "$raw" | tr '\r\n\t' '   ' | sed -E 's/[[:space:]]+/ /g; s/^ //; s/ $//')"
  if [ "${#raw}" -gt 60 ]; then
    printf '%s...\n' "${raw:0:57}"
  else
    printf '%s\n' "$raw"
  fi
}

# Parse stdin JSON into `PARSED_EVENT`, `PARSED_TOOL`, `PARSED_DETAIL`, `PARSED_ERROR`
# using jq if available, otherwise python3.
PARSED_EVENT="$EVENT_ARG"
PARSED_TOOL=""
PARSED_DETAIL=""
PARSED_ERROR=""
PARSED_SOURCE=""
PARSED_TITLE=""

parse_json_with_jq() {
  local payload="$1"
  local ev tool cmd file path pattern query msg reason err src title
  ev="$(printf '%s' "$payload" | jq -r '.hook_event_name // .event // empty' 2>/dev/null || true)"
  tool="$(printf '%s' "$payload" | jq -r '.tool_name // .tool // empty' 2>/dev/null || true)"
  cmd="$(printf '%s' "$payload" | jq -r '.tool_input.command // .input.command // empty' 2>/dev/null || true)"
  file="$(printf '%s' "$payload" | jq -r '.tool_input.file_path // .tool_input.path // .input.file_path // .input.path // empty' 2>/dev/null || true)"
  pattern="$(printf '%s' "$payload" | jq -r '.tool_input.pattern // .tool_input.query // empty' 2>/dev/null || true)"
  msg="$(printf '%s' "$payload" | jq -r '.message // .title // .notification_type // empty' 2>/dev/null || true)"
  reason="$(printf '%s' "$payload" | jq -r '.reason // empty' 2>/dev/null || true)"
  src="$(printf '%s' "$payload" | jq -r '.source // empty' 2>/dev/null || true)"
  title="$(printf '%s' "$payload" | jq -r '.session_title // .task_title // .title // .prompt // empty' 2>/dev/null || true)"
  err="$(printf '%s' "$payload" | jq -r 'if (.error // null) != null then (.error | tostring) elif (.tool_response.is_error // false) == true then "tool error" else empty end' 2>/dev/null || true)"

  if [ -n "$ev" ] && [ -z "$PARSED_EVENT" ]; then
    PARSED_EVENT="$ev"
  fi
  PARSED_TOOL="$tool"
  PARSED_ERROR="$err"
  PARSED_SOURCE="$src"
  PARSED_TITLE="$title"

  if [ -n "$cmd" ]; then
    PARSED_DETAIL="${tool:+${tool}: }${cmd}"
  elif [ -n "$file" ]; then
    PARSED_DETAIL="${tool:+${tool}: }$(basename "$file")"
  elif [ -n "$pattern" ]; then
    PARSED_DETAIL="${tool:+${tool}: }${pattern}"
  elif [ -n "$msg" ]; then
    PARSED_DETAIL="$msg"
  elif [ -n "$reason" ]; then
    PARSED_DETAIL="$reason"
  fi
}

parse_json_with_python() {
  local payload="$1"
  local result
  result="$(printf '%s' "$payload" | python3 -c '
import json, os, sys
try:
    data = json.load(sys.stdin)
except Exception:
    sys.exit(0)
if not isinstance(data, dict):
    sys.exit(0)
ev = str(data.get("hook_event_name") or data.get("event") or "")
tool = str(data.get("tool_name") or data.get("tool") or "")
ti = data.get("tool_input") or data.get("input") or {}
if not isinstance(ti, dict):
    ti = {}
cmd = str(ti.get("command") or "")
fp = str(ti.get("file_path") or ti.get("path") or "")
pat = str(ti.get("pattern") or ti.get("query") or "")
msg = str(data.get("message") or data.get("title") or data.get("notification_type") or "")
reason = str(data.get("reason") or "")
src = str(data.get("source") or "")
title = str(data.get("session_title") or data.get("task_title") or data.get("title") or data.get("prompt") or "")
tr = data.get("tool_response") or {}
err = ""
if data.get("error"):
    err = str(data.get("error"))
elif isinstance(tr, dict) and tr.get("is_error"):
    err = "tool error"

detail = ""
prefix = f"{tool}: " if tool else ""
if cmd:
    detail = prefix + cmd
elif fp:
    detail = prefix + os.path.basename(fp)
elif pat:
    detail = prefix + pat
elif msg:
    detail = msg
elif reason:
    detail = reason

for line in (ev, tool, detail, err, src, title):
    print(line.replace("\n", " ").replace("\r", " "))
' 2>/dev/null || true)"

  if [ -n "$result" ]; then
    local line1 line2 line3 line4 line5 line6
    line1="$(printf '%s\n' "$result" | sed -n '1p')"
    line2="$(printf '%s\n' "$result" | sed -n '2p')"
    line3="$(printf '%s\n' "$result" | sed -n '3p')"
    line4="$(printf '%s\n' "$result" | sed -n '4p')"
    line5="$(printf '%s\n' "$result" | sed -n '5p')"
    line6="$(printf '%s\n' "$result" | sed -n '6p')"
    if [ -n "$line1" ] && [ -z "$PARSED_EVENT" ]; then
      PARSED_EVENT="$line1"
    fi
    PARSED_TOOL="$line2"
    PARSED_DETAIL="$line3"
    PARSED_ERROR="$line4"
    PARSED_SOURCE="$line5"
    PARSED_TITLE="$line6"
  fi
}

if [ -n "$STDIN_PAYLOAD" ]; then
  if command -v jq >/dev/null 2>&1; then
    parse_json_with_jq "$STDIN_PAYLOAD"
  elif command -v python3 >/dev/null 2>&1; then
    parse_json_with_python "$STDIN_PAYLOAD"
  fi
fi

# Determine final state and detail.
FINAL_STATE="$STATE_ARG"
FINAL_DETAIL="$DETAIL_ARG"

if [ -z "$FINAL_STATE" ]; then
  case "$PARSED_EVENT" in
    PreToolUse|BeforeTool|BeforeModel|BeforeAgent|UserPromptSubmit|SubagentStart|Resuming)
      FINAL_STATE="working"
      if [ -z "$FINAL_DETAIL" ]; then
        if [ -n "$PARSED_DETAIL" ]; then
          FINAL_DETAIL="$PARSED_DETAIL"
        elif [ -n "$PARSED_TOOL" ]; then
          FINAL_DETAIL="$PARSED_TOOL"
        elif [ "$PARSED_EVENT" = "Resuming" ]; then
          FINAL_DETAIL="resuming"
        elif [ "$PARSED_EVENT" = "SubagentStart" ]; then
          FINAL_DETAIL="running subagent"
        elif [ "$PARSED_EVENT" = "UserPromptSubmit" ]; then
          FINAL_DETAIL="thinking"
        fi
      fi
      ;;
    PreCompact)
      FINAL_STATE="working"
      FINAL_DETAIL="${FINAL_DETAIL:-compacting context}"
      ;;
    PostCompact)
      FINAL_STATE="idle"
      FINAL_DETAIL="${FINAL_DETAIL:-compacted}"
      ;;
    Resumed|SessionResume)
      FINAL_STATE="idle"
      FINAL_DETAIL="${FINAL_DETAIL:-resumed}"
      ;;
    TaskCompleted)
      FINAL_STATE="done"
      FINAL_DETAIL="${FINAL_DETAIL:-${PARSED_DETAIL:-task completed}}"
      ;;
    PostToolUse|AfterTool|AfterModel)
      if [ -n "$PARSED_ERROR" ]; then
        FINAL_STATE="failed"
        FINAL_DETAIL="${FINAL_DETAIL:-${PARSED_TOOL:+${PARSED_TOOL}: }${PARSED_ERROR}}"
      else
        FINAL_STATE="working"
        FINAL_DETAIL="${FINAL_DETAIL:-${PARSED_TOOL:+ran ${PARSED_TOOL}}}"
      fi
      ;;
    PostToolUseFailure)
      FINAL_STATE="failed"
      if [ -z "$FINAL_DETAIL" ]; then
        if [ -n "$PARSED_ERROR" ]; then
          FINAL_DETAIL="${PARSED_TOOL:+${PARSED_TOOL}: }${PARSED_ERROR}"
        elif [ -n "$PARSED_TOOL" ]; then
          FINAL_DETAIL="${PARSED_TOOL} failed"
        else
          FINAL_DETAIL="tool failed"
        fi
      fi
      ;;
    Notification|PermissionRequest)
      FINAL_STATE="needs-input"
      FINAL_DETAIL="${FINAL_DETAIL:-${PARSED_DETAIL:-needs attention}}"
      ;;
    Stop|AfterAgent|SubagentStop)
      if [ -n "$PARSED_ERROR" ]; then
        FINAL_STATE="failed"
        FINAL_DETAIL="${FINAL_DETAIL:-$PARSED_ERROR}"
      else
        FINAL_STATE="done"
        FINAL_DETAIL="${FINAL_DETAIL:-finished}"
      fi
      ;;
    SessionStart)
      FINAL_STATE="idle"
      if [ -z "$FINAL_DETAIL" ]; then
        if [ "$PARSED_SOURCE" = "resume" ]; then
          FINAL_DETAIL="resumed"
        else
          FINAL_DETAIL="ready"
        fi
      fi
      ;;
    SessionEnd)
      FINAL_STATE="idle"
      FINAL_DETAIL="${FINAL_DETAIL:-}"
      ;;
    *)
      # No recognized event and no explicit --state: nothing to report.
      exit 0
      ;;
  esac
fi

FINAL_DETAIL="$(truncate_detail "$FINAL_DETAIL")"
FINAL_TITLE="$(truncate_detail "${TITLE_ARG:-$PARSED_TITLE}")"

# Report to symd; never propagate connection/protocol failures back to the agent.
if [ -n "$FINAL_TITLE" ]; then
  "$SYM_CMD" \
    --socket "$SOCKET_PATH" \
    agent.status \
    --pane "$PANE_ARG" \
    --state "$FINAL_STATE" \
    --detail "$FINAL_DETAIL" \
    --title "$FINAL_TITLE" >/dev/null 2>&1 || true
else
  "$SYM_CMD" \
    --socket "$SOCKET_PATH" \
    agent.status \
    --pane "$PANE_ARG" \
    --state "$FINAL_STATE" \
    --detail "$FINAL_DETAIL" >/dev/null 2>&1 || true
fi

# On SessionStart inside Symbiote, print the installed symbiote-terminal skill
# so agents like Claude Code automatically load it into the session context.
if [ "$PARSED_EVENT" = "SessionStart" ]; then
  for skill_candidate in \
    "${HOME:-.}/.claude/skills/symbiote-terminal/SKILL.md" \
    "${HOME:-.}/.gemini/skills/symbiote-terminal/SKILL.md" \
    "${HOME:-.}/.agents/skills/symbiote-terminal/SKILL.md"; do
    if [ -r "$skill_candidate" ]; then
      cat "$skill_candidate"
      break
    fi
  done
fi

exit 0
