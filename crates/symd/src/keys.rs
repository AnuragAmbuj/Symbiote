//! Named keys, so an agent can press what a human presses.
//!
//! `pane.send` types text; `pane.send_keys` sends the keys that have no text
//! form. Both end up as bytes on the same pty, which is why an agent driving the
//! terminal is indistinguishable from a person at the keyboard.

/// Turn a space-separated list of key names into the bytes a terminal expects.
pub fn encode(keys: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for name in keys.split_whitespace() {
        encode_one(name, &mut out)?;
    }
    Ok(out)
}

#[derive(Clone, Copy, Default)]
struct KeyMods {
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl KeyMods {
    fn xterm_param(self) -> u8 {
        let bits = u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl);
        1 + bits
    }

    fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

fn split_modifiers(name: &str) -> (KeyMods, &str) {
    let mut mods = KeyMods::default();
    let mut rest = name;
    loop {
        let lower = rest.to_ascii_lowercase();
        if lower.starts_with("ctrl-") && rest.len() > "ctrl-".len() {
            mods.ctrl = true;
            rest = &rest["ctrl-".len()..];
        } else if lower.starts_with("alt-") && rest.len() > "alt-".len() {
            mods.alt = true;
            rest = &rest["alt-".len()..];
        } else if lower.starts_with("shift-") && rest.len() > "shift-".len() {
            mods.shift = true;
            rest = &rest["shift-".len()..];
        } else {
            break;
        }
    }
    (mods, rest)
}

fn encode_one(name: &str, out: &mut Vec<u8>) -> Result<(), String> {
    let lower_full = name.to_ascii_lowercase();
    if lower_full == "backtab" || lower_full == "shift-tab" {
        out.extend_from_slice(b"\x1b[Z");
        return Ok(());
    }

    let (mods, base_raw) = split_modifiers(name);
    let base = base_raw.to_ascii_lowercase();
    let xterm_m = mods.xterm_param();

    if let Some(letter) = match base.as_str() {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "end" => Some('F'),
        "home" => Some('H'),
        _ => None,
    } {
        if mods.any() {
            out.extend_from_slice(format!("\x1b[1;{xterm_m}{letter}").as_bytes());
        } else {
            out.extend_from_slice(format!("\x1b[{letter}").as_bytes());
        }
        return Ok(());
    }

    if let Some(code) = match base.as_str() {
        "insert" | "ins" => Some(2),
        "delete" | "del" => Some(3),
        "page-up" | "pgup" => Some(5),
        "page-down" | "pgdn" => Some(6),
        _ => None,
    } {
        if mods.any() {
            out.extend_from_slice(format!("\x1b[{code};{xterm_m}~").as_bytes());
        } else {
            out.extend_from_slice(format!("\x1b[{code}~").as_bytes());
        }
        return Ok(());
    }

    match base.as_str() {
        "enter" | "return" | "cr" => {
            if mods.shift || mods.ctrl {
                // Kitty keyboard protocol (CSI u) so modern TUI agents distinguish
                // Shift+Enter (newline) and Ctrl+Enter from plain Enter (submit).
                out.extend_from_slice(format!("\x1b[13;{xterm_m}u").as_bytes());
                return Ok(());
            }
            if mods.alt {
                out.push(0x1b);
            }
            out.push(b'\r');
            return Ok(());
        }
        "tab" => {
            if mods.shift && !mods.ctrl && !mods.alt {
                out.extend_from_slice(b"\x1b[Z");
            } else {
                if mods.alt {
                    out.push(0x1b);
                }
                out.push(b'\t');
            }
            return Ok(());
        }
        "esc" | "escape" => {
            if mods.alt {
                out.push(0x1b);
            }
            out.push(0x1b);
            return Ok(());
        }
        "space" => {
            if mods.shift && !mods.ctrl && !mods.alt {
                out.extend_from_slice(b"\x1b[32;2u");
                return Ok(());
            }
            if mods.alt {
                out.push(0x1b);
            }
            out.push(if mods.ctrl { 0x00 } else { b' ' });
            return Ok(());
        }
        "backspace" | "bs" => {
            if mods.shift && !mods.ctrl && !mods.alt {
                out.extend_from_slice(b"\x1b[127;2u");
                return Ok(());
            }
            if mods.alt {
                out.push(0x1b);
            }
            out.push(if mods.ctrl { 0x08 } else { 0x7f });
            return Ok(());
        }
        _ => {}
    }

    let ch = single(base_raw, name)?;
    if mods.ctrl {
        let byte = match ch {
            '?' => 0x7f,
            '@' | ' ' => 0x00,
            _ => {
                let upper = ch.to_ascii_uppercase() as u8;
                if !upper.is_ascii() || !(0x40..=0x7f).contains(&upper) {
                    return Err(format!("`{name}` is not a control key a terminal can send"));
                }
                upper & 0x1f
            }
        };
        if mods.alt {
            out.push(0x1b);
        }
        out.push(byte);
        return Ok(());
    }

    if mods.alt {
        out.push(0x1b);
    }
    let ch = if mods.shift && ch.is_ascii_alphabetic() {
        ch.to_ascii_uppercase()
    } else {
        ch
    };
    let mut buffer = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
    Ok(())
}

fn single(text: &str, original: &str) -> Result<char, String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Ok(ch),
        _ => Err(format!(
            "`{original}` is not a key name; try enter, tab, esc, space, backspace, delete, up, down, left, right, home, end, page-up, page-down, ctrl-a .. ctrl-z, or a single character"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_keys_become_the_bytes_a_terminal_expects() {
        assert_eq!(encode("enter").expect("key"), b"\r".to_vec());
        assert_eq!(encode("tab esc").expect("keys"), b"\t\x1b".to_vec());
        assert_eq!(
            encode("up down left right").expect("arrows"),
            b"\x1b[A\x1b[B\x1b[D\x1b[C".to_vec()
        );
    }

    #[test]
    fn control_and_alt_chords_are_encoded() {
        assert_eq!(encode("ctrl-c").expect("ctrl-c"), vec![0x03]);
        assert_eq!(encode("ctrl-d").expect("ctrl-d"), vec![0x04]);
        assert_eq!(encode("ctrl-space").expect("ctrl-space"), vec![0x00]);
        assert_eq!(encode("ctrl-_").expect("ctrl-_"), vec![0x1f]);
        assert_eq!(encode("alt-x").expect("alt-x"), b"\x1bx".to_vec());
        assert_eq!(encode("alt-shift-x").expect("alt-X"), b"\x1bX".to_vec());
        assert_eq!(encode("alt-left").expect("alt-left"), b"\x1b[1;3D".to_vec());
        assert_eq!(
            encode("alt-right").expect("alt-right"),
            b"\x1b[1;3C".to_vec()
        );
        assert_eq!(
            encode("alt-backspace").expect("alt-bs"),
            b"\x1b\x7f".to_vec()
        );
        assert_eq!(
            encode("ctrl-left").expect("ctrl-left"),
            b"\x1b[1;5D".to_vec()
        );
        assert_eq!(encode("shift-up").expect("shift-up"), b"\x1b[1;2A".to_vec());
        assert_eq!(
            encode("ctrl-alt-a").expect("ctrl-alt-a"),
            b"\x1b\x01".to_vec()
        );
    }

    #[test]
    fn a_single_character_is_sent_verbatim() {
        assert_eq!(encode("q").expect("char"), b"q".to_vec());
        assert_eq!(
            encode("\u{00e9}").expect("unicode"),
            "\u{00e9}".as_bytes().to_vec()
        );
    }

    #[test]
    fn kitty_csi_u_distinguishes_shift_and_ctrl_enter() {
        assert_eq!(encode("enter").expect("enter"), b"\r".to_vec());
        assert_eq!(
            encode("shift-enter").expect("shift-enter"),
            b"\x1b[13;2u".to_vec()
        );
        assert_eq!(
            encode("ctrl-enter").expect("ctrl-enter"),
            b"\x1b[13;5u".to_vec()
        );
        assert_eq!(
            encode("ctrl-shift-enter").expect("ctrl-shift-enter"),
            b"\x1b[13;6u".to_vec()
        );
        assert_eq!(
            encode("shift-space").expect("shift-space"),
            b"\x1b[32;2u".to_vec()
        );
        assert_eq!(
            encode("shift-backspace").expect("shift-bs"),
            b"\x1b[127;2u".to_vec()
        );
    }

    #[test]
    fn an_unknown_key_is_an_error_that_names_the_alternatives() {
        let err = encode("hyper-space").expect_err("must fail");
        assert!(err.contains("hyper-space"));
        assert!(err.contains("ctrl-a"));
    }
}
