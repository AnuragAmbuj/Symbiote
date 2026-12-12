#!/usr/bin/env bash
# End-to-end test for `sym remote setup` against a throwaway local sshd.
#
# Builds `symd` and `sym`, starts a private OpenSSH server on 127.0.0.1 with a
# generated host key and client key, installs and verifies the supervised remote
# daemon, checks the saved remote profile and a tunneled `sym list`, then
# exercises logs, restart, stop, `sym remote local`, and `--no-start` with
# server-side agent files. Everything
# lives in one /tmp directory that is removed on exit.
#
# Requires: bash, ssh, scp, ssh-keygen, sshd, python3, cargo, and macOS launchd
# (the agent is bootstrapped from a temporary service directory).
# Linux's sshd usually needs root to start; on macOS it runs as the current user.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

skip() {
  echo "SKIP: $*"
  exit 0
}

for tool in ssh scp ssh-keygen python3 cargo; do
  command -v "$tool" >/dev/null 2>&1 || skip "'$tool' is not installed"
done

SSHD_BIN="${SSHD_BIN:-}"
if [ -z "$SSHD_BIN" ]; then
  SSHD_BIN="$(command -v sshd 2>/dev/null || true)"
fi
if [ -z "$SSHD_BIN" ] && [ -x /usr/sbin/sshd ]; then
  SSHD_BIN=/usr/sbin/sshd
fi
[ -n "$SSHD_BIN" ] && [ -x "$SSHD_BIN" ] || skip "no sshd binary found (set SSHD_BIN)"

if [ "$(uname -s)" != "Darwin" ]; then
  skip "the supervised lifecycle test bootstraps a launchd agent; run it on macOS"
fi

SERVICE_LABEL=dev.symbiote.symd
if launchctl print "gui/$(id -u)/$SERVICE_LABEL" >/dev/null 2>&1; then
  skip "a launchd service with the test label is already running"
fi

CURRENT_USER="$(id -un)"

# Keep the path short: Unix-domain socket paths are limited (~104 bytes).
WORK="$(mktemp -d /tmp/symbiote-remote-setup.XXXXXX)"
SSHD_PID=""
LOCAL_PID=""
DAEMON_SOCKET=""
DAEMON_SOCKET_NO_START=""

cleanup() {
  status=$?
  if [ -n "$LOCAL_PID" ]; then
    kill "$LOCAL_PID" 2>/dev/null || true
    wait "$LOCAL_PID" 2>/dev/null || true
  fi
  # Unload the agent first: its KeepAlive policy would restart a daemon we kill.
  launchctl bootout "gui/$(id -u)/$SERVICE_LABEL" >/dev/null 2>&1 || true
  if [ "$status" -ne 0 ] && [ -f "$WORK/sshd.log" ]; then
    echo "--- sshd log ---" >&2
    cat "$WORK/sshd.log" >&2 || true
  fi
  if [ -n "$SSHD_PID" ]; then
    kill "$SSHD_PID" 2>/dev/null || true
    wait "$SSHD_PID" 2>/dev/null || true
  fi
  for socket in "$DAEMON_SOCKET" "$DAEMON_SOCKET_NO_START"; do
    [ -n "$socket" ] || continue
    for pid in $(ps -axo pid=,command= | awk -v needle="--socket $socket" 'index($0, needle) { print $1 }'); do
      [ "$pid" = "$$" ] || kill "$pid" 2>/dev/null || true
    done
  done
  rm -rf "$WORK"
}
trap cleanup EXIT

PORT="$(python3 - <<'PY'
import socket
sock = socket.socket()
sock.bind(("127.0.0.1", 0))
print(sock.getsockname()[1])
sock.close()
PY
)"

ssh-keygen -q -t ed25519 -N '' -f "$WORK/host_key"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/client_key"
cp "$WORK/client_key.pub" "$WORK/authorized_keys"
chmod 600 "$WORK/authorized_keys"

cat >"$WORK/sshd_config" <<EOF
Port $PORT
ListenAddress 127.0.0.1
HostKey $WORK/host_key
PidFile $WORK/sshd.pid
AuthorizedKeysFile $WORK/authorized_keys
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
PermitRootLogin no
UsePAM no
X11Forwarding no
AllowTcpForwarding yes
AllowStreamLocalForwarding yes
StreamLocalBindUnlink yes
Subsystem sftp internal-sftp
AllowUsers $CURRENT_USER
# Keep server-side setup writes (daemon log, agent files) in the temp dir.
SetEnv HOME=$WORK/remote-home
LogLevel ERROR
EOF

awk -v port="$PORT" '{print "[127.0.0.1]:" port, $1, $2}' "$WORK/host_key.pub" >"$WORK/known_hosts"
cat >"$WORK/ssh_config" <<EOF
Host symbiote-test
  HostName 127.0.0.1
  Port $PORT
  User $CURRENT_USER
  IdentityFile $WORK/client_key
  IdentitiesOnly yes
  StrictHostKeyChecking yes
  UserKnownHostsFile $WORK/known_hosts
  LogLevel ERROR
EOF

"$SSHD_BIN" -D -e -f "$WORK/sshd_config" >>"$WORK/sshd.log" 2>&1 &
SSHD_PID=$!

ready=0
for _ in $(seq 1 100); do
  if ! kill -0 "$SSHD_PID" 2>/dev/null; then
    fail "sshd exited during startup"
  fi
  if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then
    exec 3<&-
    ready=1
    break
  fi
  sleep 0.1
done
[ "$ready" -eq 1 ] || fail "sshd did not listen on 127.0.0.1:$PORT"

echo "Building sym and symd"
cargo build --quiet --locked -p sym-cli -p symd
SYM="$REPO_ROOT/target/debug/sym"
SYMD="$REPO_ROOT/target/debug/symd"
[ -x "$SYM" ] || fail "missing $SYM"
[ -x "$SYMD" ] || fail "missing $SYMD"

export SYMBIOTE_REMOTE_CONFIG="$WORK/remote.json"
unset SYMBIOTE_SSH_HOST SYMBIOTE_REMOTE_SOCKET SYMBIOTE_SSH_PORT \
  SYMBIOTE_SSH_IDENTITY_FILE SYMBIOTE_SOCKET 2>/dev/null || true

DAEMON_SOCKET="$WORK/remote/symd.sock"
echo "Creating a Remote Box in a private local workspace"
LOCAL_SOCKET="$WORK/local.sock"
mkdir -p "$WORK/local-home"
HOME="$WORK/local-home" SYMBIOTE_STATE="$WORK/local-state.json" \
  "$SYMD" --socket "$LOCAL_SOCKET" --yes >"$WORK/local.log" 2>&1 &
LOCAL_PID=$!
for _ in $(seq 1 100); do
  [ ! -S "$LOCAL_SOCKET" ] || break
  sleep 0.05
done
[ -S "$LOCAL_SOCKET" ] || fail "local workspace did not start"
BOX_ID="$("$SYM" --socket "$LOCAL_SOCKET" box.add --name qa-build --host symbiote-test \
  --port "$PORT" --identity_file "$WORK/client_key" --ssh_config "$WORK/ssh_config")"
echo "Running sym remote setup from $BOX_ID"
SYMBIOTE_SOCKET="$LOCAL_SOCKET" "$SYM" remote setup \
  --box "$BOX_ID" \
  --remote-socket "$DAEMON_SOCKET" \
  --install-dir "$WORK/bin" \
  --service-dir "$WORK/services" \
  --binary "$SYMD" \
  --select

[ -x "$WORK/bin/symd" ] || fail "symd was not installed on the remote side"
[ -f "$WORK/services/$SERVICE_LABEL.plist" ] || fail "launchd agent was not installed"
[ -S "$DAEMON_SOCKET" ] || fail "remote daemon socket was not created"
[ -f "$SYMBIOTE_REMOTE_CONFIG" ] || fail "remote endpoint was not saved"
"$SYM" remote list | grep -Fq "* qa-build  symbiote-test:$PORT" || fail "box profile was not selected"

status="$("$SYM" remote status)"
case "$status" in
  *symbiote-test*"$DAEMON_SOCKET"*) ;;
  *) fail "remote status did not show the saved endpoint: $status" ;;
esac

echo "Listing the remote workspace through the SSH tunnel"
"$SYM" list >/dev/null

echo "Reading the supervised daemon log"
"$SYM" remote logs --lines 5 >/dev/null

echo "Restarting the supervised daemon"
"$SYM" remote restart
"$SYM" list >/dev/null

echo "Stopping the supervised daemon"
"$SYM" remote stop
if "$SYM" list >/dev/null 2>&1; then
  fail "the daemon still answers after sym remote stop"
fi

echo "Switching back to the local daemon"
"$SYM" remote local
python3 - "$SYMBIOTE_REMOTE_CONFIG" <<'PY' || fail "remote local should clear the active profile but keep saved profiles"
import json, sys
data = json.load(open(sys.argv[1]))
sys.exit(0 if data.get("active") is None and data.get("endpoints") else 1)
PY
"$SYM" remote status | grep -q "Local daemon is the default target" \
  || fail "remote status did not report the local default"

DAEMON_SOCKET_NO_START="$WORK/remote-no-start/symd.sock"
echo "Installing with --no-start and server-side agent files"
"$SYM" remote setup \
  --host symbiote-test \
  --ssh-config "$WORK/ssh_config" \
  --remote-socket "$DAEMON_SOCKET_NO_START" \
  --install-dir "$WORK/bin-no-start" \
  --service-dir "$WORK/services" \
  --binary "$SYMD" \
  --with-agent \
  --no-start \
  --no-select

[ -x "$WORK/bin-no-start/symd" ] || fail "--no-start did not install the binary"
[ -x "$WORK/bin-no-start/sym" ] || fail "--with-agent did not install the sym CLI"
[ ! -S "$DAEMON_SOCKET_NO_START" ] || fail "--no-start unexpectedly started a daemon"
python3 - "$SYMBIOTE_REMOTE_CONFIG" <<'PY' || fail "--no-select changed the saved profiles"
import json, sys
data = json.load(open(sys.argv[1]))
sys.exit(0 if data.get("active") is None and len(data.get("endpoints", [])) == 1 else 1)
PY

REMOTE_HOME="$WORK/remote-home"
[ -f "$REMOTE_HOME/.symbiote/agent-env.sh" ] || fail "agent-env.sh was not written"
grep -q "export SYMBIOTE_SOCKET='$DAEMON_SOCKET_NO_START'" "$REMOTE_HOME/.symbiote/agent-env.sh" \
  || fail "agent-env.sh does not export the remote socket"
[ -f "$REMOTE_HOME/.symbiote/agent-mcp.json" ] || fail "agent-mcp.json was not written"
python3 - "$REMOTE_HOME/.symbiote/agent-mcp.json" "$WORK/bin-no-start/sym" "$DAEMON_SOCKET_NO_START" <<'PY'
import json, sys
path, sym, socket = sys.argv[1:]
with open(path) as fh:
    config = json.load(fh)
server = config["mcpServers"]["symbiote"]
assert server["command"] == sym, server
assert server["args"] == ["mcp"], server
assert server["env"]["SYMBIOTE_SOCKET"] == socket, server
PY
[ -x "$REMOTE_HOME/.symbiote/hooks/sym-agent-hook.sh" ] || fail "agent hook is missing or not executable"
[ -s "$REMOTE_HOME/.agents/skills/symbiote-terminal/SKILL.md" ] || fail "agent skill was not written"
grep -q "name: symbiote-terminal" "$REMOTE_HOME/.agents/skills/symbiote-terminal/SKILL.md" \
  || fail "agent skill looks empty"

echo "remote_setup integration: all checks passed"
