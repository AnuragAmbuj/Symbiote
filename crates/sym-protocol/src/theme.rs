//! `theme/v1`: one appearance document for the chrome and the terminal.
//!
//! The colour layer is Ghostty's: `palette = N=#RRGGBB`, `background`,
//! `foreground`, `cursor-color` and friends, so existing Ghostty themes import
//! unchanged and our export round-trips back into Ghostty. We add `[ui]` and
//! `[terminal]` blocks for everything a terminal-only palette cannot describe.
//!
//! Import is untrusted input: unknown keys are rejected rather than ignored, and
//! nothing here can name a command, a path or a font file.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Opacity used by the terminal renderer for text with the DIM attribute.
pub const TERMINAL_DIM_OPACITY: f32 = 0.62;

/// An 8-bit-per-channel colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Rgb {
    /// Build a colour from its channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parse `#RRGGBB` or `#RGB`.
    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        let hex = text.trim().trim_start_matches('#');
        let expand = |index: usize, width: usize| -> Result<u8, ThemeError> {
            let slice = &hex[index..index + width];
            if width == 1 {
                u8::from_str_radix(&format!("{slice}{slice}"), 16)
            } else {
                u8::from_str_radix(slice, 16)
            }
            .map_err(|_| ThemeError::BadColour(text.to_string()))
        };
        match hex.len() {
            3 => Ok(Self::new(expand(0, 1)?, expand(1, 1)?, expand(2, 1)?)),
            6 => Ok(Self::new(expand(0, 2)?, expand(2, 2)?, expand(4, 2)?)),
            _ => Err(ThemeError::BadColour(text.to_string())),
        }
    }

    /// `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Relative luminance, per WCAG 2.x.
    pub fn luminance(self) -> f32 {
        fn channel(value: u8) -> f32 {
            let value = value as f32 / 255.0;
            if value <= 0.039_28 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG contrast ratio against another colour, in `1.0..=21.0`.
    pub fn contrast(self, other: Rgb) -> f32 {
        let (light, dark) = {
            let a = self.luminance();
            let b = other.luminance();
            if a >= b { (a, b) } else { (b, a) }
        };
        (light + 0.05) / (dark + 0.05)
    }
}

/// Why a theme could not be read or applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    /// A colour value was not `#RRGGBB`.
    BadColour(String),
    /// A line was not `key = value`.
    BadLine {
        /// 1-based line number.
        line: usize,
        /// The line as written.
        text: String,
    },
    /// A key we do not accept. Themes are untrusted input, so this is an error.
    UnknownKey(String),
    /// A value was not the type the key expects.
    BadValue {
        /// Key as written.
        key: String,
        /// The offending value.
        value: String,
    },
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::BadColour(value) => write!(f, "`{value}` is not a #rrggbb colour"),
            ThemeError::BadLine { line, text } => {
                write!(f, "line {line}: expected `key = value`, got `{text}`")
            }
            ThemeError::UnknownKey(key) => write!(
                f,
                "unknown theme key `{key}`; themes may only set appearance, not commands or paths"
            ),
            ThemeError::BadValue { key, value } => {
                write!(f, "`{key}` does not accept `{value}`")
            }
        }
    }
}

impl std::error::Error for ThemeError {}

/// The 256-colour palette plus the terminal's own colours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    /// Foreground for cells with no explicit colour.
    pub foreground: Rgb,
    /// Background for cells with no explicit colour.
    pub background: Rgb,
    /// Cursor fill.
    pub cursor: Rgb,
    /// Text drawn under the cursor.
    pub cursor_text: Rgb,
    /// Selection background.
    pub selection_background: Rgb,
    /// Selection foreground.
    pub selection_foreground: Rgb,
    /// The 256 palette entries, in index order.
    pub entries: Vec<Rgb>,
}

impl Default for Palette {
    fn default() -> Self {
        Self::from_lists(
            Rgb::new(0xe8, 0xee, 0xeb),
            Rgb::new(0x0a, 0x0c, 0x0d),
            Rgb::new(0x6f, 0xe3, 0xb2),
            Rgb::new(0x06, 0x11, 0x0d),
            Rgb::new(0x22, 0x3a, 0x32),
            Rgb::new(0xe8, 0xee, 0xeb),
            &[
                0x0a0c0d, 0xff7a90, 0x7ee2b8, 0xf2c97d, 0x7cc7ff, 0xc3a6ff, 0x7fe3d4, 0xc6d0cc,
                0x4a5451, 0xff9aab, 0x9becd0, 0xf7d99a, 0xa3d8ff, 0xd8c4ff, 0xa9f0e4, 0xf2f7f5,
            ],
        )
    }
}

impl Palette {
    fn from_lists(
        foreground: Rgb,
        background: Rgb,
        cursor: Rgb,
        cursor_text: Rgb,
        selection_background: Rgb,
        selection_foreground: Rgb,
        base16: &[u32; 16],
    ) -> Self {
        let mut entries: Vec<Rgb> = base16
            .iter()
            .map(|value| {
                Rgb::new(
                    ((value >> 16) & 0xff) as u8,
                    ((value >> 8) & 0xff) as u8,
                    (value & 0xff) as u8,
                )
            })
            .collect();
        // The 6x6x6 colour cube, then the 24-step grey ramp: the xterm layout.
        let steps = [0u8, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
        for r in steps {
            for g in steps {
                for b in steps {
                    entries.push(Rgb::new(r, g, b));
                }
            }
        }
        for index in 0..24u8 {
            let value = 8 + index * 10;
            entries.push(Rgb::new(value, value, value));
        }
        debug_assert_eq!(entries.len(), 256);
        Self {
            foreground,
            background,
            cursor,
            cursor_text,
            selection_background,
            selection_foreground,
            entries,
        }
    }

    /// The colour for a palette index.
    pub fn get(&self, index: u16) -> Rgb {
        self.entries
            .get(index as usize)
            .copied()
            .unwrap_or(self.foreground)
    }

    /// Set one palette entry. Indices outside `0..256` are ignored.
    pub fn set(&mut self, index: u16, colour: Rgb) {
        if let Some(slot) = self.entries.get_mut(index as usize) {
            *slot = colour;
        }
    }

    /// Resolve a cell colour: explicit RGB stays, a palette index goes through
    /// the active palette, and nothing means the terminal default.
    pub fn resolve(&self, colour: Option<crate::ColorSpec>, default: Rgb) -> Rgb {
        match colour {
            None => default,
            Some(crate::ColorSpec::Rgb { r, g, b }) => Rgb::new(r, g, b),
            Some(crate::ColorSpec::Index { index }) => self.get(index),
        }
    }
}

/// Terminal geometry, cursor, and behaviour options that are not colours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalStyle {
    /// Padding inside a pane, in points.
    pub padding: f32,
    /// Cursor shape (`block`, `bar`, `underline`).
    pub cursor_style: String,
    /// Whether the cursor blinks when focused.
    pub cursor_blink: bool,
    /// Minimum contrast between text and background; 0 disables.
    pub min_contrast: f32,
    /// Scrollback lines kept per pane.
    pub scrollback: usize,
    /// Render SGR bold foreground ANSI 0..7 using bright slots 8..15.
    pub bold_is_bright: bool,
    /// Terminal background opacity (0.50..=1.00) over Liquid Glass window backing.
    pub background_opacity: f32,
    /// Optional path to a wallpaper image rendered behind the terminal grid.
    #[serde(default)]
    pub background_image: Option<String>,
    /// Opacity of `background_image` (`0.0..=1.0`).
    #[serde(default = "default_background_image_opacity")]
    pub background_image_opacity: f32,
    /// Terminal bell behaviour (`badge`, `flash`, `silent`).
    pub bell_mode: String,
    /// Automatically copy selected cells to the system clipboard on mouse release.
    pub copy_on_select: bool,
    /// Send macOS Option key as Esc+key (`Meta`) for shell word/line navigation.
    pub option_as_alt: bool,
    /// Confirm before closing a pane with an active foreground/running process.
    pub confirm_on_close: bool,
    /// Spawn interactive shells as login shells (`-l`).
    pub login_shell: bool,
    /// Mouse wheel / trackpad scroll speed multiplier (`0.25..=5.0`).
    pub scroll_multiplier: f32,
    /// Word delimiter characters for double-click word selection (TOML configurable).
    pub word_separators: String,
}

impl Default for TerminalStyle {
    fn default() -> Self {
        Self {
            padding: 8.0,
            cursor_style: "block".into(),
            cursor_blink: true,
            min_contrast: 3.0,
            scrollback: 10_000,
            bold_is_bright: true,
            background_opacity: 0.96,
            background_image: None,
            background_image_opacity: default_background_image_opacity(),
            bell_mode: "badge".into(),
            copy_on_select: false,
            option_as_alt: true,
            confirm_on_close: true,
            login_shell: false,
            scroll_multiplier: 1.0,
            word_separators: " ()[]{}'\",;".into(),
        }
    }
}

fn default_background_image_opacity() -> f32 {
    0.28
}

/// Typography for the chrome and for the grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fonts {
    /// Interface font family.
    pub ui: String,
    /// Interface font size in points.
    pub ui_size: f32,
    /// Monospace family used by panes.
    pub mono: String,
    /// Monospace size in points.
    pub mono_size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            ui: "Inter".into(),
            ui_size: 13.0,
            mono: "JetBrains Mono".into(),
            mono_size: 13.0,
            line_height: 1.25,
        }
    }
}

/// Colours for the chrome around the grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chrome {
    /// App background.
    pub surface: String,
    /// Raised panels: sidebar, tab strip, status bar.
    pub raised: String,
    /// Hairlines and dividers.
    pub border: String,
    /// Primary text.
    pub text: String,
    /// Secondary text.
    pub muted: String,
    /// The single accent.
    pub accent: String,
    /// Text on the accent.
    pub on_accent: String,
    /// Colour of the "needs you" badge.
    pub attention: String,
    /// Corner radius in points.
    pub radius: f32,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            surface: "#101314".into(),
            raised: "#161a1b".into(),
            border: "#242b2c".into(),
            text: "#e8eeeb".into(),
            muted: "#8b9591".into(),
            accent: "#6fe3b2".into(),
            on_accent: "#06110d".into(),
            attention: "#ff6b81".into(),
            radius: 8.0,
        }
    }
}

/// One appearance document, resolved: chrome tokens, fonts, terminal geometry
/// and the palette that cell indices resolve against.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    /// Theme name, used by `theme.set` and the picker.
    pub name: String,
    /// Chrome colours.
    pub chrome: Chrome,
    /// Fonts and sizes.
    pub fonts: Fonts,
    /// Terminal geometry.
    pub terminal: TerminalStyle,
    /// Colours.
    pub palette: Palette,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "symbiote-night".into(),
            chrome: Chrome::default(),
            fonts: Fonts::default(),
            terminal: TerminalStyle::default(),
            palette: Palette::default(),
        }
    }
}

impl Theme {
    /// Opacity used to render DIM cells. A few bundled palettes need a higher
    /// value to keep their effective default foreground at WCAG AA contrast;
    /// imported themes retain the original renderer opacity.
    pub fn terminal_dim_opacity(&self) -> f32 {
        match self.name.as_str() {
            "symbiote-day" => 0.67,
            "catppuccin-latte" => 0.83,
            "one-dark" => 0.78,
            "solarized-dark" => 0.88,
            "solarized-light" => 0.96,
            _ => TERMINAL_DIM_OPACITY,
        }
    }

    /// The default foreground composited over the terminal background using the
    /// same opacity as DIM text in the terminal renderer.
    pub fn effective_dim_foreground(&self) -> Rgb {
        let opacity = self.terminal_dim_opacity();
        let composite_channel = |foreground: u8, background: u8| {
            (f32::from(foreground) * opacity + f32::from(background) * (1.0 - opacity)).round()
                as u8
        };

        let foreground = self.palette.foreground;
        let background = self.palette.background;
        Rgb::new(
            composite_channel(foreground.r, background.r),
            composite_channel(foreground.g, background.g),
            composite_channel(foreground.b, background.b),
        )
    }

    /// Parse a Ghostty-compatible theme document.
    pub fn parse(name: &str, text: &str) -> Result<Self, ThemeError> {
        let mut theme = Theme {
            name: name.to_string(),
            ..Theme::default()
        };
        let mut section = String::new();
        let mut palette: BTreeMap<u16, Rgb> = BTreeMap::new();

        for (index, raw) in text.lines().enumerate() {
            let line_number = index + 1;
            // `#` starts a comment only at the beginning of a line: it is also
            // the prefix of every `#rrggbb` value, so stripping it anywhere
            // would eat the colours.
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(header) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                section = header.trim().to_ascii_lowercase();
                if !matches!(section.as_str(), "ui" | "ui.fonts" | "terminal") {
                    return Err(ThemeError::UnknownKey(format!("[{section}]")));
                }
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| ThemeError::BadLine {
                line: line_number,
                text: raw.trim().to_string(),
            })?;
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match section.as_str() {
                "ui" => theme.set_chrome(&key, value)?,
                "ui.fonts" => theme.set_font(&key, value)?,
                "terminal" => theme.set_terminal(&key, value)?,
                _ => match key.as_str() {
                    "palette" => {
                        let (slot, colour) =
                            value.split_once('=').ok_or_else(|| ThemeError::BadValue {
                                key: key.clone(),
                                value: value.to_string(),
                            })?;
                        let slot: u16 = slot.trim().parse().map_err(|_| ThemeError::BadValue {
                            key: key.clone(),
                            value: value.to_string(),
                        })?;
                        palette.insert(slot, Rgb::parse(colour)?);
                    }
                    "background" => theme.palette.background = Rgb::parse(value)?,
                    "foreground" => theme.palette.foreground = Rgb::parse(value)?,
                    "cursor-color" => theme.palette.cursor = Rgb::parse(value)?,
                    "cursor-text" => theme.palette.cursor_text = Rgb::parse(value)?,
                    "selection-background" => {
                        theme.palette.selection_background = Rgb::parse(value)?
                    }
                    "selection-foreground" => {
                        theme.palette.selection_foreground = Rgb::parse(value)?
                    }
                    "name" => theme.name = value.to_string(),
                    other => return Err(ThemeError::UnknownKey(other.to_string())),
                },
            }
        }
        for (slot, colour) in palette {
            theme.palette.set(slot, colour);
        }
        theme.validate()?;
        Ok(theme)
    }

    /// Validate numeric appearance values that come from an imported config.
    pub fn validate(&self) -> Result<(), ThemeError> {
        let valid_range =
            |value: f32, min: f32, max: f32| value.is_finite() && (min..=max).contains(&value);
        for (key, value, min, max) in [
            ("radius", self.chrome.radius, 0.0, 32.0),
            ("ui-size", self.fonts.ui_size, 9.0, 32.0),
            ("mono-size", self.fonts.mono_size, 9.0, 32.0),
            ("line-height", self.fonts.line_height, 1.0, 2.0),
            ("padding", self.terminal.padding, 0.0, 64.0),
            ("min-contrast", self.terminal.min_contrast, 0.0, 21.0),
            (
                "background-opacity",
                self.terminal.background_opacity,
                0.4,
                1.0,
            ),
            (
                "scroll-multiplier",
                self.terminal.scroll_multiplier,
                0.25,
                5.0,
            ),
        ] {
            if !valid_range(value, min, max) {
                return Err(ThemeError::BadValue {
                    key: key.into(),
                    value: value.to_string(),
                });
            }
        }
        if self.terminal.scrollback > 1_000_000 {
            return Err(ThemeError::BadValue {
                key: "scrollback".into(),
                value: self.terminal.scrollback.to_string(),
            });
        }
        if !matches!(
            self.terminal.cursor_style.as_str(),
            "block" | "bar" | "underline"
        ) {
            return Err(ThemeError::BadValue {
                key: "cursor-style".into(),
                value: self.terminal.cursor_style.clone(),
            });
        }
        if !matches!(
            self.terminal.bell_mode.as_str(),
            "badge" | "flash" | "silent"
        ) {
            return Err(ThemeError::BadValue {
                key: "bell-mode".into(),
                value: self.terminal.bell_mode.clone(),
            });
        }
        Ok(())
    }

    /// Set a supported terminal option and validate the resulting configuration.
    pub fn set_terminal_option(&mut self, key: &str, value: &str) -> Result<(), ThemeError> {
        self.set_terminal(key, value)?;
        self.validate()
    }

    fn set_chrome(&mut self, key: &str, value: &str) -> Result<(), ThemeError> {
        let colour = |value: &str| Rgb::parse(value).map(|rgb| rgb.hex());
        match key {
            "surface" => self.chrome.surface = colour(value)?,
            "raised" => self.chrome.raised = colour(value)?,
            "border" => self.chrome.border = colour(value)?,
            "text" => self.chrome.text = colour(value)?,
            "muted" => self.chrome.muted = colour(value)?,
            "accent" => self.chrome.accent = colour(value)?,
            "on-accent" => self.chrome.on_accent = colour(value)?,
            "attention" => self.chrome.attention = colour(value)?,
            "radius" => {
                self.chrome.radius = value.parse().map_err(|_| ThemeError::BadValue {
                    key: key.into(),
                    value: value.into(),
                })?
            }
            other => return Err(ThemeError::UnknownKey(format!("[ui] {other}"))),
        }
        Ok(())
    }

    fn set_font(&mut self, key: &str, value: &str) -> Result<(), ThemeError> {
        let bad = || ThemeError::BadValue {
            key: key.into(),
            value: value.into(),
        };
        match key {
            "ui" => self.fonts.ui = value.to_string(),
            "mono" => self.fonts.mono = value.to_string(),
            "ui-size" => self.fonts.ui_size = value.parse().map_err(|_| bad())?,
            "mono-size" => self.fonts.mono_size = value.parse().map_err(|_| bad())?,
            "line-height" => self.fonts.line_height = value.parse().map_err(|_| bad())?,
            other => return Err(ThemeError::UnknownKey(format!("[ui.fonts] {other}"))),
        }
        Ok(())
    }

    fn set_terminal(&mut self, key: &str, value: &str) -> Result<(), ThemeError> {
        let bad = || ThemeError::BadValue {
            key: key.into(),
            value: value.into(),
        };
        let parse_bool = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(bad()),
        };
        match key {
            "padding" => self.terminal.padding = value.parse().map_err(|_| bad())?,
            "scrollback" => self.terminal.scrollback = value.parse().map_err(|_| bad())?,
            "min-contrast" | "min_contrast" => {
                self.terminal.min_contrast = value.parse().map_err(|_| bad())?;
            }
            "cursor-style" | "cursor_style" => {
                if !matches!(value, "block" | "bar" | "underline") {
                    return Err(bad());
                }
                self.terminal.cursor_style = value.to_string();
            }
            "cursor-blink" | "cursor_blink" => self.terminal.cursor_blink = parse_bool(value)?,
            "bold-is-bright" | "bold_is_bright" => {
                self.terminal.bold_is_bright = parse_bool(value)?;
            }
            "background-opacity" | "background_opacity" => {
                self.terminal.background_opacity = value.parse().map_err(|_| bad())?;
            }
            "background-image" | "background_image" => {
                let trimmed = value.trim().trim_matches('"').trim_matches('\'');
                self.terminal.background_image = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
            "background-image-opacity" | "background_image_opacity" => {
                let op: f32 = value.parse().map_err(|_| bad())?;
                if !op.is_finite() || !(0.0..=1.0).contains(&op) {
                    return Err(bad());
                }
                self.terminal.background_image_opacity = op;
            }
            "bell-mode" | "bell_mode" => {
                if !matches!(value, "badge" | "flash" | "silent") {
                    return Err(bad());
                }
                self.terminal.bell_mode = value.to_string();
            }
            "copy-on-select" | "copy_on_select" => {
                self.terminal.copy_on_select = parse_bool(value)?;
            }
            "option-as-alt" | "option_as_alt" => {
                self.terminal.option_as_alt = parse_bool(value)?;
            }
            "confirm-on-close" | "confirm_on_close" => {
                self.terminal.confirm_on_close = parse_bool(value)?;
            }
            "login-shell" | "login_shell" => self.terminal.login_shell = parse_bool(value)?,
            "scroll-multiplier" | "scroll_multiplier" => {
                self.terminal.scroll_multiplier = value.parse().map_err(|_| bad())?;
            }
            "line-height" | "line_height" => {
                self.fonts.line_height = value.parse().map_err(|_| bad())?;
            }
            "word-separators" | "word_separators" => {
                self.terminal.word_separators = value.to_string();
            }
            other => return Err(ThemeError::UnknownKey(format!("[terminal] {other}"))),
        }
        Ok(())
    }

    /// Render the colour layer as a Ghostty theme file, so edits round-trip.
    pub fn to_ghostty(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# {}\n", self.name));
        out.push_str(&format!("background = {}\n", self.palette.background.hex()));
        out.push_str(&format!("foreground = {}\n", self.palette.foreground.hex()));
        out.push_str(&format!("cursor-color = {}\n", self.palette.cursor.hex()));
        out.push_str(&format!(
            "cursor-text = {}\n",
            self.palette.cursor_text.hex()
        ));
        out.push_str(&format!(
            "selection-background = {}\n",
            self.palette.selection_background.hex()
        ));
        out.push_str(&format!(
            "selection-foreground = {}\n",
            self.palette.selection_foreground.hex()
        ));
        for (index, colour) in self.palette.entries.iter().take(256).enumerate() {
            out.push_str(&format!("palette = {index}={}\n", colour.hex()));
        }
        out
    }

    /// The parts of the theme a Ghostty file cannot express, as `[ui]` and
    /// `[terminal]` blocks.
    pub fn to_extensions(&self) -> String {
        let mut out = String::new();
        out.push_str("[ui]\n");
        out.push_str(&format!("surface = {}\n", self.chrome.surface));
        out.push_str(&format!("raised = {}\n", self.chrome.raised));
        out.push_str(&format!("border = {}\n", self.chrome.border));
        out.push_str(&format!("text = {}\n", self.chrome.text));
        out.push_str(&format!("muted = {}\n", self.chrome.muted));
        out.push_str(&format!("accent = {}\n", self.chrome.accent));
        out.push_str(&format!("on-accent = {}\n", self.chrome.on_accent));
        out.push_str(&format!("attention = {}\n", self.chrome.attention));
        out.push_str(&format!("radius = {}\n", self.chrome.radius));
        out.push_str("[ui.fonts]\n");
        out.push_str(&format!("ui = {}\n", self.fonts.ui));
        out.push_str(&format!("ui-size = {}\n", self.fonts.ui_size));
        out.push_str(&format!("mono = {}\n", self.fonts.mono));
        out.push_str(&format!("mono-size = {}\n", self.fonts.mono_size));
        out.push_str(&format!("line-height = {}\n", self.fonts.line_height));
        out.push_str("[terminal]\n");
        out.push_str(&format!("padding = {}\n", self.terminal.padding));
        out.push_str(&format!("cursor-style = {}\n", self.terminal.cursor_style));
        out.push_str(&format!("cursor-blink = {}\n", self.terminal.cursor_blink));
        out.push_str(&format!("min-contrast = {}\n", self.terminal.min_contrast));
        out.push_str(&format!("scrollback = {}\n", self.terminal.scrollback));
        out.push_str(&format!(
            "bold-is-bright = {}\n",
            self.terminal.bold_is_bright
        ));
        out.push_str(&format!(
            "background-opacity = {:.2}\n",
            self.terminal.background_opacity
        ));
        if let Some(ref img) = self.terminal.background_image
            && !img.trim().is_empty()
        {
            out.push_str(&format!("background-image = {}\n", img.trim()));
        }
        out.push_str(&format!(
            "background-image-opacity = {:.2}\n",
            self.terminal.background_image_opacity
        ));
        out.push_str(&format!("bell-mode = {}\n", self.terminal.bell_mode));
        out.push_str(&format!(
            "copy-on-select = {}\n",
            self.terminal.copy_on_select
        ));
        out.push_str(&format!(
            "option-as-alt = {}\n",
            self.terminal.option_as_alt
        ));
        out.push_str(&format!(
            "confirm-on-close = {}\n",
            self.terminal.confirm_on_close
        ));
        out.push_str(&format!("login-shell = {}\n", self.terminal.login_shell));
        out.push_str(&format!(
            "scroll-multiplier = {:.2}\n",
            self.terminal.scroll_multiplier
        ));
        out
    }

    /// A theme switch must be a repaint, so a palette entry whose text is
    /// unreadable is reported rather than silently kept.
    pub fn contrast_warnings(&self) -> Vec<String> {
        if self.terminal.min_contrast <= 0.0 {
            return Vec::new();
        }
        let mut warnings = Vec::new();
        let background = self.palette.background;
        for (index, colour) in self.palette.entries.iter().enumerate().take(16) {
            // Slots 0 and 8 are the black and the dim grey: by convention they
            // are used for backgrounds and hairlines, so they are exempt.
            if index == 0 || index == 8 {
                continue;
            }
            let ratio = colour.contrast(background);
            if ratio < self.terminal.min_contrast {
                warnings.push(format!(
                    "palette {index} ({}) is {ratio:.1}:1 against the background",
                    colour.hex()
                ));
            }
        }
        let dim_ratio = self
            .effective_dim_foreground()
            .contrast(self.palette.background);
        if dim_ratio < self.terminal.min_contrast {
            warnings.push(format!(
                "terminal dim foreground is {dim_ratio:.1}:1 against the background"
            ));
        }
        match Rgb::parse(&self.chrome.text) {
            Ok(text) => {
                if let Ok(surface) = Rgb::parse(&self.chrome.surface) {
                    let ratio = text.contrast(surface);
                    if ratio < 4.5 {
                        warnings.push(format!("ui text is {ratio:.1}:1 on the surface"));
                    }
                }
            }
            Err(_) => warnings.push("ui text colour is not a colour".into()),
        }
        match Rgb::parse(&self.chrome.muted) {
            Ok(muted) => {
                for (name, surface) in [
                    ("surface", &self.chrome.surface),
                    ("raised", &self.chrome.raised),
                ] {
                    if let Ok(surface) = Rgb::parse(surface) {
                        let ratio = muted.contrast(surface);
                        if ratio < 4.5 {
                            warnings.push(format!("ui muted text is {ratio:.1}:1 on the {name}"));
                        }
                    }
                }
            }
            Err(_) => warnings.push("ui muted text colour is not a colour".into()),
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_in_both_forms() {
        assert_eq!(
            Rgb::parse("#7aa2f7").expect("6 digit"),
            Rgb::new(0x7a, 0xa2, 0xf7)
        );
        assert_eq!(
            Rgb::parse("7aa2f7").expect("no hash"),
            Rgb::new(0x7a, 0xa2, 0xf7)
        );
        assert_eq!(
            Rgb::parse("#fab").expect("3 digit"),
            Rgb::new(0xff, 0xaa, 0xbb)
        );
        assert!(matches!(
            Rgb::parse("#12345"),
            Err(ThemeError::BadColour(_))
        ));
        assert!(matches!(
            Rgb::parse("#gggggg"),
            Err(ThemeError::BadColour(_))
        ));
    }

    #[test]
    fn hex_round_trips() {
        for value in ["#000000", "#ffffff", "#7aa2f7"] {
            assert_eq!(Rgb::parse(value).expect("parse").hex(), value);
        }
    }

    #[test]
    fn contrast_follows_wcag_extremes() {
        let white = Rgb::new(0xff, 0xff, 0xff);
        let black = Rgb::new(0, 0, 0);
        assert!((white.contrast(black) - 21.0).abs() < 0.01);
        assert!((white.contrast(white) - 1.0).abs() < 0.01);
        assert_eq!(white.contrast(black), black.contrast(white));
    }

    const GHOSTTY: &str = r#"
# Tokyo Night, as Ghostty ships it
palette = 0=#15161e
palette = 1=#f7768e
palette = 4=#7aa2f7
background = #16161e
foreground = #c0caf5
cursor-color = #c0caf5
cursor-text = #16161e
selection-background = #28344a
selection-foreground = #c0caf5
"#;

    #[test]
    fn imports_a_ghostty_theme_unchanged() {
        let theme = Theme::parse("tokyo-night", GHOSTTY).expect("parse");
        assert_eq!(theme.palette.background, Rgb::new(0x16, 0x16, 0x1e));
        assert_eq!(theme.palette.foreground, Rgb::new(0xc0, 0xca, 0xf5));
        assert_eq!(theme.palette.get(1), Rgb::new(0xf7, 0x76, 0x8e));
        assert_eq!(theme.palette.get(4), Rgb::new(0x7a, 0xa2, 0xf7));
        // Untouched entries keep the default cube.
        assert_eq!(theme.palette.get(16), Rgb::new(0, 0, 0));
        assert_eq!(theme.palette.entries.len(), 256);
    }

    #[test]
    fn parses_our_extension_blocks() {
        let text = format!(
            "{GHOSTTY}\n[ui]\nsurface = #1f2335\naccent = #7aa2f7\nradius = 8\n[ui.fonts]\nmono = Berkeley Mono\nmono-size = 14\n[terminal]\npadding = 12\ncursor-style = bar\n"
        );
        let theme = Theme::parse("tokyo-night", &text).expect("parse");
        assert_eq!(theme.chrome.surface, "#1f2335");
        assert_eq!(theme.chrome.radius, 8.0);
        assert_eq!(theme.fonts.mono, "Berkeley Mono");
        assert_eq!(theme.fonts.mono_size, 14.0);
        assert_eq!(theme.terminal.padding, 12.0);
        assert_eq!(theme.terminal.cursor_style, "bar");
    }

    #[test]
    fn rejects_unknown_keys_loudly() {
        let err = Theme::parse("evil", "command = rm -rf /").expect_err("must reject");
        assert!(matches!(err, ThemeError::UnknownKey(_)));
        assert!(err.to_string().contains("unknown theme key"));

        let err = Theme::parse("evil", "[ui]\nfont-file = /etc/passwd").expect_err("must reject");
        assert!(matches!(err, ThemeError::UnknownKey(_)));

        let err = Theme::parse("evil", "[hooks]\nrun = anything").expect_err("must reject");
        assert!(matches!(err, ThemeError::UnknownKey(_)));
    }

    #[test]
    fn rejects_a_line_without_an_equals_sign() {
        let err = Theme::parse("broken", "background #16161e").expect_err("must reject");
        assert!(matches!(err, ThemeError::BadLine { line: 1, .. }));
    }

    #[test]
    fn rejects_a_bad_cursor_style() {
        let err = Theme::parse("t", "[terminal]\ncursor-style = sparkle").expect_err("must reject");
        assert!(matches!(err, ThemeError::BadValue { .. }));
    }

    #[test]
    fn rejects_non_finite_or_out_of_range_terminal_settings() {
        for config in [
            "[terminal]\npadding = NaN",
            "[terminal]\npadding = 65",
            "[terminal]\nmin-contrast = 22",
            "[terminal]\nscrollback = 1000001",
            "[ui.fonts]\nmono-size = inf",
        ] {
            assert!(
                Theme::parse("invalid", config).is_err(),
                "accepted invalid config {config:?}"
            );
        }
    }

    #[test]
    fn export_of_the_colour_layer_reimports_identically() {
        let original = Theme::parse("tokyo-night", GHOSTTY).expect("parse");
        let exported = original.to_ghostty();
        let reimported = Theme::parse("tokyo-night", &exported).expect("reparse");
        assert_eq!(reimported.palette, original.palette);
        assert!(!exported.contains("[ui]"), "export stays Ghostty-valid");
    }

    #[test]
    fn full_round_trip_preserves_every_field() {
        let original = Theme {
            name: "custom".into(),
            chrome: Chrome {
                radius: 10.0,
                ..Chrome::default()
            },
            fonts: Fonts {
                mono_size: 15.0,
                line_height: 1.4,
                ..Fonts::default()
            },
            terminal: TerminalStyle {
                padding: 4.0,
                scrollback: 500,
                ..TerminalStyle::default()
            },
            palette: Palette::default(),
        };
        let text = format!("{}{}", original.to_ghostty(), original.to_extensions());
        let parsed = Theme::parse("custom", &text).expect("parse");
        assert_eq!(parsed.chrome, original.chrome);
        assert_eq!(parsed.fonts, original.fonts);
        assert_eq!(parsed.terminal, original.terminal);
        assert_eq!(parsed.palette, original.palette);
    }

    #[test]
    fn palette_indices_resolve_and_truecolour_survives_a_theme_change() {
        let theme = Theme::default();
        let index = Some(crate::ColorSpec::Index { index: 2 });
        let rgb = Some(crate::ColorSpec::Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(
            theme.palette.resolve(index, theme.palette.foreground),
            theme.palette.get(2)
        );
        assert_eq!(
            theme.palette.resolve(rgb, theme.palette.foreground),
            Rgb::new(1, 2, 3)
        );
        assert_eq!(
            theme.palette.resolve(None, theme.palette.foreground),
            theme.palette.foreground
        );

        let mut other = theme.clone();
        other.palette.set(2, Rgb::new(0, 255, 0));
        assert_eq!(
            other.palette.resolve(index, other.palette.foreground),
            Rgb::new(0, 255, 0)
        );
        assert_eq!(
            other.palette.resolve(rgb, other.palette.foreground),
            Rgb::new(1, 2, 3)
        );
    }

    #[test]
    fn default_theme_muted_text_meets_wcag_aa() {
        let warnings = Theme::default().contrast_warnings();
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.starts_with("ui muted text is")),
            "{warnings:?}"
        );
    }

    #[test]
    fn low_contrast_muted_and_dim_roles_are_reported() {
        let mut theme = Theme::default();
        theme.terminal.min_contrast = 4.5;
        theme.palette.background = Rgb::new(0, 0, 0);
        theme.palette.foreground = Rgb::new(0x77, 0x77, 0x77);
        theme.chrome.muted = "#000000".into();
        theme.chrome.surface = "#000000".into();
        theme.chrome.raised = "#000000".into();

        let warnings = theme.contrast_warnings();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("terminal dim foreground")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("ui muted text") && warning.contains("surface")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("ui muted text") && warning.contains("raised")),
            "{warnings:?}"
        );
    }

    #[test]
    fn effective_dim_foreground_matches_terminal_renderer_opacity() {
        let mut theme = Theme::default();
        theme.palette.background = Rgb::new(0, 0, 0);
        theme.palette.foreground = Rgb::new(0x77, 0x77, 0x77);

        assert_eq!(theme.effective_dim_foreground(), Rgb::new(0x4a, 0x4a, 0x4a));
    }

    #[test]
    fn low_contrast_text_is_reported() {
        let mut theme = Theme::default();
        theme.chrome.text = "#202020".into();
        theme.chrome.surface = "#1f2335".into();
        let warnings = theme.contrast_warnings();
        assert!(
            warnings.iter().any(|warning| warning.contains("ui text")),
            "{warnings:?}"
        );
    }

    #[test]
    fn out_of_range_palette_writes_are_ignored() {
        let mut palette = Palette::default();
        let before = palette.clone();
        palette.set(9999, Rgb::new(1, 1, 1));
        assert_eq!(palette, before);
        assert_eq!(palette.get(9999), palette.foreground);
    }
}
