#!/usr/bin/env bash
# Black-box test for a `sym` client talking to a remote `symd` through the
# OpenSSH stream-local (Unix-socket) tunnel it starts itself.
#
# Starts a private sshd on 127.0.0.1 with a generated host key and client key in
# a temp dir, runs `symd` directly with an explicit --socket (no supervisor),
# then runs `target/debug/sym list` with the SYMBIOTE_SSH_* endpoint variables.
# A second run points at a missing remote socket and must fail with a clear
# error. Everything lives in one temp directory that is removed on exit.
#
# Requires: bash, ssh, ssh-keygen, sshd, python3, cargo. Linux's sshd usually
# needs root to start; on macOS (and Linux user sessions) it runs as the current
# user. If sshd is unavailable or cannot start, the script prints SKIP and
# exits 0.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

skip() {
  if [ "${REQUIRE_SSH_TUNNEL:-0}" = 1 ]; then
    fail "$*"
  fi
  echo "SKIP: $*"
  exit 0
}

for tool in ssh ssh-keygen python3 cargo; do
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

CURRENT_USER="$(id -un)"

# Keep the path short: Unix-domain socket paths are limited (~104 bytes).
WORK="$(mktemp -d /tmp/symbiote-ssh-tunnel.XXXXXX)"
SSHD_PID=""
DAEMON_PID=""
REMOTE_SOCKET="$WORK/remote.sock"

cleanup() {
  status=$?
  if [ "$status" -ne 0 ] && [ -f "$WORK/sshd.log" ]; then
    echo "--- sshd log ---" >&2
    cat "$WORK/sshd.log" >&2 || true
  fi
  if [ -n "$DAEMON_PID" ]; then
    kill "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  if [ -n "$SSHD_PID" ]; then
    kill "$SSHD_PID" 2>/dev/null || true
    wait "$SSHD_PID" 2>/dev/null || true
  fi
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

"$SSHD_BIN" -D -e -f "$WORK/sshd_config" >>"$WORK/sshd.log" 2>&1 &
SSHD_PID=$!

ready=0
for _ in $(seq 1 100); do
  if ! kill -0 "$SSHD_PID" 2>/dev/null; then
    skip "sshd could not start as $CURRENT_USER (private sshd usually needs root on Linux)"
  fi
  if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then
    exec 3<&-
    ready=1
    break
  fi
  sleep 0.1
done
if [ "$ready" -ne 1 ]; then
  skip "private sshd did not listen on 127.0.0.1:$PORT as $CURRENT_USER"
fi

echo "Building sym and symd"
cargo build --quiet --locked -p sym-cli -p symd
SYM="$REPO_ROOT/target/debug/sym"
SYMD="$REPO_ROOT/target/debug/symd"
[ -x "$SYM" ] || fail "missing $SYM"
[ -x "$SYMD" ] || fail "missing $SYMD"

# A private config/known_hosts keeps host keys and identities out of the real
# home. Only the config passed through SYMBIOTE_SSH_CONFIG knows this alias.
LOCAL_HOME="$WORK/local-home"
mkdir -p "$LOCAL_HOME/.ssh"
chmod 700 "$LOCAL_HOME/.ssh"
SSH_CONFIG="$LOCAL_HOME/.ssh/config"
cat >"$SSH_CONFIG" <<EOF
Host symbiote-tunnel.invalid
  HostName 127.0.0.1
  User $CURRENT_USER
  Port $PORT
  IdentityFile $WORK/client_key
  IdentitiesOnly yes
  StrictHostKeyChecking yes
  UserKnownHostsFile $WORK/known_hosts
  LogLevel ERROR
EOF
chmod 600 "$SSH_CONFIG"

# OpenSSH stores a non-default port in brackets in known_hosts.
HOST_KEY_TYPE="$(awk 'NR == 1 { print $1 }' "$WORK/host_key.pub")"
HOST_KEY_B64="$(awk 'NR == 1 { print $2 }' "$WORK/host_key.pub")"
printf '[127.0.0.1]:%s %s %s\n' "$PORT" "$HOST_KEY_TYPE" "$HOST_KEY_B64" >"$WORK/known_hosts"
chmod 600 "$WORK/known_hosts"

# Run symd directly (no supervisor) and isolate any state it persists.
mkdir -p "$WORK/daemon-home"
SYMBIOTE_STATE="$WORK/state.json" HOME="$WORK/daemon-home" \
  "$SYMD" --socket "$REMOTE_SOCKET" >>"$WORK/symd.log" 2>&1 &
DAEMON_PID=$!

daemon_ready=0
for _ in $(seq 1 100); do
  if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
    fail "symd exited during startup"
  fi
  if [ -S "$REMOTE_SOCKET" ]; then
    daemon_ready=1
    break
  fi
  sleep 0.1
done
[ "$daemon_ready" -eq 1 ] || fail "symd did not create $REMOTE_SOCKET"

remote_env=(
  HOME="$LOCAL_HOME"
  SYMBIOTE_SSH_HOST=symbiote-tunnel.invalid
  SYMBIOTE_SSH_PORT="$PORT"
  SYMBIOTE_REMOTE_SOCKET="$REMOTE_SOCKET"
  SYMBIOTE_SSH_IDENTITY_FILE="$WORK/client_key"
  SYMBIOTE_SSH_CONFIG="$SSH_CONFIG"
  SYMBIOTE_REMOTE_CONFIG="$WORK/remote.json"
)

echo "Listing the daemon over the SSH stream-local tunnel"
env -u SYMBIOTE_SOCKET "${remote_env[@]}" "$SYM" list >"$WORK/list.out"
grep -q "space-1" "$WORK/list.out" || fail "tunneled list did not show the daemon's space: $(cat "$WORK/list.out")"
grep -q "tab-" "$WORK/list.out" || fail "tunneled list did not show a tab: $(cat "$WORK/list.out")"

echo "Checking that a missing remote socket fails clearly"
if env -u SYMBIOTE_SOCKET "${remote_env[@]}" \
  SYMBIOTE_REMOTE_SOCKET="$WORK/missing.sock" \
  "$SYM" list >"$WORK/bad.out" 2>"$WORK/bad.err"; then
  fail "sym list unexpectedly succeeded against a missing remote socket"
fi
if ! grep -qiE "symd|tunnel|did not answer" "$WORK/bad.err"; then
  fail "missing remote socket error was not clear: $(cat "$WORK/bad.err")"
fi

echo "ssh_tunnel integration: all checks passed"
