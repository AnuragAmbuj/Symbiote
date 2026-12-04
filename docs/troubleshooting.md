---
title: Troubleshooting
description: Diagnose installation, daemon startup, terminal rendering, Linux library, agent, and SSH connection problems.
permalink: /troubleshooting/
section: support and troubleshooting
---

# Troubleshooting

Start with the symptom below. When reporting a bug, include the operating system and version, CPU architecture, Symbiote version, relevant error text, and reproducible steps. Remove tokens, hostnames, private paths, and other sensitive values before sharing logs.

## The CLI says it cannot reach `symd`

The UI normally starts the daemon if it cannot connect. If you are using the CLI before opening the app, start it explicitly:

```sh
symd
sym list
```

Check that both commands run as the same user. Inspect `SYMBIOTE_SOCKET` and `XDG_RUNTIME_DIR`; the CLI and daemon must agree on the socket path. If you changed `SYMBIOTE_SOCKET`, export it in both environments. A stale socket after an unclean shutdown can prevent startup; first confirm no `symd` process is running, then remove only the socket path shown in the error.

## The UI opens but shows no workspace

1. Check whether `symd` is running and whether the UI and daemon use the same socket.
2. Open a terminal and try `sym list` with the same environment.
3. Check the daemon's stderr if you started it manually.
4. If state restoration is failing, back up `~/.symbiote/state.json` before testing with a separate `SYMBIOTE_STATE` path.

Do not delete workspace state as a first step; it may contain layout and theme preferences.

## A Linux app does not launch

Confirm the release architecture matches your machine (`x86_64` or `aarch64`) and install the Ubuntu runtime packages listed in [Installation]({{ '/installation/' | relative_url }}). From a terminal, run `~/.local/bin/sym-ui` to reveal loader and display errors. Check that an X11 or Wayland session is available and that Vulkan-capable graphics drivers are installed.

If the desktop launcher is missing, confirm `~/.local/share/applications/symbiote.desktop` exists. You can launch the executable directly while the desktop environment refreshes its application index.

## macOS blocks or warns about the app

The current bundles are unsigned and not notarized, so macOS can show an unidentified-developer warning. Verify that you downloaded the expected release asset and review the source before deciding whether to open it. The bundle does not disable Gatekeeper or install a signing identity.

## A split starts in the wrong directory

Local shells inherit their launch environment and working directory. Use the split command's `cwd` argument to request a directory, or navigate within the shell. For Remote Boxes, the working directory and shell come from the remote host.

## SSH connection fails

Test the connection outside Symbiote first:

```sh
ssh -vv your-host-alias
```

Check `~/.ssh/config`, key permissions, network access, port, host-key verification, and the authentication method. If a password-backed connection stops finding its credential, check that your OS keyring is running and unlocked. Remove and re-add the box if you intentionally need to replace the stored credential.

## Agent status does not appear

- Confirm the agent is running inside a Symbiote pane.
- Confirm `sym` is on the agent process's `PATH` and resolves to the intended installation.
- Run `sym list` and verify the pane ID.
- Use `sym agent.status --pane <pane-id> --state working --detail "checking integration"` to test the path manually.
- For hooks, inspect the agent's config and run `./hooks/hook_smoke.sh` from a source checkout.

## Terminal input or completion behaves unexpectedly

Symbiote sends terminal keys to the PTY. Shell-native completion, key bindings, and interactive programs may consume those keys. Check the shell's own configuration and whether the application enabled mouse reporting. Use **Shift** with mouse selection to override terminal mouse reporting.

## Still stuck?

Search existing [GitHub issues](https://github.com/AnuragAmbuj/Symbiote/issues) or open a new one with a minimal reproduction. For security concerns, see [Security model]({{ '/security/' | relative_url }}) and use a private reporting route rather than a public issue.
