//! Embedded planar vector SVG icons and theme colour helpers.

use std::sync::OnceLock;

use gpui_kit::{FontFallbacks, Hsla, SharedString, Svg, WindowTextSystem, px, rgb, svg};
use sym_protocol::{ColorSpec, Rgb, Theme};

pub const SYMBIOTE: &[u8] = include_bytes!("../../../assets/icons/symbiote.svg");
pub const SPLIT_RIGHT: &[u8] = include_bytes!("../../../assets/icons/split-right.svg");
pub const SPLIT_DOWN: &[u8] = include_bytes!("../../../assets/icons/split-down.svg");
pub const TERMINAL: &[u8] = include_bytes!("../../../assets/icons/terminal.svg");
pub const TAB_GROUP: &[u8] = include_bytes!("../../../assets/icons/tab-group.svg");
pub const THEME: &[u8] = include_bytes!("../../../assets/icons/theme.svg");
pub const ZOOM: &[u8] = include_bytes!("../../../assets/icons/zoom.svg");
pub const UNZOOM: &[u8] = include_bytes!("../../../assets/icons/unzoom.svg");
pub const SWAP: &[u8] = include_bytes!("../../../assets/icons/swap.svg");
pub const PLUS: &[u8] = include_bytes!("../../../assets/icons/plus.svg");
pub const SIDEBAR: &[u8] = include_bytes!("../../../assets/icons/sidebar.svg");
pub const SEARCH: &[u8] = include_bytes!("../../../assets/icons/search.svg");
pub const MONITOR: &[u8] = include_bytes!("../../../assets/icons/monitor.svg");
pub const CHEVRON_RIGHT: &[u8] = include_bytes!("../../../assets/icons/chevron-right.svg");
pub const CHEVRON_DOWN: &[u8] = include_bytes!("../../../assets/icons/chevron-down.svg");
pub const BELL: &[u8] = include_bytes!("../../../assets/icons/bell.svg");
pub const HISTORY: &[u8] = include_bytes!("../../../assets/icons/history.svg");
pub const MENU: &[u8] = include_bytes!("../../../assets/icons/menu.svg");
pub const CLOSE: &[u8] = include_bytes!("../../../assets/icons/close.svg");
pub const AGENT_WORKING: &[u8] = include_bytes!("../../../assets/icons/agent-working.svg");
pub const AGENT_NEEDS_INPUT: &[u8] = include_bytes!("../../../assets/icons/agent-needs-input.svg");
pub const AGENT_DONE: &[u8] = include_bytes!("../../../assets/icons/agent-done.svg");
pub const AGENT_FAILED: &[u8] = include_bytes!("../../../assets/icons/agent-failed.svg");
pub const AGENT_CLAUDE: &[u8] = include_bytes!("../../../assets/icons/agent-claude.svg");
pub const AGENT_ANTIGRAVITY: &[u8] = include_bytes!("../../../assets/icons/agent-antigravity.svg");
pub const AGENT_OPENCODE: &[u8] = include_bytes!("../../../assets/icons/agent-opencode.svg");
pub const AGENT_CODEX: &[u8] = include_bytes!("../../../assets/icons/agent-codex.svg");
pub const AGENT_GEMINI: &[u8] = include_bytes!("../../../assets/icons/agent-gemini.svg");

use gpui_kit::Styled as _;

/// Render an embedded planar SVG icon at `size` points, tinted with `color`.
pub fn icon(data: &'static [u8], size_px: f32, color: u32) -> Svg {
    svg().data(data).size(px(size_px)).text_color(rgb(color))
}

/// Render the full-colour Symbiote app mark at `size` points.
pub fn app_mark(size_px: f32) -> Svg {
    svg().data(SYMBIOTE).size(px(size_px))
}

/// Parse `#rrggbb` or `#rgb` into `0xRRGGBB`, falling back to `fallback`.
pub fn hex_u32(hex: &str, fallback: u32) -> u32 {
    Rgb::parse(hex)
        .map(|c| ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32)
        .unwrap_or(fallback)
}

/// Convert a packed `0xRRGGBB` into GPUI `Hsla`.
pub fn hsla_u32(color: u32, alpha: f32) -> Hsla {
    let mut hsla: Hsla = rgb(color).into();
    hsla.a = alpha;
    hsla
}

/// Convert `sym_protocol::Rgb` to packed `0xRRGGBB`.
pub fn rgb_u32(c: Rgb) -> u32 {
    ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

/// Choose black or white text for the strongest contrast on a solid fill.
pub fn contrast_text(background: u32) -> u32 {
    let background = Rgb::new(
        ((background >> 16) & 0xff) as u8,
        ((background >> 8) & 0xff) as u8,
        (background & 0xff) as u8,
    );
    let light = Rgb::new(0xff, 0xff, 0xff);
    let dark = Rgb::new(0x0b, 0x0e, 0x14);
    rgb_u32(if light.contrast(background) >= dark.contrast(background) {
        light
    } else {
        dark
    })
}

/// Resolve an optional `ColorSpec` against the active theme palette.
pub fn resolve_color(theme: &Theme, spec: Option<ColorSpec>, default: u32) -> u32 {
    match spec {
        None => default,
        Some(ColorSpec::Rgb { r, g, b }) => ((r as u32) << 16) | ((g as u32) << 8) | b as u32,
        Some(ColorSpec::Index { index }) => rgb_u32(theme.palette.get(index)),
    }
}

/// Curated solid colour swatches for tab groups (`(name, 0xRRGGBB)`).
pub const GROUP_SWATCHES: &[(&str, u32)] = &[
    ("blue", 0x3b82f6),
    ("cyan", 0x06b6d4),
    ("violet", 0x8b5cf6),
    ("green", 0x22c55e),
    ("amber", 0xf59e0b),
    ("rose", 0xf43f5e),
];

/// Resolve a tab-group colour name (`blue`, `cyan`, `violet`, `green`, `amber`, `rose`)
/// or `#rrggbb` into a crisp solid `0xRRGGBB`.
pub fn group_color_u32(theme: &Theme, name: &str) -> u32 {
    let lower = name.trim().to_ascii_lowercase();
    for (swatch, hex) in GROUP_SWATCHES {
        if lower == *swatch {
            return *hex;
        }
    }
    match lower.as_str() {
        "purple" => 0x8b5cf6,
        "yellow" => 0xf59e0b,
        "red" => 0xf43f5e,
        "" => 0x3b82f6,
        _ => hex_u32(name, hex_u32(&theme.chrome.accent, 0x3b82f6)),
    }
}

/// Cycle through built-in tab-group accent colours.
pub fn next_group_color(current: &str) -> &'static str {
    let idx = GROUP_SWATCHES
        .iter()
        .position(|(c, _)| *c == current)
        .unwrap_or(0);
    GROUP_SWATCHES[(idx + 1) % GROUP_SWATCHES.len()].0
}

/// Pick a random default tab-group colour, avoiding `used` colours when possible.
pub fn random_group_color(used: &[&str]) -> &'static str {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let unused: Vec<&'static str> = GROUP_SWATCHES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !used.iter().any(|u| u.eq_ignore_ascii_case(name)))
        .collect();
    if !unused.is_empty() {
        unused[nanos % unused.len()]
    } else {
        GROUP_SWATCHES[nanos % GROUP_SWATCHES.len()].0
    }
}

/// Linearly interpolate between two packed `0xRRGGBB` colours.
pub fn mix_u32(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let ar = ((a >> 16) & 0xff) as f32;
    let ag = ((a >> 8) & 0xff) as f32;
    let ab = (a & 0xff) as f32;
    let br = ((b >> 16) & 0xff) as f32;
    let bg = ((b >> 8) & 0xff) as f32;
    let bb = (b & 0xff) as f32;
    let r = (ar * inv + br * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag * inv + bg * t).round().clamp(0.0, 255.0) as u32;
    let b = (ab * inv + bb * t).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

/// Stable Herdr-style avatar badge colour for a space by index.
pub fn space_avatar_color(index: usize) -> u32 {
    const MARK: &[u32] = &[
        0x22a99a, // teal
        0xe3814f, // amber-orange
        0x5b8def, // blue
        0x8b7cf6, // violet
        0x3fae6a, // green
        0xd9649a, // rose
    ];
    MARK[index % MARK.len()]
}

/// First uppercase character of a space name for its compact square badge.
pub fn space_avatar_char(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string())
}

fn channel_linear(c: u32) -> f32 {
    let s = (c & 0xff) as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance_u32(c: u32) -> f32 {
    0.2126 * channel_linear(c >> 16) + 0.7152 * channel_linear(c >> 8) + 0.0722 * channel_linear(c)
}

/// Compute WCAG 2.x contrast ratio (`1.0`..`21.0`) between two `0xRRGGBB` colours.
pub fn contrast_ratio_u32(a: u32, b: u32) -> f32 {
    let la = luminance_u32(a);
    let lb = luminance_u32(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Nudge `fg` toward high-contrast `target` (white/foreground on dark, black/foreground on light)
/// until it achieves at least `min_ratio` contrast against `bg`.
pub fn ensure_contrast_u32(fg: u32, bg: u32, target: u32, min_ratio: f32) -> u32 {
    if contrast_ratio_u32(fg, bg) >= min_ratio {
        return fg;
    }
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        let candidate = mix_u32(fg, target, mid);
        if contrast_ratio_u32(candidate, bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix_u32(fg, target, hi)
}

/// Derived Herdr-compatible UI colour surface hierarchy for a `Theme`.
#[derive(Clone, Copy, Debug)]
pub struct UiPalette {
    pub canvas: u32,
    pub chrome: u32,
    pub term_bg: u32,
    pub raised: u32,
    pub tab_track: u32,
    pub tab_active: u32,
    pub hover: u32,
    pub selected: u32,
    pub popover: u32,
    pub border: u32,
    pub foreground: u32,
    pub muted: u32,
    pub dim: u32,
    pub accent: u32,
    pub blocked: u32,
    pub working: u32,
    pub done: u32,
}

impl UiPalette {
    pub fn from_theme(theme: &Theme) -> Self {
        let term_bg = rgb_u32(theme.palette.background);
        let surface = hex_u32(&theme.chrome.surface, 0x1f2335);
        let raised = hex_u32(&theme.chrome.raised, 0x24283b);
        let border = hex_u32(&theme.chrome.border, 0x2f334d);
        let foreground = hex_u32(&theme.chrome.text, 0xc0caf5);
        let muted = hex_u32(&theme.chrome.muted, 0x7d86a8);
        let accent = hex_u32(&theme.chrome.accent, 0x7aa2f7);
        let blocked = hex_u32(&theme.chrome.attention, 0xf7768e);
        let working = rgb_u32(theme.palette.get(3));
        let done = rgb_u32(theme.palette.get(2));
        let is_light = theme.palette.background.luminance() > 0.45;

        let chrome = mix_u32(surface, term_bg, if is_light { 0.25 } else { 0.36 });
        let canvas = mix_u32(chrome, term_bg, if is_light { 0.35 } else { 0.60 });
        let hover = mix_u32(chrome, foreground, if is_light { 0.06 } else { 0.07 });
        let selected = mix_u32(chrome, foreground, if is_light { 0.10 } else { 0.11 });
        let tab_track = if is_light {
            mix_u32(chrome, foreground, 0.065)
        } else {
            mix_u32(chrome, term_bg, 0.45)
        };
        let tab_active = if is_light {
            mix_u32(term_bg, 0xffffff, 0.78)
        } else {
            selected
        };
        let pole = if is_light { 0x0b0e14 } else { 0xf4f6fb };

        let foreground = ensure_contrast_u32(foreground, selected, pole, 7.2);
        let muted = ensure_contrast_u32(muted, tab_track, pole, 5.0);
        let dim = ensure_contrast_u32(muted, tab_track, pole, 4.3);
        let accent = ensure_contrast_u32(accent, selected, pole, 4.5);
        let blocked = ensure_contrast_u32(blocked, selected, pole, 4.5);
        let working = ensure_contrast_u32(working, selected, pole, 4.5);
        let done = ensure_contrast_u32(done, selected, pole, 4.5);
        let border = ensure_contrast_u32(border, chrome, foreground, 1.35);

        Self {
            canvas,
            chrome,
            term_bg,
            raised,
            tab_track,
            tab_active,
            hover,
            selected,
            popover: raised,
            border,
            foreground,
            muted,
            dim,
            accent,
            blocked,
            working,
            done,
        }
    }
}

pub fn shared(s: impl Into<SharedString>) -> SharedString {
    s.into()
}

/// Cached list of installed system font family names.
pub fn installed_fonts(text_system: &WindowTextSystem) -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| text_system.all_font_names())
}

/// Resolve a monospace font family guaranteed to exist on this machine.
/// GPUI panics or falls back to a proportional system font when asked for an
/// uninstalled family name like `JetBrains Mono` on a stock macOS system.
pub fn resolve_mono_font(requested: &str, text_system: &WindowTextSystem) -> SharedString {
    let installed = installed_fonts(text_system);
    if let Ok(env_font) = std::env::var("SYMBIOTE_FONT")
        && installed.iter().any(|name| name == &env_font)
    {
        return SharedString::from(env_font);
    }
    if installed.iter().any(|name| name == requested) {
        return SharedString::from(requested.to_string());
    }
    const CANDIDATES: &[&str] = &[
        "SF Mono",
        "Google Sans Code",
        "Menlo",
        "Monaco",
        "JetBrainsMono Nerd Font Mono",
        "JetBrainsMono Nerd Font",
        "0xProto Nerd Font Mono",
        "0xProto Nerd Font",
        "JetBrains Mono",
        "Fira Code",
        "Cascadia Mono",
        "Atkinson Hyperlegible Mono",
        "DejaVu Sans Mono",
        "Noto Sans Mono",
        "Liberation Mono",
        "Courier New",
    ];
    for candidate in CANDIDATES {
        if installed.iter().any(|name| name == candidate) {
            return SharedString::from((*candidate).to_string());
        }
    }
    if let Some(nerd) = installed
        .iter()
        .find(|n| n.contains("Nerd Font Mono") || n.contains("Nerd Font"))
    {
        return SharedString::from(nerd.clone());
    }
    SharedString::from(".SystemUIFont")
}

/// Resolve a UI font family, falling back cleanly to `.SystemUIFont`.
pub fn resolve_ui_font(requested: &str, text_system: &WindowTextSystem) -> SharedString {
    let installed = installed_fonts(text_system);
    if installed.iter().any(|name| name == requested) {
        SharedString::from(requested.to_string())
    } else {
        SharedString::from(".SystemUIFont")
    }
}

/// Installed fallback fonts for box drawing, Nerd/patched glyphs, Unicode, and Emoji.
pub fn mono_fallbacks(text_system: &WindowTextSystem) -> Option<FontFallbacks> {
    static FALLBACKS: OnceLock<Option<FontFallbacks>> = OnceLock::new();
    FALLBACKS
        .get_or_init(|| {
            let installed = installed_fonts(text_system);
            let mut list: Vec<String> = Vec::new();
            let mut push_if = |name: &str| {
                if !list.iter().any(|existing| existing == name)
                    && installed.iter().any(|n| n == name)
                {
                    list.push(name.to_string());
                }
            };

            // Prioritize dedicated symbol/Nerd/patched fonts so PUA glyphs resolve crisply.
            push_if("Symbols Nerd Font Mono");
            push_if("Symbols Nerd Font");
            for name in installed {
                let lower = name.to_ascii_lowercase();
                if lower.contains("nerd font mono")
                    || lower.contains("nerdfontmono")
                    || lower.contains("nerd font")
                    || lower.contains("nerdfont")
                    || lower.contains("powerline")
                {
                    push_if(name);
                }
            }

            const STANDARD: &[&str] = &[
                "Menlo",
                "SF Mono",
                "Monaco",
                "Google Sans Code",
                "Apple Symbols",
                "Apple Color Emoji",
                "CJKSymbolsFallback",
                "Arial Unicode MS",
                "STIXGeneral",
                "DejaVu Sans Mono",
                "Noto Color Emoji",
                "Noto Sans Symbols",
                "Noto Sans Symbols2",
            ];
            for candidate in STANDARD {
                push_if(candidate);
            }

            if list.is_empty() {
                None
            } else {
                Some(FontFallbacks::from_fonts(list))
            }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_text_uses_the_higher_contrast_foreground() {
        for background in [0x1e_40_af, 0xfacc15, 0x7aa2f7] {
            let foreground = contrast_text(background);
            let bg = Rgb::new(
                ((background >> 16) & 0xff) as u8,
                ((background >> 8) & 0xff) as u8,
                (background & 0xff) as u8,
            );
            let fg = Rgb::new(
                ((foreground >> 16) & 0xff) as u8,
                ((foreground >> 8) & 0xff) as u8,
                (foreground & 0xff) as u8,
            );
            assert!(fg.contrast(bg) >= 4.5);
        }
    }
}
