---
title: Remote Boxes
description: Connect to SSH hosts through Symbiote Remote Boxes and organize remote shells in familiar spaces, tabs, and panes.
permalink: /remote-boxes/
section: remote workspaces
---

# Remote Boxes

Remote Boxes bring SSH-backed shells into the same workspace model as local terminal work. A box is a saved connection description; connecting it opens or focuses a space whose panes start remote shells over SSH.

## Before you connect

- Install and configure `ssh` on the local computer.
- Confirm that `ssh <host-or-alias>` works from a normal terminal.
- Add host aliases, identity files, and jump-host rules to `~/.ssh/config` if you use them.
- For password authentication, Symbiote can store the password in the operating system keyring; use SSH keys when available.

Symbiote uses the local OpenSSH client and its existing host configuration. First test the connection outside Symbiote so that host-key verification and authentication prompts are handled explicitly.

## Add and connect a box

You can use the **Remote Boxes** controls in the UI or the CLI. The command accepts a display name, host or SSH config alias, optional port, optional identity file, optional OpenSSH config file, and optional password:

```sh
sym box.add --name staging --host deploy@staging.example.com --port 22
sym box.list
sym box.connect --box_id box-1
```

IDs above are examples; use the ID returned by `sym box.list`. If your key is not selected by SSH automatically, provide its path when adding the box:

```sh
sym box.add --name build --host build.example.com \
  --identity_file "$HOME/.ssh/build_ed25519"
```

To use a non-default OpenSSH config file for this box, add it at creation time:

```sh
sym box.add --name build --host build-alias \
  --ssh_config "$HOME/.ssh/config-build"
```

Symbiote passes that file with `ssh -F`, so aliases, `ProxyJump`, and
`HostName` mappings in it apply to every pane in the box's space.

> **Credential note:** Avoid putting passwords in command lines, shell history, or agent prompts. Prefer SSH keys. If you choose password authentication, enter it through the UI and verify that the OS keyring is available and unlocked.

## What happens after connecting

Symbiote opens an SSH-backed space for the box. New tabs and splits in that space inherit the box's SSH spawn configuration. The pane is an SSH session in a PTY; commands, shell configuration, and files are provided by the remote host. The Symbiote daemon and workspace state remain local.

The box list reports connection state. To reconnect, focus or connect the box again. To mark it disconnected or remove the saved entry:

```sh
sym box.disconnect --box_id box-1
sym box.remove --box_id box-1
```

Removing a box removes its saved connection entry; it is not a remote account deletion operation. Closing an SSH pane ends that SSH process according to SSH and remote-shell behavior.

## Reconnect behavior

The optional `auto_reconnect` setting enables SSH ControlMaster-based relogin behavior. This requires a working local OpenSSH installation and a host that accepts reconnection. It cannot preserve a remote foreground process after the SSH session and remote shell have ended; use `tmux`, `screen`, or a remote job manager when you need process persistence on the remote host.

## Boundaries and troubleshooting

- Remote Boxes are still SSH-backed shells managed by the local daemon. They are
  separate from remote daemon mode, where an SSH tunnel connects clients to a
  `symd` process running on the server.
- Remote daemon mode is opt-in. Install the server daemon from the local machine
  with `sym remote setup --host HOST`. The command uploads matching `symd` and
  `sym` binaries, starts the daemon under a per-user supervisor, verifies it over
  SSH, and saves a named profile. Replace `--host HOST` with `--box ID` to reuse a Remote Box's host,
  port, identity file, and SSH config instead of repeating them. See
  [Remote daemon]({{ '/remote-daemon/' | relative_url }}) for the full flow and
  options.

  Saved profiles are active until you switch away:

  ```sh
  sym remote list
  sym remote use build      # or `sym remote use local`
  sym remote remove build
  ```

  The desktop app shows the same list in **Settings → Servers** and reconnects
  when the active profile changes. Environment variables still override the
  saved selection:

  ```sh
  export SYMBIOTE_SSH_HOST=build.example.com
  export SYMBIOTE_REMOTE_SOCKET=/home/me/.symbiote/symd.sock
  # Optional overrides; OpenSSH config handles aliases, ProxyJump, and defaults.
  export SYMBIOTE_SSH_PORT=22
  export SYMBIOTE_SSH_IDENTITY_FILE="$HOME/.ssh/build_ed25519"
  export SYMBIOTE_SSH_CONFIG="$HOME/.ssh/config-build"
  unset SYMBIOTE_SOCKET # explicit local socket selection takes precedence
  sym list
  ```

  The local client starts an OpenSSH local Unix-socket forward and keeps it
  alive for the connection. OpenSSH host-key checking is retained; configure
  non-interactive key/agent authentication and verify the host key before
  starting an agent or GUI client. `--socket PATH` explicitly selects a local
  socket and takes precedence over the SSH target; `SYMBIOTE_SOCKET` also takes
  precedence and selects a local socket for clients using the default target.
- An agent running on the server can use the same remote daemon directly by
  running `sym`/`sym mcp` there with `SYMBIOTE_SOCKET` set to the server socket.
  `sym remote setup --with-agent` writes that env file, an MCP config, the
  lifecycle hook, and the generated skill on the server. Local and server-side
  clients then share one workspace, while the local UI observes the same remote
  agent panes.
- This gives shell commands the permissions of the remote daemon's OS account;
  command-manifest validation does not sandbox them. The remote daemon should
  run as the intended user, not as root.
- Shell completions, environment variables, and installed tools come from the remote shell.
- If a connection fails, run `ssh -vv <host>` locally, check the host alias and key permissions, and verify the remote host key.
- If a password lookup fails, check that your desktop keyring is running and unlocked; remove and re-add the box if you need to update stored credentials.

See [spaces, tabs, and panes]({{ '/workspaces/' | relative_url }}) for workspace organization and [the security model]({{ '/security/' | relative_url }}) for local trust boundaries.
