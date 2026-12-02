//! Terminal mouse reporting protocol encoding (SGR 1006 and X10/normal).
//!
//! Translates pointer button presses, releases, drags, motion, and wheel
//! ticks into VT escape sequences when the foreground application in a pane
//! has enabled mouse tracking (`MouseMode != MouseMode::None`).

pub use sym_protocol::MouseMode;

/// Maximum 1-based coordinate encodable as a single 7-bit ASCII byte (`32 + 95 = 127`)
/// in X10/normal mode when transported over UTF-8 `pane.send`.
pub const X10_MAX_COORD: usize = 95;

/// Mouse buttons reportable to terminal applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

impl MouseButton {
    /// Convert from GPUI's `MouseButton`, returning `None` for navigation buttons.
    pub fn from_gpui(button: gpui_kit::MouseButton) -> Option<Self> {
        match button {
            gpui_kit::MouseButton::Left => Some(Self::Left),
            gpui_kit::MouseButton::Middle => Some(Self::Middle),
            gpui_kit::MouseButton::Right => Some(Self::Right),
            gpui_kit::MouseButton::Navigate(_) => None,
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Middle => 1,
            Self::Right => 2,
        }
    }
}

/// Mouse interaction event kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Drag,
    Move,
    WheelUp,
    WheelDown,
}

/// Keyboard modifiers attached to a mouse report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseModifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl MouseModifiers {
    /// Extract xterm-reportable modifiers (`shift`, `alt`, `ctrl`) from GPUI modifiers.
    pub fn from_gpui(modifiers: gpui_kit::Modifiers) -> Self {
        Self {
            shift: modifiers.shift,
            alt: modifiers.alt,
            ctrl: modifiers.control,
        }
    }

    /// Encode modifier bits per xterm mouse reporting (`shift=4`, `alt=8`, `ctrl=16`).
    pub fn mask(self) -> u8 {
        let mut bits = 0u8;
        if self.shift {
            bits |= 4;
        }
        if self.alt {
            bits |= 8;
        }
        if self.ctrl {
            bits |= 16;
        }
        bits
    }
}

/// Whether terminal mouse reporting should intercept pointer events instead of
/// running local UI selection. Holding `Shift` always overrides mouse reporting
/// so users can select text inside mouse-aware apps (vim, tmux, htop).
pub fn is_reporting_active(mode: MouseMode, shift_held: bool) -> bool {
    mode != MouseMode::None && !shift_held
}

/// Convert 0-based grid coordinates (from `PaneMetrics::cell_at`) into 1-based
/// terminal mouse coordinates.
pub fn to_one_based(col: usize, row: usize) -> (usize, usize) {
    (col.saturating_add(1), row.saturating_add(1))
}

/// Encode a mouse event into an xterm SGR (`CSI < b ; x ; y M/m`) or
/// X10/normal (`CSI M cb cx cy`) escape sequence.
///
/// `col` and `row` are 1-based cell coordinates (`0` is out of range and returns `None`).
///
/// In X10/normal mode (`mouse_sgr == false`), `pane.send` transports UTF-8 strings, so
/// coordinates above [`X10_MAX_COORD`] (`95`, where `32 + 95 = 127`) return `None` rather
/// than emitting multi-byte UTF-8 sequences that would corrupt the 3-byte X10 packet.
pub fn encode_mouse(
    mode: MouseMode,
    mouse_sgr: bool,
    button: MouseButton,
    action: MouseAction,
    modifiers: MouseModifiers,
    col: usize,
    row: usize,
) -> Option<String> {
    let allowed = match mode {
        MouseMode::None => false,
        MouseMode::Click => matches!(
            action,
            MouseAction::Press
                | MouseAction::Release
                | MouseAction::WheelUp
                | MouseAction::WheelDown
        ),
        MouseMode::Drag => matches!(
            action,
            MouseAction::Press
                | MouseAction::Release
                | MouseAction::Drag
                | MouseAction::WheelUp
                | MouseAction::WheelDown
        ),
        MouseMode::Motion => true,
    };
    if !allowed {
        return None;
    }

    if col == 0 || row == 0 {
        return None;
    }

    let base_cb: u8 = match action {
        MouseAction::Press => button.code(),
        MouseAction::Release => {
            if mouse_sgr {
                button.code()
            } else {
                3
            }
        }
        MouseAction::Drag => button.code() + 32,
        MouseAction::Move => 3 + 32,
        MouseAction::WheelUp => 64,
        MouseAction::WheelDown => 65,
    };
    let cb = base_cb | modifiers.mask();

    if mouse_sgr {
        let suffix = if action == MouseAction::Release {
            'm'
        } else {
            'M'
        };
        Some(format!("\x1b[<{cb};{col};{row}{suffix}"))
    } else {
        if col > X10_MAX_COORD || row > X10_MAX_COORD {
            return None;
        }
        let mut out = String::with_capacity(6);
        out.push_str("\x1b[M");
        out.push((32 + cb) as char);
        out.push((32 + col as u8) as char);
        out.push((32 + row as u8) as char);
        Some(out)
    }
}

/// Convert a vertical scroll pixel delta (`dy > 0` = scroll up, `dy < 0` = scroll down)
/// into one or more wheel mouse sequences for the active reporting mode.
pub fn encode_wheel_delta(
    mode: MouseMode,
    mouse_sgr: bool,
    modifiers: MouseModifiers,
    col: usize,
    row: usize,
    dy: f32,
) -> Vec<String> {
    if dy.abs() < 0.5 {
        return Vec::new();
    }
    let action = if dy > 0.0 {
        MouseAction::WheelUp
    } else {
        MouseAction::WheelDown
    };
    let steps = ((dy.abs() / 14.0).round() as usize).clamp(1, 12);
    let Some(seq) = encode_mouse(
        mode,
        mouse_sgr,
        MouseButton::Left,
        action,
        modifiers,
        col,
        row,
    ) else {
        return Vec::new();
    };
    vec![seq; steps]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_mode_reports_nothing() {
        assert_eq!(
            encode_mouse(
                MouseMode::None,
                true,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                1,
                1,
            ),
            None
        );
        assert!(!is_reporting_active(MouseMode::None, false));
        assert!(is_reporting_active(MouseMode::Click, false));
        assert!(!is_reporting_active(MouseMode::Click, true));
    }

    #[test]
    fn sgr_press_release_and_buttons() {
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                12,
                5,
            )
            .as_deref(),
            Some("\x1b[<0;12;5M")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Release,
                MouseModifiers::default(),
                12,
                5,
            )
            .as_deref(),
            Some("\x1b[<0;12;5m")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Middle,
                MouseAction::Press,
                MouseModifiers::default(),
                3,
                4,
            )
            .as_deref(),
            Some("\x1b[<1;3;4M")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Right,
                MouseAction::Release,
                MouseModifiers::default(),
                150,
                48,
            )
            .as_deref(),
            Some("\x1b[<2;150;48m")
        );
    }

    #[test]
    fn x10_press_release_drag_and_wheel() {
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                1,
                1,
            )
            .as_deref(),
            Some("\x1b[M !!")
        );
        // X10 release uses button code 3 ('#' = 35) regardless of button.
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Right,
                MouseAction::Release,
                MouseModifiers::default(),
                10,
                20,
            )
            .as_deref(),
            Some("\x1b[M#*4")
        );
        // Drag in Drag mode: Left (0) + motion (32) + base (32) = 64 = '@'
        assert_eq!(
            encode_mouse(
                MouseMode::Drag,
                false,
                MouseButton::Left,
                MouseAction::Drag,
                MouseModifiers::default(),
                5,
                6,
            )
            .as_deref(),
            Some("\x1b[M@%&")
        );
        // WheelUp: 64 + 32 = 96 = '`'
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Left,
                MouseAction::WheelUp,
                MouseModifiers::default(),
                1,
                1,
            )
            .as_deref(),
            Some("\x1b[M`!!")
        );
    }

    #[test]
    fn drag_and_motion_mode_filtering() {
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Drag,
                MouseModifiers::default(),
                4,
                4,
            ),
            None
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Drag,
                true,
                MouseButton::Left,
                MouseAction::Drag,
                MouseModifiers::default(),
                4,
                4,
            )
            .as_deref(),
            Some("\x1b[<32;4;4M")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Drag,
                true,
                MouseButton::Left,
                MouseAction::Move,
                MouseModifiers::default(),
                4,
                4,
            ),
            None
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Motion,
                true,
                MouseButton::Left,
                MouseAction::Move,
                MouseModifiers::default(),
                4,
                4,
            )
            .as_deref(),
            Some("\x1b[<35;4;4M")
        );
    }

    #[test]
    fn modifiers_and_wheel_in_sgr() {
        let mods = MouseModifiers {
            shift: true,
            alt: true,
            ctrl: true,
        };
        assert_eq!(mods.mask(), 4 + 8 + 16);
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Right,
                MouseAction::Press,
                mods,
                8,
                9,
            )
            .as_deref(),
            Some("\x1b[<30;8;9M")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::WheelUp,
                MouseModifiers {
                    shift: false,
                    alt: false,
                    ctrl: true,
                },
                20,
                10,
            )
            .as_deref(),
            Some("\x1b[<80;20;10M")
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::WheelDown,
                MouseModifiers::default(),
                20,
                10,
            )
            .as_deref(),
            Some("\x1b[<65;20;10M")
        );
    }

    #[test]
    fn out_of_range_coordinates() {
        // 0-based coordinates passed by mistake are rejected.
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                0,
                5,
            ),
            None
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                5,
                0,
            ),
            None
        );
        // X10 rejects coordinates above 95 (would exceed 7-bit ASCII in UTF-8 pane.send).
        assert!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                95,
                95,
            )
            .is_some()
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                96,
                10,
            ),
            None
        );
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                false,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                10,
                250,
            ),
            None
        );
        // SGR handles large coordinates without limit.
        assert_eq!(
            encode_mouse(
                MouseMode::Click,
                true,
                MouseButton::Left,
                MouseAction::Press,
                MouseModifiers::default(),
                320,
                180,
            )
            .as_deref(),
            Some("\x1b[<0;320;180M")
        );
    }

    #[test]
    fn wheel_delta_generates_directional_steps() {
        let up = encode_wheel_delta(
            MouseMode::Click,
            true,
            MouseModifiers::default(),
            5,
            5,
            28.0,
        );
        assert_eq!(up, vec!["\x1b[<64;5;5M", "\x1b[<64;5;5M"]);

        let down = encode_wheel_delta(
            MouseMode::Click,
            true,
            MouseModifiers::default(),
            5,
            5,
            -14.0,
        );
        assert_eq!(down, vec!["\x1b[<65;5;5M"]);
    }
}
