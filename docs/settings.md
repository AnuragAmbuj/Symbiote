---
title: Settings and themes
description: Customize terminal behavior, fonts, colors, and imported Ghostty-compatible themes.
permalink: /settings/
---

# Settings and themes

Open **Settings** from the app menu or toolbar. The settings window groups controls by Appearance, Typography, Terminal, Agents, and Shortcuts. Use **⌘,** on macOS or the platform command modifier shown in the shortcut list to open it. Most changes update the shared workspace through the daemon.

## Appearance

Choose a built-in theme or import a Ghostty-compatible `.conf` file. A theme affects the terminal palette and supported interface colors; palette-indexed terminal content can be redrawn in the new colors without restarting the shell. The bundled presets include light and dark appearances. Contrast tools help review readability, but you should still choose colors that work for your display and vision.

## Typography

Choose a monospace font family and point size for terminal cells. If a requested family is unavailable, the renderer uses its font fallback behavior. Installed fonts are provided by the operating system; Symbiote does not bundle commercial fonts. Set `SYMBIOTE_FONT` in the environment to provide an initial font override.

## Terminal options

- **Monospace font and size** affect terminal text.
- **Cursor style** selects the terminal cursor shape.
- **Pane padding** changes space around the terminal grid.
- **Minimum contrast** adjusts the renderer's contrast treatment.
- **Scrollback** sets the history limit for new panes. Existing pane histories are not resized.

The settings UI sends supported changes to the daemon. Cursor shape supports `block`, `bar`, and `underline`. Pane padding is measured in points; minimum contrast can be set to zero to disable the renderer treatment. Scrollback is a per-pane line limit and a settings change applies to new panes; existing pane histories are not resized. The active imported theme file is updated for supported font and terminal-option edits; built-in themes remain read-only. Workspace state, including the resolved theme, is saved locally and restored on startup.

## Advanced theme configuration

Use **Settings → Appearance → Import Theme** to import a Ghostty-compatible `.conf` theme. Symbiote reads Ghostty palette keys and its own `[ui]`, `[ui.fonts]`, and `[terminal]` sections. Unknown keys and values outside supported ranges are rejected. The custom sections accept these keys:

| Section | Keys |
| --- | --- |
| `[ui]` | `surface`, `raised`, `border`, `text`, `muted`, `accent`, `on-accent`, `attention`, `radius` |
| `[ui.fonts]` | `ui`, `mono`, `ui-size`, `mono-size`, `line-height` |
| `[terminal]` | `padding`, `cursor-style`, `min-contrast`, `scrollback` |

```conf
background = #16161e
foreground = #c0caf5

[ui]
accent = #7aa2f7
on-accent = #16161e

[ui.fonts]
mono = "SF Mono"
mono-size = 13

[terminal]
cursor-style = bar
padding = 12
min-contrast = 4.5
scrollback = 25000
```

Imported themes live under `$XDG_CONFIG_HOME/symbiote/themes/`, or `~/.config/symbiote/themes/` when the XDG variable is unset. Built-in themes are not overwritten. An invalid theme is rejected rather than partially applied.

### Which value wins?

On startup, Symbiote restores the saved workspace state from `~/.symbiote/state.json` (or the file named by `$SYMBIOTE_STATE`). That saved state includes the active, resolved theme and takes precedence over the imported theme's original defaults. Importing or selecting another theme replaces the active theme; subsequent supported Settings edits update the saved workspace and imported file.

## Completion and titles

Tab completion is handled by the shell in the focused pane. Install or configure completion using the instructions for that shell; Symbiote passes Tab through the PTY unchanged.

Tab titles follow an OSC title sent by the active pane, or its working directory and Git branch when no title is supplied. `tab.rename` sets a persistent title and disables automatic title updates for that tab.

## Agent setup and shortcuts

The Agents pane detects supported installations and offers a one-click setup for hooks, MCP, and generated skill files. Read [Agents and MCP]({{ '/agents/' | relative_url }}) before enabling an integration. The Shortcuts pane lists current keyboard bindings. A full quick-reference table is available in [Keyboard shortcuts]({{ '/keyboard-shortcuts/' | relative_url }}).

Built-in and imported themes provide appearance profiles. Separate named terminal-profile switching is not currently supported.
