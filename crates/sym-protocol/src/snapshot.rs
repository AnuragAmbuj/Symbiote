//! The workspace state the daemon pushes to clients.
//!
//! Panes are described as rows of [`Cell`]s that carry palette *indices*, not
//! colours. A client resolves indices against the active [`crate::Theme`] at paint
//! time, so switching theme is a repaint rather than a re-parse or a round trip.

use serde::{Deserialize, Serialize};

/// Stable identifier of a space. Never reused within a daemon run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpaceId(pub String);

/// Stable identifier of a tab.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub String);

/// Stable identifier of a tab group.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabGroupId(pub String);

/// Stable identifier of a pane.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaneId(pub String);

impl std::fmt::Display for SpaceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for TabGroupId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for PaneId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a pane was split from its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDir {
    /// New pane sits to the right; the parent keeps the left half.
    Right,
    /// New pane sits below; the parent keeps the top half.
    Down,
}

/// The layout tree of one tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Layout {
    /// A single pane filling the tab.
    Leaf {
        /// The pane.
        pane: PaneId,
    },
    /// Two children side by side (`right`) or stacked (`down`).
    Split {
        /// Direction of the first split.
        dir: SplitDir,
        /// Fraction of the space given to `first`, in `0.15..=0.85`.
        ratio: f32,
        /// Left or top child.
        first: Box<Layout>,
        /// Right or bottom child.
        second: Box<Layout>,
    },
}

impl Layout {
    /// Every pane in the tree, left to right and top to bottom.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<PaneId>) {
        match self {
            Layout::Leaf { pane } => out.push(pane.clone()),
            Layout::Split { first, second, .. } => {
                first.collect(out);
                second.collect(out);
            }
        }
    }

    /// True when `pane` is in this tree.
    pub fn contains(&self, pane: &PaneId) -> bool {
        match self {
            Layout::Leaf { pane: leaf } => leaf == pane,
            Layout::Split { first, second, .. } => first.contains(pane) || second.contains(pane),
        }
    }

    /// Number of panes.
    pub fn len(&self) -> usize {
        match self {
            Layout::Leaf { .. } => 1,
            Layout::Split { first, second, .. } => first.len() + second.len(),
        }
    }

    /// Whether the tree holds no panes (never true for a real tab).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Rebalance split ratios recursively so sibling subtrees share space proportionally.
    pub fn equalize(&mut self) {
        if let Layout::Split {
            ratio,
            first,
            second,
            ..
        } = self
        {
            first.equalize();
            second.equalize();
            let left = first.len() as f32;
            let right = second.len() as f32;
            if left + right > 0.0 {
                *ratio = left / (left + right);
            }
        }
    }

    /// Build a balanced chain of splits along `dir`.
    pub fn chain(panes: &[PaneId], dir: SplitDir) -> Option<Self> {
        match panes {
            [] => None,
            [only] => Some(Layout::Leaf { pane: only.clone() }),
            [first, rest @ ..] => {
                let total = panes.len() as f32;
                let second = Box::new(Self::chain(rest, dir)?);
                Some(Layout::Split {
                    dir,
                    ratio: 1.0 / total,
                    first: Box::new(Layout::Leaf {
                        pane: first.clone(),
                    }),
                    second,
                })
            }
        }
    }

    /// Build a tiled layout from a list of panes.
    pub fn tiled(panes: &[PaneId]) -> Option<Self> {
        match panes.len() {
            0 => None,
            1 => Some(Layout::Leaf {
                pane: panes[0].clone(),
            }),
            2 => Self::chain(panes, SplitDir::Right),
            n => {
                let cols = (n as f32).sqrt().ceil() as usize;
                let mut col_trees = Vec::new();
                for chunk in panes.chunks((n + cols - 1) / cols) {
                    if let Some(col) = Self::chain(chunk, SplitDir::Down) {
                        col_trees.push(col);
                    }
                }
                Self::combine_trees(&col_trees, SplitDir::Right)
            }
        }
    }

    fn combine_trees(trees: &[Layout], dir: SplitDir) -> Option<Self> {
        match trees {
            [] => None,
            [only] => Some(only.clone()),
            [first, rest @ ..] => {
                let total = trees.len() as f32;
                Some(Layout::Split {
                    dir,
                    ratio: 1.0 / total,
                    first: Box::new(first.clone()),
                    second: Box::new(Self::combine_trees(rest, dir)?),
                })
            }
        }
    }

    /// Arrange `panes` into a named preset (`tiled`, `even-h`, `even-v`, `main-left`, `equalize`).
    pub fn arrange(&self, preset: &str) -> Result<Self, String> {
        let panes = self.panes();
        match preset {
            "tiled" => Self::tiled(&panes).ok_or_else(|| "no panes to tile".to_string()),
            "even-h" => Self::chain(&panes, SplitDir::Right)
                .ok_or_else(|| "no panes to arrange".to_string()),
            "even-v" => {
                Self::chain(&panes, SplitDir::Down).ok_or_else(|| "no panes to arrange".to_string())
            }
            "main-left" => {
                if panes.len() <= 1 {
                    return Ok(self.clone());
                }
                let stack = Self::chain(&panes[1..], SplitDir::Down)
                    .ok_or_else(|| "no panes to arrange".to_string())?;
                Ok(Layout::Split {
                    dir: SplitDir::Right,
                    ratio: 0.6,
                    first: Box::new(Layout::Leaf {
                        pane: panes[0].clone(),
                    }),
                    second: Box::new(stack),
                })
            }
            "equalize" => {
                let mut next = self.clone();
                next.equalize();
                Ok(next)
            }
            other => Err(format!(
                "unknown layout `{other}`; expected tiled, even-h, even-v, main-left, or equalize"
            )),
        }
    }

    /// Rotate pane positions through the existing tree shape.
    pub fn rotate_panes(&self, forward: bool) -> Self {
        let mut panes = self.panes();
        if panes.len() <= 1 {
            return self.clone();
        }
        if forward {
            panes.rotate_right(1);
        } else {
            panes.rotate_left(1);
        }
        let mut iter = panes.into_iter();
        self.fill_leaves(&mut iter)
    }

    fn fill_leaves(&self, iter: &mut impl Iterator<Item = PaneId>) -> Self {
        match self {
            Layout::Leaf { pane } => Layout::Leaf {
                pane: iter.next().unwrap_or_else(|| pane.clone()),
            },
            Layout::Split {
                dir,
                ratio,
                first,
                second,
            } => Layout::Split {
                dir: *dir,
                ratio: *ratio,
                first: Box::new(first.fill_leaves(iter)),
                second: Box::new(second.fill_leaves(iter)),
            },
        }
    }

    /// Replace `target` with a split that keeps it in `first` and adds `new` in
    /// `second`. Returns `false` when `target` is not in the tree.
    pub fn split(&mut self, target: &PaneId, dir: SplitDir, new: PaneId) -> bool {
        self.split_oriented(target, dir, false, new)
    }

    /// Replace `target` with a split along `dir`, placing `new` in `first` when
    /// `new_first` is `true` (used for left/up splits) or `second` when `false`.
    pub fn split_oriented(
        &mut self,
        target: &PaneId,
        dir: SplitDir,
        new_first: bool,
        new: PaneId,
    ) -> bool {
        match self {
            Layout::Leaf { pane } if pane == target => {
                let existing = Box::new(Layout::Leaf { pane: pane.clone() });
                let inserted = Box::new(Layout::Leaf { pane: new });
                let (first, second) = if new_first {
                    (inserted, existing)
                } else {
                    (existing, inserted)
                };
                *self = Layout::Split {
                    dir,
                    ratio: 0.5,
                    first,
                    second,
                };
                true
            }
            Layout::Leaf { .. } => false,
            Layout::Split { first, second, .. } => {
                first.split_oriented(target, dir, new_first, new.clone())
                    || second.split_oriented(target, dir, new_first, new)
            }
        }
    }

    /// Remove `target`, promoting its sibling into its place. Returns `false`
    /// when the pane is not present or is the last pane in the tab.
    pub fn remove(&mut self, target: &PaneId) -> bool {
        match self {
            Layout::Leaf { .. } => false,
            Layout::Split { first, second, .. } => {
                let first_is_target = matches!(&**first, Layout::Leaf { pane } if pane == target);
                let second_is_target = matches!(&**second, Layout::Leaf { pane } if pane == target);
                if first_is_target {
                    *self = (**second).clone();
                    return true;
                }
                if second_is_target {
                    *self = (**first).clone();
                    return true;
                }
                first.remove(target) || second.remove(target)
            }
        }
    }

    /// Set the split ratio of the nearest split ancestor whose `first` subtree
    /// contains `pane` (or whose `second` subtree contains `pane` when `first`
    /// is a sibling), clamped to `0.15..=0.85`.
    pub fn set_ratio(&mut self, target: &PaneId, next_ratio: f32) -> bool {
        let clamped = next_ratio.clamp(0.15, 0.85);
        match self {
            Layout::Leaf { .. } => false,
            Layout::Split {
                ratio,
                first,
                second,
                ..
            } => {
                // Prefer adjusting the deepest split containing `target` so nested
                // splits resize locally first.
                if first.set_ratio(target, clamped) || second.set_ratio(target, clamped) {
                    return true;
                }
                if first.contains(target) || second.contains(target) {
                    *ratio = clamped;
                    return true;
                }
                false
            }
        }
    }

    /// Swap the positions of two panes in this layout tree.
    pub fn swap(&mut self, a: &PaneId, b: &PaneId) -> bool {
        if a == b || !self.contains(a) || !self.contains(b) {
            return false;
        }
        self.swap_inner(a, b);
        true
    }

    fn swap_inner(&mut self, a: &PaneId, b: &PaneId) {
        match self {
            Layout::Leaf { pane } => {
                if pane == a {
                    *pane = b.clone();
                } else if pane == b {
                    *pane = a.clone();
                }
            }
            Layout::Split { first, second, .. } => {
                first.swap_inner(a, b);
                second.swap_inner(a, b);
            }
        }
    }

    /// Compute normalized `(pane, x, y, width, height)` rectangles inside `(x, y, w, h)`.
    pub fn rects(&self, x: f32, y: f32, w: f32, h: f32) -> Vec<(PaneId, f32, f32, f32, f32)> {
        let mut out = Vec::new();
        self.collect_rects(x, y, w, h, &mut out);
        out
    }

    /// Find the nearest neighbor pane from `target` in `dir`
    /// (`"left"`, `"right"`, `"up"`, `"down"`, `"next"`, or `"prev"`).
    pub fn neighbor(&self, target: &PaneId, dir: &str) -> Option<PaneId> {
        let rects = self.rects(0.0, 0.0, 1000.0, 1000.0);
        let pos = rects.iter().position(|(id, ..)| id == target)?;
        if rects.len() < 2 {
            return None;
        }
        match dir {
            "next" => return Some(rects[(pos + 1) % rects.len()].0.clone()),
            "prev" => return Some(rects[(pos + rects.len() - 1) % rects.len()].0.clone()),
            _ => {}
        }
        let (_, ax, ay, aw, ah) = rects[pos];
        let acx = ax + aw * 0.5;
        let acy = ay + ah * 0.5;
        let mut best: Option<(f32, &PaneId)> = None;
        for &(ref id, bx, by, bw, bh) in &rects {
            if id == target {
                continue;
            }
            let bcx = bx + bw * 0.5;
            let bcy = by + bh * 0.5;
            let matches = match dir {
                "left" => bcx < acx - 1.0 && ay < by + bh && by < ay + ah,
                "right" => bcx > acx + 1.0 && ay < by + bh && by < ay + ah,
                "up" => bcy < acy - 1.0 && ax < bx + bw && bx < ax + aw,
                "down" => bcy > acy + 1.0 && ax < bx + bw && bx < ax + aw,
                _ => false,
            };
            if !matches {
                continue;
            }
            let (primary, cross) = match dir {
                "left" | "right" => ((bcx - acx).abs(), (bcy - acy).abs()),
                _ => ((bcy - acy).abs(), (bcx - acx).abs()),
            };
            let score = primary + cross * 2.0;
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, id));
            }
        }
        best.map(|(_, id)| id.clone())
    }

    fn collect_rects(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        out: &mut Vec<(PaneId, f32, f32, f32, f32)>,
    ) {
        match self {
            Layout::Leaf { pane } => out.push((pane.clone(), x, y, w, h)),
            Layout::Split {
                dir,
                ratio,
                first,
                second,
            } => match dir {
                SplitDir::Right => {
                    let first_w = w * *ratio;
                    first.collect_rects(x, y, first_w, h, out);
                    second.collect_rects(x + first_w, y, w - first_w, h, out);
                }
                SplitDir::Down => {
                    let first_h = h * *ratio;
                    first.collect_rects(x, y, w, first_h, out);
                    second.collect_rects(x, y + first_h, w, h - first_h, out);
                }
            },
        }
    }
}

/// One terminal cell after parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// The glyph. Empty for the second half of a wide character.
    pub ch: char,
    /// Foreground: a palette index or an explicit RGB value; `None` means the
    /// terminal default. Indices are resolved against the active theme at paint.
    pub fg: Option<ColorSpec>,
    /// Background, with the same rules as `fg`.
    pub bg: Option<ColorSpec>,
    /// Bold, italic, underline, and friends.
    pub attrs: Attrs,
}

impl Default for Cell {
    /// A blank cell is a space, not a NUL, so text read back from a grid is the
    /// text a person sees.
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: None,
            bg: None,
            attrs: Attrs::default(),
        }
    }
}

impl Cell {
    /// Whether this cell is an untouched blank at the start of a row.
    pub fn is_blank(&self) -> bool {
        self.ch == ' ' && self.fg.is_none() && self.bg.is_none() && self.attrs == Attrs::default()
    }
}

/// A colour that may be a palette entry or an explicit RGB value from a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ColorSpec {
    /// Index into the 256-entry palette; a theme switch re-resolves it.
    Index {
        /// Palette slot.
        index: u16,
    },
    /// Explicit 24-bit colour a program asked for; themes do not touch it.
    Rgb {
        /// Red.
        r: u8,
        /// Green.
        g: u8,
        /// Blue.
        b: u8,
    },
}

/// Cell attributes, packed so a `Cell` stays small.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Attrs(pub u16);

impl Attrs {
    /// Bold.
    pub const BOLD: Attrs = Attrs(1 << 0);
    /// Italic.
    pub const ITALIC: Attrs = Attrs(1 << 1);
    /// Underline.
    pub const UNDERLINE: Attrs = Attrs(1 << 2);
    /// Inverse (swap foreground and background at paint).
    pub const INVERSE: Attrs = Attrs(1 << 3);
    /// Dim / faint.
    pub const DIM: Attrs = Attrs(1 << 4);
    /// Strikethrough.
    pub const STRIKETHROUGH: Attrs = Attrs(1 << 5);
    /// Leading cell of a double-width character.
    pub const WIDE: Attrs = Attrs(1 << 6);
    /// Trailing spacer cell of a double-width character.
    pub const WIDE_SPACER: Attrs = Attrs(1 << 7);
    /// Concealed / invisible text.
    pub const HIDDEN: Attrs = Attrs(1 << 8);

    /// Whether every flag in `other` is set.
    pub fn contains(self, other: Attrs) -> bool {
        self.0 & other.0 == other.0
    }

    /// Union of two attribute sets.
    pub fn union(self, other: Attrs) -> Attrs {
        Attrs(self.0 | other.0)
    }
}

impl std::ops::BitOr for Attrs {
    type Output = Attrs;

    fn bitor(self, rhs: Attrs) -> Attrs {
        self.union(rhs)
    }
}

/// Cursor shape in a pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    /// Filled box.
    #[default]
    Block,
    /// Vertical bar.
    Bar,
    /// Underline.
    Underline,
}

/// What an agent in a pane reports about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentState {
    /// No agent in this pane.
    Idle,
    /// Working without needing the human.
    Working,
    /// Blocked on a human decision.
    NeedsInput,
    /// Finished its task.
    Done,
    /// Exited with a failure.
    Failed,
}

/// Supported coding-agent CLIs whose sessions can be listed and resumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Anthropic Claude Code (`claude`).
    ClaudeCode,
    /// OpenCode (`opencode`).
    OpenCode,
    /// Google Antigravity (`agy`).
    Antigravity,
    /// Any other agent adapter added later.
    #[serde(other)]
    Other,
}

impl AgentKind {
    /// Canonical short identifier used on the wire and in CLI flags.
    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude",
            AgentKind::OpenCode => "opencode",
            AgentKind::Antigravity => "antigravity",
            AgentKind::Other => "other",
        }
    }

    /// Human-readable label shown in the UI.
    pub fn display_name(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Antigravity => "Antigravity",
            AgentKind::Other => "Other",
        }
    }

    /// Parse a case-insensitive agent name or CLI alias.
    pub fn from_str_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" | "claude_code" => Some(AgentKind::ClaudeCode),
            "opencode" | "open-code" | "open_code" => Some(AgentKind::OpenCode),
            "antigravity" | "agy" => Some(AgentKind::Antigravity),
            _ => None,
        }
    }

    /// Build the `(program, args)` tuple to resume a specific session ID.
    pub fn resume_command(self, session_id: &str) -> Option<(&'static str, Vec<String>)> {
        let id = session_id.trim();
        if id.is_empty() {
            return None;
        }
        match self {
            AgentKind::ClaudeCode => Some(("claude", vec!["--resume".to_string(), id.to_string()])),
            AgentKind::OpenCode => Some(("opencode", vec!["-s".to_string(), id.to_string()])),
            AgentKind::Antigravity => {
                Some(("agy", vec!["--conversation".to_string(), id.to_string()]))
            }
            AgentKind::Other => None,
        }
    }

    /// Build a POSIX-quoted shell command line to resume `session_id`.
    pub fn resume_shell_line(self, session_id: &str) -> Option<String> {
        let (prog, args) = self.resume_command(session_id)?;
        let mut parts = Vec::with_capacity(1 + args.len());
        parts.push(prog.to_string());
        for arg in args {
            let escaped = arg.replace('\'', "'\\''");
            parts.push(format!("'{escaped}'"));
        }
        Some(parts.join(" "))
    }
}

/// Active or last-known agent session bound to a pane for automatic restore.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneAgentSession {
    /// Which agent owns the session.
    pub agent: AgentKind,
    /// Agent-native session or conversation identifier.
    pub session_id: String,
    /// Optional human-readable session title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// One discoverable historical session from a coding agent's local storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionSummary {
    /// Agent-native session or conversation ID.
    pub id: String,
    /// Which agent produced this session.
    pub agent: AgentKind,
    /// Human-readable title or first prompt snippet.
    pub title: String,
    /// Project working directory associated with the session, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Unix epoch milliseconds when the session was last updated.
    pub updated_at_ms: u64,
    /// Optional status reported by the agent (e.g. "active", "idle").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// Mouse reporting mode requested by the running terminal application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseMode {
    /// Mouse reporting is off; clicks select text locally.
    #[default]
    None,
    /// Click / press-release reporting (`?9h` / `?1000h`).
    Click,
    /// Button-event drag reporting (`?1002h`).
    Drag,
    /// Any-event motion reporting (`?1003h`).
    Motion,
}

/// A semantic command span recorded from OSC 133 prompt/command/output markers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandBlock {
    /// Command text when captured.
    #[serde(default)]
    pub command: String,
    /// Exit status reported by OSC 133;D, if finished.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Unix timestamp (seconds) when the command started.
    #[serde(default)]
    pub started_at: u64,
    /// Unix timestamp (seconds) when the command finished.
    #[serde(default)]
    pub finished_at: Option<u64>,
    /// Brief summary of output or status.
    #[serde(default)]
    pub summary: String,
}

/// A named text buffer in the daemon's snippet stack (separate from the OS clipboard).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedBuffer {
    /// Unique buffer name.
    pub name: String,
    /// Buffer contents.
    pub text: String,
    /// Unix timestamp (seconds) when the buffer was created or updated.
    #[serde(default)]
    pub updated_at: u64,
}

/// An ephemeral floating overlay shown above the workspace without altering splits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupSnapshot {
    /// Overlay title.
    pub title: String,
    /// Text body displayed inside the popup.
    #[serde(default)]
    pub body: String,
    /// Optional pane id backing an interactive popup.
    #[serde(default)]
    pub pane_id: Option<PaneId>,
    /// Unix timestamp (seconds) when the popup opened.
    #[serde(default)]
    pub opened_at: u64,
}

/// A pending agent action awaiting human approval in the Attention Inbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    /// Unique approval id.
    pub id: String,
    /// Manifest command waiting for approval (e.g. `pane.send`, `pane.close`).
    pub command: String,
    /// Command arguments as key/value pairs.
    #[serde(default)]
    pub args: Vec<(String, String)>,
    /// Target pane id when applicable.
    #[serde(default)]
    pub pane_id: Option<PaneId>,
    /// Short human-readable reason the policy gated this action.
    #[serde(default)]
    pub reason: String,
    /// Unix timestamp (seconds) when the request was queued.
    #[serde(default)]
    pub created_at: u64,
}

/// An OSC 8 hyperlink span inside the visible viewport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HyperlinkSpan {
    /// Viewport row index.
    pub row: usize,
    /// Inclusive starting column.
    pub start_col: usize,
    /// Inclusive ending column.
    pub end_col: usize,
    /// Target URI (e.g. `https://...` or `file://...`).
    pub uri: String,
}

/// The visible screen of one pane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaneSnapshot {
    /// Pane identity.
    pub id: PaneId,
    /// Title shown in the tab strip and sidebar.
    pub title: String,
    /// Current working directory, when known (from OSC 7 or child process).
    #[serde(default)]
    pub cwd: Option<String>,
    /// Current git branch or short detached SHA in `cwd`, when inside a git repo.
    #[serde(default)]
    pub git_branch: Option<String>,
    /// Grid width in cells.
    pub cols: usize,
    /// Grid height in cells.
    pub rows: usize,
    /// Row-major cells, `rows * cols` long.
    pub cells: Vec<Cell>,
    /// Cursor column.
    pub cursor_col: usize,
    /// Cursor row.
    pub cursor_row: usize,
    /// Whether the cursor is visible.
    pub cursor_visible: bool,
    /// Cursor shape.
    pub cursor_shape: CursorShape,
    /// Lines of scrollback available above the viewport.
    pub scrollback: usize,
    /// How far the viewport is scrolled up from the live bottom.
    pub scrolled_up: usize,
    /// Active terminal mouse reporting mode.
    #[serde(default)]
    pub mouse_mode: MouseMode,
    /// Whether SGR (`?1006h`) extended mouse encoding is active.
    #[serde(default)]
    pub mouse_sgr: bool,
    /// Agent state, when a pane is running an agent that reports it.
    pub agent: AgentState,
    /// Short agent detail, e.g. "reading src/main.rs".
    pub agent_detail: String,
    /// Agent session bound to this pane for automatic restore, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<PaneAgentSession>,
    /// Whether the foreground process is still running.
    pub running: bool,
    /// Number of terminal bell (`\x07`) events seen in this pane.
    #[serde(default)]
    pub bell_count: u64,
    /// OSC 8 hyperlinks visible in the current viewport.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<HyperlinkSpan>,
    /// Exit code of the foreground process once exited (when known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Whether this pane stays open after its process exits.
    #[serde(default)]
    pub remain_on_exit: bool,
    /// Whether background output marks this pane as having unseen activity.
    #[serde(default)]
    pub monitor_activity: bool,
    /// Silence threshold (ms) for activity monitoring, if enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor_silence_ms: Option<u64>,
    /// Set when monitored activity or silence triggered since the last focus.
    #[serde(default)]
    pub has_activity: bool,
    /// Recent OSC 133 semantic command blocks for this pane.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandBlock>,
    /// Number of modified/untracked files in this pane's git repo (when known).
    #[serde(default)]
    pub git_dirty_count: usize,
    /// Lines added vs HEAD in this pane's git repo (when known).
    #[serde(default)]
    pub git_added: usize,
    /// Lines deleted vs HEAD in this pane's git repo (when known).
    #[serde(default)]
    pub git_deleted: usize,
    /// When set, this pane displays an image file instead of a PTY grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
}

impl PaneSnapshot {
    /// The text of one row, with trailing blanks trimmed.
    pub fn row_text(&self, row: usize) -> String {
        if row >= self.rows {
            return String::new();
        }
        let start = row * self.cols;
        let end = start + self.cols;
        let mut line: String = self.cells[start..end].iter().map(|cell| cell.ch).collect();
        while line.ends_with(' ') {
            line.pop();
        }
        line
    }

    /// The whole visible screen as text, trailing blank lines removed.
    pub fn text(&self) -> String {
        let mut lines: Vec<String> = (0..self.rows).map(|row| self.row_text(row)).collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        if lines.is_empty() {
            // A blank screen is empty text, not one empty line: a caller that
            // dumps a fresh pane should print nothing at all.
            return String::new();
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

/// A named, colour-coded group of tabs inside a space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroupSnapshot {
    /// Group identity.
    pub id: TabGroupId,
    /// Display title.
    pub title: String,
    /// Named colour (`blue`, `cyan`, `violet`, `green`, `amber`, `rose`) or `#rrggbb`.
    #[serde(default)]
    pub color: String,
    /// Whether the group's tabs are collapsed in the tab strip.
    #[serde(default)]
    pub collapsed: bool,
}

/// One tab: a layout tree plus its panes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabSnapshot {
    /// Tab identity.
    pub id: TabId,
    /// Tab title.
    pub title: String,
    /// Optional tab group that owns this tab.
    #[serde(default)]
    pub group: Option<TabGroupId>,
    /// Optional zoomed pane occupying the entire tab area.
    #[serde(default)]
    pub zoomed: Option<PaneId>,
    /// Layout of the panes.
    pub layout: Layout,
    /// The focused pane inside this tab.
    pub focused: PaneId,
    /// The panes themselves, in layout order.
    pub panes: Vec<PaneSnapshot>,
    /// When true, keystrokes typed into the focused pane broadcast to all panes in this tab.
    #[serde(default)]
    pub sync_panes: bool,
}

impl TabSnapshot {
    /// The snapshot of one pane.
    pub fn pane(&self, id: &PaneId) -> Option<&PaneSnapshot> {
        self.panes.iter().find(|pane| &pane.id == id)
    }
}

/// Connection status of a configured remote box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteBoxStatus {
    /// Not connected.
    #[default]
    Disconnected,
    /// Establishing an SSH session.
    Connecting,
    /// Active SSH session.
    Connected,
    /// Last connection attempt failed.
    Error,
}

/// A configured remote SSH host ("box").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteBoxSnapshot {
    /// Stable box identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// SSH host (e.g. `user@host` or SSH config alias).
    pub host: String,
    /// Optional SSH port.
    #[serde(default)]
    pub port: Option<u16>,
    /// Current connection status.
    #[serde(default)]
    pub status: RemoteBoxStatus,
    /// Human-readable status detail or error message.
    #[serde(default)]
    pub detail: String,
    /// Optional SSH identity file (`-i`).
    #[serde(default)]
    pub identity_file: Option<String>,
    /// Optional OpenSSH config file (`-F`).
    #[serde(default)]
    pub ssh_config: Option<String>,
    /// Whether a password is stored in the OS native keyring.
    #[serde(default)]
    pub has_password: bool,
    /// Whether to keep SSH ControlMaster alive and auto-relogin.
    #[serde(default)]
    pub auto_reconnect: bool,
}

/// One space: a named group of tabs, the unit the sidebar shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceSnapshot {
    /// Space identity.
    pub id: SpaceId,
    /// Space name.
    pub name: String,
    /// Tab groups defined in this space.
    #[serde(default)]
    pub groups: Vec<TabGroupSnapshot>,
    /// Tabs, in strip order.
    pub tabs: Vec<TabSnapshot>,
    /// The active tab.
    pub active_tab: Option<TabId>,
    /// Remote box ID if this space is bound to a remote SSH box.
    #[serde(default)]
    pub remote_box: Option<String>,
}

impl SpaceSnapshot {
    /// Find a tab group by id.
    pub fn group(&self, id: &TabGroupId) -> Option<&TabGroupSnapshot> {
        self.groups.iter().find(|group| &group.id == id)
    }

    /// The active tab, if any.
    pub fn active(&self) -> Option<&TabSnapshot> {
        let id = self.active_tab.as_ref()?;
        self.tabs.iter().find(|tab| &tab.id == id)
    }

    /// How many panes are running an agent that needs the human.
    pub fn panes_needing_input(&self) -> usize {
        self.tabs
            .iter()
            .flat_map(|tab| &tab.panes)
            .filter(|pane| pane.agent == AgentState::NeedsInput)
            .count()
    }
}

/// The whole workspace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    /// Monotonic revision; clients ignore snapshots older than what they hold.
    pub revision: u64,
    /// Spaces, in sidebar order.
    pub spaces: Vec<SpaceSnapshot>,
    /// The focused space.
    pub active_space: Option<SpaceId>,
    /// The focused pane anywhere in the workspace.
    pub focused_pane: Option<PaneId>,
    /// Resolved appearance, so a client never needs a second round trip.
    pub theme: crate::Theme,
    /// Most recent OSC 52 clipboard text written by a pane.
    #[serde(default)]
    pub clipboard: Option<String>,
    /// Monotonic counter incremented whenever `clipboard` changes.
    #[serde(default)]
    pub clipboard_seq: u64,
    /// Configured remote SSH boxes.
    #[serde(default)]
    pub boxes: Vec<RemoteBoxSnapshot>,
    /// Named human/agent snippet stack (separate from OS clipboard).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buffers: Vec<NamedBuffer>,
    /// Ephemeral floating overlay above the workspace, if open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<PopupSnapshot>,
    /// Pending agent actions gated by the daemon approval policy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_approvals: Vec<ApprovalRequest>,
}

impl WorkspaceSnapshot {
    /// An empty workspace.
    pub fn empty(theme: crate::Theme) -> Self {
        Self {
            revision: 0,
            spaces: Vec::new(),
            active_space: None,
            focused_pane: None,
            theme,
            clipboard: None,
            clipboard_seq: 0,
            boxes: Vec::new(),
            buffers: Vec::new(),
            popup: None,
            pending_approvals: Vec::new(),
        }
    }

    /// Find a space by id.
    pub fn space(&self, id: &SpaceId) -> Option<&SpaceSnapshot> {
        self.spaces.iter().find(|space| &space.id == id)
    }

    /// Find a space by id, mutably.
    pub fn space_mut(&mut self, id: &SpaceId) -> Option<&mut SpaceSnapshot> {
        self.spaces.iter_mut().find(|space| &space.id == id)
    }

    /// Find the space whose id or name matches `needle`.
    pub fn resolve_space(&self, needle: &str) -> Option<&SpaceSnapshot> {
        self.spaces
            .iter()
            .find(|space| space.id.0 == needle)
            .or_else(|| self.spaces.iter().find(|space| space.name == needle))
    }

    /// Find a tab by id across all spaces.
    pub fn find_tab(&self, id: &TabId) -> Option<(&SpaceSnapshot, &TabSnapshot)> {
        self.spaces.iter().find_map(|space| {
            space
                .tabs
                .iter()
                .find(|tab| &tab.id == id)
                .map(|tab| (space, tab))
        })
    }

    /// Find a pane and the tab and space that own it.
    pub fn find_pane(&self, id: &PaneId) -> Option<(&SpaceSnapshot, &TabSnapshot, &PaneSnapshot)> {
        self.spaces.iter().find_map(|space| {
            space
                .tabs
                .iter()
                .find_map(|tab| tab.pane(id).map(|pane| (space, tab, pane)))
        })
    }

    /// Total panes in the workspace.
    pub fn pane_count(&self) -> usize {
        self.spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .map(|tab| tab.panes.len())
            .sum()
    }

    /// Panes whose agent needs the human, for the inbox badge.
    pub fn needing_input(&self) -> usize {
        self.spaces
            .iter()
            .map(SpaceSnapshot::panes_needing_input)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> PaneId {
        PaneId(id.to_string())
    }

    #[test]
    fn split_then_remove_restores_the_original_layout() {
        let mut layout = Layout::Leaf {
            pane: pane("pane-1"),
        };
        assert!(layout.split(&pane("pane-1"), SplitDir::Right, pane("pane-2")));
        assert_eq!(layout.panes(), vec![pane("pane-1"), pane("pane-2")]);
        assert!(layout.remove(&pane("pane-2")));
        assert_eq!(
            layout,
            Layout::Leaf {
                pane: pane("pane-1")
            }
        );
    }

    #[test]
    fn removing_the_first_child_promotes_the_second() {
        let mut layout = Layout::Leaf { pane: pane("a") };
        layout.split(&pane("a"), SplitDir::Right, pane("b"));
        layout.split(&pane("b"), SplitDir::Down, pane("c"));
        assert_eq!(layout.len(), 3);
        assert!(layout.remove(&pane("a")));
        assert_eq!(layout.panes(), vec![pane("b"), pane("c")]);
        assert!(!layout.contains(&pane("a")));
    }

    #[test]
    fn removing_a_pane_that_is_not_there_changes_nothing() {
        let mut layout = Layout::Leaf { pane: pane("a") };
        layout.split(&pane("a"), SplitDir::Down, pane("b"));
        let before = layout.clone();
        assert!(!layout.remove(&pane("zzz")));
        assert_eq!(layout, before);
    }

    #[test]
    fn the_last_pane_cannot_be_removed_from_a_tab() {
        let mut layout = Layout::Leaf { pane: pane("only") };
        assert!(!layout.remove(&pane("only")));
        assert_eq!(layout.panes(), vec![pane("only")]);
    }

    #[test]
    fn splitting_a_pane_outside_the_tree_reports_false() {
        let mut layout = Layout::Leaf { pane: pane("a") };
        assert!(!layout.split(&pane("b"), SplitDir::Right, pane("c")));
    }

    #[test]
    fn layout_survives_a_json_round_trip() {
        let mut layout = Layout::Leaf { pane: pane("a") };
        layout.split(&pane("a"), SplitDir::Right, pane("b"));
        layout.split(&pane("b"), SplitDir::Down, pane("c"));
        let json = serde_json::to_string(&layout).expect("serialize");
        let back: Layout = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, layout);
        assert_eq!(back.panes().len(), 3);
    }

    fn snapshot_of(text: &[&str], cols: usize, rows: usize) -> PaneSnapshot {
        let mut cells = vec![
            Cell {
                ch: ' ',
                ..Cell::default()
            };
            cols * rows
        ];
        for (row, line) in text.iter().enumerate().take(rows) {
            for (col, ch) in line.chars().take(cols).enumerate() {
                cells[row * cols + col] = Cell {
                    ch,
                    ..Cell::default()
                };
            }
        }
        PaneSnapshot {
            id: pane("p1"),
            title: "shell".into(),
            cwd: None,
            git_branch: None,
            cols,
            rows,
            cells,
            cursor_col: 0,
            cursor_row: 0,
            cursor_visible: true,
            cursor_shape: CursorShape::Block,
            scrollback: 0,
            scrolled_up: 0,
            mouse_mode: MouseMode::None,
            mouse_sgr: false,
            agent: AgentState::Idle,
            agent_detail: String::new(),
            agent_session: None,
            running: true,
            bell_count: 0,
            hyperlinks: Vec::new(),
            exit_code: None,
            remain_on_exit: false,
            monitor_activity: false,
            monitor_silence_ms: None,
            has_activity: false,
            commands: Vec::new(),
            git_dirty_count: 0,
            git_added: 0,
            git_deleted: 0,
            image_path: None,
        }
    }

    #[test]
    fn pane_text_trims_trailing_blanks_and_blank_lines() {
        let pane = snapshot_of(&["hello   ", "", "", ""], 8, 4);
        assert_eq!(pane.row_text(0), "hello");
        assert_eq!(pane.text(), "hello\n");
    }

    #[test]
    fn pane_text_keeps_interior_spacing() {
        let pane = snapshot_of(&["a  b"], 4, 1);
        assert_eq!(pane.text(), "a  b\n");
    }

    #[test]
    fn attrs_compose_with_bit_or_and_contains() {
        let attrs = Attrs::BOLD | Attrs::UNDERLINE;
        assert!(attrs.contains(Attrs::BOLD));
        assert!(attrs.contains(Attrs::UNDERLINE));
        assert!(!attrs.contains(Attrs::ITALIC));
        assert!(attrs.contains(Attrs::default()));
    }

    #[test]
    fn workspace_lookups_find_every_level() {
        let theme = crate::Theme::default();
        let mut workspace = WorkspaceSnapshot::empty(theme);
        let mut layout = Layout::Leaf {
            pane: pane("pane-1"),
        };
        layout.split(&pane("pane-1"), SplitDir::Right, pane("pane-2"));
        let mut first = snapshot_of(&["$ ls"], 8, 2);
        first.id = pane("pane-1");
        let mut second = snapshot_of(&["$ htop"], 8, 2);
        second.id = pane("pane-2");
        second.agent = AgentState::NeedsInput;
        workspace.spaces.push(SpaceSnapshot {
            id: SpaceId("space-1".into()),
            name: "backend".into(),
            groups: vec![TabGroupSnapshot {
                id: TabGroupId("group-1".into()),
                title: "api".into(),
                color: "blue".into(),
                collapsed: false,
            }],
            tabs: vec![TabSnapshot {
                id: TabId("tab-1".into()),
                title: "zsh".into(),
                group: Some(TabGroupId("group-1".into())),
                zoomed: None,
                sync_panes: false,
                layout,
                focused: pane("pane-2"),
                panes: vec![first, second],
            }],
            active_tab: Some(TabId("tab-1".into())),
            remote_box: None,
        });
        workspace.active_space = Some(SpaceId("space-1".into()));

        assert_eq!(workspace.pane_count(), 2);
        assert_eq!(workspace.needing_input(), 1);
        assert_eq!(
            workspace.spaces[0]
                .group(&TabGroupId("group-1".into()))
                .expect("group")
                .title,
            "api"
        );
        assert_eq!(
            workspace.resolve_space("backend").expect("by name").name,
            "backend"
        );
        assert_eq!(
            workspace.resolve_space("space-1").expect("by id").name,
            "backend"
        );
        assert!(workspace.resolve_space("nope").is_none());
        let (space, tab, found) = workspace.find_pane(&pane("pane-2")).expect("pane");
        assert_eq!(space.name, "backend");
        assert_eq!(tab.title, "zsh");
        assert_eq!(found.text(), "$ htop\n");
        assert!(workspace.find_tab(&TabId("tab-1".into())).is_some());
        assert!(workspace.find_tab(&TabId("tab-9".into())).is_none());
    }

    #[test]
    fn layout_swap_set_ratio_and_rects_work() {
        let mut layout = Layout::Leaf { pane: pane("a") };
        layout.split(&pane("a"), SplitDir::Right, pane("b"));
        assert!(layout.set_ratio(&pane("a"), 0.7));
        let rects = layout.rects(0.0, 0.0, 100.0, 50.0);
        assert_eq!(rects.len(), 2);
        assert!((rects[0].3 - 70.0).abs() < 0.01);
        assert!((rects[1].1 - 70.0).abs() < 0.01);
        assert!(layout.swap(&pane("a"), &pane("b")));
        assert_eq!(layout.panes(), vec![pane("b"), pane("a")]);
    }

    #[test]
    fn legacy_snapshots_deserialize_with_default_new_fields() {
        let json = serde_json::json!({
            "revision": 3,
            "spaces": [{
                "id": "s1",
                "name": "main",
                "tabs": [{
                    "id": "t1",
                    "title": "zsh",
                    "layout": { "kind": "leaf", "pane": "p1" },
                    "focused": "p1",
                    "panes": [{
                        "id": "p1",
                        "title": "zsh",
                        "cols": 2,
                        "rows": 1,
                        "cells": [],
                        "cursor_col": 0,
                        "cursor_row": 0,
                        "cursor_visible": true,
                        "cursor_shape": "block",
                        "scrollback": 0,
                        "scrolled_up": 0,
                        "agent": "idle",
                        "agent_detail": "",
                        "running": true
                    }]
                }],
                "active_tab": "t1"
            }],
            "active_space": "s1",
            "focused_pane": "p1",
            "theme": crate::Theme::default()
        });
        let snap: WorkspaceSnapshot = serde_json::from_value(json).expect("deserialize legacy");
        assert_eq!(snap.clipboard, None);
        assert_eq!(snap.clipboard_seq, 0);
        let p = &snap.spaces[0].tabs[0].panes[0];
        assert_eq!(p.cwd, None);
        assert_eq!(p.git_branch, None);
        assert_eq!(p.mouse_mode, MouseMode::None);
        assert!(!p.mouse_sgr);
    }

    #[test]
    fn split_oriented_and_neighbor_navigation_work() {
        let mut layout = Layout::Leaf { pane: pane("p1") };
        assert!(layout.split_oriented(&pane("p1"), SplitDir::Right, true, pane("left")));
        assert_eq!(layout.panes(), vec![pane("left"), pane("p1")]);
        assert!(layout.split_oriented(&pane("p1"), SplitDir::Down, true, pane("top")));
        assert_eq!(layout.panes(), vec![pane("left"), pane("top"), pane("p1")]);
        assert_eq!(layout.neighbor(&pane("p1"), "left"), Some(pane("left")));
        assert_eq!(layout.neighbor(&pane("p1"), "up"), Some(pane("top")));
        assert_eq!(layout.neighbor(&pane("top"), "down"), Some(pane("p1")));
        assert_eq!(layout.neighbor(&pane("left"), "right"), Some(pane("top")));
        assert_eq!(layout.neighbor(&pane("left"), "prev"), Some(pane("p1")));
        assert_eq!(layout.neighbor(&pane("p1"), "next"), Some(pane("left")));
    }

    #[test]
    fn remote_box_snapshot_round_trips_and_defaults() {
        assert_eq!(RemoteBoxStatus::default(), RemoteBoxStatus::Disconnected);
        let box_snap = RemoteBoxSnapshot {
            id: "box-1".into(),
            name: "prod".into(),
            host: "ubuntu@10.0.0.5".into(),
            port: Some(2222),
            status: RemoteBoxStatus::Connected,
            detail: "connected".into(),
            identity_file: Some("~/.ssh/id_ed25519".into()),
            ssh_config: Some("~/.ssh/config-build".into()),
            has_password: false,
            auto_reconnect: true,
        };
        let json = serde_json::to_string(&box_snap).expect("serialize RemoteBoxSnapshot");
        let back: RemoteBoxSnapshot =
            serde_json::from_str(&json).expect("deserialize RemoteBoxSnapshot");
        assert_eq!(back, box_snap);

        // Backwards compatibility: SpaceSnapshot without remote_box, WorkspaceSnapshot without boxes
        let legacy_space = serde_json::json!({
            "id": "space-1",
            "name": "main",
            "tabs": [],
            "active_tab": null
        });
        let space: SpaceSnapshot = serde_json::from_value(legacy_space).expect("legacy space");
        assert_eq!(space.remote_box, None);
    }
}
