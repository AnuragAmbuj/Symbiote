//! Unified Settings & Appearance modal (`Appearance`, `Typography`, `Shortcuts`).
//!
//! Kept decoupled from `Shell` via [`SettingsState`] and [`SettingsAction`] so
//! `lib.rs` only handles wiring actions to `symd` commands and native file dialogs.

use std::collections::HashSet;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FontWeight, KeyDownEvent, MouseButton, SharedString, Window, div, font,
    px, rgb,
};
use sym_protocol::{RemoteEndpoint, Rgb, SshTarget, Theme};

use crate::icons::{
    CLOSE, SEARCH, THEME, UiPalette, hex_u32, hsla_u32, icon, installed_fonts, mono_fallbacks,
    resolve_mono_font, rgb_u32, shared,
};

/// Embedded planar SVG icon for the Settings trigger and modal header.
pub const SETTINGS_ICON: &[u8] = include_bytes!("../../../assets/icons/settings.svg");

/// Minimum selectable terminal monospace font size in points.
pub const MIN_FONT_SIZE: f32 = 10.0;
/// Maximum selectable terminal monospace font size in points.
pub const MAX_FONT_SIZE: f32 = 28.0;
/// Fallback terminal font size when an invalid number is encountered.
pub const DEFAULT_FONT_SIZE: f32 = 13.0;

/// Representative sample combining Nerd Font Powerline/PUA, ASCII, CJK, and emoji.
pub const FONT_PREVIEW_SAMPLE: &str = "󰀵  ->  日本語 🚀";

trait SettingsTestIdSupport: Sized {
    type Output: IntoElement;
    fn test_observed(self) -> Self::Output;
}

#[cfg(test)]
impl<E: gpui_kit::test::TestSupportExt> SettingsTestIdSupport for E
where
    gpui_kit::base::test_support::Observed<E>: IntoElement,
{
    type Output = gpui_kit::base::test_support::Observed<E>;

    fn test_observed(self) -> Self::Output {
        self.test_support()
    }
}

#[cfg(not(test))]
impl<E: IntoElement> SettingsTestIdSupport for E {
    type Output = Self;

    fn test_observed(self) -> Self::Output {
        self
    }
}

/// Sections inside the Settings & Appearance drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Typography,
    Terminal,
    Servers,
    Agents,
    Shortcuts,
}

impl SettingsTab {
    /// Human-readable label for the tab pill.
    pub const fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Typography => "Typography",
            SettingsTab::Terminal => "Terminal",
            SettingsTab::Servers => "Servers",
            SettingsTab::Agents => "Agents",
            SettingsTab::Shortcuts => "Shortcuts",
        }
    }

    /// Stable element ID for GPUI click handlers and tests.
    pub const fn id(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "settings-tab-appearance",
            SettingsTab::Typography => "settings-tab-typography",
            SettingsTab::Terminal => "settings-tab-terminal",
            SettingsTab::Servers => "settings-tab-servers",
            SettingsTab::Agents => "settings-tab-agents",
            SettingsTab::Shortcuts => "settings-tab-shortcuts",
        }
    }

    /// Cycle to the next tab in display order.
    pub const fn next(self) -> Self {
        match self {
            SettingsTab::Appearance => SettingsTab::Typography,
            SettingsTab::Typography => SettingsTab::Terminal,
            SettingsTab::Terminal => SettingsTab::Servers,
            SettingsTab::Servers => SettingsTab::Agents,
            SettingsTab::Agents => SettingsTab::Shortcuts,
            SettingsTab::Shortcuts => SettingsTab::Appearance,
        }
    }

    /// Cycle to the previous tab in display order.
    pub const fn previous(self) -> Self {
        match self {
            SettingsTab::Appearance => SettingsTab::Shortcuts,
            SettingsTab::Typography => SettingsTab::Appearance,
            SettingsTab::Terminal => SettingsTab::Typography,
            SettingsTab::Servers => SettingsTab::Terminal,
            SettingsTab::Agents => SettingsTab::Servers,
            SettingsTab::Shortcuts => SettingsTab::Agents,
        }
    }

    const ALL: [SettingsTab; 6] = [
        SettingsTab::Appearance,
        SettingsTab::Typography,
        SettingsTab::Terminal,
        SettingsTab::Servers,
        SettingsTab::Agents,
        SettingsTab::Shortcuts,
    ];
}

/// Editable fields in the server endpoint form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EndpointField {
    #[default]
    Name,
    Host,
    Socket,
    Port,
    IdentityFile,
    SshConfig,
}

impl EndpointField {
    /// Stable element ID for the field input.
    pub const fn id(self) -> &'static str {
        match self {
            EndpointField::Name => "endpoint-field-name",
            EndpointField::Host => "endpoint-field-host",
            EndpointField::Socket => "endpoint-field-socket",
            EndpointField::Port => "endpoint-field-port",
            EndpointField::IdentityFile => "endpoint-field-identity",
            EndpointField::SshConfig => "endpoint-field-config",
        }
    }

    /// Human-readable field label.
    pub const fn label(self) -> &'static str {
        match self {
            EndpointField::Name => "Name",
            EndpointField::Host => "SSH host",
            EndpointField::Socket => "Remote socket",
            EndpointField::Port => "Port",
            EndpointField::IdentityFile => "Identity file",
            EndpointField::SshConfig => "SSH config",
        }
    }

    const fn next(self) -> Self {
        match self {
            EndpointField::Name => EndpointField::Host,
            EndpointField::Host => EndpointField::Socket,
            EndpointField::Socket => EndpointField::Port,
            EndpointField::Port => EndpointField::IdentityFile,
            EndpointField::IdentityFile => EndpointField::SshConfig,
            EndpointField::SshConfig => EndpointField::Name,
        }
    }

    const fn previous(self) -> Self {
        match self {
            EndpointField::Name => EndpointField::SshConfig,
            EndpointField::Host => EndpointField::Name,
            EndpointField::Socket => EndpointField::Host,
            EndpointField::Port => EndpointField::Socket,
            EndpointField::IdentityFile => EndpointField::Port,
            EndpointField::SshConfig => EndpointField::IdentityFile,
        }
    }
}

/// In-progress "Add/Edit server" form inside Settings → Servers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndpointDraft {
    pub name: String,
    pub host: String,
    pub socket: String,
    pub port: String,
    pub identity_file: String,
    pub ssh_config: String,
    pub field: EndpointField,
    pub error: Option<String>,
    /// Original profile name when editing, so a rename can move the record.
    pub editing: Option<String>,
}

impl EndpointDraft {
    /// Start a blank form or copy an existing profile into one.
    pub fn for_endpoint(endpoint: Option<&RemoteEndpoint>) -> Self {
        match endpoint {
            Some(endpoint) => Self {
                name: endpoint.name.clone(),
                host: endpoint.target.host.clone(),
                socket: endpoint.target.remote_socket.display().to_string(),
                port: endpoint
                    .target
                    .port
                    .map(|port| port.to_string())
                    .unwrap_or_default(),
                identity_file: endpoint
                    .target
                    .identity_file
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
                ssh_config: endpoint
                    .target
                    .ssh_config
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
                field: EndpointField::Name,
                error: None,
                editing: Some(endpoint.name.clone()),
            },
            None => Self::default(),
        }
    }

    /// Validate the form and turn it into a saved endpoint.
    pub fn to_endpoint(&self) -> Result<RemoteEndpoint, String> {
        let name = self.name.trim();
        let host = self.host.trim();
        let socket = self.socket.trim();
        if name.is_empty() {
            return Err("Name is required.".into());
        }
        if name.chars().count() > 64 {
            return Err("Name must be 64 characters or fewer.".into());
        }
        if host.is_empty() {
            return Err("SSH host is required.".into());
        }
        if socket.is_empty() {
            return Err("Remote socket path is required.".into());
        }
        if !socket.starts_with('/') {
            return Err("Remote socket must be an absolute path (start with /).".into());
        }
        let port = if self.port.trim().is_empty() {
            None
        } else {
            Some(
                self.port
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| "Port must be between 1 and 65535.".to_string())?,
            )
        };
        let identity = self.identity_file.trim();
        let config = self.ssh_config.trim();
        Ok(RemoteEndpoint::new(
            name,
            SshTarget {
                host: host.to_string(),
                remote_socket: socket.into(),
                port,
                identity_file: (!identity.is_empty()).then(|| identity.into()),
                ssh_config: (!config.is_empty()).then(|| config.into()),
            },
        ))
    }

    fn active_value_mut(&mut self) -> &mut String {
        match self.field {
            EndpointField::Name => &mut self.name,
            EndpointField::Host => &mut self.host,
            EndpointField::Socket => &mut self.socket,
            EndpointField::Port => &mut self.port,
            EndpointField::IdentityFile => &mut self.identity_file,
            EndpointField::SshConfig => &mut self.ssh_config,
        }
    }
}

/// Actions emitted by the Settings UI for `Shell` to execute.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    /// Switch active theme via `theme.set`.
    SetTheme(String),
    /// Apply monospace font family and point size via `theme.font`.
    SetFont { family: String, size: f32 },
    /// Update terminal cursor style (`block`, `bar`, `underline`).
    SetCursorStyle(String),
    /// Update terminal pane inner padding in points.
    SetPadding(f32),
    /// Update minimum text-to-background contrast ratio (0 disables).
    SetMinContrast(f32),
    /// Update scrollback buffer line limit per pane.
    SetScrollback(usize),
    /// Update any key supported by `theme.terminal.set`.
    SetTerminalOption { key: &'static str, value: String },
    /// Apply a built-in or `config.toml` terminal profile.
    ApplyProfile(Box<sym_protocol::ProfileConfig>),
    /// Reload `~/.config/symbiote/config.toml` and apply overrides.
    ReloadConfig,
    /// Prompt for a Ghostty `.conf` file and import it via `theme.import`.
    ImportTheme,
    /// Apply an edited custom theme live without creating a permanent preset file.
    ApplyCustomTheme(Box<Theme>),
    /// Save an edited custom theme to the themes directory and apply it.
    SaveThemeAs(Box<Theme>),
    /// Select a saved remote server, or `None` for the local daemon.
    SelectEndpoint(Option<String>),
    /// Persist the draft profile and make it the active target.
    SaveEndpoint {
        endpoint: Box<RemoteEndpoint>,
        replaces: Option<String>,
    },
    /// Delete a saved remote server profile.
    RemoveEndpoint(String),
    /// Provision `symd`, `sym`, and agent hooks on a saved remote server via SSH.
    ProvisionEndpoint(String),
    /// Re-read the local profile list.
    RefreshEndpoints,
    /// One-click install hook script, `SKILL.md`, and MCP config for detected agents.
    ConnectAgents,
    /// Dismiss the Settings drawer.
    Close,
}

/// Result of routing a key event through [`SettingsState::handle_key`].
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsKeyResult {
    pub consumed: bool,
    pub action: Option<SettingsAction>,
}

/// Which text input inside [`ThemeDraft`] currently has keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeDraftField {
    Name,
    Bg,
    Fg,
    Cursor,
    Accent,
    BgImage,
}

impl ThemeDraftField {
    fn next(self) -> Self {
        match self {
            Self::Name => Self::Bg,
            Self::Bg => Self::Fg,
            Self::Fg => Self::Cursor,
            Self::Cursor => Self::Accent,
            Self::Accent => Self::BgImage,
            Self::BgImage => Self::Name,
        }
    }
    fn previous(self) -> Self {
        match self {
            Self::Name => Self::BgImage,
            Self::Bg => Self::Name,
            Self::Fg => Self::Bg,
            Self::Cursor => Self::Fg,
            Self::Accent => Self::Cursor,
            Self::BgImage => Self::Accent,
        }
    }
}

/// Editable live preview draft for customizing a Symbiote theme.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeDraft {
    pub name: String,
    pub bg: String,
    pub fg: String,
    pub cursor: String,
    pub accent: String,
    pub background_opacity: f32,
    pub background_image: String,
    pub background_image_opacity: f32,
    pub focused: ThemeDraftField,
}

impl ThemeDraft {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            name: format!("{}-custom", theme.name),
            bg: theme.palette.background.hex(),
            fg: theme.palette.foreground.hex(),
            cursor: theme.palette.cursor.hex(),
            accent: theme.chrome.accent.clone(),
            background_opacity: theme.terminal.background_opacity,
            background_image: theme.terminal.background_image.clone().unwrap_or_default(),
            background_image_opacity: theme.terminal.background_image_opacity,
            focused: ThemeDraftField::Name,
        }
    }

    pub fn field_mut(&mut self, field: ThemeDraftField) -> &mut String {
        match field {
            ThemeDraftField::Name => &mut self.name,
            ThemeDraftField::Bg => &mut self.bg,
            ThemeDraftField::Fg => &mut self.fg,
            ThemeDraftField::Cursor => &mut self.cursor,
            ThemeDraftField::Accent => &mut self.accent,
            ThemeDraftField::BgImage => &mut self.background_image,
        }
    }

    /// Build a live preview `Theme` from `base` plus valid draft overrides.
    pub fn to_theme(&self, base: &Theme) -> Theme {
        let mut t = base.clone();
        let trimmed_name = self.name.trim();
        if !trimmed_name.is_empty() {
            t.name = trimmed_name.to_string();
        }
        if let Some(bg) = sym_protocol::Rgb::parse(self.bg.trim()).ok() {
            t.palette.background = bg;
            t.chrome.surface = bg.hex();
        }
        if let Some(fg) = sym_protocol::Rgb::parse(self.fg.trim()).ok() {
            t.palette.foreground = fg;
            t.chrome.text = fg.hex();
        }
        if let Some(cur) = sym_protocol::Rgb::parse(self.cursor.trim()).ok() {
            t.palette.cursor = cur;
        }
        if let Some(acc) = sym_protocol::Rgb::parse(self.accent.trim()).ok() {
            t.chrome.accent = acc.hex();
        }
        t.terminal.background_opacity = self.background_opacity.clamp(0.4, 1.0);
        let img = self.background_image.trim();
        t.terminal.background_image = if img.is_empty() {
            None
        } else {
            Some(img.to_string())
        };
        t.terminal.background_image_opacity = self.background_image_opacity.clamp(0.0, 1.0);
        t
    }
}

/// Self-contained UI state for the Settings drawer.
#[derive(Clone, Debug, Default)]
pub struct SettingsState {
    pub open: bool,
    pub tab: SettingsTab,
    pub theme_query: String,
    pub font_query: String,
    /// Optional live editor draft inside the Appearance tab.
    pub theme_draft: Option<ThemeDraft>,
    pub status_note: Option<String>,
    pub status_is_error: bool,
    pub agents_connecting: bool,
    pub custom_profiles: Vec<sym_protocol::ProfileConfig>,
    pub active_profile: Option<String>,
    pub config_path: Option<String>,
    /// Saved remote daemon profiles from `remote.json`.
    pub endpoints: Vec<RemoteEndpoint>,
    /// Name of the currently selected profile, if any.
    pub active_endpoint: Option<String>,
    /// In-progress add/edit form for a server profile.
    pub endpoint_draft: Option<EndpointDraft>,
    /// Error while reading the profile list.
    pub endpoint_error: Option<String>,
    /// Environment variable that currently overrides the saved selection.
    pub endpoint_env_override: Option<String>,
}

impl SettingsState {
    /// Sync custom TOML profiles and resolved config path from a loaded `UserConfig`.
    pub fn sync_user_config(&mut self, cfg: &sym_protocol::UserConfig, path: &std::path::Path) {
        self.custom_profiles = cfg.profiles.values().cloned().collect();
        self.active_profile = cfg.active_profile.clone();
        self.config_path = Some(path.display().to_string());
    }
    /// Open Settings directly on a chosen tab.
    pub fn open_on(&mut self, tab: SettingsTab) {
        self.open = true;
        self.tab = tab;
        if tab == SettingsTab::Servers {
            self.reload_endpoints();
        }
    }

    /// Read the remote profile list and the active selection from disk.
    pub fn reload_endpoints(&mut self) {
        self.endpoint_env_override = endpoint_env_override();
        match sym_protocol::list_remote_endpoints() {
            Ok(endpoints) => {
                self.endpoints = endpoints;
                self.endpoint_error = None;
            }
            Err(err) => {
                self.endpoints.clear();
                self.endpoint_error = Some(format!("Cannot read remote servers: {err}"));
            }
        }
        match sym_protocol::active_remote_endpoint() {
            Ok(active) => self.active_endpoint = active.map(|endpoint| endpoint.name),
            Err(err) => {
                self.active_endpoint = None;
                self.endpoint_error = Some(format!("Cannot read the active server: {err}"));
            }
        }
    }

    /// Open the add/edit form, seeded from an existing profile when `name` is set.
    pub fn open_endpoint_draft(&mut self, name: Option<&str>) {
        let endpoint =
            name.and_then(|name| self.endpoints.iter().find(|endpoint| endpoint.name == name));
        self.endpoint_draft = Some(EndpointDraft::for_endpoint(endpoint));
    }

    /// Dismiss the add/edit form without saving.
    pub fn close_endpoint_draft(&mut self) {
        self.endpoint_draft = None;
    }

    /// Append pasted text to the focused field of the endpoint form.
    pub fn paste_into_endpoint_draft(&mut self, text: &str) {
        if let Some(draft) = self.endpoint_draft.as_mut() {
            draft.active_value_mut().push_str(text);
        }
    }

    /// Validate the form and emit the save action, or show the field error.
    pub fn submit_endpoint_draft(&mut self) -> Option<SettingsAction> {
        let draft = self.endpoint_draft.take()?;
        match draft.to_endpoint() {
            Ok(endpoint) => Some(SettingsAction::SaveEndpoint {
                endpoint: Box::new(endpoint),
                replaces: draft.editing.clone(),
            }),
            Err(err) => {
                let mut draft = draft;
                draft.error = Some(err);
                self.endpoint_draft = Some(draft);
                None
            }
        }
    }

    fn handle_endpoint_key(&mut self, event: &KeyDownEvent) -> SettingsKeyResult {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.endpoint_draft = None;
                SettingsKeyResult {
                    consumed: true,
                    action: None,
                }
            }
            "enter" => {
                let action = self.submit_endpoint_draft();
                SettingsKeyResult {
                    consumed: true,
                    action,
                }
            }
            "tab" => {
                if let Some(draft) = self.endpoint_draft.as_mut() {
                    draft.field = if event.keystroke.modifiers.shift {
                        draft.field.previous()
                    } else {
                        draft.field.next()
                    };
                }
                SettingsKeyResult {
                    consumed: true,
                    action: None,
                }
            }
            "backspace" => {
                if let Some(draft) = self.endpoint_draft.as_mut() {
                    draft.active_value_mut().pop();
                }
                SettingsKeyResult {
                    consumed: true,
                    action: None,
                }
            }
            _ => {
                let control = event.keystroke.modifiers.control
                    || event.keystroke.modifiers.alt
                    || event.keystroke.modifiers.platform;
                if control {
                    return SettingsKeyResult {
                        consumed: false,
                        action: None,
                    };
                }
                if let Some(text) = event.keystroke.key_char.as_deref()
                    && !text.is_empty()
                    && let Some(draft) = self.endpoint_draft.as_mut()
                {
                    draft.active_value_mut().push_str(text);
                    return SettingsKeyResult {
                        consumed: true,
                        action: None,
                    };
                }
                SettingsKeyResult {
                    consumed: false,
                    action: None,
                }
            }
        }
    }

    /// Toggle visibility, keeping the previously selected tab.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Close the Settings drawer.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Record an inline status message (e.g. Ghostty theme import feedback).
    pub fn set_status(&mut self, message: impl Into<String>, is_error: bool) {
        self.status_note = Some(message.into());
        self.status_is_error = is_error;
    }

    fn active_query_mut(&mut self) -> Option<&mut String> {
        match self.tab {
            SettingsTab::Appearance | SettingsTab::Agents => Some(&mut self.theme_query),
            SettingsTab::Typography => Some(&mut self.font_query),
            SettingsTab::Terminal | SettingsTab::Servers | SettingsTab::Shortcuts => None,
        }
    }

    /// Handle keyboard input while Settings is open so keystrokes do not leak to the PTY.
    pub fn handle_key(&mut self, event: &KeyDownEvent) -> SettingsKeyResult {
        if !self.open {
            return SettingsKeyResult {
                consumed: false,
                action: None,
            };
        }
        if self.tab == SettingsTab::Servers && self.endpoint_draft.is_some() {
            return self.handle_endpoint_key(event);
        }
        if self.tab == SettingsTab::Appearance && self.theme_draft.is_some() {
            if let Some(draft) = self.theme_draft.as_mut() {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        self.theme_draft = None;
                        return SettingsKeyResult {
                            consumed: true,
                            action: None,
                        };
                    }
                    "tab" if event.keystroke.modifiers.shift => {
                        draft.focused = draft.focused.previous();
                    }
                    "tab" => {
                        draft.focused = draft.focused.next();
                    }
                    "backspace" => {
                        draft.field_mut(draft.focused).pop();
                    }
                    _ => {
                        if !event.keystroke.modifiers.platform
                            && !event.keystroke.modifiers.control
                            && let Some(ch) = event.keystroke.key_char.as_deref()
                        {
                            draft.field_mut(draft.focused).push_str(ch);
                        }
                    }
                }
                return SettingsKeyResult {
                    consumed: true,
                    action: None,
                };
            }
        }

        match event.keystroke.key.as_str() {
            "escape" => {
                self.open = false;
                return SettingsKeyResult {
                    consumed: true,
                    action: Some(SettingsAction::Close),
                };
            }
            "tab" if event.keystroke.modifiers.control => {
                self.tab = if event.keystroke.modifiers.shift {
                    self.tab.previous()
                } else {
                    self.tab.next()
                };
            }
            "tab" => {
                return SettingsKeyResult {
                    consumed: false,
                    action: None,
                };
            }
            "backspace" => {
                if let Some(query) = self.active_query_mut() {
                    query.pop();
                }
            }
            _ => {
                if !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                    && let Some(ch) = event.keystroke.key_char.as_deref()
                    && let Some(query) = self.active_query_mut()
                {
                    query.push_str(ch);
                }
            }
        }

        SettingsKeyResult {
            consumed: true,
            action: None,
        }
    }
}

/// Clamp and snap a terminal font size into `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
pub fn clamp_font_size(size: f32) -> f32 {
    if !size.is_finite() {
        return DEFAULT_FONT_SIZE;
    }
    size.round().clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

/// Step the terminal font size by `delta` points within `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
pub fn step_font_size(current: f32, delta: f32) -> f32 {
    clamp_font_size(clamp_font_size(current) + delta)
}

/// Filter installed theme names case-insensitively by `query`.
pub fn filter_themes(themes: &[String], query: &str) -> Vec<String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return themes.to_vec();
    }
    themes
        .iter()
        .filter(|name| name.to_lowercase().contains(&needle))
        .cloned()
        .collect()
}

/// Heuristic identifying monospace and Nerd/coding fonts from system font names.
pub fn is_monospace_candidate(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("braille") {
        return false;
    }
    const MARKERS: &[&str] = &[
        "mono",
        "nerd",
        "code",
        "console",
        "terminal",
        "courier",
        "menlo",
        "monaco",
        "consolas",
        "inconsolata",
        "iosevka",
        "hack",
        "fira",
        "jetbrains",
        "cascadia",
        "berkeley",
        "victor",
        "fantasque",
        "anonymous",
        "dejavu sans mono",
        "liberation mono",
        "hermit",
        "profont",
        "input",
        "meslo",
        "0xproto",
        "commit",
        "maple",
        "monaspace",
        "sarasa",
        "pragmata",
        "andale",
        "fixed",
        "powerline",
    ];
    MARKERS.iter().any(|marker| lower.contains(marker))
}

/// Extract and prioritize monospace/Nerd font candidates from all installed system fonts.
pub fn installed_mono_candidates(installed: &[String]) -> Vec<String> {
    const PRIORITY: &[&str] = &[
        "SF Mono",
        "Menlo",
        "Monaco",
        "Google Sans Code",
        "JetBrainsMono Nerd Font Mono",
        "JetBrainsMono Nerd Font",
        "JetBrains Mono",
        "0xProto Nerd Font Mono",
        "0xProto Nerd Font",
        "Fira Code",
        "Cascadia Mono",
        "MesloLGS NF",
        "MesloLGS Nerd Font Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Courier New",
    ];

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for preferred in PRIORITY {
        if let Some(exact) = installed.iter().find(|name| name.as_str() == *preferred)
            && seen.insert(exact.clone())
        {
            out.push(exact.clone());
        }
    }

    let mut rest_nerd = Vec::new();
    let mut rest_mono = Vec::new();
    for name in installed {
        if seen.contains(name) || !is_monospace_candidate(name) {
            continue;
        }
        seen.insert(name.clone());
        let lower = name.to_ascii_lowercase();
        if lower.contains("nerd") || lower.contains("powerline") {
            rest_nerd.push(name.clone());
        } else {
            rest_mono.push(name.clone());
        }
    }

    rest_nerd.sort_by_key(|a| a.to_ascii_lowercase());
    rest_mono.sort_by_key(|a| a.to_ascii_lowercase());
    out.extend(rest_nerd);
    out.extend(rest_mono);
    out
}

/// Filter installed fonts for the Typography picker.
///
/// With an empty query, shows prioritized monospace & Nerd font candidates.
/// With a non-empty query, shows matching monospace candidates first and appends
/// any other matching installed fonts so nothing is hidden.
pub fn filter_fonts(installed: &[String], query: &str) -> Vec<String> {
    let mono = installed_mono_candidates(installed);
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return mono;
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in mono {
        if name.to_lowercase().contains(&needle) && seen.insert(name.clone()) {
            out.push(name);
        }
    }
    let mut extra = Vec::new();
    for name in installed {
        if !seen.contains(name) && name.to_lowercase().contains(&needle) {
            seen.insert(name.clone());
            extra.push(name.clone());
        }
    }
    extra.sort_by_key(|a| a.to_ascii_lowercase());
    out.extend(extra);
    out
}

/// Single labelled colour swatch extracted from a [`Theme`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteSwatch {
    pub label: &'static str,
    pub hex: String,
    pub color: u32,
}

/// Full palette breakdown for the Appearance inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeSwatches {
    pub ansi_normal: [PaletteSwatch; 8],
    pub ansi_bright: [PaletteSwatch; 8],
    pub semantic: Vec<PaletteSwatch>,
}

fn make_rgb_swatch(label: &'static str, color_rgb: Rgb) -> PaletteSwatch {
    PaletteSwatch {
        label,
        hex: color_rgb.hex(),
        color: rgb_u32(color_rgb),
    }
}

fn make_hex_swatch(label: &'static str, raw: &str, fallback: u32) -> PaletteSwatch {
    let color = hex_u32(raw, fallback);
    let r = ((color >> 16) & 0xff) as u8;
    let g = ((color >> 8) & 0xff) as u8;
    let b = (color & 0xff) as u8;
    PaletteSwatch {
        label,
        hex: Rgb::new(r, g, b).hex(),
        color,
    }
}

/// Extract ANSI 0..15 and key semantic tokens from `theme`.
pub fn extract_theme_swatches(theme: &Theme) -> ThemeSwatches {
    const NORMAL_LABELS: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];
    const BRIGHT_LABELS: [&str; 8] = ["8", "9", "10", "11", "12", "13", "14", "15"];

    let ansi_normal = std::array::from_fn(|idx| {
        make_rgb_swatch(NORMAL_LABELS[idx], theme.palette.get(idx as u16))
    });
    let ansi_bright = std::array::from_fn(|idx| {
        make_rgb_swatch(BRIGHT_LABELS[idx], theme.palette.get((idx + 8) as u16))
    });

    let semantic = vec![
        make_rgb_swatch("BG", theme.palette.background),
        make_rgb_swatch("FG", theme.palette.foreground),
        make_rgb_swatch("Cursor", theme.palette.cursor),
        make_rgb_swatch("Select", theme.palette.selection_background),
        make_hex_swatch("Accent", &theme.chrome.accent, 0x7aa2f7),
        make_hex_swatch("Alert", &theme.chrome.attention, 0xf7768e),
    ];

    ThemeSwatches {
        ansi_normal,
        ansi_bright,
        semantic,
    }
}

/// WCAG contrast summary for a theme's terminal and UI chrome surfaces.
#[derive(Clone, Debug, PartialEq)]
pub struct ContrastReport {
    pub term_ratio: f32,
    pub term_grade: &'static str,
    pub term_dim_ratio: f32,
    pub term_dim_grade: &'static str,
    pub chrome_ratio: f32,
    pub chrome_grade: &'static str,
    pub muted_surface_ratio: f32,
    pub muted_surface_grade: &'static str,
    pub muted_raised_ratio: f32,
    pub muted_raised_grade: &'static str,
    pub accent_ratio: f32,
    pub accent_grade: &'static str,
    pub is_light: bool,
}

/// Map a WCAG 2.x contrast ratio (`1.0..=21.0`) to a concise badge label.
pub fn wcag_grade(ratio: f32) -> &'static str {
    if ratio >= 7.0 {
        "AAA"
    } else if ratio >= 4.5 {
        "AA"
    } else if ratio >= 3.0 {
        "AA Large"
    } else {
        "Low"
    }
}

/// Compute contrast ratios and grades for terminal, chrome, muted, dim, and accent roles.
pub fn evaluate_contrast(theme: &Theme) -> ContrastReport {
    let term_ratio = theme.palette.foreground.contrast(theme.palette.background);
    let term_dim_ratio = theme
        .effective_dim_foreground()
        .contrast(theme.palette.background);
    let surface = Rgb::parse(&theme.chrome.surface).unwrap_or(theme.palette.background);
    let chrome_text = Rgb::parse(&theme.chrome.text).unwrap_or(theme.palette.foreground);
    let muted = Rgb::parse(&theme.chrome.muted).unwrap_or(Rgb::new(0x86, 0x8e, 0xae));
    let raised = Rgb::parse(&theme.chrome.raised).unwrap_or(Rgb::new(0x24, 0x28, 0x3b));
    let accent = Rgb::parse(&theme.chrome.accent).unwrap_or(Rgb::new(0x7a, 0xa2, 0xf7));
    let on_accent = Rgb::parse(&theme.chrome.on_accent).unwrap_or(Rgb::new(0x16, 0x16, 0x1e));

    let chrome_ratio = chrome_text.contrast(surface);
    let muted_surface_ratio = muted.contrast(surface);
    let muted_raised_ratio = muted.contrast(raised);
    let accent_ratio = on_accent.contrast(accent);
    let is_light = theme.palette.background.luminance() > 0.45;

    ContrastReport {
        term_ratio,
        term_grade: wcag_grade(term_ratio),
        term_dim_ratio,
        term_dim_grade: wcag_grade(term_dim_ratio),
        chrome_ratio,
        chrome_grade: wcag_grade(chrome_ratio),
        muted_surface_ratio,
        muted_surface_grade: wcag_grade(muted_surface_ratio),
        muted_raised_ratio,
        muted_raised_grade: wcag_grade(muted_raised_ratio),
        accent_ratio,
        accent_grade: wcag_grade(accent_ratio),
        is_light,
    }
}

/// One row in the Shortcuts reference tab.
#[derive(Clone, Copy, Debug)]
pub struct ShortcutItem {
    pub keys: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
}

/// Logical group of shortcuts shown in the Shortcuts tab.
#[derive(Clone, Copy, Debug)]
pub struct ShortcutGroup {
    pub title: &'static str,
    pub items: &'static [ShortcutItem],
}

/// Curated keyboard & mouse reference matching `sym-ui` bindings.
pub const SHORTCUT_GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        title: "Navigation & Workspace",
        items: &[
            ShortcutItem {
                keys: "⌘K",
                label: "Command Palette",
                detail: "Search commands, spaces, tabs, panes, and themes",
            },
            ShortcutItem {
                keys: "⌘,",
                label: "Settings",
                detail: "Themes, Ghostty import, fonts, and shortcuts",
            },
            ShortcutItem {
                keys: "⌘\\",
                label: "Toggle Sidebar",
                detail: "Expand or collapse the Spaces & Agents rail",
            },
            ShortcutItem {
                keys: "⌘1..9",
                label: "Switch Tab",
                detail: "Jump to tab slot 1–9 in the active space",
            },
            ShortcutItem {
                keys: "⌘⌃1..9",
                label: "Switch Space",
                detail: "Jump to workspace slot 1–9",
            },
            ShortcutItem {
                keys: "⌘R",
                label: "Refresh Workspace",
                detail: "Request an immediate daemon snapshot sync",
            },
        ],
    },
    ShortcutGroup {
        title: "Tabs, Splits & Panes",
        items: &[
            ShortcutItem {
                keys: "⌘T",
                label: "New Tab (Linux: Ctrl+Shift+T)",
                detail: "Open a shell tab in the active space",
            },
            ShortcutItem {
                keys: "⌘W / ⌘⇧W",
                label: "Close Pane / Close Tab",
                detail: "Close focused pane or the entire active tab",
            },
            ShortcutItem {
                keys: "⌘N / ⌘⇧N",
                label: "New Space",
                detail: "Create a named workspace in the sidebar",
            },
            ShortcutItem {
                keys: "⌘G / ⌘⇧G",
                label: "New Tab Group",
                detail: "Group related tabs in a Safari-style colour pill track",
            },
            ShortcutItem {
                keys: "⌃⌥⇥ / ⌘⌃G",
                label: "Next / Previous Tab Group",
                detail: "Jump between tab groups (auto-expands collapsed groups)",
            },
            ShortcutItem {
                keys: "⌘←/→/↑/↓",
                label: "Split Pane (Linux: Ctrl+Shift+Arrows)",
                detail: "Split left, right, up, or down (⌘D / ⌘⇧D also supported)",
            },
            ShortcutItem {
                keys: "⌘⌥←/→/↑/↓",
                label: "Focus Neighbor Pane",
                detail: "Move focus geometrically across split panes",
            },
            ShortcutItem {
                keys: "⌘[ / ⌘]",
                label: "Previous / Next Pane",
                detail: "Cycle focus across panes in the active tab",
            },
            ShortcutItem {
                keys: "⌃⇥ / ⌘⇧[/]",
                label: "Next / Previous Tab",
                detail: "Cycle tabs in the active space",
            },
            ShortcutItem {
                keys: "⌘⏎ / ⌘Z",
                label: "Toggle Zoom",
                detail: "Expand the focused pane to fill the workspace",
            },
            ShortcutItem {
                keys: "⌘= / ⌘+ / ⌘- / ⌘0",
                label: "Font Size + / - / Reset",
                detail: "Adjust monospace terminal font size",
            },
            ShortcutItem {
                keys: "⌘W",
                label: "Close Pane",
                detail: "Close the focused pane (or tab when last pane)",
            },
        ],
    },
    ShortcutGroup {
        title: "Mouse & Terminal",
        items: &[
            ShortcutItem {
                keys: "⇧ + Click / Drag",
                label: "Mouse Shift Override",
                detail: "Bypass app mouse reporting to select text locally",
            },
            ShortcutItem {
                keys: "⌘C / ⌘V",
                label: "Copy / Paste",
                detail: "Copy selected cells or paste clipboard into PTY",
            },
            ShortcutItem {
                keys: "Right Click",
                label: "Context Menu",
                detail: "Manage spaces, tabs, tab groups, and split panes",
            },
        ],
    },
];

/// Render the Herdr-styled Settings & Appearance overlay.
pub fn render_settings_modal<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    themes: &[String],
    window: &Window,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    render_settings_inner(state, theme, themes, window, cx, on_state, on_action, false)
}

/// Render Settings filling a dedicated native OS window.
pub fn render_settings_window<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    themes: &[String],
    window: &Window,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    render_settings_inner(state, theme, themes, window, cx, on_state, on_action, true)
}

#[allow(clippy::too_many_arguments)]
fn render_settings_inner<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    themes: &[String],
    window: &Window,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
    standalone_window: bool,
) -> AnyElement {
    let p = UiPalette::from_theme(theme);
    let text_sys = window.text_system();
    let resolved_font = resolve_mono_font(&theme.fonts.mono, text_sys).to_string();
    let font_size = clamp_font_size(theme.fonts.mono_size);

    let left_pad = if standalone_window && cfg!(target_os = "macos") {
        82.0
    } else {
        14.0
    };

    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(46.0))
        .pl(px(left_pad))
        .pr(px(14.0))
        .flex_shrink_0()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(icon(SETTINGS_ICON, 15.0, p.accent))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .child(shared("Settings")),
                )
                .child(
                    div()
                        .max_w(px(340.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .bg(rgb(p.chrome))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(11.0))
                        .text_color(rgb(p.dim))
                        .truncate()
                        .child(shared(format!(
                            "{} · {} · {:.0}pt",
                            theme.name, resolved_font, font_size
                        ))),
                ),
        );

    // The standalone window already has native traffic lights on macOS, so the
    // custom close button is only drawn where those don't exist: the embedded
    // modal and standalone windows on Linux and other platforms.
    if !standalone_window || !cfg!(target_os = "macos") {
        header = header.child(
            div()
                .id("settings-close-btn")
                .w(px(26.0))
                .h(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_state(this).close();
                    on_action(this, SettingsAction::Close, cx);
                    if standalone_window {
                        window.remove_window();
                    }
                    cx.notify();
                }))
                .child(icon(CLOSE, 12.0, p.dim))
                .test_observed(),
        );
    }

    let mut tab_bar = div()
        .id("settings-tab-bar")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(14.0))
        .pb(px(10.0))
        .overflow_x_scroll()
        .border_b_1()
        .border_color(rgb(p.border))
        .flex_shrink_0();

    for tab in SettingsTab::ALL {
        let active = state.tab == tab;
        tab_bar = tab_bar.child(
            div()
                .id(tab.id())
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(if active {
                    hsla_u32(p.border, 1.0)
                } else {
                    hsla_u32(p.popover, 0.0)
                })
                .bg(if active {
                    hsla_u32(p.selected, 1.0)
                } else {
                    hsla_u32(p.popover, 0.0)
                })
                .text_size(px(12.2))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(if active { p.foreground } else { p.muted }))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let state = on_state(this);
                    state.tab = tab;
                    if tab == SettingsTab::Servers {
                        state.reload_endpoints();
                    }
                    cx.notify();
                }))
                .child(shared(tab.label()))
                .test_observed(),
        );
    }

    let body = match state.tab {
        SettingsTab::Appearance => {
            render_appearance_tab(state, theme, themes, &p, cx, on_state, on_action)
        }
        SettingsTab::Typography => render_typography_tab(
            state,
            theme,
            &resolved_font,
            font_size,
            &p,
            window,
            cx,
            on_state,
            on_action,
        ),
        SettingsTab::Terminal => render_terminal_tab(state, theme, &p, cx, on_action),
        SettingsTab::Servers => render_servers_tab(state, &p, cx, on_state, on_action),
        SettingsTab::Agents => render_agents_tab(state, &p, cx, on_action),
        SettingsTab::Shortcuts => render_shortcuts_tab(&p),
    };

    if standalone_window {
        return div()
            .id("settings-window")
            .w_full()
            .h_full()
            .bg(rgb(p.popover))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(tab_bar)
            .child(body)
            .into_any_element();
    }

    div()
        .id("settings-modal")
        .absolute()
        .top(px(48.0))
        .right(px(14.0))
        .w(px(580.0))
        .max_h(px(660.0))
        .rounded(px(12.0))
        .bg(rgb(p.popover))
        .border_1()
        .border_color(rgb(p.border))
        .shadow_lg()
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .child(header)
        .child(tab_bar)
        .child(body)
        .into_any_element()
}

fn render_search_box<V: 'static>(
    id: &'static str,
    clear_id: &'static str,
    query: &str,
    placeholder: &'static str,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_clear: impl Fn(&mut V) + Copy + 'static,
) -> AnyElement {
    let empty = query.is_empty();
    div()
        .id(id)
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(px(32.0))
        .px(px(10.0))
        .gap(px(8.0))
        .rounded(px(8.0))
        .bg(rgb(p.term_bg))
        .border_1()
        .border_color(hsla_u32(p.accent, 0.7))
        .cursor_text()
        .child(icon(SEARCH, 14.0, p.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .overflow_hidden()
                .when(empty, |row| {
                    row.child(
                        div()
                            .w(px(1.5))
                            .h(px(14.0))
                            .mr(px(2.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(p.accent)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.2))
                            .text_color(rgb(p.dim))
                            .child(shared(placeholder.to_string())),
                    )
                })
                .when(!empty, |row| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.2))
                            .text_color(rgb(p.foreground))
                            .child(shared(query.to_string())),
                    )
                    .child(
                        div()
                            .w(px(1.5))
                            .h(px(14.0))
                            .ml(px(1.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(p.accent)),
                    )
                }),
        )
        .when(!empty, |row| {
            row.child(
                div()
                    .id(clear_id)
                    .p(px(3.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_clear(this);
                        cx.notify();
                    }))
                    .child(icon(CLOSE, 10.5, p.dim)),
            )
        })
        .into_any_element()
}

fn render_appearance_tab<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    themes: &[String],
    p: &UiPalette,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let preview_theme = state
        .theme_draft
        .as_ref()
        .map(|d| d.to_theme(theme))
        .unwrap_or_else(|| theme.clone());
    let filtered = filter_themes(themes, &state.theme_query);
    let swatches = extract_theme_swatches(&preview_theme);
    let contrast = evaluate_contrast(&preview_theme);
    let is_editing = state.theme_draft.is_some();
    let base_for_edit = theme.clone();

    let toolbar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .flex_shrink_0()
        .child(render_search_box(
            "settings-theme-search",
            "settings-theme-search-clear",
            &state.theme_query,
            "Type to filter themes…",
            p,
            cx,
            move |this| on_state(this).theme_query.clear(),
        ))
        .child(
            div()
                .id("settings-import-theme-btn")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(rgb(p.chrome))
                .border_1()
                .border_color(rgb(p.border))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.foreground))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)).border_color(rgb(p.accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_action(this, SettingsAction::ImportTheme, cx);
                    cx.notify();
                }))
                .child(icon(THEME, 13.0, p.accent))
                .child(shared("Import Ghostty…"))
                .test_observed(),
        )
        .child(
            div()
                .id("settings-customize-theme-btn")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(if is_editing {
                    hsla_u32(p.accent, 0.16)
                } else {
                    hsla_u32(p.chrome, 1.0)
                })
                .border_1()
                .border_color(rgb(if is_editing { p.accent } else { p.border }))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if is_editing { p.accent } else { p.foreground }))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)).border_color(rgb(p.accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let st = on_state(this);
                    if st.theme_draft.is_some() {
                        st.theme_draft = None;
                    } else {
                        st.theme_draft = Some(ThemeDraft::from_theme(&base_for_edit));
                    }
                    cx.notify();
                }))
                .child(shared(if is_editing { "Done" } else { "Customize" }))
                .test_observed(),
        );

    let mut list_col = div()
        .id("settings-themes-scroll")
        .w(px(214.0))
        .h_full()
        .min_h_0()
        .flex_shrink_0()
        .overflow_y_scroll()
        .p(px(6.0))
        .rounded(px(9.0))
        .bg(rgb(p.chrome))
        .border_1()
        .border_color(rgb(p.border))
        .flex()
        .flex_col()
        .gap(px(2.0));

    if filtered.is_empty() {
        list_col = list_col.child(
            div()
                .px(px(8.0))
                .py(px(10.0))
                .text_size(px(12.0))
                .text_color(rgb(p.dim))
                .child(shared(format!(
                    "No theme matching \"{}\"",
                    state.theme_query
                ))),
        );
    } else {
        for name in filtered {
            let is_active = name == theme.name;
            let picked = name.clone();
            list_col = list_col.child(
                div()
                    .id(SharedString::from(format!("settings-theme-{name}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(29.0))
                    .flex_shrink_0()
                    .px(px(8.0))
                    .gap(px(6.0))
                    .rounded(px(6.0))
                    .bg(if is_active {
                        hsla_u32(p.selected, 1.0)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .hover(|s| s.bg(rgb(p.hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(this, SettingsAction::SetTheme(picked.clone()), cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .min_w_0()
                            .flex_1()
                            .child(icon(THEME, 12.5, if is_active { p.accent } else { p.dim }))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(12.2))
                                    .text_color(rgb(if is_active { p.foreground } else { p.muted }))
                                    .child(shared(name)),
                            ),
                    )
                    .when(is_active, |row| {
                        row.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(p.accent)))
                    })
                    .test_observed(),
            );
        }
    }

    let inspector_col = render_theme_inspector(
        &preview_theme,
        theme,
        state.theme_draft.as_ref(),
        &swatches,
        &contrast,
        p,
        cx,
        on_state,
        on_action,
    );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(10.0))
        .p(px(14.0))
        .child(toolbar)
        .when_some(state.status_note.as_ref(), |col, note| {
            let tone = if state.status_is_error {
                p.blocked
            } else {
                p.done
            };
            col.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(hsla_u32(tone, 0.12))
                    .border_1()
                    .border_color(hsla_u32(tone, 0.45))
                    .text_size(px(11.5))
                    .text_color(rgb(tone))
                    .child(shared(note.clone())),
            )
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .gap(px(12.0))
                .min_w_0()
                .child(list_col)
                .child(inspector_col),
        )
        .into_any_element()
}

fn contrast_badge_color(grade: &str, p: &UiPalette) -> u32 {
    match grade {
        "AAA" | "AA" => p.done,
        "AA Large" => p.working,
        _ => p.blocked,
    }
}

fn render_contrast_pill(
    label: &'static str,
    ratio: f32,
    grade: &'static str,
    p: &UiPalette,
) -> AnyElement {
    let tone = contrast_badge_color(grade, p);
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(rgb(p.term_bg))
        .border_1()
        .border_color(rgb(p.border))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(p.muted))
                .child(shared(label)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .child(shared(format!("{ratio:.1}:1"))),
                )
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(hsla_u32(tone, 0.16))
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(tone))
                        .child(shared(grade)),
                ),
        )
        .into_any_element()
}

fn render_swatch_cell(swatch: &PaletteSwatch, p: &UiPalette, compact: bool) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(3.0))
        .items_center()
        .child(
            div()
                .w_full()
                .h(px(if compact { 20.0 } else { 24.0 }))
                .rounded(px(5.0))
                .bg(rgb(swatch.color))
                .border_1()
                .border_color(hsla_u32(p.foreground, 0.16)),
        )
        .child(
            div()
                .text_size(px(9.8))
                .text_color(rgb(p.dim))
                .truncate()
                .child(shared(swatch.label)),
        )
        .into_any_element()
}

fn render_theme_inspector<V: 'static>(
    theme: &Theme,
    base_theme: &Theme,
    draft: Option<&ThemeDraft>,
    swatches: &ThemeSwatches,
    contrast: &ContrastReport,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let mode_label = if contrast.is_light { "Light" } else { "Dark" };
    let term_bg = rgb_u32(theme.palette.background);
    let term_fg = rgb_u32(theme.palette.foreground);
    let ansi_green = rgb_u32(theme.palette.get(2));
    let ansi_cyan = rgb_u32(theme.palette.get(6));
    let ansi_yellow = rgb_u32(theme.palette.get(3));
    let ansi_magenta = rgb_u32(theme.palette.get(5));

    let mut semantic_row = div().flex().flex_row().gap(px(6.0));
    for sw in &swatches.semantic {
        semantic_row = semantic_row.child(render_swatch_cell(sw, p, false));
    }

    let mut ansi_normal_row = div().flex().flex_row().gap(px(5.0));
    for sw in &swatches.ansi_normal {
        ansi_normal_row = ansi_normal_row.child(render_swatch_cell(sw, p, true));
    }

    let mut ansi_bright_row = div().flex().flex_row().gap(px(5.0));
    for sw in &swatches.ansi_bright {
        ansi_bright_row = ansi_bright_row.child(render_swatch_cell(sw, p, true));
    }

    let content = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .truncate()
                        .child(shared(theme.name.clone())),
                )
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .bg(rgb(p.raised))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(10.5))
                        .text_color(rgb(p.muted))
                        .child(shared(mode_label)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.dim))
                        .child(shared("Contrast (WCAG 2.x)")),
                )
                .child(render_contrast_pill(
                    "Terminal FG / BG",
                    contrast.term_ratio,
                    contrast.term_grade,
                    p,
                ))
                .child(render_contrast_pill(
                    "Terminal Dim / BG",
                    contrast.term_dim_ratio,
                    contrast.term_dim_grade,
                    p,
                ))
                .child(render_contrast_pill(
                    "Chrome Text / Surface",
                    contrast.chrome_ratio,
                    contrast.chrome_grade,
                    p,
                ))
                .child(render_contrast_pill(
                    "Muted / Surface",
                    contrast.muted_surface_ratio,
                    contrast.muted_surface_grade,
                    p,
                ))
                .child(render_contrast_pill(
                    "Muted / Raised",
                    contrast.muted_raised_ratio,
                    contrast.muted_raised_grade,
                    p,
                ))
                .child(render_contrast_pill(
                    "Accent / On-Accent",
                    contrast.accent_ratio,
                    contrast.accent_grade,
                    p,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.dim))
                        .child(shared("Tokens & ANSI 16 Palette")),
                )
                .child(semantic_row)
                .child(ansi_normal_row)
                .child(ansi_bright_row),
        )
        .child({
            let preview_card = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(9.0))
                .rounded(px(7.0))
                .overflow_hidden()
                .bg(hsla_u32(
                    term_bg,
                    theme.terminal.background_opacity.clamp(0.4, 1.0),
                ))
                .border_1()
                .border_color(rgb(p.border))
                .text_size(px(11.5))
                .when_some(
                    theme
                        .terminal
                        .background_image
                        .clone()
                        .filter(|path| !path.is_empty() && std::path::Path::new(path).is_file()),
                    |el, img_path| {
                        el.child(
                            gpui_kit::img(std::path::PathBuf::from(img_path))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(gpui_kit::ObjectFit::Cover)
                                .opacity(theme.terminal.background_image_opacity.clamp(0.0, 1.0)),
                        )
                    },
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .truncate()
                        .child(div().text_color(rgb(ansi_cyan)).child(shared("~/Symbiote")))
                        .child(div().text_color(rgb(ansi_magenta)).child(shared("main")))
                        .child(div().text_color(rgb(term_fg)).child(shared("cargo test"))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .truncate()
                        .child(div().text_color(rgb(ansi_green)).child(shared("ok")))
                        .child(
                            div()
                                .text_color(rgb(ansi_yellow))
                                .child(shared("12 passed")),
                        )
                        .child(div().text_color(rgb(term_fg)).child(shared("· theme/v1"))),
                );
            preview_card
        })
        .when_some(draft, |col, d| {
            let field_row = |id: &'static str,
                             label: &'static str,
                             val: String,
                             field: ThemeDraftField,
                             swatch_hex: Option<&str>,
                             cx: &mut Context<V>| {
                let is_focused = d.focused == field;
                let swatch_color = swatch_hex
                    .and_then(|hx| sym_protocol::Rgb::parse(hx.trim()).ok())
                    .map(rgb_u32);
                div()
                    .id(SharedString::from(id))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(rgb(p.raised))
                    .border_1()
                    .border_color(rgb(if is_focused { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(dr) = on_state(this).theme_draft.as_mut() {
                            dr.focused = field;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(88.0))
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .text_color(rgb(p.muted))
                            .child(shared(label)),
                    )
                    .when_some(swatch_color, |r, c| {
                        r.child(
                            div()
                                .w(px(14.0))
                                .h(px(14.0))
                                .rounded(px(3.0))
                                .bg(rgb(c))
                                .border_1()
                                .border_color(hsla_u32(p.foreground, 0.2)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(if val.is_empty() { p.dim } else { p.foreground }))
                            .child(shared(if val.is_empty() {
                                "Click to type…".to_string()
                            } else {
                                val
                            })),
                    )
            };

            let reset_base = base_theme.clone();
            let apply_theme = theme.clone();
            let save_theme = theme.clone();
            let bg_op = d.background_opacity;
            let img_op = d.background_image_opacity;

            col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .pt(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.foreground))
                            .child(shared("Theme Editor (live preview)")),
                    )
                    .child(field_row("theme-ed-name", "Name", d.name.clone(), ThemeDraftField::Name, None, cx))
                    .child(field_row("theme-ed-bg", "Background", d.bg.clone(), ThemeDraftField::Bg, Some(&d.bg), cx))
                    .child(field_row("theme-ed-fg", "Foreground", d.fg.clone(), ThemeDraftField::Fg, Some(&d.fg), cx))
                    .child(field_row("theme-ed-cursor", "Cursor", d.cursor.clone(), ThemeDraftField::Cursor, Some(&d.cursor), cx))
                    .child(field_row("theme-ed-accent", "Accent", d.accent.clone(), ThemeDraftField::Accent, Some(&d.accent), cx))
                    .child(field_row("theme-ed-bgimg", "Wallpaper", d.background_image.clone(), ThemeDraftField::BgImage, None, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .pt(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(px(11.0)).text_color(rgb(p.muted)).child(shared("Pane α")))
                                    .child(
                                        div()
                                            .id("theme-ed-pane-op-dec")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgb(p.raised))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.foreground))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(dr) = on_state(this).theme_draft.as_mut() {
                                                    dr.background_opacity = (dr.background_opacity - 0.04).clamp(0.4, 1.0);
                                                }
                                                cx.notify();
                                            }))
                                            .child(shared("‹")),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(rgb(p.foreground)).child(shared(format!("{bg_op:.2}"))))
                                    .child(
                                        div()
                                            .id("theme-ed-pane-op-inc")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgb(p.raised))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.foreground))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(dr) = on_state(this).theme_draft.as_mut() {
                                                    dr.background_opacity = (dr.background_opacity + 0.04).clamp(0.4, 1.0);
                                                }
                                                cx.notify();
                                            }))
                                            .child(shared("›")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(px(11.0)).text_color(rgb(p.muted)).child(shared("Wall α")))
                                    .child(
                                        div()
                                            .id("theme-ed-wall-op-dec")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgb(p.raised))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.foreground))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(dr) = on_state(this).theme_draft.as_mut() {
                                                    dr.background_image_opacity = (dr.background_image_opacity - 0.04).clamp(0.0, 1.0);
                                                }
                                                cx.notify();
                                            }))
                                            .child(shared("‹")),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(rgb(p.foreground)).child(shared(format!("{img_op:.2}"))))
                                    .child(
                                        div()
                                            .id("theme-ed-wall-op-inc")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgb(p.raised))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.foreground))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(dr) = on_state(this).theme_draft.as_mut() {
                                                    dr.background_image_opacity = (dr.background_image_opacity + 0.04).clamp(0.0, 1.0);
                                                }
                                                cx.notify();
                                            }))
                                            .child(shared("›")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .gap(px(6.0))
                            .pt(px(4.0))
                            .child(
                                div()
                                    .id("theme-ed-reset")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.raised))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        on_state(this).theme_draft = Some(ThemeDraft::from_theme(&reset_base));
                                        cx.notify();
                                    }))
                                    .child(shared("Reset")),
                            )
                            .child(
                                div()
                                    .id("theme-ed-apply")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.raised))
                                    .border_1()
                                    .border_color(rgb(p.accent))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        on_action(this, SettingsAction::ApplyCustomTheme(Box::new(apply_theme.clone())), cx);
                                        cx.notify();
                                    }))
                                    .child(shared("Apply")),
                            )
                            .child(
                                div()
                                    .id("theme-ed-save")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.accent))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(rgb_u32(
                                        sym_protocol::Rgb::parse(&theme.chrome.on_accent)
                                            .unwrap_or(sym_protocol::Rgb::new(0x06, 0x12, 0x10)),
                                    )))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        on_action(this, SettingsAction::SaveThemeAs(Box::new(save_theme.clone())), cx);
                                        cx.notify();
                                    }))
                                    .child(shared("Save as New Theme")),
                            ),
                    ),
            )
        });

    div()
        .id("settings-appearance-preview")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(12.0))
        .rounded(px(9.0))
        .bg(rgb(p.chrome))
        .border_1()
        .border_color(rgb(p.border))
        .child(content)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_typography_tab<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    resolved_font: &str,
    font_size: f32,
    p: &UiPalette,
    window: &Window,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let text_sys = window.text_system();
    let installed = installed_fonts(text_sys);
    // `TestAppContext`'s `NoopTextSystem` reports zero system fonts; supply
    // standard monospace names there so headless UI tests still exercise selection.
    let fallback_owned: Vec<String>;
    let font_source: &[String] = if installed.is_empty() {
        fallback_owned = ["SF Mono", "Menlo", "Monaco", "JetBrains Mono"]
            .into_iter()
            .map(str::to_string)
            .collect();
        &fallback_owned
    } else {
        installed
    };
    let filtered = filter_fonts(font_source, &state.font_query);

    let active_family_for_size = if theme.fonts.mono.trim().is_empty() {
        resolved_font.to_string()
    } else {
        theme.fonts.mono.clone()
    };
    let dec_family = active_family_for_size.clone();
    let inc_family = active_family_for_size;
    let dec_size = step_font_size(font_size, -1.0);
    let inc_size = step_font_size(font_size, 1.0);
    let can_dec = font_size > MIN_FONT_SIZE;
    let can_inc = font_size < MAX_FONT_SIZE;

    let controls_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .flex_shrink_0()
        .child(render_search_box(
            "settings-font-search",
            "settings-font-search-clear",
            &state.font_query,
            "Filter installed monospace & Nerd fonts…",
            p,
            cx,
            move |this| on_state(this).font_query.clear(),
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .p(px(2.0))
                .rounded(px(8.0))
                .bg(rgb(p.chrome))
                .border_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .px(px(6.0))
                        .text_size(px(11.0))
                        .text_color(rgb(p.dim))
                        .child(shared("Size")),
                )
                .child(
                    div()
                        .id("settings-font-dec")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if can_dec { p.foreground } else { p.dim }))
                        .cursor_pointer()
                        .when(can_dec, |b| b.hover(|s| s.bg(rgb(p.hover))))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_action(
                                this,
                                SettingsAction::SetFont {
                                    family: dec_family.clone(),
                                    size: dec_size,
                                },
                                cx,
                            );
                            cx.notify();
                        }))
                        .child(shared("−"))
                        .test_observed(),
                )
                .child(
                    div()
                        .id("settings-font-size-value")
                        .w(px(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .child(shared(format!("{font_size:.0}pt"))),
                )
                .child(
                    div()
                        .id("settings-font-inc")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if can_inc { p.foreground } else { p.dim }))
                        .cursor_pointer()
                        .when(can_inc, |b| b.hover(|s| s.bg(rgb(p.hover))))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_action(
                                this,
                                SettingsAction::SetFont {
                                    family: inc_family.clone(),
                                    size: inc_size,
                                },
                                cx,
                            );
                            cx.notify();
                        }))
                        .child(shared("+"))
                        .test_observed(),
                ),
        );

    let mut preview_font = font(SharedString::from(resolved_font.to_string()));
    preview_font.fallbacks = mono_fallbacks(text_sys);
    let term_fg = rgb_u32(theme.palette.foreground);
    let ansi_cyan = rgb_u32(theme.palette.get(6));

    let family_note = if resolved_font == theme.fonts.mono {
        format!("Active: {resolved_font}")
    } else {
        format!(
            "Resolved: {resolved_font} (configured: {})",
            theme.fonts.mono
        )
    };

    let preview_card = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(12.0))
        .rounded(px(9.0))
        .bg(rgb(p.term_bg))
        .border_1()
        .border_color(rgb(p.border))
        .flex_shrink_0()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(p.muted))
                        .truncate()
                        .child(shared(family_note)),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(p.dim))
                        .child(shared(format!(
                            "line-height {:.2}× · 10..28pt",
                            theme.fonts.line_height
                        ))),
                ),
        )
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .font(preview_font.clone())
                .text_size(px(font_size))
                .text_color(rgb(ansi_cyan))
                .child(shared(FONT_PREVIEW_SAMPLE)),
        )
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .font(preview_font)
                .text_size(px((font_size * 0.9).clamp(10.0, 22.0)))
                .text_color(rgb(term_fg))
                .child(shared("0123456789 != === <=> | [sym-ui]")),
        );

    let list_header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(2.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.dim))
                .child(shared("Installed Monospace & Nerd Fonts")),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(p.dim))
                .child(shared(format!("{} available", filtered.len()))),
        );

    let mut font_list = div()
        .id("settings-fonts-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(6.0))
        .rounded(px(9.0))
        .bg(rgb(p.chrome))
        .border_1()
        .border_color(rgb(p.border))
        .flex()
        .flex_col()
        .gap(px(2.0));

    if filtered.is_empty() {
        font_list = font_list.child(
            div()
                .px(px(8.0))
                .py(px(10.0))
                .text_size(px(12.0))
                .text_color(rgb(p.dim))
                .child(shared(format!("No font matching \"{}\"", state.font_query))),
        );
    } else {
        for (idx, family) in filtered.iter().enumerate() {
            let is_active = family == &theme.fonts.mono || family == resolved_font;
            let is_nerd = family.to_ascii_lowercase().contains("nerd");
            let picked = family.clone();

            font_list = font_list.child(
                div()
                    .id(SharedString::from(format!("settings-font-opt-{idx}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(30.0))
                    .flex_shrink_0()
                    .px(px(9.0))
                    .gap(px(8.0))
                    .rounded(px(6.0))
                    .bg(if is_active {
                        hsla_u32(p.selected, 1.0)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .hover(|s| s.bg(rgb(p.hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(
                            this,
                            SettingsAction::SetFont {
                                family: picked.clone(),
                                size: font_size,
                            },
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.4))
                            .text_color(rgb(if is_active { p.foreground } else { p.muted }))
                            .child(shared(family.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .when(is_nerd, |row| {
                                row.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(hsla_u32(p.accent, 0.14))
                                        .text_size(px(10.0))
                                        .text_color(rgb(p.accent))
                                        .child(shared("Nerd")),
                                )
                            })
                            .when(is_active, |row| {
                                row.child(
                                    div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(p.accent)),
                                )
                            }),
                    )
                    .test_observed(),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(10.0))
        .p(px(14.0))
        .child(controls_row)
        .child(preview_card)
        .child(list_header)
        .child(font_list)
        .into_any_element()
}

fn render_terminal_tab<V: 'static>(
    state: &SettingsState,
    theme: &Theme,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let term = &theme.terminal;

    // Compact sliding toggle switch (pill track + circular thumb).
    let switch_control = |id: &'static str, key: &'static str, current: bool| {
        let next = if current { "false" } else { "true" };
        let knob_color = if current {
            theme.chrome.on_accent.as_str()
                .strip_prefix('#')
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .unwrap_or(0x0b0e14)
        } else {
            p.foreground
        };
        div()
            .id(SharedString::from(id))
            .w(px(34.0))
            .h(px(20.0))
            .p(px(2.0))
            .flex_shrink_0()
            .rounded_full()
            .border_1()
            .border_color(if current {
                hsla_u32(p.accent, 0.9)
            } else {
                hsla_u32(p.border, 1.0)
            })
            .bg(if current {
                rgb(p.accent)
            } else {
                rgb(p.term_bg)
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .when(!current, |el| el.justify_start())
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .on_click(cx.listener(move |this, _, _, cx| {
                on_action(
                    this,
                    SettingsAction::SetTerminalOption {
                        key,
                        value: next.to_string(),
                    },
                    cx,
                );
                cx.notify();
            }))
            .child(
                div()
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded_full()
                    .bg(rgb(knob_color)),
            )
            .into_any_element()
    };

    // Joined matte segmented selector (active segment lifts to p.raised).
    let segmented = |id_prefix: &'static str,
                     items: Vec<(String, String, bool, SettingsAction)>| {
        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .p(px(2.0))
            .gap(px(2.0))
            .rounded(px(7.0))
            .bg(rgb(p.term_bg))
            .border_1()
            .border_color(rgb(p.border));
        for (suffix, label, active, action) in items {
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-{suffix}")))
                    .px(px(10.0))
                    .py(px(3.5))
                    .rounded(px(5.0))
                    .bg(if active {
                        hsla_u32(p.raised, 1.0)
                    } else {
                        hsla_u32(p.term_bg, 0.0)
                    })
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active { p.foreground } else { p.muted }))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(p.foreground)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(this, action.clone(), cx);
                        cx.notify();
                    }))
                    .child(shared(label)),
            );
        }
        bar.into_any_element()
    };

    // Compact `<  value  >` cycle stepper for numeric/enum selectors.
    let stepper = |id_prefix: &'static str,
                   items: Vec<(String, bool, SettingsAction)>| {
        let len = items.len();
        let cur_idx = items.iter().position(|(_, active, _)| *active).unwrap_or(0);
        let prev_idx = if cur_idx == 0 { len - 1 } else { cur_idx - 1 };
        let next_idx = (cur_idx + 1) % len;
        let label = items
            .get(cur_idx)
            .map(|(l, _, _)| l.clone())
            .unwrap_or_default();
        let prev_action = items[prev_idx].2.clone();
        let next_action = items[next_idx].2.clone();

        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .rounded(px(7.0))
            .bg(rgb(p.term_bg))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-prev")))
                    .w(px(26.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.5))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(this, prev_action.clone(), cx);
                        cx.notify();
                    }))
                    .child(shared("‹")),
            )
            .child(
                div()
                    .min_w(px(58.0))
                    .px(px(8.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_r_1()
                    .border_color(hsla_u32(p.border, 0.7))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.foreground))
                    .child(shared(label)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-next")))
                    .w(px(26.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.5))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(this, next_action.clone(), cx);
                        cx.notify();
                    }))
                    .child(shared("›")),
            )
            .into_any_element()
    };

    // Single horizontal row inside a grouped matte card.
    let setting_row = |title: &'static str,
                       desc: &'static str,
                       control: AnyElement,
                       with_top_border: bool| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .px(px(14.0))
            .py(px(10.0))
            .when(with_top_border, |el| {
                el.border_t_1().border_color(hsla_u32(p.border, 0.75))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.5))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground))
                            .child(shared(title)),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(p.dim))
                            .child(shared(desc)),
                    ),
            )
            .child(control)
    };

    let group_card = |label: &'static str, rows: Vec<gpui_kit::Div>| {
        let mut card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded(px(10.0))
            .bg(rgb(p.chrome))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden();
        for row in rows {
            card = card.child(row);
        }
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.dim))
                    .child(shared(label)),
            )
            .child(card)
    };

    // Profiles (built-in presets + custom [profiles.<name>] from config.toml)
    let mut profiles = sym_protocol::config::builtin_profiles();
    for custom in &state.custom_profiles {
        if let Some(existing) = profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&custom.name))
        {
            *existing = custom.clone();
        } else {
            profiles.push(custom.clone());
        }
    }
    let profile_items: Vec<_> = profiles
        .iter()
        .map(|prof| {
            let active = state
                .active_profile
                .as_deref()
                .is_some_and(|cur| cur.eq_ignore_ascii_case(&prof.name));
            (
                prof.name.to_lowercase().replace(' ', "-"),
                prof.name.clone(),
                active,
                SettingsAction::ApplyProfile(Box::new(prof.clone())),
            )
        })
        .collect();
    let active_prof_desc = state
        .active_profile
        .as_deref()
        .and_then(|name| profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name)))
        .map(|p| p.description.clone())
        .unwrap_or_else(|| {
            "One-click presets for theme, font, cursor, padding, contrast, and opacity.".to_string()
        });
    let mut profile_pills = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0));
    for (suffix, label, active, action) in profile_items {
        profile_pills = profile_pills.child(
            div()
                .id(SharedString::from(format!("term-profile-{suffix}")))
                .px(px(10.0))
                .py(px(4.5))
                .rounded(px(6.0))
                .border_1()
                .border_color(if active {
                    hsla_u32(p.accent, 0.7)
                } else {
                    hsla_u32(p.border, 1.0)
                })
                .bg(rgb(if active { p.raised } else { p.term_bg }))
                .text_size(px(11.8))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active { p.foreground } else { p.muted }))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_action(this, action.clone(), cx);
                    cx.notify();
                }))
                .child(shared(label)),
        );
    }
    let profiles_block = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(12.0))
        .child(profile_pills)
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(p.dim))
                .child(shared(active_prof_desc)),
        );

    let cursor_ctrl = segmented(
        "term-cursor",
        [
            ("block", "Block"),
            ("bar", "Bar"),
            ("underline", "Underline"),
        ]
        .into_iter()
        .map(|(val, label)| {
            (
                val.to_string(),
                label.to_string(),
                term.cursor_style == val,
                SettingsAction::SetCursorStyle(val.to_string()),
            )
        })
        .collect(),
    );

    let padding_ctrl = stepper(
        "term-pad",
        [0.0_f32, 4.0, 8.0, 12.0, 16.0]
            .into_iter()
            .map(|val| {
                (
                    format!("{val:.0} pt"),
                    (term.padding - val).abs() < 0.1,
                    SettingsAction::SetPadding(val),
                )
            })
            .collect(),
    );

    let line_height_ctrl = stepper(
        "term-lh",
        [1.05_f32, 1.15, 1.20, 1.30, 1.40]
            .into_iter()
            .map(|val| {
                (
                    format!("{val:.2}×"),
                    (theme.fonts.line_height - val).abs() < 0.02,
                    SettingsAction::SetTerminalOption {
                        key: "line-height",
                        value: format!("{val:.2}"),
                    },
                )
            })
            .collect(),
    );

    let opacity_ctrl = stepper(
        "term-opacity",
        [0.75_f32, 0.85, 0.92, 0.96, 1.0]
            .into_iter()
            .map(|val| {
                (
                    format!("{:.0}%", val * 100.0),
                    (term.background_opacity - val).abs() < 0.025,
                    SettingsAction::SetTerminalOption {
                        key: "background-opacity",
                        value: format!("{val:.2}"),
                    },
                )
            })
            .collect(),
    );

    let contrast_ctrl = stepper(
        "term-contrast",
        [
            (0.0_f32, "Off"),
            (1.5, "1.5:1"),
            (3.0, "3.0:1"),
            (4.5, "4.5:1"),
            (7.0, "7.0:1"),
        ]
        .into_iter()
        .map(|(val, label)| {
            (
                label.to_string(),
                (term.min_contrast - val).abs() < 0.05,
                SettingsAction::SetMinContrast(val),
            )
        })
        .collect(),
    );

    let scrollback_ctrl = stepper(
        "term-scroll",
        [
            (1_000_usize, "1k"),
            (5_000, "5k"),
            (10_000, "10k"),
            (25_000, "25k"),
            (50_000, "50k"),
            (100_000, "100k"),
        ]
        .into_iter()
        .map(|(val, label)| {
            (
                label.to_string(),
                term.scrollback == val,
                SettingsAction::SetScrollback(val),
            )
        })
        .collect(),
    );

    let bell_ctrl = segmented(
        "term-bell",
        [("badge", "Badge"), ("flash", "Flash"), ("silent", "Silent")]
            .into_iter()
            .map(|(val, label)| {
                (
                    val.to_string(),
                    label.to_string(),
                    term.bell_mode == val,
                    SettingsAction::SetTerminalOption {
                        key: "bell-mode",
                        value: val.to_string(),
                    },
                )
            })
            .collect(),
    );

    let scroll_speed_ctrl = stepper(
        "term-scroll-mult",
        [0.5_f32, 1.0, 1.5, 2.0]
            .into_iter()
            .map(|val| {
                (
                    format!("{val:.1}×"),
                    (term.scroll_multiplier - val).abs() < 0.05,
                    SettingsAction::SetTerminalOption {
                        key: "scroll-multiplier",
                        value: format!("{val:.2}"),
                    },
                )
            })
            .collect(),
    );

    let resolved_cfg_path = state
        .config_path
        .clone()
        .unwrap_or_else(|| sym_protocol::config::config_path().display().to_string());
    let toml_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(14.0))
        .py(px(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgb(p.muted))
                        .truncate()
                        .child(shared(resolved_cfg_path)),
                )
                .child(
                    div()
                        .text_size(px(10.8))
                        .text_color(rgb(p.dim))
                        .child(shared(
                            "shell, shell_args, cwd, term, [terminal.env], word_separators, [profiles.*]",
                        )),
                ),
        )
        .child(
            div()
                .id("term-reload-toml")
                .flex_shrink_0()
                .px(px(11.0))
                .py(px(5.5))
                .rounded(px(6.0))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.raised))
                .text_size(px(11.8))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.foreground))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_action(this, SettingsAction::ReloadConfig, cx);
                    cx.notify();
                }))
                .child(shared("Reload")),
        );

    let mut body = div()
        .id("settings-terminal-body")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p(px(16.0))
        .gap(px(16.0))
        .overflow_y_scroll();
    if let Some(note) = state.status_note.as_ref() {
        body = body.child(render_settings_status(note, state.status_is_error, p));
    }
    body.child(group_card("PROFILE", vec![profiles_block]))
        .child(group_card(
            "CURSOR & DISPLAY",
            vec![
                setting_row("Cursor Style", "Shape of the cursor in active panes.", cursor_ctrl, false),
                setting_row(
                    "Cursor Blink",
                    "Blink the cursor while a pane has focus.",
                    switch_control("term-blink", "cursor-blink", term.cursor_blink),
                    true,
                ),
                setting_row("Pane Padding", "Inner margin around the terminal grid.", padding_ctrl, true),
                setting_row("Line Height", "Vertical spacing multiplier for rows.", line_height_ctrl, true),
                setting_row("Background Opacity", "Surface opacity over window backing.", opacity_ctrl, true),
                setting_row("Minimum Contrast", "Warn below this color contrast ratio.", contrast_ctrl, true),
                setting_row(
                    "Bold Uses Bright Colors",
                    "Map bold ANSI 0–7 to bright slots 8–15.",
                    switch_control("term-bold-bright", "bold-is-bright", term.bold_is_bright),
                    true,
                ),
            ],
        ))
        .child(group_card(
            "INPUT & BEHAVIOR",
            vec![
                setting_row(
                    "Copy on Selection",
                    "Copy highlighted text on mouse release.",
                    switch_control("term-copy-select", "copy-on-select", term.copy_on_select),
                    false,
                ),
                setting_row(
                    "Option Key as Alt",
                    "Send Esc+key sequences with Option.",
                    switch_control("term-opt-alt", "option-as-alt", term.option_as_alt),
                    true,
                ),
                setting_row(
                    "Confirm Before Closing",
                    "Prompt when closing an active process.",
                    switch_control("term-confirm-close", "confirm-on-close", term.confirm_on_close),
                    true,
                ),
                setting_row("Wheel Scroll Speed", "Mouse wheel and trackpad multiplier.", scroll_speed_ctrl, true),
            ],
        ))
        .child(group_card(
            "SHELL & BUFFER",
            vec![
                setting_row(
                    "Start as Login Shell",
                    "Pass -l when spawning local shells.",
                    switch_control("term-login-shell", "login-shell", term.login_shell),
                    false,
                ),
                setting_row("Scrollback History", "Max lines retained per new pane.", scrollback_ctrl, true),
                setting_row("Bell Behavior", "How BEL (\\x07) alerts are shown.", bell_ctrl, true),
            ],
        ))
        .child(group_card("CONFIG.TOML", vec![toml_row]))
        .into_any_element()
}

fn render_settings_status(note: &str, is_error: bool, p: &UiPalette) -> AnyElement {
    let tone = if is_error { p.blocked } else { p.done };
    div()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(7.0))
        .bg(hsla_u32(tone, 0.12))
        .border_1()
        .border_color(hsla_u32(tone, 0.45))
        .text_size(px(11.5))
        .text_color(rgb(tone))
        .child(shared(note.to_string()))
        .into_any_element()
}

fn endpoint_env_override() -> Option<String> {
    if std::env::var_os("SYMBIOTE_SOCKET").is_some() {
        Some(
            "SYMBIOTE_SOCKET selects a local socket, so the saved server profile is ignored."
                .to_string(),
        )
    } else if std::env::var_os("SYMBIOTE_SSH_HOST").is_some() {
        Some("SYMBIOTE_SSH_HOST overrides the selected server profile.".to_string())
    } else {
        None
    }
}

fn render_server_action_button<V: 'static>(
    id: impl Into<SharedString>,
    label: &'static str,
    primary: bool,
    p: &UiPalette,
    cx: &mut Context<V>,
    handler: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .px(px(9.0))
        .h(px(26.0))
        .rounded(px(6.0))
        .when(primary, |el| {
            el.bg(rgb(p.accent))
                .text_color(rgb(crate::icons::contrast_text(p.accent)))
        })
        .when(!primary, |el| {
            el.bg(rgb(p.chrome))
                .border_1()
                .border_color(rgb(p.border))
                .text_color(rgb(p.muted))
        })
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            handler(this, cx);
            cx.notify();
        }))
        .child(shared(label))
        .into_any_element()
}

fn render_endpoint_field<V: 'static>(
    field: EndpointField,
    value: &str,
    placeholder: &str,
    focused: bool,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
) -> AnyElement {
    let label = field.label();
    div()
        .id(field.id())
        .flex()
        .flex_col()
        .gap(px(4.0))
        .cursor_text()
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(draft) = on_state(this).endpoint_draft.as_mut() {
                draft.field = field;
            }
            cx.notify();
        }))
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if focused { p.accent } else { p.dim }))
                .child(shared(label)),
        )
        .child(
            div()
                .h(px(28.0))
                .flex()
                .items_center()
                .px(px(8.0))
                .rounded(px(6.0))
                .bg(rgb(p.term_bg))
                .border_1()
                .border_color(hsla_u32(if focused { p.accent } else { p.border }, 1.0))
                .text_size(px(12.0))
                .text_color(rgb(if value.is_empty() {
                    p.dim
                } else {
                    p.foreground
                }))
                .truncate()
                .child(shared(if value.is_empty() {
                    placeholder.to_string()
                } else {
                    value.to_string()
                })),
        )
        .into_any_element()
}

fn render_servers_tab<V: 'static>(
    state: &SettingsState,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_state: impl Fn(&mut V) -> &mut SettingsState + Copy + 'static,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let mut scroll = div()
        .id(if state.endpoint_draft.is_some() {
            "settings-server-editor-scroll"
        } else {
            "settings-servers-scroll"
        })
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(14.0))
        .gap(px(12.0));

    scroll = scroll.child(
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground))
                    .child(shared("Remote servers")),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(p.dim))
                    .child(shared(
                        "Select which symd workspace the app and CLI use. Servers run symd on another host and forward its Unix socket over SSH.",
                    )),
            ),
    );

    if let Some(note) = state.endpoint_env_override.as_ref() {
        scroll = scroll.child(render_settings_status(note, false, p));
    }
    if let Some(err) = state.endpoint_error.as_ref() {
        scroll = scroll.child(render_settings_status(err, true, p));
    }
    if let Some(note) = state.status_note.as_ref() {
        scroll = scroll.child(render_settings_status(note, state.status_is_error, p));
    }

    if state.endpoint_draft.is_none() {
        // Local daemon card.
        let local_active = state.active_endpoint.is_none();
        scroll = scroll.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(9.0))
                .bg(rgb(p.raised))
                .border_1()
                .border_color(hsla_u32(
                    if local_active { p.accent } else { p.border },
                    1.0,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(icon(crate::icons::TERMINAL, 12.5, p.foreground))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.foreground))
                                        .child(shared("This Mac")),
                                )
                                .when(local_active, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(hsla_u32(p.accent, 0.16))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.accent))
                                            .child(shared("ACTIVE")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(p.dim))
                                .child(shared("Local daemon · manager socket")),
                        ),
                )
                .when(!local_active, |el| {
                    el.child(render_server_action_button(
                        "server-use-local",
                        "Use local",
                        false,
                        p,
                        cx,
                        move |this, cx| {
                            on_action(this, SettingsAction::SelectEndpoint(None), cx);
                        },
                    ))
                }),
        );

        for endpoint in &state.endpoints {
            let name = endpoint.name.clone();
            let is_active = state.active_endpoint.as_deref() == Some(name.as_str());
            let host = endpoint.target.host.clone();
            let socket = endpoint.target.remote_socket.display().to_string();
            let mut detail = String::new();
            if let Some(port) = endpoint.target.port {
                detail.push_str(&format!("Port {port}"));
            }
            if let Some(path) = endpoint.target.identity_file.as_ref() {
                if !detail.is_empty() {
                    detail.push_str(" · ");
                }
                detail.push_str(&format!("Key {}", path.display()));
            }
            if let Some(path) = endpoint.target.ssh_config.as_ref() {
                if !detail.is_empty() {
                    detail.push_str(" · ");
                }
                detail.push_str(&format!("Config {}", path.display()));
            }
            if detail.is_empty() {
                detail.push_str("Default SSH settings");
            }

            let use_name = name.clone();
            let edit_name = name.clone();
            let remove_name = name.clone();
            scroll = scroll.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(9.0))
                    .bg(rgb(p.raised))
                    .border_1()
                    .border_color(hsla_u32(if is_active { p.accent } else { p.border }, 1.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(icon(crate::icons::MONITOR, 12.5, p.foreground))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.foreground))
                                                    .truncate()
                                                    .child(shared(name.clone())),
                                            )
                                            .when(is_active, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(hsla_u32(p.accent, 0.16))
                                                        .text_size(px(9.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(p.accent))
                                                        .child(shared("ACTIVE")),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.muted))
                                            .truncate()
                                            .child(shared(host)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(!is_active, |el| {
                                        el.child(render_server_action_button(
                                            SharedString::from(format!("server-use-{name}")),
                                            "Use",
                                            true,
                                            p,
                                            cx,
                                            move |this, cx| {
                                                on_action(
                                                    this,
                                                    SettingsAction::SelectEndpoint(Some(
                                                        use_name.clone(),
                                                    )),
                                                    cx,
                                                );
                                            },
                                        ))
                                    })
                                    .child(render_server_action_button(
                                        SharedString::from(format!("server-edit-{edit_name}")),
                                        "Edit",
                                        false,
                                        p,
                                        cx,
                                        move |this, _cx| {
                                            on_state(this).open_endpoint_draft(Some(&edit_name));
                                        },
                                    ))
                                    .child({
                                        let prov_name = remove_name.clone();
                                        render_server_action_button(
                                            SharedString::from(format!(
                                                "server-setup-{remove_name}"
                                            )),
                                            "Setup Agent",
                                            false,
                                            p,
                                            cx,
                                            move |this, cx| {
                                                on_action(
                                                    this,
                                                    SettingsAction::ProvisionEndpoint(
                                                        prov_name.clone(),
                                                    ),
                                                    cx,
                                                );
                                            },
                                        )
                                    })
                                    .child(render_server_action_button(
                                        SharedString::from(format!("server-remove-{remove_name}")),
                                        "Remove",
                                        false,
                                        p,
                                        cx,
                                        move |this, cx| {
                                            on_action(
                                                this,
                                                SettingsAction::RemoveEndpoint(remove_name.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.dim))
                                    .truncate()
                                    .child(shared(format!("Socket {socket}"))),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.dim))
                                    .truncate()
                                    .child(shared(detail)),
                            ),
                    ),
            );
        }

        if state.endpoints.is_empty() && state.endpoint_draft.is_none() {
            scroll = scroll.child(
            div()
                .px(px(12.0))
                .py(px(14.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(hsla_u32(p.border, 0.7))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgb(p.muted))
                        .child(shared("No saved servers yet")),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.dim))
                        .child(shared(
                            "Add a profile here, or install one with `sym remote setup --host HOST`.",
                        )),
                ),
        );
        }
    }

    if let Some(draft) = state.endpoint_draft.as_ref() {
        let editing = draft.editing.is_some();
        let focused = draft.field;
        let name_value = draft.name.clone();
        let host_value = draft.host.clone();
        let socket_value = draft.socket.clone();
        let port_value = draft.port.clone();
        let identity_value = draft.identity_file.clone();
        let config_value = draft.ssh_config.clone();
        let error = draft.error.clone();
        scroll = scroll.child(
            div()
                .flex()
                .flex_col()
                .gap(px(9.0))
                .px(px(12.0))
                .py(px(12.0))
                .rounded(px(9.0))
                .bg(rgb(p.raised))
                .border_1()
                .border_color(hsla_u32(p.accent, 0.65))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .child(shared(if editing { "Edit server" } else { "Add server" })),
                )
                .child(render_endpoint_field(
                    EndpointField::Name,
                    &name_value,
                    "build-01",
                    focused == EndpointField::Name,
                    p,
                    cx,
                    on_state,
                ))
                .child(render_endpoint_field(
                    EndpointField::Host,
                    &host_value,
                    "user@host or SSH config alias",
                    focused == EndpointField::Host,
                    p,
                    cx,
                    on_state,
                ))
                .child(render_endpoint_field(
                    EndpointField::Socket,
                    &socket_value,
                    "/home/you/.symbiote/symd.sock",
                    focused == EndpointField::Socket,
                    p,
                    cx,
                    on_state,
                ))
                .child(render_endpoint_field(
                    EndpointField::Port,
                    &port_value,
                    "22",
                    focused == EndpointField::Port,
                    p,
                    cx,
                    on_state,
                ))
                .child(render_endpoint_field(
                    EndpointField::IdentityFile,
                    &identity_value,
                    "~/.ssh/id_ed25519",
                    focused == EndpointField::IdentityFile,
                    p,
                    cx,
                    on_state,
                ))
                .child(render_endpoint_field(
                    EndpointField::SshConfig,
                    &config_value,
                    "~/.ssh/config-build",
                    focused == EndpointField::SshConfig,
                    p,
                    cx,
                    on_state,
                ))
                .when_some(error, |el, error| {
                    el.child(render_settings_status(&error, true, p))
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(6.0))
                        .child(render_server_action_button(
                            "endpoint-cancel",
                            "Cancel",
                            false,
                            p,
                            cx,
                            move |this, _| {
                                on_state(this).close_endpoint_draft();
                            },
                        ))
                        .child(render_server_action_button(
                            "endpoint-save",
                            "Save & use",
                            true,
                            p,
                            cx,
                            move |this, cx| {
                                if let Some(action) = on_state(this).submit_endpoint_draft() {
                                    on_action(this, action, cx);
                                }
                            },
                        )),
                ),
        );
    } else {
        scroll = scroll.child(
            render_server_action_button(
                "server-add-profile",
                "Add server profile",
                false,
                p,
                cx,
                move |this, _| {
                    on_state(this).open_endpoint_draft(None);
                },
            )
            .into_any_element(),
        );
    }

    scroll
        .child(
            div()
                .pt(px(2.0))
                .text_size(px(10.5))
                .text_color(rgb(p.dim))
                .child(shared(
                    "Install or supervise a server from a terminal with `sym remote setup --host HOST`. Selecting a profile reconnects this app immediately.",
                )),
        )
        .into_any_element()
}

fn render_agents_tab<V: 'static>(
    state: &SettingsState,
    p: &UiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsAction, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let home = crate::agent_setup::home_dir();
    let detected = crate::agent_setup::detect_agents(&home);
    let total = detected.len();
    let mut list = div()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .bg(rgb(p.raised))
        .border_1()
        .border_color(rgb(p.border))
        .overflow_hidden();
    for (idx, agent) in detected.into_iter().enumerate() {
        let (status_text, status_color) = if agent.connected {
            ("Connected", p.done)
        } else if agent.installed {
            ("Ready", p.accent)
        } else {
            ("Not installed", p.dim)
        };
        let agent_icon = match agent.kind {
            crate::agent_setup::AgentKind::ClaudeCode => crate::icons::AGENT_CLAUDE,
            crate::agent_setup::AgentKind::GeminiCli => crate::icons::AGENT_GEMINI,
            crate::agent_setup::AgentKind::OpenCode => crate::icons::AGENT_OPENCODE,
            crate::agent_setup::AgentKind::Antigravity => crate::icons::AGENT_ANTIGRAVITY,
            crate::agent_setup::AgentKind::Codex => crate::icons::AGENT_CODEX,
            crate::agent_setup::AgentKind::Cursor => crate::icons::TERMINAL,
        };
        let short_path = agent
            .config_path
            .strip_prefix(&home)
            .map(|rel| format!("~/{}", rel.display()))
            .unwrap_or_else(|_| agent.config_path.display().to_string());

        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .py(px(10.0))
            .gap(px(12.0));
        if idx + 1 < total {
            row = row.border_b_1().border_color(hsla_u32(p.border, 0.55));
        }
        list = list.child(
            row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(28.0))
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .bg(hsla_u32(p.chrome, 0.85))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::icons::icon(
                                agent_icon,
                                15.0,
                                if agent.installed { p.foreground } else { p.dim },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if agent.installed {
                                                p.foreground
                                            } else {
                                                p.muted
                                            }))
                                            .child(shared(agent.kind.name())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(p.dim))
                                            .child(shared(agent.kind.capabilities())),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.dim))
                                    .child(shared(short_path)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgb(status_color)),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(if agent.connected || agent.installed {
                                p.muted
                            } else {
                                p.dim
                            }))
                            .child(shared(status_text)),
                    ),
            ),
        );
    }

    let list = list.flex_shrink_0();
    let connecting = state.agents_connecting;
    let mut body = div()
        .id("settings-agents-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(14.0))
        .gap(px(12.0))
        .child(list);
    if let Some(note) = state.status_note.as_ref() {
        body = body.child(render_settings_status(note, state.status_is_error, p));
    }
    body.child(
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .pt(px(4.0))
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(11.0))
                    .text_color(rgb(p.dim))
                    .child(shared("Installs sym-agent-hook.sh, SKILL.md, and sym mcp.")),
            )
            .child(
                div()
                    .id("settings-connect-agents-btn")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(14.0))
                    .h(px(32.0))
                    .rounded(px(8.0))
                    .bg(rgb(p.accent))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(crate::icons::contrast_text(p.accent)))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_action(this, SettingsAction::ConnectAgents, cx);
                    }))
                    .child(shared(if connecting {
                        "Connecting…"
                    } else {
                        "Connect Detected Agents"
                    })),
            ),
    )
    .into_any_element()
}

fn render_shortcuts_tab(p: &UiPalette) -> AnyElement {
    let mut scroll = div()
        .id("settings-shortcuts-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0));

    for group in SHORTCUT_GROUPS {
        let mut card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .p(px(10.0))
            .gap(px(4.0))
            .rounded(px(9.0))
            .bg(rgb(p.chrome))
            .border_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .px(px(4.0))
                    .pb(px(4.0))
                    .text_size(px(11.2))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.accent))
                    .child(shared(group.title)),
            );

        for item in group.items {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(6.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(12.2))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.foreground))
                                    .child(shared(item.label)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(p.dim))
                                    .truncate()
                                    .child(shared(item.detail)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(rgb(p.term_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.muted))
                            .child(shared(item.keys)),
                    ),
            );
        }

        scroll = scroll.child(card);
    }

    scroll.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        Bounds, Keystroke, Modifiers, Render, TestAppContext, WindowBounds, WindowOptions, size,
    };

    #[test]
    fn clamp_and_step_font_size_respects_bounds_and_nan() {
        assert_eq!(clamp_font_size(5.0), MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(10.0), 10.0);
        assert_eq!(clamp_font_size(14.4), 14.0);
        assert_eq!(clamp_font_size(40.0), MAX_FONT_SIZE);
        assert_eq!(clamp_font_size(f32::NAN), DEFAULT_FONT_SIZE);
        assert_eq!(clamp_font_size(f32::INFINITY), DEFAULT_FONT_SIZE);

        assert_eq!(step_font_size(10.0, -1.0), 10.0);
        assert_eq!(step_font_size(13.0, 1.0), 14.0);
        assert_eq!(step_font_size(28.0, 1.0), 28.0);
    }

    #[test]
    fn filter_themes_matches_case_insensitively() {
        let themes = vec![
            "symbiote-night".to_string(),
            "symbiote-day".to_string(),
            "tokyo-night".to_string(),
            "catppuccin-mocha".to_string(),
        ];
        assert_eq!(filter_themes(&themes, ""), themes);
        assert_eq!(
            filter_themes(&themes, "NIGHT"),
            vec!["symbiote-night".to_string(), "tokyo-night".to_string()]
        );
        assert_eq!(
            filter_themes(&themes, "  mocha "),
            vec!["catppuccin-mocha".to_string()]
        );
        assert!(filter_themes(&themes, "solarized").is_empty());
    }

    #[test]
    fn filter_fonts_prioritizes_monospace_and_allows_fallback_search() {
        let installed = vec![
            "Arial".to_string(),
            "Helvetica Neue".to_string(),
            "Zed Mono Custom".to_string(),
            "Menlo".to_string(),
            "JetBrainsMono Nerd Font Mono".to_string(),
            "SF Mono".to_string(),
            "Apple Braille".to_string(),
        ];

        let mono = installed_mono_candidates(&installed);
        assert_eq!(mono[0], "SF Mono");
        assert_eq!(mono[1], "Menlo");
        assert_eq!(mono[2], "JetBrainsMono Nerd Font Mono");
        assert!(mono.contains(&"Zed Mono Custom".to_string()));
        assert!(!mono.contains(&"Arial".to_string()));
        assert!(!mono.contains(&"Apple Braille".to_string()));

        assert_eq!(
            filter_fonts(&installed, "nerd"),
            vec!["JetBrainsMono Nerd Font Mono".to_string()]
        );
        // Searching explicitly can still surface non-mono system fonts as fallback.
        assert_eq!(
            filter_fonts(&installed, "helv"),
            vec!["Helvetica Neue".to_string()]
        );
    }

    #[test]
    fn extract_theme_swatches_reads_16_ansi_and_semantic_tokens() {
        let theme = Theme::default();
        let swatches = extract_theme_swatches(&theme);
        assert_eq!(swatches.ansi_normal.len(), 8);
        assert_eq!(swatches.ansi_bright.len(), 8);
        assert_eq!(swatches.ansi_normal[1].color, 0xff7a90);
        assert_eq!(swatches.ansi_normal[1].hex, "#ff7a90");
        assert_eq!(swatches.ansi_bright[7].color, 0xf2f7f5);
        assert_eq!(swatches.semantic.len(), 6);
        assert_eq!(swatches.semantic[0].label, "BG");
        assert_eq!(swatches.semantic[0].hex, "#0a0c0d");
        assert_eq!(swatches.semantic[4].label, "Accent");
        assert_eq!(swatches.semantic[4].hex, "#6fe3b2");
    }

    #[test]
    fn evaluate_contrast_reports_wcag_grades_for_dark_and_light_themes() {
        let dark = Theme::default();
        let report = evaluate_contrast(&dark);
        assert!(!report.is_light);
        assert!(report.term_ratio > 7.0);
        assert_eq!(report.term_grade, "AAA");
        assert!(report.chrome_ratio >= 4.5);

        let mut low = Theme::default();
        low.palette.background = Rgb::new(0x40, 0x40, 0x40);
        low.palette.foreground = Rgb::new(0x55, 0x55, 0x55);
        let low_report = evaluate_contrast(&low);
        assert_eq!(low_report.term_grade, "Low");

        let mut light = Theme::default();
        light.palette.background = Rgb::new(0xf7, 0xf7, 0xfb);
        light.palette.foreground = Rgb::new(0x1f, 0x23, 0x35);
        let light_report = evaluate_contrast(&light);
        assert!(light_report.is_light);
        assert_eq!(light_report.term_grade, "AAA");
    }

    #[test]
    fn evaluate_contrast_reports_muted_and_effective_dim_roles() {
        let mut theme = Theme::default();
        theme.palette.background = Rgb::new(0, 0, 0);
        theme.palette.foreground = Rgb::new(0x77, 0x77, 0x77);
        theme.chrome.muted = "#777777".into();
        theme.chrome.surface = "#000000".into();
        theme.chrome.raised = "#181818".into();

        let report = evaluate_contrast(&theme);
        assert!(report.term_dim_ratio < 4.5);
        assert_eq!(report.term_dim_grade, "Low");
        assert!(report.muted_surface_ratio >= 4.5);
        assert!(report.muted_raised_ratio < 4.5);
    }

    fn key_event(key: &str, key_char: Option<&str>) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers::default(),
                key: key.to_string(),
                key_char: key_char.map(|s| s.to_string()),
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn settings_state_keyboard_handling_filters_and_closes() {
        let mut state = SettingsState::default();
        assert!(!state.handle_key(&key_event("a", Some("a"))).consumed);

        state.open_on(SettingsTab::Appearance);
        assert!(state.handle_key(&key_event("t", Some("t"))).consumed);
        assert!(state.handle_key(&key_event("o", Some("o"))).consumed);
        assert_eq!(state.theme_query, "to");
        state.handle_key(&key_event("backspace", None));
        assert_eq!(state.theme_query, "t");

        let tab_res = state.handle_key(&key_event("tab", None));
        assert!(!tab_res.consumed);
        assert_eq!(state.tab, SettingsTab::Appearance);

        let res = state.handle_key(&key_event("escape", None));
        assert!(res.consumed);
        assert_eq!(res.action, Some(SettingsAction::Close));
        assert!(!state.open);
    }

    #[test]
    fn settings_tabs_include_servers_in_cycle_order() {
        assert_eq!(SettingsTab::Terminal.next(), SettingsTab::Servers);
        assert_eq!(SettingsTab::Servers.next(), SettingsTab::Agents);
        assert_eq!(SettingsTab::Servers.previous(), SettingsTab::Terminal);
        assert_eq!(SettingsTab::Agents.previous(), SettingsTab::Servers);
        assert_eq!(SettingsTab::Servers.label(), "Servers");
        assert_eq!(SettingsTab::Servers.id(), "settings-tab-servers");
    }

    #[test]
    fn endpoint_draft_validates_required_fields_and_optional_port() {
        let mut draft = EndpointDraft::for_endpoint(None);
        assert!(draft.to_endpoint().is_err(), "empty form must be rejected");

        draft.name = "build".into();
        draft.host = "build.example.com".into();
        draft.socket = "relative/sock".into();
        let err = draft.to_endpoint().expect_err("relative socket rejected");
        assert!(err.contains("absolute"), "{err}");

        draft.socket = "/home/me/.symbiote/symd.sock".into();
        draft.port = "not-a-port".into();
        let err = draft.to_endpoint().expect_err("bad port rejected");
        assert!(err.contains("Port"), "{err}");

        draft.port = "2222".into();
        draft.identity_file = "~/.ssh/id_ed25519".into();
        let endpoint = draft.to_endpoint().expect("valid draft");
        assert_eq!(endpoint.name, "build");
        assert_eq!(endpoint.target.host, "build.example.com");
        assert_eq!(endpoint.target.port, Some(2222));
        assert_eq!(
            endpoint
                .target
                .identity_file
                .as_deref()
                .map(|p| p.to_string_lossy().to_string()),
            Some("~/.ssh/id_ed25519".to_string())
        );
        assert_eq!(endpoint.target.ssh_config, None);
    }

    #[test]
    fn endpoint_draft_round_trips_an_existing_profile() {
        let endpoint = RemoteEndpoint::new(
            "staging",
            SshTarget {
                host: "staging.example.com".into(),
                remote_socket: "/home/me/.symbiote/symd.sock".into(),
                port: None,
                identity_file: None,
                ssh_config: Some("/home/me/.ssh/config-staging".into()),
            },
        );
        let draft = EndpointDraft::for_endpoint(Some(&endpoint));
        assert_eq!(draft.editing.as_deref(), Some("staging"));
        assert!(draft.port.is_empty());
        assert_eq!(draft.to_endpoint().expect("round trip"), endpoint);
    }

    #[test]
    fn endpoint_form_keys_edit_fields_and_submit_a_save_action() {
        let mut state = SettingsState::default();
        state.open_on(SettingsTab::Servers);
        state.endpoint_draft = Some(EndpointDraft {
            name: "build".into(),
            host: "build.example.com".into(),
            socket: "/home/me/.symbiote/symd.sock".into(),
            editing: Some("build".into()),
            ..Default::default()
        });

        let res = state.handle_key(&key_event("tab", None));
        assert!(res.consumed);
        assert_eq!(
            state.endpoint_draft.as_ref().map(|d| d.field),
            Some(EndpointField::Host)
        );

        state.handle_key(&key_event("x", Some("x")));
        assert_eq!(
            state.endpoint_draft.as_ref().map(|d| d.host.clone()),
            Some("build.example.comx".to_string())
        );
        state.handle_key(&key_event("backspace", None));
        assert_eq!(
            state.endpoint_draft.as_ref().map(|d| d.host.clone()),
            Some("build.example.com".to_string())
        );

        let submit = state.handle_key(&key_event("enter", None));
        assert!(state.endpoint_draft.is_none(), "form closes after submit");
        match submit.action {
            Some(SettingsAction::SaveEndpoint { endpoint, replaces }) => {
                assert_eq!(endpoint.name, "build");
                assert_eq!(replaces.as_deref(), Some("build"));
            }
            other => panic!("expected SaveEndpoint, got {other:?}"),
        }
    }

    #[test]
    fn endpoint_form_escape_cancels_without_an_action() {
        let mut state = SettingsState::default();
        state.open_on(SettingsTab::Servers);
        state.open_endpoint_draft(None);
        let res = state.handle_key(&key_event("escape", None));
        assert!(res.consumed);
        assert!(res.action.is_none());
        assert!(state.endpoint_draft.is_none());
        assert!(state.open, "escape only closes the form, not Settings");
    }

    struct TestHost {
        state: SettingsState,
        theme: Theme,
        themes: Vec<String>,
        actions: Vec<SettingsAction>,
    }

    impl Render for TestHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let modal = if self.state.open {
                Some(render_settings_modal(
                    &self.state,
                    &self.theme,
                    &self.themes,
                    window,
                    cx,
                    |this| &mut this.state,
                    |this, action, _| {
                        if let SettingsAction::SetFont { size, .. } = &action {
                            this.theme.fonts.mono_size = *size;
                        }
                        this.actions.push(action);
                    },
                ))
            } else {
                None
            };
            div().relative().size_full().children(modal)
        }
    }

    struct StandaloneHost {
        state: SettingsState,
        theme: Theme,
        themes: Vec<String>,
        actions: Vec<SettingsAction>,
    }

    impl Render for StandaloneHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            render_settings_window(
                &self.state,
                &self.theme,
                &self.themes,
                window,
                cx,
                |this| &mut this.state,
                |this, action, _| this.actions.push(action),
            )
        }
    }

    #[gpui_kit::test]
    fn standalone_settings_close_control_matches_platform(cx: &mut TestAppContext) {
        let (win_handle, host) = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(900.0), px(760.0)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| StandaloneHost {
                        state: SettingsState {
                            open: true,
                            ..Default::default()
                        },
                        theme: Theme::default(),
                        themes: vec!["symbiote-night".into()],
                        actions: Vec::new(),
                    })
                },
            )
            .expect("open standalone settings test window")
        });

        if cfg!(target_os = "macos") {
            // macOS shows native traffic lights in the standalone window, so
            // the custom close button must not duplicate them.
            cx.update_window(win_handle, |_, window, _| {
                assert!(
                    window.try_find("settings-close-btn").is_none(),
                    "standalone settings should rely on native traffic lights on macOS"
                );
            })
            .expect("inspect standalone settings header");
        } else {
            assert_eq!(cx.windows().len(), 1);
            cx.update_window(win_handle, |_, window, cx| {
                window.click("settings-close-btn", cx);
            })
            .expect("click standalone settings close");

            host.read_with(cx, |host, _| {
                assert!(!host.state.open);
                assert_eq!(host.actions.last(), Some(&SettingsAction::Close));
            });
            assert!(
                cx.windows().is_empty(),
                "the standalone close button should remove the window"
            );
        }
    }

    #[gpui_kit::test]
    fn gpui_settings_modal_switches_tabs_and_emits_actions(cx: &mut TestAppContext) {
        let (win_handle, host) = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(900.0), px(760.0)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| TestHost {
                        state: SettingsState {
                            open: true,
                            ..Default::default()
                        },
                        theme: Theme::default(),
                        themes: vec!["symbiote-night".into(), "tokyo-night".into()],
                        actions: Vec::new(),
                    })
                },
            )
            .expect("open settings test window")
        });

        cx.update_window(win_handle, |_, window, cx| {
            window.click("settings-theme-tokyo-night", cx);
            window.click("settings-import-theme-btn", cx);
            window.click("settings-tab-typography", cx);
            window.click("settings-font-inc", cx);
            window.click("settings-font-dec", cx);
            window.click("settings-font-opt-0", cx);
            window.click("settings-tab-shortcuts", cx);
            window.click("settings-close-btn", cx);
        })
        .expect("interact with settings modal");

        host.read_with(cx, |host, _| {
            assert!(!host.state.open);
            assert_eq!(host.state.tab, SettingsTab::Shortcuts);
            assert!(
                host.actions
                    .contains(&SettingsAction::SetTheme("tokyo-night".into())),
                "expected SetTheme(tokyo-night), got {:?}",
                host.actions
            );
            assert!(
                host.actions.contains(&SettingsAction::ImportTheme),
                "expected ImportTheme, got {:?}",
                host.actions
            );
            assert!(
                host.actions
                    .iter()
                    .any(|a| matches!(a, SettingsAction::SetFont { size, .. } if (*size - 14.0).abs() < 0.01)),
                "expected font increment to 14pt, got {:?}",
                host.actions
            );
            assert!(
                host.actions.last() == Some(&SettingsAction::Close),
                "expected Close as last action, got {:?}",
                host.actions
            );
        });
    }
}
