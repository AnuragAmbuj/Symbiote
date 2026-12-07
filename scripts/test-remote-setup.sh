#!/usr/bin/env bash
# End-to-end test for `sym remote setup` against a throwaway local sshd.
#
# Builds `symd` and `sym`, starts a private OpenSSH server on 127.0.0.1 with a
# generated host key and client key, installs and verifies the supervised remote
# daemon, checks the saved default endpoint and a tunneled `sym list`, then
# exercises logs, restart, stop, `sym remote local`, and `--no-start`. Everything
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

CURRENT_USER="$(id -un)"

# Keep the path short: Unix-domain socket paths are limited (~104 bytes).
WORK="$(mktemp -d /tmp/symbiote-remote-setup.XXXXXX)"
SSHD_PID=""
DAEMON_SOCKET=""
DAEMON_SOCKET_NO_START=""

cleanup() {
  status=$?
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
LogLevel ERROR
EOF

cat >"$WORK/ssh_config" <<EOF
Host symbiote-test
  HostName 127.0.0.1
  Port $PORT
  User $CURRENT_USER
  IdentityFile $WORK/client_key
  IdentitiesOnly yes
  StrictHostKeyChecking no
  UserKnownHostsFile /dev/null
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
echo "Running sym remote setup"
"$SYM" remote setup \
  --host symbiote-test \
  --ssh-config "$WORK/ssh_config" \
  --remote-socket "$DAEMON_SOCKET" \
  --install-dir "$WORK/bin" \
  --service-dir "$WORK/services" \
  --binary "$SYMD" \
  --select

[ -x "$WORK/bin/symd" ] || fail "symd was not installed on the remote side"
[ -f "$WORK/services/$SERVICE_LABEL.plist" ] || fail "launchd agent was not installed"
[ -S "$DAEMON_SOCKET" ] || fail "remote daemon socket was not created"
[ -f "$SYMBIOTE_REMOTE_CONFIG" ] || fail "remote endpoint was not saved"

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
[ ! -e "$SYMBIOTE_REMOTE_CONFIG" ] || fail "remote endpoint file was not removed"
"$SYM" remote status | grep -q "Local daemon is the default target" \
  || fail "remote status did not report the local default"

DAEMON_SOCKET_NO_START="$WORK/remote-no-start/symd.sock"
echo "Installing with --no-start"
"$SYM" remote setup \
  --host symbiote-test \
  --ssh-config "$WORK/ssh_config" \
  --remote-socket "$DAEMON_SOCKET_NO_START" \
  --install-dir "$WORK/bin-no-start" \
  --service-dir "$WORK/services" \
  --binary "$SYMD" \
  --no-start \
  --no-select

[ -x "$WORK/bin-no-start/symd" ] || fail "--no-start did not install the binary"
[ ! -S "$DAEMON_SOCKET_NO_START" ] || fail "--no-start unexpectedly started a daemon"
[ ! -e "$SYMBIOTE_REMOTE_CONFIG" ] || fail "--no-select saved an endpoint"

echo "remote_setup integration: all checks passed"
