---
title: Frequently asked questions
description: Quick answers about Symbiote's persistent sessions, shells, agents, SSH support, operating systems, and project status.
permalink: /faq/
section: common questions
---

# Frequently asked questions

## Does closing the window stop my shell?

No. The `symd` daemon owns panes and their PTY processes, so closing the desktop window does not stop them. Reopen the app to reconnect. Quitting the daemon or ending the operating-system session will stop local shells.

## Is Symbiote a shell or a shell replacement?

No. Symbiote is a desktop terminal workspace. Each pane starts a real shell in a PTY. Your shell, dotfiles, completion plugins, and command-line tools continue to provide shell behavior.

## How does it work with coding agents?

The CLI, MCP server, and supported lifecycle hooks let an agent interact with the same workspace. The daemon validates requests against the shared command manifest, while commands that send input still run as the local user's shell. Read [Agents and MCP]({{ '/agents/' | relative_url }}) and the [security model]({{ '/security/' | relative_url }}).

## Does Symbiote sandbox an agent?

No. Manifest validation limits which daemon commands a client can request; it is not a sandbox. A shell can run programs with the current user's operating-system permissions. Use the agent's own approval controls and do not connect untrusted agents to sensitive workspaces.

## Which operating systems and architectures are supported?

The project targets macOS 13 or newer and Linux desktop environments using X11 or Wayland. The published `v0.2.1` release has Apple Silicon and Intel macOS bundles and Ubuntu x86-64 and ARM64 tarballs. Windows support is planned, but no official Windows build is available yet. The current daemon transport and PTY implementation use Unix-domain sockets. See [Installation]({{ '/installation/' | relative_url }}) for dependencies and package details.

## Is the macOS app signed?

No. Current public bundles are unsigned and not notarized. macOS may display an unidentified-developer warning. Review the source and release artifact before deciding whether to open it.

## Does Symbiote include a shell or SSH server?

No. It uses the shell available to the current user. Remote Boxes use the local OpenSSH client to start remote shells. Remote daemon mode is different: it installs and supervises `symd` on the server and forwards its Unix socket over OpenSSH. See [Remote daemon]({{ '/remote-daemon/' | relative_url }}).

## Are terminal processes restored after reboot?

No. Workspace layout, identifiers, and settings are persisted, but PTY processes are operating-system processes. A reboot ends them. Use remote process managers such as `tmux` or `screen` when work needs to continue on another host or across a disconnect.

## Where are settings and workspace state stored?

Workspace state is in `~/.symbiote/state.json` by default. Set `SYMBIOTE_STATE` to use another state-file path. Imported themes are stored under `$XDG_CONFIG_HOME/symbiote/themes/`, or `~/.config/symbiote/themes/` when the XDG variable is unset.

## Does it require an account or paid service?

No account or paid service is required to use the open-source project or the GitHub Pages documentation site. The project is licensed under MIT.

## How can I contribute or report a problem?

Browse the [source repository](https://github.com/AnuragAmbuj/Symbiote), search [open issues](https://github.com/AnuragAmbuj/Symbiote/issues), or read the [troubleshooting guide]({{ '/troubleshooting/' | relative_url }}). Please use a private reporting route for security vulnerabilities.
