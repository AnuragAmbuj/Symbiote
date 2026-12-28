//! TOML configuration (`~/.config/symbiote/config.toml`) and terminal profiles.
//!
//! Settings shown in the UI can override live state, while power-user options
//! (`shell`, `shell_args`, `cwd`, `term`, `env`, `word_separators`, custom
//! `[profiles.<name>]`, etc.) live cleanly in `config.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme::Theme;

/// Named profile preset (built-in or user-defined in `[profiles.<name>]`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub name: String,
    pub description: String,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub cursor_style: Option<String>,
    pub cursor_blink: Option<bool>,
    pub padding: Option<f32>,
    pub min_contrast: Option<f32>,
    pub scrollback: Option<usize>,
    pub background_opacity: Option<f32>,
    pub background_image: Option<String>,
    pub background_image_opacity: Option<f32>,
    pub bold_is_bright: Option<bool>,
    pub bell_mode: Option<String>,
    pub copy_on_select: Option<bool>,
    pub option_as_alt: Option<bool>,
    pub confirm_on_close: Option<bool>,
    pub login_shell: Option<bool>,
    pub scroll_multiplier: Option<f32>,
    pub shell: Option<String>,
    pub cwd: Option<String>,
}

/// Complete TOML user configuration (`config.toml`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfig {
    pub theme: Option<String>,
    pub mono_font: Option<String>,
    pub mono_size: Option<f32>,
    pub line_height: Option<f32>,
    pub ui_font: Option<String>,
    pub ui_size: Option<f32>,
    pub shell: Option<String>,
    pub shell_args: Vec<String>,
    pub cwd: Option<String>,
    pub term: String,
    pub env: BTreeMap<String, String>,
    pub cursor_style: Option<String>,
    pub cursor_blink: Option<bool>,
    pub padding: Option<f32>,
    pub min_contrast: Option<f32>,
    pub scrollback: Option<usize>,
    pub background_opacity: Option<f32>,
    pub background_image: Option<String>,
    pub background_image_opacity: Option<f32>,
    pub bold_is_bright: Option<bool>,
    pub bell_mode: Option<String>,
    pub copy_on_select: Option<bool>,
    pub option_as_alt: Option<bool>,
    pub confirm_on_close: Option<bool>,
    pub login_shell: Option<bool>,
    pub scroll_multiplier: Option<f32>,
    pub word_separators: Option<String>,
    pub active_profile: Option<String>,
    pub profiles: BTreeMap<String, ProfileConfig>,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            theme: None,
            mono_font: None,
            mono_size: None,
            line_height: None,
            ui_font: None,
            ui_size: None,
            shell: None,
            shell_args: Vec::new(),
            cwd: None,
            term: "xterm-256color".to_string(),
            env: BTreeMap::new(),
            cursor_style: None,
            cursor_blink: None,
            padding: None,
            min_contrast: None,
            scrollback: None,
            background_opacity: None,
            background_image: None,
            background_image_opacity: None,
            bold_is_bright: None,
            bell_mode: None,
            copy_on_select: None,
            option_as_alt: None,
            confirm_on_close: None,
            login_shell: None,
            scroll_multiplier: None,
            word_separators: None,
            active_profile: None,
            profiles: BTreeMap::new(),
        }
    }
}

/// Built-in terminal customization profiles available out of the box.
pub fn builtin_profiles() -> Vec<ProfileConfig> {
    vec![
        ProfileConfig {
            name: "Default".into(),
            description: "Balanced dark/light terminal defaults (13pt, 8pt pad, 10k scrollback)"
                .into(),
            font_size: Some(13.0),
            line_height: Some(1.20),
            cursor_style: Some("block".into()),
            cursor_blink: Some(true),
            padding: Some(8.0),
            min_contrast: Some(3.0),
            scrollback: Some(10_000),
            background_opacity: Some(0.96),
            bold_is_bright: Some(true),
            bell_mode: Some("badge".into()),
            confirm_on_close: Some(true),
            ..Default::default()
        },
        ProfileConfig {
            name: "Compact".into(),
            description: "Dense splits and coding view (11.5pt, 4pt pad, bar cursor, 25k lines)"
                .into(),
            font_size: Some(12.0),
            line_height: Some(1.12),
            cursor_style: Some("bar".into()),
            cursor_blink: Some(true),
            padding: Some(4.0),
            min_contrast: Some(3.0),
            scrollback: Some(25_000),
            background_opacity: Some(0.95),
            bold_is_bright: Some(true),
            ..Default::default()
        },
        ProfileConfig {
            name: "Presentation".into(),
            description: "Large readable type for demos & screen sharing (18pt, 14pt pad, opaque)"
                .into(),
            font_size: Some(18.0),
            line_height: Some(1.30),
            cursor_style: Some("block".into()),
            cursor_blink: Some(false),
            padding: Some(14.0),
            min_contrast: Some(4.5),
            background_opacity: Some(1.0),
            bold_is_bright: Some(true),
            ..Default::default()
        },
        ProfileConfig {
            name: "High Contrast".into(),
            description:
                "Maximum legibility (WCAG AAA 7:1 contrast floor, solid backing, underline)".into(),
            font_size: Some(14.0),
            line_height: Some(1.25),
            cursor_style: Some("underline".into()),
            cursor_blink: Some(false),
            padding: Some(10.0),
            min_contrast: Some(7.0),
            background_opacity: Some(1.0),
            bold_is_bright: Some(true),
            ..Default::default()
        },
        ProfileConfig {
            name: "Liquid Glass".into(),
            description:
                "Translucent macOS vibrancy backdrop with crisp bar cursor & copy-on-select".into(),
            font_size: Some(13.0),
            line_height: Some(1.20),
            cursor_style: Some("bar".into()),
            cursor_blink: Some(true),
            padding: Some(10.0),
            min_contrast: Some(3.0),
            background_opacity: Some(0.84),
            copy_on_select: Some(true),
            ..Default::default()
        },
    ]
}

/// Resolve the TOML config path (`$SYMBIOTE_CONFIG`, `$XDG_CONFIG_HOME/symbiote/config.toml`,
/// or `~/.config/symbiote/config.toml`).
pub fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var("SYMBIOTE_CONFIG") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("symbiote").join("config.toml");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("symbiote").join("config.toml")
}

/// Default well-commented `config.toml` template documenting options outside the Settings UI.
pub fn default_toml_template() -> String {
    r#"# Symbiote configuration (~/.config/symbiote/config.toml)
# Options changed in the Settings UI also persist automatically; edit this file
# for power-user shell/environment settings or custom terminal profiles, then
# click "Reload config.toml" in Settings -> Terminal or run `sym config.reload`.

[appearance]
# theme = "symbiote-night"
# background_opacity = 0.96   # 0.50 .. 1.00 over Liquid Glass window backing

[fonts]
# mono = "SF Mono"
# mono_size = 13.0
# line_height = 1.20
# ui = "Inter"
# ui_size = 13.0

[terminal]
# shell = "/bin/zsh"          # override default $SHELL
# shell_args = ["-l"]         # extra arguments passed to the spawned shell
# cwd = "~/Developer"         # default starting directory for new local panes
# term = "xterm-256color"
# cursor_style = "block"      # "block" | "bar" | "underline"
# cursor_blink = true
# padding = 8.0
# min_contrast = 3.0          # 0.0 (off) .. 21.0
# scrollback = 10000
# bold_is_bright = true
# bell_mode = "badge"         # "badge" | "flash" | "silent"
# copy_on_select = false
# option_as_alt = true        # macOS Option key sends Esc+key (Meta)
# confirm_on_close = true
# login_shell = false
# scroll_multiplier = 1.0     # 0.25 .. 5.00
# word_separators = " ()[]{}'\",;"

[terminal.env]
# EDITOR = "nvim"
# PAGER = "less -R"

# Custom profiles can be defined here and applied in Settings -> Terminal:
# [profiles.work]
# description = "Compact coding profile"
# theme = "tokyo-night"
# font = "JetBrains Mono"
# font_size = 12.5
# cursor_style = "bar"
# padding = 6.0
# scrollback = 50000
# background_opacity = 0.92
"#
    .to_string()
}

/// Load `config.toml` if present, or write the default template on first run and return defaults.
pub fn load_or_init_config(path: &Path) -> Result<UserConfig, String> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, default_toml_template());
        return Ok(UserConfig::default());
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
    UserConfig::parse(&raw)
}

impl UserConfig {
    /// Parse a subset of standard TOML covering sections, key/values, arrays, and `[profiles.<name>]`.
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        let mut section = String::new();

        for (idx, raw_line) in source.lines().enumerate() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_string();
                if let Some(prof_name) = section.strip_prefix("profiles.") {
                    let key = unquote(prof_name).to_string();
                    cfg.profiles
                        .entry(key.clone())
                        .or_insert_with(|| ProfileConfig {
                            name: key,
                            ..Default::default()
                        });
                }
                continue;
            }
            let Some((raw_k, raw_v)) = line.split_once('=') else {
                return Err(format!(
                    "config.toml line {}: expected `key = value`",
                    idx + 1
                ));
            };
            let key = unquote(raw_k.trim());
            let val = raw_v.trim();

            if section == "terminal.env" || section == "env" {
                cfg.env.insert(key.to_string(), unquote(val).to_string());
                continue;
            }
            if let Some(prof_name) = section.strip_prefix("profiles.") {
                let pkey = unquote(prof_name).to_string();
                let profile = cfg
                    .profiles
                    .entry(pkey.clone())
                    .or_insert_with(|| ProfileConfig {
                        name: pkey,
                        ..Default::default()
                    });
                apply_profile_kv(profile, key, val)?;
                continue;
            }

            apply_root_kv(&mut cfg, &section, key, val)
                .map_err(|e| format!("config.toml line {}: {e}", idx + 1))?;
        }
        Ok(cfg)
    }

    /// Apply configured `[appearance]`, `[fonts]`, and `[terminal]` overrides onto a `Theme`.
    pub fn apply_to_theme(&self, theme: &mut Theme) {
        if let Some(mono) = &self.mono_font
            && !mono.is_empty()
        {
            theme.fonts.mono = mono.clone();
        }
        if let Some(size) = self.mono_size {
            theme.fonts.mono_size = size.clamp(9.0, 32.0);
        }
        if let Some(lh) = self.line_height {
            theme.fonts.line_height = lh.clamp(1.0, 2.0);
        }
        if let Some(ui) = &self.ui_font
            && !ui.is_empty()
        {
            theme.fonts.ui = ui.clone();
        }
        if let Some(ui_size) = self.ui_size {
            theme.fonts.ui_size = ui_size.clamp(9.0, 32.0);
        }
        if let Some(style) = &self.cursor_style
            && matches!(style.as_str(), "block" | "bar" | "underline")
        {
            theme.terminal.cursor_style = style.clone();
        }
        if let Some(blink) = self.cursor_blink {
            theme.terminal.cursor_blink = blink;
        }
        if let Some(pad) = self.padding {
            theme.terminal.padding = pad.clamp(0.0, 64.0);
        }
        if let Some(mc) = self.min_contrast {
            theme.terminal.min_contrast = mc.clamp(0.0, 21.0);
        }
        if let Some(sb) = self.scrollback {
            theme.terminal.scrollback = sb.min(1_000_000);
        }
        if let Some(op) = self.background_opacity {
            theme.terminal.background_opacity = op.clamp(0.4, 1.0);
        }
        if let Some(img) = &self.background_image {
            let trimmed = img.trim();
            theme.terminal.background_image = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(op) = self.background_image_opacity {
            theme.terminal.background_image_opacity = op.clamp(0.0, 1.0);
        }
        if let Some(bb) = self.bold_is_bright {
            theme.terminal.bold_is_bright = bb;
        }
        if let Some(bm) = &self.bell_mode
            && matches!(bm.as_str(), "badge" | "flash" | "silent")
        {
            theme.terminal.bell_mode = bm.clone();
        }
        if let Some(cos) = self.copy_on_select {
            theme.terminal.copy_on_select = cos;
        }
        if let Some(oaa) = self.option_as_alt {
            theme.terminal.option_as_alt = oaa;
        }
        if let Some(coc) = self.confirm_on_close {
            theme.terminal.confirm_on_close = coc;
        }
        if let Some(ls) = self.login_shell {
            theme.terminal.login_shell = ls;
        }
        if let Some(sm) = self.scroll_multiplier {
            theme.terminal.scroll_multiplier = sm.clamp(0.25, 5.0);
        }
        if let Some(ws) = &self.word_separators {
            theme.terminal.word_separators = ws.clone();
        }
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(raw: &str) -> &str {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => Err(format!("expected bool, got `{other}`")),
    }
}

fn parse_f32(raw: &str) -> Result<f32, String> {
    raw.trim()
        .parse::<f32>()
        .map_err(|_| format!("expected number, got `{}`", raw.trim()))
}

fn parse_usize(raw: &str) -> Result<usize, String> {
    raw.trim()
        .replace('_', "")
        .parse::<usize>()
        .map_err(|_| format!("expected integer, got `{}`", raw.trim()))
}

fn parse_string_array(raw: &str) -> Result<Vec<String>, String> {
    let s = raw.trim();
    if !s.starts_with('[') || !s.ends_with(']') {
        return Err(format!("expected string array `[...]`, got `{s}`"));
    }
    let inner = s[1..s.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    Ok(inner
        .split(',')
        .map(|part| unquote(part).to_string())
        .filter(|item| !item.is_empty())
        .collect())
}

fn apply_root_kv(cfg: &mut UserConfig, section: &str, key: &str, val: &str) -> Result<(), String> {
    match (section, key) {
        ("appearance" | "", "theme") => cfg.theme = Some(unquote(val).to_string()),
        ("appearance" | "terminal" | "window", "background_opacity" | "background-opacity") => {
            cfg.background_opacity = Some(parse_f32(val)?);
        }
        ("appearance" | "terminal" | "window", "background_image" | "background-image") => {
            cfg.background_image = Some(unquote(val).to_string());
        }
        (
            "appearance" | "terminal" | "window",
            "background_image_opacity" | "background-image-opacity",
        ) => {
            cfg.background_image_opacity = Some(parse_f32(val)?);
        }
        ("fonts" | "", "mono" | "font") => cfg.mono_font = Some(unquote(val).to_string()),
        ("fonts" | "", "mono_size" | "mono-size" | "font_size") => {
            cfg.mono_size = Some(parse_f32(val)?);
        }
        ("fonts" | "", "line_height" | "line-height") => cfg.line_height = Some(parse_f32(val)?),
        ("fonts", "ui") => cfg.ui_font = Some(unquote(val).to_string()),
        ("fonts", "ui_size" | "ui-size") => cfg.ui_size = Some(parse_f32(val)?),
        ("terminal" | "behavior" | "", "shell") => cfg.shell = Some(unquote(val).to_string()),
        ("terminal" | "behavior" | "", "shell_args" | "shell-args") => {
            cfg.shell_args = parse_string_array(val)?;
        }
        ("terminal" | "behavior" | "", "cwd") => cfg.cwd = Some(unquote(val).to_string()),
        ("terminal" | "", "term") => cfg.term = unquote(val).to_string(),
        ("terminal" | "", "cursor_style" | "cursor-style") => {
            cfg.cursor_style = Some(unquote(val).to_string());
        }
        ("terminal" | "", "cursor_blink" | "cursor-blink") => {
            cfg.cursor_blink = Some(parse_bool(val)?);
        }
        ("terminal" | "", "padding") => cfg.padding = Some(parse_f32(val)?),
        ("terminal" | "", "min_contrast" | "min-contrast") => {
            cfg.min_contrast = Some(parse_f32(val)?);
        }
        ("terminal" | "", "scrollback") => cfg.scrollback = Some(parse_usize(val)?),
        ("terminal" | "", "bold_is_bright" | "bold-is-bright") => {
            cfg.bold_is_bright = Some(parse_bool(val)?);
        }
        ("terminal" | "behavior" | "", "bell_mode" | "bell-mode") => {
            cfg.bell_mode = Some(unquote(val).to_string());
        }
        ("terminal" | "behavior" | "", "copy_on_select" | "copy-on-select") => {
            cfg.copy_on_select = Some(parse_bool(val)?);
        }
        ("terminal" | "behavior" | "", "option_as_alt" | "option-as-alt") => {
            cfg.option_as_alt = Some(parse_bool(val)?);
        }
        ("terminal" | "behavior" | "", "confirm_on_close" | "confirm-on-close") => {
            cfg.confirm_on_close = Some(parse_bool(val)?);
        }
        ("terminal" | "behavior" | "", "login_shell" | "login-shell") => {
            cfg.login_shell = Some(parse_bool(val)?);
        }
        ("terminal" | "behavior" | "", "scroll_multiplier" | "scroll-multiplier") => {
            cfg.scroll_multiplier = Some(parse_f32(val)?);
        }
        ("terminal" | "behavior" | "", "word_separators" | "word-separators") => {
            cfg.word_separators = Some(unquote(val).to_string());
        }
        ("", "profile" | "active_profile") => cfg.active_profile = Some(unquote(val).to_string()),
        _ => {}
    }
    Ok(())
}

fn apply_profile_kv(p: &mut ProfileConfig, key: &str, val: &str) -> Result<(), String> {
    match key {
        "description" => p.description = unquote(val).to_string(),
        "theme" => p.theme = Some(unquote(val).to_string()),
        "font" | "mono" => p.font = Some(unquote(val).to_string()),
        "font_size" | "mono_size" => p.font_size = Some(parse_f32(val)?),
        "line_height" => p.line_height = Some(parse_f32(val)?),
        "cursor_style" => p.cursor_style = Some(unquote(val).to_string()),
        "cursor_blink" => p.cursor_blink = Some(parse_bool(val)?),
        "padding" => p.padding = Some(parse_f32(val)?),
        "min_contrast" => p.min_contrast = Some(parse_f32(val)?),
        "scrollback" => p.scrollback = Some(parse_usize(val)?),
        "background_opacity" => p.background_opacity = Some(parse_f32(val)?),
        "background_image" | "background-image" => p.background_image = Some(unquote(val).to_string()),
        "background_image_opacity" | "background-image-opacity" => {
            p.background_image_opacity = Some(parse_f32(val)?);
        }
        "bold_is_bright" => p.bold_is_bright = Some(parse_bool(val)?),
        "bell_mode" => p.bell_mode = Some(unquote(val).to_string()),
        "copy_on_select" => p.copy_on_select = Some(parse_bool(val)?),
        "option_as_alt" => p.option_as_alt = Some(parse_bool(val)?),
        "confirm_on_close" => p.confirm_on_close = Some(parse_bool(val)?),
        "login_shell" => p.login_shell = Some(parse_bool(val)?),
        "scroll_multiplier" => p.scroll_multiplier = Some(parse_f32(val)?),
        "shell" => p.shell = Some(unquote(val).to_string()),
        "cwd" => p.cwd = Some(unquote(val).to_string()),
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_toml_config_sections_env_and_profiles() {
        let src = r#"
[appearance]
theme = "tokyo-night"
background_opacity = 0.88

[fonts]
mono = "JetBrains Mono"
mono_size = 14.5
line_height = 1.25

[terminal]
shell = "/bin/zsh"
shell_args = ["-l", "-i"]
cursor_style = "bar"
cursor_blink = false
scrollback = 50_000
copy_on_select = true
bold_is_bright = false
bell_mode = "flash"
word_separators = " /:"

[terminal.env]
EDITOR = "nvim"

[profiles.work]
description = "Work setup"
theme = "dracula"
font_size = 12.5
padding = 6.0
"#;
        let cfg = UserConfig::parse(src).expect("parse toml");
        assert_eq!(cfg.theme.as_deref(), Some("tokyo-night"));
        assert_eq!(cfg.background_opacity, Some(0.88));
        assert_eq!(cfg.mono_font.as_deref(), Some("JetBrains Mono"));
        assert_eq!(cfg.shell.as_deref(), Some("/bin/zsh"));
        assert_eq!(cfg.shell_args, vec!["-l", "-i"]);
        assert_eq!(cfg.scrollback, Some(50_000));
        assert_eq!(cfg.copy_on_select, Some(true));
        assert_eq!(cfg.env.get("EDITOR").map(String::as_str), Some("nvim"));
        let work = cfg.profiles.get("work").expect("work profile");
        assert_eq!(work.theme.as_deref(), Some("dracula"));
        assert_eq!(work.padding, Some(6.0));
    }
}
