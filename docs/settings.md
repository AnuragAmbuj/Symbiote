---
title: Settings and themes
description: Customize terminal behavior, fonts, colors, and imported Ghostty-compatible themes.
permalink: /settings/
---

# Settings and themes

Open **Settings** from the app menu or toolbar. Built-in and imported themes control the app's palette and supported terminal appearance. Terminal controls are also available directly in the Terminal settings pane.

## Terminal options

- **Monospace font and size** affect terminal text.
- **Cursor style** selects the terminal cursor shape.
- **Pane padding** changes space around the terminal grid.
- **Minimum contrast** adjusts the renderer's contrast treatment.
- **Scrollback** sets the history limit for new panes. Existing pane histories are not resized.

The settings UI sends supported changes to the daemon. The active imported theme file is updated for font and terminal-option edits; built-in themes remain read-only. Workspace state, including the resolved theme, is saved locally and restored on startup.

## Advanced theme configuration

Use **Settings → Appearance → Import Theme** to import a Ghostty-compatible `.conf` theme. Symbiote reads Ghostty palette keys and its own `[ui]`, `[ui.fonts]`, and `[terminal]` sections. Unknown keys and values outside the supported numeric ranges are rejected.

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

Imported themes live under `$XDG_CONFIG_HOME/symbiote/themes/`, or `~/.config/symbiote/themes/` when the XDG variable is unset. Built-in themes are not overwritten.

### Which value wins?

On startup, Symbiote restores the saved workspace state from `~/.symbiote/state.json` (or the file named by `$SYMBIOTE_STATE`). That saved state includes the active, resolved theme and takes precedence over the imported theme's original defaults. Importing or selecting another theme replaces the active theme; subsequent supported Settings edits update the saved workspace and imported file.

## Completion and titles

Tab completion is handled by the shell in the focused pane. Install or configure completion using the instructions for that shell; Symbiote passes Tab through the PTY unchanged.

Tab titles follow an OSC title sent by the active pane, or its working directory and Git branch when no title is supplied. `tab.rename` sets a persistent title and disables automatic title updates for that tab.

## Appearance profiles

Built-in and imported themes provide appearance profiles. A separate terminal-profile layer is not currently supported.
