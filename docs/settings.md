---
title: Settings, profiles, and TOML config
description: Customize terminal behavior, built-in and custom profiles, fonts, colors, and ~/.config/symbiote/config.toml.
permalink: /settings/
---

# Settings, profiles, and TOML config

Open **Settings** from the toolbar gear icon, the app menu, or with <kbd>⌘</kbd><kbd>,</kbd> (<kbd>Ctrl</kbd>+<kbd>,</kbd> on Linux). Changes update the live daemon immediately and persist with your workspace state.

## Servers

**Settings → Servers** manages the remote daemon profiles described in
[Remote daemon]({{ '/remote-daemon/' | relative_url }}). The list shows the local
daemon and every saved SSH endpoint, with the active target marked. You can:

- **Use** a profile, or **Use local** to switch back. The app reconnects
  immediately; the CLI and MCP server follow the same saved selection on their
  next connection.
- **Add server profile** or **Edit** a profile: name, SSH host, absolute remote
  socket, port, identity file, and optional OpenSSH config file. **Save & use**
  validates the fields, writes the `0600` profile store, and switches to it.
- **Remove** a profile. Removing the active profile keeps the others and falls
  back to the local daemon.

The app manages profiles that are already installed. It does not upload a
binary; install or upgrade a server from a terminal with `sym remote setup`
(see [Remote daemon]({{ '/remote-daemon/' | relative_url }})). If
`SYMBIOTE_SOCKET` or `SYMBIOTE_SSH_HOST` is set, the
tab shows a warning because the environment overrides the saved selection until
the app is restarted without it.

## Terminal Profiles

**Settings → Terminal** includes five one-click presets out of the box, plus any custom `[profiles.<name>]` blocks you define in `config.toml`:

- **Default**: Balanced dark `symbiote-night` workspace (`SF Mono`, `block` cursor, `8pt` padding, `96%` opacity).
- **Compact**: Tighter padding (`4pt`), `1.12×` line height, `bar` cursor, and `25k` scrollback for dense multi-pane layouts.
- **Presentation**: High-legibility `16pt` type (`1.30×` line height, `16pt` padding, `100%` opacity) for demos and screen sharing.
- **High Contrast**: Enforces `7.0:1` minimum contrast (`100%` opacity, `1.25×` line height, steady `block` cursor).
- **Liquid Glass**: Translucent `84%` terminal background opacity over macOS blurred window backing.

## Appearance & Typography

- **Appearance**: Switch between bundled presets (`symbiote-night`, `symbiote-day`, `tokyo-night`, `catppuccin-mocha`, `catppuccin-latte`, `gruvbox-dark`, `nord`, `dracula`, `rose-pine`, `one-dark`, `solarized-dark`, `solarized-light`) or import any Ghostty-compatible `.conf` file. Live WCAG 2.x contrast ratios cover Terminal FG/BG, Terminal Dim/BG, Chrome Text/Surface, Muted/Surface, Muted/Raised, and Accent/On-Accent.
- **Typography**: Search installed monospace and Nerd Font families with live terminal preview cards and point-size presets (`11pt`–`20pt` or decimal sizes via profiles/`config.toml`). Set `SYMBIOTE_FONT` to override the initial startup font.

## Terminal Options in Settings

All runtime terminal controls in **Settings → Terminal** are organized into compact grouped matte rows (**Profile**, **Cursor & Display**, **Input & Behavior**, **Shell & Buffer**, and **config.toml**) with sliding toggle switches, joined segmented selectors, and `‹ value ›` steppers mapped directly to `theme.terminal.set`:

| Option | Keys / Values | Effect |
| --- | --- | --- |
| **Cursor Style** | `block`, `bar`, `underline` | Shape of the active terminal cursor. |
| **Cursor Blink** | `true` / `false` | Blink cursor while the pane holds focus. |
| **Pane Padding** | `0pt` – `16pt` (up to `64`) | Inner margin around the terminal grid. |
| **Line Height** | `1.05×` – `1.40×` | Vertical line-height multiplier for terminal rows. |
| **Background Opacity** | `75%` – `100%` (`0.40..1.00`) | Terminal background opacity over Liquid Glass backing. |
| **Minimum Contrast** | `Off`, `1.5:1` – `7.0:1` | Warn when palette colors or dim text fall below target contrast. |
| **Bold Is Bright** | `true` / `false` | Render bold ANSI colors `0–7` using bright slots `8–15`. |
| **Scrollback History** | `1k` – `100k` (up to `1,000,000`) | History line capacity retained by newly spawned panes. |
| **Bell Mode** | `badge`, `flash`, `silent` | How BEL (`\x07`) events surface in the workspace UI. |
| **Copy on Select** | `true` / `false` | Automatically copy dragged text selections on mouse release. |
| **Option as Alt** | `true` / `false` | Send `Esc+key` Meta sequences when holding macOS Option. |
| **Confirm on Close** | `true` / `false` | Prompt before closing panes with an active running process. |
| **Login Shell** | `true` / `false` | Spawn local shells with `-l` (when `shell_args` is unset). |
| **Scroll Multiplier** | `0.5×` – `2.0×` (`0.25..5.0`) | Scrollback speed multiplier for mouse wheel & trackpad. |

## TOML Configuration (`config.toml`)

Power-user options outside the Settings UI live in `~/.config/symbiote/config.toml` (overridable via `$SYMBIOTE_CONFIG` or `$XDG_CONFIG_HOME/symbiote/config.toml`). Edit the file and click **Reload config.toml** in **Settings → Terminal**, or run `sym config.reload`:

```toml
[appearance]
theme = "tokyo-night"
background_opacity = 0.92

[fonts]
mono = "JetBrains Mono"
mono_size = 13.0
line_height = 1.20

[terminal]
shell = "/bin/zsh"
shell_args = ["-l"]
cwd = "~/Developer"
term = "xterm-256color"
cursor_style = "bar"
bold_is_bright = true
copy_on_select = false
option_as_alt = true
word_separators = " ()[]{}'\",;"

[terminal.env]
EDITOR = "nvim"
PAGER = "less -R"

[profiles.work]
description = "Compact multi-pane coding setup"
theme = "tokyo-night"
font = "JetBrains Mono"
font_size = 12.5
cursor_style = "bar"
padding = 6.0
scrollback = 50000
background_opacity = 0.94
```

## Ghostty `.conf` Theme Import

Use **Settings → Appearance → Import Theme** to import Ghostty themes (`$XDG_CONFIG_HOME/symbiote/themes/`). Symbiote also reads `[ui]`, `[ui.fonts]`, and `[terminal]` sections and validates every key cleanly.

## Shell Completion & Titles

Tab completion is passed directly to the PTY so zsh, bash, fish, and CLI completion scripts work natively. Tab titles follow OSC title sequences or fall back to the active working directory and Git branch.
