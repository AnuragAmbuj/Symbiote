---
title: Security model
description: Learn how Symbiote scopes local daemon access, validates commands, handles SSH credentials, and what agent integrations can do.
permalink: /security/
section: security and trust
---

# Security model

Symbiote is a local terminal application. Its security model is based on the current operating-system user, local IPC permissions, explicit SSH configuration, and a shared command manifest. It is not a sandbox for shell commands or coding agents.

## Local daemon socket

`symd` listens on a Unix-domain socket under the current user's runtime directory, or under `~/.symbiote/` when no runtime directory is available. The socket is local; the daemon does not bind a network port for UI, CLI, or MCP clients. Do not make the socket directory broadly writable or share it with untrusted users.

Every client that can access the socket can request the commands available to that user. Run the desktop app, CLI, and integrations as the same user. Do not run one component with elevated privileges unless you understand the resulting file, process, and socket ownership implications.

## Manifest validation is not a sandbox

The daemon validates command names and arguments against `manifest/v1`. This prevents clients from inventing daemon operations outside the manifest, but it does not make shell input safe. `pane.send` and `pane.send_keys` intentionally send input to a shell. That shell can run any program the user could normally run.

An agent using Symbiote inherits the host user's permissions through the shell. Continue to use the agent's own approval settings, review commands before approval, and avoid connecting untrusted agents to a workspace with sensitive credentials or data.

## SSH and stored passwords

Remote Boxes use the local OpenSSH client. Host keys, SSH identities, and host aliases follow the local SSH setup. Optional passwords are stored using the operating-system keyring integration; they are not encrypted by Symbiote itself. The keyring must be available and protected by the operating system account.

Do not pass secrets as CLI arguments where shell history or agent logs might record them. Prefer SSH keys and a protected agent or keychain. Review remote host keys before accepting them.

## Remote daemon connections

For remote daemon mode, Symbiote starts the local OpenSSH client and forwards a
private local Unix socket to the remote `symd` Unix socket. It does not open a
public TCP listener. OpenSSH's normal host-key verification, SSH configuration,
identity selection, and host access rules remain in effect. The local forwarding
socket lives in a mode-`0700` temporary directory and the tunnel is owned by the
client connection. Verify the server host key and establish non-interactive SSH
authentication before launching a GUI or MCP process; the client will not accept
host keys or read authentication prompts from an MCP stdio stream.

The remote daemon executes pane shells with the remote account's operating-system
permissions. Anyone who can access its socket or authenticate as that SSH account
can invoke the daemon's manifest commands, including sending arbitrary shell
input. Use a dedicated unprivileged account and keep its socket private.

Remote and local daemon targets are selected explicitly. Saved profiles live in
`~/.config/symbiote/remote.json` with mode `0600`. Saves replace the file atomically
and preserve existing directory permissions. Only the `active` name is
changed when you switch; the app does not upload binaries from the profile
editor. `--socket PATH` or `SYMBIOTE_SOCKET` selects a local socket, while
`SYMBIOTE_SSH_HOST` together with `SYMBIOTE_REMOTE_SOCKET` opts into the
SSH-forwarded daemon for clients using the default target when `SYMBIOTE_SOCKET`
is unset. Environment variables therefore override the saved selection.

`sym remote setup --with-agent` writes an env file (`0600`), an MCP config, an
executable hook, and a generated skill under the server account's home directory.
Review those files on the server as you would any other agent configuration.

## State and configuration files

Workspace state is stored locally at `~/.symbiote/state.json` unless `SYMBIOTE_STATE` selects another path. Theme files and agent configuration are also local files. Back them up or remove them using normal user-level file permissions. Agent setup edits supported agent config files; inspect those changes if your configuration is customized.

## Unsigned macOS builds

Current public macOS app bundles are unsigned and not notarized. macOS may warn when opening them. Do not bypass platform protections unless you have reviewed and trust the source and release artifact. Checksums can detect accidental corruption, but only a trusted signature can establish publisher identity.

## Reporting a vulnerability

Please do not publish exploitable details in a public issue. Use GitHub's private vulnerability reporting for the repository if enabled; otherwise contact the maintainers through a private channel listed in the repository profile. Include the affected version, platform, steps to reproduce, and impact. Do not include real credentials or customer data.
