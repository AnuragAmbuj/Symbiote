//! Streaming scanner for inline terminal image protocols:
//! - iTerm2 Inline Images: `ESC ] 1337 ; File=[params]:<base64> (BEL | ESC \)`
//! - Kitty Graphics:       `ESC _ G [k=v,...];<base64> ESC \`
//!
//! Decoded images are written under `$TMPDIR/symbiote-images/` so `symd` can
//! open them immediately in an auto-split native image viewer pane without
//! bloating the terminal cell grid.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_PAYLOAD_BYTES: usize = 24 * 1024 * 1024; // ~16 MiB decoded base64 limit
static IMAGE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default)]
enum ScanState {
    #[default]
    Ground,
    Esc,
    /// Reading `ESC ] ...` until BEL or `ESC \`.
    Osc(Vec<u8>),
    OscEsc(Vec<u8>),
    /// Reading `ESC _ ...` until `ESC \`.
    Apc(Vec<u8>),
    ApcEsc(Vec<u8>),
}

/// Decoded image emitted by [`InlineImageScanner::scan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedImage {
    pub title: String,
    pub path: PathBuf,
}

/// Per-pane streaming scanner for iTerm2 OSC 1337 and Kitty APC G images.
#[derive(Clone, Debug, Default)]
pub struct InlineImageScanner {
    state: ScanState,
    /// Buffered base64 payload for multi-chunk Kitty `m=1` transfers.
    kitty_buf: Vec<u8>,
}

impl InlineImageScanner {
    /// Feed a chunk of raw PTY output bytes and return any completed images.
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<DetectedImage> {
        let mut out = Vec::new();
        for &b in bytes {
            let state = std::mem::take(&mut self.state);
            self.state = match state {
                ScanState::Ground => {
                    if b == 0x1b {
                        ScanState::Esc
                    } else {
                        ScanState::Ground
                    }
                }
                ScanState::Esc => match b {
                    b']' => ScanState::Osc(Vec::new()),
                    b'_' => ScanState::Apc(Vec::new()),
                    0x1b => ScanState::Esc,
                    _ => ScanState::Ground,
                },
                ScanState::Osc(mut buf) => {
                    if b == 0x07 {
                        if let Some(img) = handle_iterm_osc(&buf) {
                            out.push(img);
                        }
                        ScanState::Ground
                    } else if b == 0x1b {
                        ScanState::OscEsc(buf)
                    } else if buf.len() < MAX_PAYLOAD_BYTES {
                        // Only keep buffering if we might still match `1337;File=`.
                        if buf.len() >= 10 || b"1337;File=".get(buf.len()).is_none() || buf.starts_with(b"1337;File=") {
                            if buf.len() < 10 && b != b"1337;File="[buf.len()] {
                                ScanState::Ground
                            } else {
                                buf.push(b);
                                ScanState::Osc(buf)
                            }
                        } else {
                            buf.push(b);
                            ScanState::Osc(buf)
                        }
                    } else {
                        ScanState::Ground
                    }
                }
                ScanState::OscEsc(buf) => {
                    if b == b'\\' {
                        if let Some(img) = handle_iterm_osc(&buf) {
                            out.push(img);
                        }
                        ScanState::Ground
                    } else {
                        ScanState::Ground
                    }
                }
                ScanState::Apc(mut buf) => {
                    if b == 0x1b {
                        ScanState::ApcEsc(buf)
                    } else if buf.len() < MAX_PAYLOAD_BYTES {
                        if buf.is_empty() && b != b'G' {
                            ScanState::Ground
                        } else {
                            buf.push(b);
                            ScanState::Apc(buf)
                        }
                    } else {
                        ScanState::Ground
                    }
                }
                ScanState::ApcEsc(buf) => {
                    if b == b'\\' {
                        if let Some(img) = self.handle_kitty_apc(&buf) {
                            out.push(img);
                        }
                        ScanState::Ground
                    } else {
                        ScanState::Ground
                    }
                }
            };
        }
        out
    }

    fn handle_kitty_apc(&mut self, buf: &[u8]) -> Option<DetectedImage> {
        let rest = buf.strip_prefix(b"G")?;
        let (meta, payload) = match rest.iter().position(|&c| c == b';') {
            Some(idx) => (&rest[..idx], &rest[idx + 1..]),
            None => (rest, &[][..]),
        };

        let mut more = false;
        let mut is_query_or_delete = false;
        for part in meta.split(|&c| c == b',') {
            if let Some(val) = part.strip_prefix(b"m=") {
                more = val == b"1";
            } else if let Some(val) = part.strip_prefix(b"a=")
                && (val == b"q" || val == b"d")
            {
                is_query_or_delete = true;
            }
        }
        if is_query_or_delete {
            return None;
        }

        if self.kitty_buf.len() + payload.len() > MAX_PAYLOAD_BYTES {
            self.kitty_buf.clear();
            return None;
        }
        self.kitty_buf.extend_from_slice(payload);
        if more {
            return None;
        }

        let b64 = std::mem::take(&mut self.kitty_buf);
        if b64.is_empty() {
            return None;
        }
        let decoded = decode_base64(&b64)?;
        let ext = sniff_image_ext(&decoded)?;
        save_image(None, ext, &decoded)
    }
}

fn handle_iterm_osc(buf: &[u8]) -> Option<DetectedImage> {
    let rest = buf.strip_prefix(b"1337;File=")?;
    let colon = rest.iter().position(|&c| c == b':')?;
    let params = &rest[..colon];
    let payload = &rest[colon + 1..];
    if payload.is_empty() {
        return None;
    }

    let mut name: Option<String> = None;
    for part in params.split(|&c| c == b';') {
        if let Some(val) = part.strip_prefix(b"name=")
            && let Some(bytes) = decode_base64(val)
            && let Ok(s) = String::from_utf8(bytes)
        {
            let clean = s
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&s)
                .trim()
                .to_string();
            if !clean.is_empty() {
                name = Some(clean);
            }
        }
    }

    let decoded = decode_base64(payload)?;
    let ext = sniff_image_ext(&decoded).or_else(|| {
        name.as_deref()
            .and_then(|n| n.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()))
            .and_then(|e| match e.as_str() {
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(e),
                _ => None,
            })
            .map(|_| "png")
    })?;
    save_image(name.as_deref(), ext, &decoded)
}

fn save_image(name: Option<&str>, ext: &str, bytes: &[u8]) -> Option<DetectedImage> {
    let dir = std::env::temp_dir().join("symbiote-images");
    std::fs::create_dir_all(&dir).ok()?;
    let seq = IMAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = if let Some(n) = name {
        let safe: String = n
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!("{seq}-{safe}")
    } else {
        format!("img-{seq}.{ext}")
    };
    let path = dir.join(&file_name);
    std::fs::write(&path, bytes).ok()?;
    let title = name.map(str::to_string).unwrap_or(file_name);
    Some(DetectedImage { title, path })
}

fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"BM") {
        Some("bmp")
    } else {
        None
    }
}

/// Minimal dependency-free base64 decoder that skips ASCII whitespace.
pub fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut quad = [0u8; 4];
    let mut qlen = 0usize;
    let mut pad = 0usize;

    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            quad[qlen] = 0;
            qlen += 1;
            pad += 1;
        } else {
            quad[qlen] = val(b)?;
            qlen += 1;
        }
        if qlen == 4 {
            out.push((quad[0] << 2) | (quad[1] >> 4));
            if pad < 2 {
                out.push((quad[1] << 4) | (quad[2] >> 2));
            }
            if pad == 0 {
                out.push((quad[2] << 6) | quad[3]);
            }
            qlen = 0;
            pad = 0;
        }
    }
    if qlen != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY_PNG_B64: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aX1sAAAAASUVORK5CYII=";

    #[test]
    fn decodes_iterm_osc_1337_with_bel_and_st() {
        let mut scanner = InlineImageScanner::default();
        // "cat.png" base64 = "Y2F0LnBuZw=="
        let seq = format!("\x1b]1337;File=name=Y2F0LnBuZw==;inline=1:{TINY_PNG_B64}\x07");
        let imgs = scanner.scan(seq.as_bytes());
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].title, "cat.png");
        assert!(imgs[0].path.is_file());
        let bytes = std::fs::read(&imgs[0].path).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let _ = std::fs::remove_file(&imgs[0].path);

        // Split across arbitrary chunk boundaries with ESC \ terminator.
        let seq_st = format!("\x1b]1337;File=inline=1:{TINY_PNG_B64}\x1b\\");
        let mid = seq_st.len() / 2;
        assert!(scanner.scan(&seq_st.as_bytes()[..mid]).is_empty());
        let imgs2 = scanner.scan(&seq_st.as_bytes()[mid..]);
        assert_eq!(imgs2.len(), 1);
        let _ = std::fs::remove_file(&imgs2[0].path);
    }

    #[test]
    fn decodes_kitty_apc_single_and_chunked() {
        let mut scanner = InlineImageScanner::default();
        let mid = TINY_PNG_B64.len() / 2;
        let c1 = format!("\x1b_Ga=T,f=100,m=1;{}\x1b\\", &TINY_PNG_B64[..mid]);
        let c2 = format!("\x1b_Gm=0;{}\x1b\\", &TINY_PNG_B64[mid..]);
        assert!(scanner.scan(c1.as_bytes()).is_empty());
        let imgs = scanner.scan(c2.as_bytes());
        assert_eq!(imgs.len(), 1);
        let bytes = std::fs::read(&imgs[0].path).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let _ = std::fs::remove_file(&imgs[0].path);
    }

    #[test]
    fn ignores_kitty_queries() {
        let mut scanner = InlineImageScanner::default();
        let q = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";
        assert!(scanner.scan(q).is_empty());
    }
}
