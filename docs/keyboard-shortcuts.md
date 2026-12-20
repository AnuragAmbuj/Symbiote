---
title: Keyboard shortcuts
description: A practical reference for Symbiote's desktop navigation, tab, pane, terminal, and settings shortcuts.
permalink: /keyboard-shortcuts/
section: keyboard reference
---

# Keyboard shortcuts

Shortcuts are designed to keep workspace navigation close to the keyboard. On macOS, `⌘` means Command and `⌥` means Option. In the current Linux bindings, the general command modifier is `Ctrl+Shift` and the directional focus modifier is `Ctrl+Alt`. The app also shows its shortcut list in **Settings → Shortcuts**; use that in-app list as the final reference for your build.

## Workspace navigation

| Action | macOS | Linux |
| --- | --- | --- |
| Open command palette | `⌘K` | `Ctrl+Shift+K` |
| Open settings | `⌘,` | `Ctrl+Shift+,` |
| Toggle sidebar | `⌘\\` or `⌘B` | `Ctrl+Shift+\\` or `Ctrl+Shift+B` |
| Switch to tab 1–9 | `⌘1`…`⌘9` | `Ctrl+Shift+1`…`Ctrl+Shift+9` |
| Switch to space 1–9 | `⌘⌃1`…`⌘⌃9` | `Ctrl+Alt+1`…`Ctrl+Alt+9` |
| Cycle spaces | Use the sidebar or command palette | Use the sidebar or command palette |

## Tabs and spaces

| Action | macOS | Linux |
| --- | --- | --- |
| New tab | `⌘T` | `Ctrl+Shift+T` |
| New space | `⌘N` | `Ctrl+Shift+N` |
| New window | `⌘⇧N` | `Ctrl+Shift+N` |
| New tab group | `⌘G` | `Ctrl+Shift+G` |
| Next / previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Close focused pane (or final pane's tab) | `⌘W` | `Ctrl+Shift+W` |
| Close active tab | `⌘⇧W` | `Ctrl+Alt+W` |

Tab groups can also be navigated with `⌃⌥⇥` and `⌘⌃G` on macOS, or `Ctrl+Alt+Tab` on Linux. Group actions and shortcuts may vary with the focused control; the command palette is a useful discovery path.

## Panes

| Action | macOS | Linux |
| --- | --- | --- |
| Split left, right, up, or down | `⌘` + arrow | `Ctrl+Shift` + arrow |
| Split right | `⌘D` | `Ctrl+Shift+D` |
| Focus next / previous pane | `⌘]` / `⌘[` | `Ctrl+Shift+]` / `Ctrl+Shift+[` |
| Focus geometric neighbor | `⌘⌥` + arrow | `Ctrl+Alt` + arrow |
| Zoom / restore pane | `⌘Z` or `⌘Return` | `Ctrl+Shift+Z` or `Ctrl+Shift+Enter` |

Drag split dividers to resize panes. The CLI also supports `pane.resize_split`, `pane.swap`, and `pane.move`; see the [CLI reference]({{ '/commands/' | relative_url }}).

## Terminal and appearance

| Action | macOS | Linux |
| --- | --- | --- |
| Copy selection / paste | `⌘C` / `⌘V` | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Find in scrollback | `⌘F` | `Ctrl+Shift+F` |
| Open URL, file path, or OSC 8 link | `⌘Click` | `Ctrl+Click` |
| Select word / select line | Double-click / triple-click | Double-click / triple-click |
| Increase / decrease font | `⌘=` / `⌘-` | `Ctrl+Shift+=` / `Ctrl+Shift+-` |
| Reset font size | `⌘0` | `Ctrl+Shift+0` |
| Send shell completion | `Tab` | `Tab` |

Typing into a scrolled-up pane automatically snaps the viewport back to the live prompt. Dragging files or folders from Finder or your Linux file manager onto a pane pastes their shell-escaped paths. Modified `Shift+Enter`, `Ctrl+Enter`, `Shift+Space`, and `Shift+Backspace` emit Kitty CSI u sequences so modern TUI agents (Claude Code, OpenCode, Neovim) distinguish newlines from submit. GPUI `EntityInputHandler` provides inline preedit composition for dead keys and CJK IMEs.

Tab is forwarded to the focused shell through its PTY. Completion behavior comes from your shell and its plugins. When an application uses mouse reporting, hold **Shift** while selecting text to use the terminal's local selection behavior.

> **Shortcut conflict?** A shell, desktop environment, or input method may reserve a key combination. Check **Settings → Shortcuts** and use the command palette (`⌘K` / `Ctrl+Shift+K`) to find the corresponding action.
