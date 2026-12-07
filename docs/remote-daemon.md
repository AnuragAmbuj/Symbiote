---
title: Remote daemon
description: Install symd on a server and connect local CLI, agents, and desktop clients through OpenSSH.
permalink: /remote-daemon/
---

# Remote daemon

Remote daemon mode runs `symd` on another machine. The remote daemon owns the
workspace, tabs, and panes, and starts pane shells with the remote account's
permissions. Local clients (`sym`, `sym mcp`, and the desktop app) reach it by
forwarding a private local Unix socket through OpenSSH, so the protocol is never
exposed as a network listener.

This is different from [Remote Boxes]({{ '/remote-boxes/' | relative_url }}):
a Remote Box is an SSH shell managed by the **local** daemon. A remote daemon
replaces the local daemon for that client.

## Quick setup

Build or install a local `sym` and `symd` first. Then run, on the local machine:

```sh
sym remote setup --host build.example.com
```

The command:

1. Reads the remote home directory and checks that the remote OS and
   architecture match the local `symd` binary. Use `--binary PATH` to install a
   cross-built binary instead.
2. Uploads `symd` to `~/.local/bin/symd` and installs a systemd user unit
   (Linux) or launchd LaunchAgent (macOS) that starts and supervises it at
   `~/.symbiote/symd.sock`, logging to `~/.symbiote/symd.log`.
3. Connects through OpenSSH and completes a `Hello` handshake to verify the
   daemon answers.
4. Saves the endpoint as the default target for local clients, so `sym list`,
   `sym mcp`, and the desktop app use it. `sym remote local` switches back.

Useful options:

| Option | Meaning |
| --- | --- |
| `--host HOST` | SSH hostname or `~/.ssh/config` alias (required). |
| `--remote-socket PATH` | Absolute remote socket path. Default: `~/.symbiote/symd.sock`. |
| `--binary PATH` | Local `symd` to upload instead of the sibling of `sym`. |
| `--install-dir PATH` | Absolute remote install directory. Default: `~/.local/bin`. |
| `--service-dir PATH` | Directory for the supervisor unit. Default: `~/.config/systemd/user` (Linux) or `~/Library/LaunchAgents` (macOS). |
| `--port PORT` | SSH port. |
| `--identity-file PATH` | SSH identity file. |
| `--ssh-config PATH` | Alternate OpenSSH config file. |
| `--no-start` | Upload only; do not start or verify the daemon. |
| `--no-select` | Do not save the endpoint as the local default. |

`--no-start` still installs the binary and the service definition, but does not
start it. Start it with:

```sh
sym remote start
```

On Linux, setup enables the unit for the next login and asks `loginctl` to
enable lingering, so the user manager (and the daemon) keeps running after the
last SSH session ends. If `loginctl enable-linger` is not permitted, the daemon
still starts during a session but may stop when that session ends.

## Lifecycle

The daemon runs under the per-user supervisor, which restarts it after a crash
and starts it at login/boot:

```sh
sym remote start     # start (or ensure) the supervised daemon
sym remote stop      # stop it; it stays stopped until started again
sym remote restart   # restart it under the supervisor
sym remote logs      # tail ~/.symbiote/symd.log (--lines N for more)
```

`sym remote stop` also stops a daemon that was started outside the supervisor.
`sym remote restart` stops such a daemon first, so it can move a daemon started
by the older `nohup` path under supervision. Re-running `sym remote setup` on a
server that is already answering leaves the running daemon alone and reports
that the unit is installed; use `sym remote restart` to switch it over.

## Managing the saved endpoint

```sh
sym remote status   # prints the saved host and remote socket, or the local default
sym remote local    # removes the saved endpoint and uses the local daemon again
```

The saved endpoint lives at `$XDG_CONFIG_HOME/symbiote/remote.json`
(usually `~/.config/symbiote/remote.json`) with mode `0600`;
`SYMBIOTE_REMOTE_CONFIG` overrides the path. The desktop app shows the remote
host in its connection status when the saved endpoint is in use.

Environment variables still work and take precedence over the saved endpoint:

```sh
export SYMBIOTE_SSH_HOST=build.example.com
export SYMBIOTE_REMOTE_SOCKET=/home/me/.symbiote/symd.sock
export SYMBIOTE_SSH_PORT=22                          # optional
export SYMBIOTE_SSH_IDENTITY_FILE="$HOME/.ssh/id"    # optional
```

`SYMBIOTE_SOCKET` or `sym --socket PATH` always selects a local socket and
bypasses SSH.

## Tunnel lifetime and failures

Each client forwards the daemon socket through a private `ssh -N` process that
owns a temporary Unix socket. The forward runs with `ServerAliveInterval=15` and
`ServerAliveCountMax=3`, so a link that dies silently (laptop suspend, NAT or
VPN timeout, a server reboot) ends the tunnel instead of leaving a forwarded
socket that never answers.

A failed connection says which of the two things went wrong:

- `SSH tunnel to HOST dropped (...)` — the local OpenSSH process exited. Run
  `sym` again to open a fresh tunnel; the desktop app retries on its own.
- `remote symd on HOST did not answer (...)` — the tunnel is still up but the
  daemon did not respond, usually because it stopped or crashed. Start it again
  on the server (or re-run `sym remote setup`) and retry.

## Server-side agents

An agent running on the server uses its local `sym`/`sym mcp` directly against
the same daemon:

```sh
export SYMBIOTE_SOCKET="$HOME/.symbiote/symd.sock"
sym mcp
```

Local and server-side clients then share one workspace, and the local desktop
app sees the remote agent panes and their `agent.status` updates.

## Testing without a public server

`scripts/test-remote-setup.sh` builds the workspace binaries and a throwaway
OpenSSH server on `127.0.0.1`, then exercises `sym remote setup`, the installed
supervisor unit, the saved endpoint, `sym list` through the tunnel, `sym remote
logs`/`restart`/`stop`, `sym remote local`, and `--no-start`.
It needs `sshd`, `ssh`, `scp`, `ssh-keygen`, and `python3`, and cleans up its
temporary host, keys, daemon, sockets, and launchd agent. It currently runs on
macOS, where it can start a real launchd agent from a temporary service
directory; elsewhere it skips with a message. Unit generation and the remote
commands themselves are covered by `cargo test -p sym-cli`.

```sh
./scripts/test-remote-setup.sh
```

On Linux, a non-root `sshd` often cannot start; run the script in a disposable
environment where it can bind a high port and read the test home, or use a
container that runs an SSH server.

## Current limits

- The remote binary must match the server's OS and architecture. Build it for
  that target and pass `--binary PATH` when the local build does not match.
- Setup requires existing non-interactive OpenSSH authentication and a verified
  host key. The CLI never answers password or host-key prompts.
- The remote socket path must be absolute and cannot contain whitespace or `:`.
- There is no in-app server picker yet; use `sym remote setup`/`sym remote local`
  or the environment variables.
- The daemon runs under a systemd user unit (Linux) or launchd LaunchAgent
  (macOS). A host without a per-user supervisor is rejected during setup; there
  is no `nohup` fallback. On Linux, staying up after the last session ends
  needs `loginctl enable-linger`, which setup requests but may not be allowed.
- The keepalive values are fixed defaults; they are not configurable per
  endpoint yet.

## Build your setup command

Tweak the host and options below. The command is generated locally; no data
leaves your browser.

<div class="remote-builder" data-remote-builder>
  <div>
    <label>SSH host<input type="text" data-remote-host value="build.example.com" placeholder="build.example.com"></label>
    <label>SSH port<input type="text" data-remote-port placeholder="22 (default)"></label>
    <label>Remote socket<input type="text" data-remote-socket placeholder="~/.symbiote/symd.sock (default)"></label>
    <label>Binary to upload<input type="text" data-remote-binary placeholder="sibling of sym (default)"></label>
    <div class="builder-checks">
      <label><input type="checkbox" data-remote-no-start> --no-start</label>
      <label><input type="checkbox" data-remote-no-select> --no-select</label>
    </div>
    <p class="builder-note">Use <code>--binary PATH</code> when the server's OS or architecture differs from this machine.</p>
  </div>
  <pre data-remote-output></pre>
</div>
