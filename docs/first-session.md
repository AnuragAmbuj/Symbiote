---
title: Your first session
description: Launch Symbiote, create a workspace, and use the UI and CLI together.
permalink: /first-session/
---

# Your first session

## Start the app

Open Symbiote from Applications on macOS or from the desktop app menu on Ubuntu. The app connects to the local `symd` daemon and starts it when needed. The daemon owns the shells, so closing the window does not terminate a command or shell.

The CLI can connect to the same workspace:

```sh
sym list
sym commands
```

If you built from source, keep the `sym` executable on your `PATH`. The default daemon socket is `$XDG_RUNTIME_DIR/symbiote/symd.sock`, or `~/.symbiote/symd.sock` when `XDG_RUNTIME_DIR` is not set.

## Organize your work

Use spaces to separate projects or contexts. A space contains tabs; each tab contains one or more panes. Create a new tab or split a pane from the toolbar or the app's keyboard shortcuts. A split can run its own shell and working directory.

For example, the CLI can split the focused pane and send a command:

```sh
sym pane.split --dir down --pane pane-1
sym pane.send --pane pane-2 --text "cargo test"
sym pane.send_keys --pane pane-2 --keys enter
sym pane.wait --pane pane-2 --pattern "test result" --timeout_ms 60000
sym pane.dump --pane pane-2
```

Pane IDs are examples; use `sym list` to see the IDs in your workspace. The wait command can match visible text or an agent state; it does not guarantee a shell process has completed unless you wait for output that signals completion.

## Use your shell normally

Symbiote sends keys to the focused pane's PTY. Pressing **Tab** requests completion from the shell; suggestions come from that shell and its configured completion plugins. Symbiote does not parse the command line or provide a shell-independent completion menu.

## Keep the session available

Close the app window when you need to hide it. The daemon and shells remain active. Reopen Symbiote to reconnect to the workspace. Quit the daemon explicitly only when you intend to stop all of its panes and shell processes.

Continue with [workspaces and panes]({{ '/workspaces/' | relative_url }}), or learn the [CLI and command manifest]({{ '/commands/' | relative_url }}).
