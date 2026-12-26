//! Streaming parser for the Program Status Protocol (`OSC 7501`).
//!
//! Wire format:
//! ```text
//! ESC ] 7501 ; state=<state>[:key=value...] (BEL | ESC \)
//! ```
//!
//! Supported states: `idle`, `working`, `blocked`, `done`, `error`.
//! Supported keys: `state`, `kind` (`permission`, `question`, `auth`, ...),
//! `app`, `progress` (`0..=100`), and base64-encoded `msg`.

use sym_protocol::AgentState;

use crate::image_scan::decode_base64;

const MAX_OSC_BYTES: usize = 16 * 1024;
const PREFIX: &[u8] = b"7501;";

#[derive(Clone, Debug, Default)]
enum ScanState {
    #[default]
    Ground,
    Esc,
    Osc(Vec<u8>),
    OscEsc(Vec<u8>),
}

/// One parsed `OSC 7501` status update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: AgentState,
    pub kind: Option<String>,
    pub app: Option<String>,
    pub progress: Option<u8>,
    pub msg: Option<String>,
}

impl ProgramStatus {
    /// Format a compact single-line detail string for `PaneSnapshot::agent_detail`.
    pub fn format_detail(&self) -> String {
        let mut parts = Vec::new();
        if let Some(app) = self.app.as_deref().filter(|s| !s.is_empty()) {
            parts.push(app.to_string());
        }
        if let Some(pct) = self.progress {
            parts.push(format!("{pct}%"));
        }
        if let Some(msg) = self.msg.as_deref().filter(|s| !s.is_empty()) {
            parts.push(msg.to_string());
        } else if let Some(kind) = self.kind.as_deref().filter(|s| !s.is_empty()) {
            parts.push(kind.to_string());
        }
        parts.join(" · ")
    }
}

/// Per-pane streaming scanner for `OSC 7501` sequences.
#[derive(Clone, Debug, Default)]
pub struct Osc7501Scanner {
    state: ScanState,
}

impl Osc7501Scanner {
    /// Feed a chunk of raw PTY output bytes and return completed status updates.
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<ProgramStatus> {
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
                    0x1b => ScanState::Esc,
                    _ => ScanState::Ground,
                },
                ScanState::Osc(mut buf) => {
                    if b == 0x07 {
                        if let Some(status) = parse_osc7501(&buf) {
                            out.push(status);
                        }
                        ScanState::Ground
                    } else if b == 0x1b {
                        ScanState::OscEsc(buf)
                    } else if buf.len() < MAX_OSC_BYTES {
                        if buf.len() < PREFIX.len() && b != PREFIX[buf.len()] {
                            ScanState::Ground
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
                        if let Some(status) = parse_osc7501(&buf) {
                            out.push(status);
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
}

fn parse_osc7501(buf: &[u8]) -> Option<ProgramStatus> {
    let rest = buf.strip_prefix(PREFIX)?;
    let text = std::str::from_utf8(rest).ok()?;

    let mut state: Option<AgentState> = None;
    let mut kind: Option<String> = None;
    let mut app: Option<String> = None;
    let mut progress: Option<u8> = None;
    let mut msg: Option<String> = None;

    for pair in text.split(':') {
        let Some((key, val)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "state" => {
                state = match val {
                    "idle" => Some(AgentState::Idle),
                    "working" => Some(AgentState::Working),
                    "blocked" => Some(AgentState::NeedsInput),
                    "done" => Some(AgentState::Done),
                    "error" => Some(AgentState::Failed),
                    _ => None,
                };
            }
            "kind" if !val.is_empty() => kind = Some(sanitize_single_line(val)),
            "app" if !val.is_empty() => app = Some(sanitize_single_line(val)),
            "progress" => {
                if let Ok(pct) = val.parse::<u8>() {
                    progress = Some(pct.min(100));
                }
            }
            "msg" if !val.is_empty() => {
                if let Some(decoded) = decode_base64(val.as_bytes())
                    && let Ok(s) = String::from_utf8(decoded)
                {
                    let clean = sanitize_single_line(&s);
                    if !clean.is_empty() {
                        msg = Some(clean);
                    }
                }
            }
            _ => {}
        }
    }

    Some(ProgramStatus {
        state: state?,
        kind,
        app,
        progress,
        msg,
    })
}

fn sanitize_single_line(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_blocked_with_base64_msg_and_st_terminator() {
        let mut scanner = Osc7501Scanner::default();
        let seq = b"\x1b]7501;state=blocked:kind=permission:app=terraform:msg=QXBwbHkgMyB0byBhZGQsIDEgdG8gY2hhbmdlLCAwIHRvIGRlc3Ryb3k/\x1b\\";
        let out = scanner.scan(seq);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].state, AgentState::NeedsInput);
        assert_eq!(out[0].kind.as_deref(), Some("permission"));
        assert_eq!(out[0].app.as_deref(), Some("terraform"));
        assert_eq!(
            out[0].msg.as_deref(),
            Some("Apply 3 to add, 1 to change, 0 to destroy?")
        );
        assert_eq!(
            out[0].format_detail(),
            "terraform · Apply 3 to add, 1 to change, 0 to destroy?"
        );
    }

    #[test]
    fn parses_chunked_working_progress_with_bel() {
        let mut scanner = Osc7501Scanner::default();
        let seq = b"\x1b]7501;state=working:app=cargo:progress=62\x07";
        let mid = seq.len() / 2;
        assert!(scanner.scan(&seq[..mid]).is_empty());
        let out = scanner.scan(&seq[mid..]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].state, AgentState::Working);
        assert_eq!(out[0].progress, Some(62));
        assert_eq!(out[0].format_detail(), "cargo · 62%");
    }

    #[test]
    fn maps_all_states_and_ignores_invalid() {
        let mut scanner = Osc7501Scanner::default();
        let stream = b"\x1b]7501;state=idle\x07\x1b]7501;state=done\x07\x1b]7501;state=error\x07\x1b]7501;state=bogus\x07\x1b]7;file:///tmp\x07";
        let out = scanner.scan(stream);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].state, AgentState::Idle);
        assert_eq!(out[1].state, AgentState::Done);
        assert_eq!(out[2].state, AgentState::Failed);
    }
}
