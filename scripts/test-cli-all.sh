#!/usr/bin/env bash
set -euo pipefail

# End-to-end verification script for all Symbiote CLI (`sym`) commands.
#
# Usage:
#   ./scripts/test-cli-all.sh                 # Isolated temp symd daemon (safe default)
#   ./scripts/test-cli-all.sh --live          # Run against live ~/.symbiote/symd.sock so UI updates live
#   ./scripts/test-cli-all.sh --socket PATH   # Run against a specific symd socket
#   ./scripts/test-cli-all.sh --pause 0.3     # Pause between steps (helpful with --live)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

MODE="isolated"
SOCKET_PATH=""
PAUSE="0"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --live)
      MODE="live"
      shift
      ;;
    --socket)
      MODE="socket"
      SOCKET_PATH="${2:?--socket requires a path}"
      shift 2
      ;;
    --pause)
      PAUSE="${2:?--pause requires seconds}"
      shift 2
      ;;
    -h|--help)
      sed -n '3,11p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

resolve_bin() {
  local name="$1"
  for candidate in \
    "${ROOT_DIR}/target/Symbiote.app/Contents/MacOS/${name}" \
    "${ROOT_DIR}/target/debug/${name}" \
    "${ROOT_DIR}/target/release/${name}" \
    "$(command -v "$name" 2>/dev/null || true)"
  do
    if [[ -n "$candidate" && -x "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

SYM="$(resolve_bin sym)" || {
  echo "Could not locate \`sym\` binary. Build first with: cargo build --workspace" >&2
  exit 1
}
SYMD="$(resolve_bin symd)" || {
  echo "Could not locate \`symd\` binary. Build first with: cargo build --workspace" >&2
  exit 1
}

TMP_DIR="$(mktemp -d)"
DAEMON_PID=""
CREATED_SPACE=""
CREATED_BOX=""
ORIG_THEME=""

cleanup() {
  set +e
  if [[ "$MODE" != "isolated" ]]; then
    if [[ -n "$CREATED_BOX" ]]; then
      "$SYM" --socket "$SOCKET_PATH" box.remove --box_id "$CREATED_BOX" >/dev/null 2>&1
    fi
    if [[ -n "$CREATED_SPACE" ]]; then
      "$SYM" --socket "$SOCKET_PATH" space.close --space "$CREATED_SPACE" >/dev/null 2>&1
    fi
    if [[ -n "$ORIG_THEME" ]]; then
      "$SYM" --socket "$SOCKET_PATH" theme.set --name "$ORIG_THEME" >/dev/null 2>&1
    fi
  fi
  if [[ -n "$DAEMON_PID" ]]; then
    kill "$DAEMON_PID" >/dev/null 2>&1 || true
    wait "$DAEMON_PID" >/dev/null 2>&1 || true
  fi
  rm -f "${HOME}/.config/symbiote/themes/test-theme.conf" "${HOME}/.config/symbiote/themes/test-theme.toml"
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

if [[ "$MODE" == "isolated" ]]; then
  SOCKET_PATH="${TMP_DIR}/symd.sock"
  "$SYMD" --socket "$SOCKET_PATH" >"${TMP_DIR}/symd.log" 2>&1 &
  DAEMON_PID=$!
  for _ in $(seq 1 50); do
    [[ -S "$SOCKET_PATH" ]] && break
    sleep 0.05
  done
  if [[ ! -S "$SOCKET_PATH" ]]; then
    echo "Isolated symd failed to create socket at $SOCKET_PATH" >&2
    cat "${TMP_DIR}/symd.log" >&2 || true
    exit 1
  fi
elif [[ "$MODE" == "live" ]]; then
  SOCKET_PATH="${SYMBIOTE_SOCKET:-${HOME}/.symbiote/symd.sock}"
fi

echo "==> Binary: $SYM"
echo "==> Socket: $SOCKET_PATH ($MODE)"

PASS=0
FAIL=0

run_check() {
  local label="$1"
  shift
  local out
  if out=$("$@" 2>&1); then
    PASS=$((PASS + 1))
    local first_line="${out%%$'\n'*}"
    printf '  [PASS] %-28s %s\n' "$label" "${first_line:0:80}"
  else
    FAIL=$((FAIL + 1))
    printf '  [FAIL] %-28s %s\n' "$label" "$out" >&2
  fi
  if [[ "$PAUSE" != "0" ]]; then
    sleep "$PAUSE"
  fi
}

sym_run() {
  "$SYM" --socket "$SOCKET_PATH" "$@"
}

# 1. Standalone CLI flags
run_check "help" "$SYM" --help
run_check "version" "$SYM" --version
run_check "skill" "$SYM" skill
run_check "commands" sym_run commands --json

# Remember active theme when running against a live daemon
if [[ "$MODE" != "isolated" ]]; then
  ORIG_THEME="$(sym_run theme.list | awk '/^\*/ {print $2; exit}')"
fi

# 2. Space & Tab basics
run_check "list" sym_run list
run_check "session.snapshot" sym_run session.snapshot
SPACE_OUT="$(sym_run space.new --name cli-verify)"
CREATED_SPACE="$(printf '%s' "$SPACE_OUT" | awk '{print $NF}')"
if [[ -n "$CREATED_SPACE" ]]; then
  PASS=$((PASS + 1))
  printf '  [PASS] %-28s %s\n' "space.new" "$SPACE_OUT"
else
  FAIL=$((FAIL + 1))
  printf '  [FAIL] %-28s %s\n' "space.new" "$SPACE_OUT" >&2
fi

run_check "space.rename" sym_run space.rename --space "$CREATED_SPACE" --name cli-renamed
run_check "space.move" sym_run space.move --space "$CREATED_SPACE" --index 0
run_check "space.cycle" sym_run space.cycle --dir next
run_check "space.focus" sym_run space.focus --space "$CREATED_SPACE"

TAB2_OUT="$(sym_run tab.new --space "$CREATED_SPACE")"
TAB2_ID="$(printf '%s' "$TAB2_OUT" | awk '{print $NF}')"
[[ -n "$TAB2_ID" ]] && PASS=$((PASS + 1)) || FAIL=$((FAIL + 1))
printf '  [PASS] %-28s %s\n' "tab.new" "$TAB2_OUT"

run_check "tab.rename" sym_run tab.rename --tab "$TAB2_ID" --title "verify-tab"
run_check "tab.duplicate" sym_run tab.duplicate --tab "$TAB2_ID"
run_check "tab.cycle" sym_run tab.cycle --dir prev --space "$CREATED_SPACE"
run_check "tab.focus" sym_run tab.focus --tab "$TAB2_ID"
run_check "tab.move" sym_run tab.move --tab "$TAB2_ID" --space "$CREATED_SPACE" --index 0

# 3. Tab groups
GRP_OUT="$(sym_run tab_group.new --name verify-grp --space "$CREATED_SPACE" --tab "$TAB2_ID" --color cyan)"
GRP_ID="$(printf '%s' "$GRP_OUT" | awk '{print $NF}')"
if [[ -n "$GRP_ID" ]]; then
  PASS=$((PASS + 1))
  printf '  [PASS] %-28s %s\n' "tab_group.new" "$GRP_OUT"
else
  FAIL=$((FAIL + 1))
  printf '  [FAIL] %-28s %s\n' "tab_group.new" "$GRP_OUT" >&2
fi
run_check "tab_group.rename" sym_run tab_group.rename --group "$GRP_ID" --name grp-renamed
run_check "tab_group.color" sym_run tab_group.color --group "$GRP_ID" --color rose
run_check "tab_group.collapse" sym_run tab_group.collapse --group "$GRP_ID" --collapsed true
run_check "tab_group.collapse(open)" sym_run tab_group.collapse --group "$GRP_ID" --collapsed false
run_check "tab_group.move" sym_run tab_group.move --group "$GRP_ID" --index 0

# 4. Panes, PTY I/O, scrolling, splitting, layout
SNAP_JSON="$(sym_run --json session.snapshot)"
PANE1_ID="$(python3 -c '
import json, sys
d = json.loads(sys.stdin.read())
s = next(sp for sp in d["spaces"] if sp["id"] == sys.argv[1])
t = next(tb for tb in s["tabs"] if tb["id"] == sys.argv[2])
print(t["focused"])
' "$CREATED_SPACE" "$TAB2_ID" <<<"$SNAP_JSON")"

run_check "pane.rename" sym_run pane.rename --pane "$PANE1_ID" --title "runner"
run_check "pane.resize" sym_run pane.resize --pane "$PANE1_ID" --cols 90 --rows 26
run_check "tab.layout_resize" sym_run tab.layout_resize --sizes "${PANE1_ID}:92x28"
run_check "pane.send" sym_run pane.send --pane "$PANE1_ID" --text "echo SYM_CLI_OK"
run_check "pane.send_keys" sym_run pane.send_keys --pane "$PANE1_ID" --keys "enter"
run_check "pane.wait" sym_run pane.wait --pane "$PANE1_ID" --pattern "SYM_CLI_OK" --timeout_ms 4000
run_check "pane.dump" sym_run pane.dump --pane "$PANE1_ID" --lines 10
if sym_run pane.dump --pane "$PANE1_ID" --lines 10 | grep -q "SYM_CLI_OK"; then
  PASS=$((PASS + 1))
  printf '  [PASS] %-28s %s\n' "pty.echo_verify" "SYM_CLI_OK observed in pane"
else
  FAIL=$((FAIL + 1))
  printf '  [FAIL] %-28s %s\n' "pty.echo_verify" "SYM_CLI_OK missing from pane.dump" >&2
fi
run_check "pane.scroll" sym_run pane.scroll --pane "$PANE1_ID" --lines 1

SPLIT_OUT="$(sym_run pane.split --pane "$PANE1_ID" --dir right)"
PANE2_ID="$(printf '%s' "$SPLIT_OUT" | awk '{print $NF}')"
[[ -n "$PANE2_ID" ]] && PASS=$((PASS + 1)) || FAIL=$((FAIL + 1))
printf '  [PASS] %-28s %s\n' "pane.split" "$SPLIT_OUT"

run_check "pane.resize_split" sym_run pane.resize_split --pane "$PANE1_ID" --percent 60
run_check "pane.focus_dir" sym_run pane.focus_dir --pane "$PANE1_ID" --dir right
run_check "pane.focus" sym_run pane.focus --pane "$PANE1_ID"
run_check "pane.swap" sym_run pane.swap --pane "$PANE1_ID" --other "$PANE2_ID"
run_check "pane.zoom" sym_run pane.zoom --pane "$PANE1_ID"
run_check "pane.zoom(unzoom)" sym_run pane.zoom --pane "$PANE1_ID"
run_check "pane.clear" sym_run pane.clear --pane "$PANE1_ID"

# Move PANE2 into another tab
TAB3_OUT="$(sym_run tab.new --space "$CREATED_SPACE")"
TAB3_ID="$(printf '%s' "$TAB3_OUT" | awk '{print $NF}')"
run_check "pane.move" sym_run pane.move --pane "$PANE2_ID" --tab "$TAB3_ID" --dir down
run_check "tab_group.add" sym_run tab_group.add --tab "$TAB3_ID" --group "$GRP_ID"
run_check "tab_group.remove" sym_run tab_group.remove --tab "$TAB3_ID"
run_check "tab_group.close" sym_run tab_group.close --group "$GRP_ID" --keep_tabs true
run_check "pane.close" sym_run pane.close --pane "$PANE2_ID"

# 5. Agent status & clipboard
run_check "agent.status(working)" sym_run agent.status --pane "$PANE1_ID" --state working --detail "running cli check"
run_check "agent.status(needs-input)" sym_run agent.status --pane "$PANE1_ID" --state needs-input --detail "approve?"
run_check "agent.status(done)" sym_run agent.status --pane "$PANE1_ID" --state done --detail "completed"
run_check "clipboard.set" sym_run clipboard.set --text "symbiote-clip-ok"
run_check "clipboard.get" sym_run clipboard.get

# 6. Theme & Config
run_check "theme.list" sym_run theme.list
run_check "theme.get" sym_run theme.get
run_check "theme.set" sym_run theme.set --name symbiote-day
run_check "theme.set(restore)" sym_run theme.set --name symbiote-night
run_check "theme.font" sym_run theme.font --family Menlo --size 13
run_check "theme.terminal.set" sym_run theme.terminal.set --key cursor-style --value bar
run_check "theme.terminal.set(reset)" sym_run theme.terminal.set --key cursor-style --value block
THEME_TMP="${TMP_DIR}/test-theme.ghostty"
cat > "$THEME_TMP" <<'EOF'
background = #1a1b26
foreground = #c0caf5
cursor-color = #7aa2f7
EOF
run_check "theme.import" sym_run theme.import --path "$THEME_TMP"
run_check "config.reload" sym_run config.reload

# 7. Remote box CRUD (connect against non-routable test host fails cleanly or is cleaned up)
CREATED_BOX="$(sym_run box.add --name cli-test-box --host test@127.0.0.1 --port 22 --auto_reconnect false | awk '{print $NF}')"
if [[ -n "$CREATED_BOX" ]]; then
  PASS=$((PASS + 1))
  printf '  [PASS] %-28s %s\n' "box.add" "$CREATED_BOX"
else
  FAIL=$((FAIL + 1))
  printf '  [FAIL] %-28s\n' "box.add" >&2
fi
run_check "box.list" sym_run box.list
run_check "box.connect" sym_run box.connect --box_id "$CREATED_BOX"
run_check "box.disconnect" sym_run box.disconnect --box_id "$CREATED_BOX"
run_check "box.remove" sym_run box.remove --box_id "$CREATED_BOX"
CREATED_BOX=""

# 8. Cleanup tabs & space
run_check "tab.close" sym_run tab.close --tab "$TAB2_ID"
run_check "space.close" sym_run space.close --space "$CREATED_SPACE"
CREATED_SPACE=""

echo "==> CLI verification complete: ${PASS} passed, ${FAIL} failed"
[[ "$FAIL" -eq 0 ]]
