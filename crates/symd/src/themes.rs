//! Built-in Ghostty-compatible themes (`theme/v1`) shipped with `symd`.
//!
//! Every preset sets both the 16-colour terminal palette and Symbiote's `[ui]`
//! and `[terminal]` tokens so switching themes updates panes and chrome in one
//! repaint.

use std::path::PathBuf;

use sym_protocol::Theme;

/// Directory for user-imported themes (`theme.import`).
pub fn themes_dir() -> PathBuf {
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(config).join("symbiote").join("themes");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("symbiote").join("themes")
}

/// Rewrite an imported theme after a Settings edit; built-in themes stay read-only.
pub fn save_user_theme(theme: &Theme) -> Result<(), String> {
    let name = &theme.name;
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err("theme name must be a single file name".into());
    }
    let path = themes_dir().join(format!("{name}.conf"));
    if !path.exists() {
        return Ok(());
    }
    let mut document = theme.to_ghostty();
    document.push_str(&theme.to_extensions());
    let temp = path.with_extension(format!("conf.tmp.{}", std::process::id()));
    std::fs::write(&temp, document)
        .map_err(|err| format!("cannot write theme config {}: {err}", temp.display()))?;
    std::fs::rename(&temp, &path).map_err(|err| {
        let _ = std::fs::remove_file(&temp);
        format!("cannot update theme config {}: {err}", path.display())
    })
}

struct Preset {
    name: &'static str,
    body: &'static str,
}

const PRESETS: &[Preset] = &[
    Preset {
        name: "symbiote-day",
        body: "\
background = #f7f7fb
foreground = #2b2b3c
cursor-color = #2b6cb0
cursor-text = #f7f7fb
selection-background = #cfd8ea
selection-foreground = #1a1a26
palette = 0=#2b2b3c
palette = 1=#c0392b
palette = 2=#2f7d32
palette = 3=#a86800
palette = 4=#2b6cb0
palette = 5=#8e44ad
palette = 6=#0f7b8a
palette = 7=#5b6070
palette = 8=#8b8fa3
palette = 9=#d14b3c
palette = 10=#3f9450
palette = 11=#c28000
palette = 12=#3b7fd4
palette = 13=#a157c0
palette = 14=#1f95a6
palette = 15=#2b2b3c
[ui]
surface = #fdfdfd
raised = #eef0f6
border = #d7dbe6
text = #23232f
muted = #5f6478
accent = #2b6cb0
on-accent = #ffffff
attention = #b3202a
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "tokyo-night",
        body: "\
background = #1a1b26
foreground = #c0caf5
cursor-color = #c0caf5
cursor-text = #1a1b26
selection-background = #283457
selection-foreground = #c0caf5
palette = 0=#15161e
palette = 1=#f7768e
palette = 2=#9ece6a
palette = 3=#e0af68
palette = 4=#7aa2f7
palette = 5=#bb9af7
palette = 6=#7dcfff
palette = 7=#a9b1d6
palette = 8=#414868
palette = 9=#f7768e
palette = 10=#9ece6a
palette = 11=#e0af68
palette = 12=#7aa2f7
palette = 13=#bb9af7
palette = 14=#7dcfff
palette = 15=#c0caf5
[ui]
surface = #1a1b26
raised = #16161e
border = #292e42
text = #c0caf5
muted = #7b81a7
accent = #7aa2f7
on-accent = #15161e
attention = #f7768e
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "catppuccin-mocha",
        body: "\
background = #1e1e2e
foreground = #cdd6f4
cursor-color = #f5e0dc
cursor-text = #1e1e2e
selection-background = #45475a
selection-foreground = #cdd6f4
palette = 0=#45475a
palette = 1=#f38ba8
palette = 2=#a6e3a1
palette = 3=#f9e2af
palette = 4=#89b4fa
palette = 5=#f5c2e7
palette = 6=#94e2d5
palette = 7=#bac2de
palette = 8=#585b70
palette = 9=#f38ba8
palette = 10=#a6e3a1
palette = 11=#f9e2af
palette = 12=#89b4fa
palette = 13=#f5c2e7
palette = 14=#94e2d5
palette = 15=#a6adc8
[ui]
surface = #1e1e2e
raised = #181825
border = #313244
text = #cdd6f4
muted = #a6adc8
accent = #89b4fa
on-accent = #11111b
attention = #f38ba8
radius = 8
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "catppuccin-latte",
        body: "\
background = #eff1f5
foreground = #4c4f69
cursor-color = #dc8a78
cursor-text = #eff1f5
selection-background = #ccd0da
selection-foreground = #4c4f69
palette = 0=#5c5f77
palette = 1=#d20f39
palette = 2=#348a22
palette = 3=#ad6b00
palette = 4=#1e66f5
palette = 5=#b83d95
palette = 6=#179299
palette = 7=#4c4f69
palette = 8=#6c6f85
palette = 9=#d20f39
palette = 10=#348a22
palette = 11=#ad6b00
palette = 12=#1e66f5
palette = 13=#8839ef
palette = 14=#179299
palette = 15=#4c4f69
[ui]
surface = #eff1f5
raised = #e6e9ef
border = #ccd0da
text = #4c4f69
muted = #65687d
accent = #1e66f5
on-accent = #ffffff
attention = #d20f39
radius = 8
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "gruvbox-dark",
        body: "\
background = #282828
foreground = #ebdbb2
cursor-color = #ebdbb2
cursor-text = #282828
selection-background = #504945
selection-foreground = #ebdbb2
palette = 0=#282828
palette = 1=#fb4934
palette = 2=#b8bb26
palette = 3=#fabd2f
palette = 4=#83a598
palette = 5=#d3869b
palette = 6=#8ec07c
palette = 7=#d5c4a1
palette = 8=#665c54
palette = 9=#fb4934
palette = 10=#b8bb26
palette = 11=#fabd2f
palette = 12=#83a598
palette = 13=#d3869b
palette = 14=#8ec07c
palette = 15=#ebdbb2
[ui]
surface = #282828
raised = #1d2021
border = #3c3836
text = #ebdbb2
muted = #a89984
accent = #fe8019
on-accent = #1d2021
attention = #fb4934
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "nord",
        body: "\
background = #2e3440
foreground = #eceff4
cursor-color = #88c0d0
cursor-text = #2e3440
selection-background = #434c5e
selection-foreground = #eceff4
palette = 0=#3b4252
palette = 1=#e06c75
palette = 2=#a3be8c
palette = 3=#ebcb8b
palette = 4=#81a1c1
palette = 5=#b48ead
palette = 6=#88c0d0
palette = 7=#e5e9f0
palette = 8=#4c566a
palette = 9=#e06c75
palette = 10=#a3be8c
palette = 11=#ebcb8b
palette = 12=#81a1c1
palette = 13=#b48ead
palette = 14=#8fbcbb
palette = 15=#eceff4
[ui]
surface = #2e3440
raised = #242933
border = #3b4252
text = #eceff4
muted = #9aa5ba
accent = #88c0d0
on-accent = #242933
attention = #bf616a
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "dracula",
        body: "\
background = #282a36
foreground = #f8f8f2
cursor-color = #f8f8f2
cursor-text = #282a36
selection-background = #44475a
selection-foreground = #f8f8f2
palette = 0=#21222c
palette = 1=#ff5555
palette = 2=#50fa7b
palette = 3=#f1fa8c
palette = 4=#8be9fd
palette = 5=#ff79c6
palette = 6=#8be9fd
palette = 7=#f8f8f2
palette = 8=#6272a4
palette = 9=#ff6e6e
palette = 10=#69ff94
palette = 11=#ffffa5
palette = 12=#d6acff
palette = 13=#ff92df
palette = 14=#a4ffff
palette = 15=#ffffff
[ui]
surface = #282a36
raised = #21222c
border = #383a59
text = #f8f8f2
muted = #93a1d1
accent = #bd93f9
on-accent = #1e1f29
attention = #ff5555
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "rose-pine",
        body: "\
background = #191724
foreground = #e0def4
cursor-color = #ebbcba
cursor-text = #191724
selection-background = #2a283e
selection-foreground = #e0def4
palette = 0=#26233a
palette = 1=#eb6f92
palette = 2=#9ccfd8
palette = 3=#f6c177
palette = 4=#3e8fb0
palette = 5=#c4a7e7
palette = 6=#ebbcba
palette = 7=#e0def4
palette = 8=#6e6a86
palette = 9=#eb6f92
palette = 10=#9ccfd8
palette = 11=#f6c177
palette = 12=#3e8fb0
palette = 13=#c4a7e7
palette = 14=#ebbcba
palette = 15=#e0def4
[ui]
surface = #191724
raised = #1f1d2e
border = #26233a
text = #e0def4
muted = #908caa
accent = #c4a7e7
on-accent = #191724
attention = #eb6f92
radius = 8
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "one-dark",
        body: "\
background = #282c34
foreground = #abb2bf
cursor-color = #528bff
cursor-text = #282c34
selection-background = #3e4451
selection-foreground = #abb2bf
palette = 0=#282c34
palette = 1=#e06c75
palette = 2=#98c379
palette = 3=#e5c07b
palette = 4=#61afef
palette = 5=#c678dd
palette = 6=#56b6c2
palette = 7=#abb2bf
palette = 8=#5c6370
palette = 9=#e06c75
palette = 10=#98c379
palette = 11=#e5c07b
palette = 12=#61afef
palette = 13=#c678dd
palette = 14=#56b6c2
palette = 15=#ffffff
[ui]
surface = #282c34
raised = #21252b
border = #353b45
text = #abb2bf
muted = #8e939b
accent = #61afef
on-accent = #1e2227
attention = #e06c75
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "solarized-dark",
        body: "\
background = #002b36
foreground = #93a1a1
cursor-color = #93a1a1
cursor-text = #002b36
selection-background = #073642
selection-foreground = #eee8d5
palette = 0=#073642
palette = 1=#dc322f
palette = 2=#859900
palette = 3=#b58900
palette = 4=#268bd2
palette = 5=#d33682
palette = 6=#2aa198
palette = 7=#eee8d5
palette = 8=#586e75
palette = 9=#cb4b16
palette = 10=#859900
palette = 11=#b58900
palette = 12=#268bd2
palette = 13=#6c71c4
palette = 14=#2aa198
palette = 15=#fdf6e3
[ui]
surface = #002b36
raised = #073642
border = #174956
text = #eee8d5
muted = #8b9b9d
accent = #268bd2
on-accent = #fdf6e3
attention = #dc322f
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
    Preset {
        name: "solarized-light",
        body: "\
background = #fdf6e3
foreground = #586e75
cursor-color = #586e75
cursor-text = #fdf6e3
selection-background = #eee8d5
selection-foreground = #073642
palette = 0=#073642
palette = 1=#dc322f
palette = 2=#5c7300
palette = 3=#8c6800
palette = 4=#268bd2
palette = 5=#c22970
palette = 6=#1f857e
palette = 7=#586e75
palette = 8=#657b83
palette = 9=#cb4b16
palette = 10=#5c7300
palette = 11=#8c6800
palette = 12=#268bd2
palette = 13=#6c71c4
palette = 14=#1f857e
palette = 15=#002b36
[ui]
surface = #fdf6e3
raised = #eee8d5
border = #dcd5c0
text = #485b61
muted = #586c73
accent = #268bd2
on-accent = #ffffff
attention = #dc322f
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
    },
];

/// Every theme name that can be activated: built-ins plus imported `.conf` files.
pub fn theme_names() -> Vec<String> {
    let mut names = vec!["symbiote-night".to_string()];
    for preset in PRESETS {
        names.push(preset.name.to_string());
    }
    if let Ok(entries) = std::fs::read_dir(themes_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("conf")
                && let Some(stem) = path.file_stem()
            {
                let name = stem.to_string_lossy().to_string();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.sort();
    names
}

/// Load a theme by name, `None` when no such theme is installed.
pub fn load_theme(name: &str) -> Option<Theme> {
    if name == "symbiote-night" {
        return Some(Theme::default());
    }
    if let Some(preset) = PRESETS.iter().find(|preset| preset.name == name) {
        return Theme::parse(preset.name, preset.body).ok();
    }
    let path = themes_dir().join(format!("{name}.conf"));
    let text = std::fs::read_to_string(path).ok()?;
    let mut theme = Theme::parse(name, &text).ok()?;
    theme.name = name.to_string();
    Some(theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_themes_meet_aa_for_selected_contrast_roles() {
        assert!(load_theme("symbiote-night").is_some());
        let themes = std::iter::once(Theme::default()).chain(PRESETS.iter().map(|preset| {
            Theme::parse(preset.name, preset.body)
                .unwrap_or_else(|err| panic!("preset {} failed: {err}", preset.name))
        }));

        for theme in themes {
            let warnings = theme.contrast_warnings();
            assert!(
                warnings.is_empty(),
                "{} had contrast warnings: {warnings:?}",
                theme.name
            );
            let muted = sym_protocol::Rgb::parse(&theme.chrome.muted).expect("muted color");
            let surface = sym_protocol::Rgb::parse(&theme.chrome.surface).expect("surface color");
            let raised = sym_protocol::Rgb::parse(&theme.chrome.raised).expect("raised color");
            let dim_ratio = theme
                .effective_dim_foreground()
                .contrast(theme.palette.background);

            assert!(
                muted.contrast(surface) >= 4.5,
                "{} muted/surface is below AA",
                theme.name
            );
            assert!(
                muted.contrast(raised) >= 4.5,
                "{} muted/raised is below AA",
                theme.name
            );
            assert!(
                dim_ratio >= 4.5,
                "{} terminal DIM/background is {dim_ratio:.2}:1",
                theme.name
            );
        }
    }
}
