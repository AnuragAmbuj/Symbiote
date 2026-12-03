//! Named keys, so an agent can press what a human presses.
//!
//! `pane.send` types text; `pane.send_keys` sends the keys that have no text
//! form. Both end up as bytes on the same pty, which is why an agent driving the
//! terminal is indistinguishable from a person at the keyboard.

/// Turn a space-separated list of key names into the bytes a terminal expects.
pub fn encode(keys: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for name in keys.split_whitespace() {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "enter" | "return" | "cr" => out.push(b'\r'),
            "tab" => out.push(b'\t'),
            "backtab" | "shift-tab" => out.extend_from_slice(b"\x1b[Z"),
            "esc" | "escape" => out.push(0x1b),
            "space" => out.push(b' '),
            "backspace" | "bs" => out.push(0x7f),
            "delete" | "del" => out.extend_from_slice(b"\x1b[3~"),
            "insert" | "ins" => out.extend_from_slice(b"\x1b[2~"),
            "up" => out.extend_from_slice(b"\x1b[A"),
            "down" => out.extend_from_slice(b"\x1b[B"),
            "right" => out.extend_from_slice(b"\x1b[C"),
            "left" => out.extend_from_slice(b"\x1b[D"),
            "home" => out.extend_from_slice(b"\x1b[H"),
            "end" => out.extend_from_slice(b"\x1b[F"),
            "page-up" | "pgup" => out.extend_from_slice(b"\x1b[5~"),
            "page-down" | "pgdn" => out.extend_from_slice(b"\x1b[6~"),
            other if other.starts_with("ctrl-") => {
                let rest = &other["ctrl-".len()..];
                let ch = single(rest, name)?;
                let upper = ch.to_ascii_uppercase() as u8;
                if !upper.is_ascii() || !(0x40..=0x7f).contains(&upper) {
                    return Err(format!("`{name}` is not a control key a terminal can send"));
                }
                out.push(upper & 0x1f);
            }
            other if other.starts_with("alt-") => {
                out.push(0x1b);
                let rest = &other["alt-".len()..];
                let ch = single(rest, name)?;
                let mut buffer = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
            }
            other => {
                let ch = single(other, name)?;
                let mut buffer = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }
    Ok(out)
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
        assert_eq!(encode("alt-x").expect("alt-x"), b"\x1bx".to_vec());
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
    fn an_unknown_key_is_an_error_that_names_the_alternatives() {
        let err = encode("hyper-space").expect_err("must fail");
        assert!(err.contains("hyper-space"));
        assert!(err.contains("ctrl-a"));
    }
}
