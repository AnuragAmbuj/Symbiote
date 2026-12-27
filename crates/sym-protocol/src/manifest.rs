//! `manifest/v1`: the one command registry.
//!
//! Every user-facing action in Symbiote is a command in this list. The desktop UI
//! does not have a private path to the daemon, and neither does an agent: the CLI
//! subcommands, the MCP tools and the generated skill documentation are all
//! projections of [`COMMANDS`]. Adding a capability means adding a command here,
//! which is why an agent can do anything a human can.

use serde::Serialize;

/// Version string of the command manifest. Bumped only on a breaking change.
pub const MANIFEST_VERSION: &str = "manifest/v1";

/// How a command argument is typed and validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgKind {
    /// Free-form text.
    Text,
    /// A signed integer.
    Number,
    /// A finite floating-point or integer number.
    Float,
    /// An identifier such as `pane-2`.
    Id,
    /// One of a fixed set of values.
    Enum(&'static [&'static str]),
}

impl ArgKind {
    /// Name used in the JSON manifest.
    pub fn name(self) -> &'static str {
        match self {
            ArgKind::Text => "text",
            ArgKind::Number | ArgKind::Float => "number",
            ArgKind::Id => "id",
            ArgKind::Enum(values) => {
                // Report the first value's shape; the full list travels separately.
                if values.len() == 2 && values.contains(&"true") {
                    "boolean"
                } else {
                    "enum"
                }
            }
        }
    }
}

/// One argument of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ArgSpec {
    /// Argument name as accepted on the wire and typed by a human as a flag.
    pub name: &'static str,
    /// Type and validation rule.
    pub kind: ArgKind,
    /// Whether the argument must be supplied.
    pub required: bool,
    /// Value used when the argument is omitted.
    pub default: Option<&'static str>,
    /// One sentence a human or an agent reads to know what to pass.
    pub summary: &'static str,
}

impl ArgSpec {
    const fn required(name: &'static str, kind: ArgKind, summary: &'static str) -> Self {
        Self {
            name,
            kind,
            required: true,
            default: None,
            summary,
        }
    }

    const fn optional(
        name: &'static str,
        kind: ArgKind,
        default: &'static str,
        summary: &'static str,
    ) -> Self {
        Self {
            name,
            kind,
            required: false,
            default: Some(default),
            summary,
        }
    }

    /// The values an `Enum` argument accepts.
    pub fn values(&self) -> &'static [&'static str] {
        match self.kind {
            ArgKind::Enum(values) => values,
            _ => &[],
        }
    }
}

/// One command in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CommandSpec {
    /// Dotted command name, e.g. `pane.split`.
    pub name: &'static str,
    /// Grouping for `sym commands` and for the generated skill doc.
    pub category: &'static str,
    /// One sentence describing the effect.
    pub summary: &'static str,
    /// Arguments, in the order a human would type them.
    pub args: &'static [ArgSpec],
    /// Whether the command changes daemon state (`false` for pure reads).
    pub mutates: bool,
}

/// Every command Symbiote understands, sorted by name.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "agent.history",
        category: "agent",
        summary: "List recent resumable sessions across Claude Code, OpenCode, and Antigravity",
        args: &[
            ArgSpec::optional(
                "agent",
                ArgKind::Enum(&["all", "claude", "opencode", "antigravity"]),
                "all",
                "Filter sessions by agent kind",
            ),
            ArgSpec::optional(
                "limit",
                ArgKind::Number,
                "50",
                "Maximum number of sessions to return",
            ),
        ],
        mutates: false,
    },
    CommandSpec {
        name: "agent.resume",
        category: "agent",
        summary: "Open a tab in the active space and automatically resume an agent session",
        args: &[
            ArgSpec::required(
                "agent",
                ArgKind::Enum(&["claude", "opencode", "antigravity"]),
                "Which agent owns the session",
            ),
            ArgSpec::required(
                "session",
                ArgKind::Text,
                "Agent session or conversation ID to resume",
            ),
            ArgSpec::optional(
                "cwd",
                ArgKind::Text,
                "",
                "Working directory for the resumed session",
            ),
            ArgSpec::optional(
                "title",
                ArgKind::Text,
                "",
                "Optional tab title for the resumed session",
            ),
            ArgSpec::optional(
                "space",
                ArgKind::Id,
                "",
                "Space ID to open the session in; defaults to the active space",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "agent.status",
        category: "agent",
        summary: "Report or set the agent state of a pane so the sidebar shows it",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to label, or the focused pane"),
            ArgSpec::required(
                "state",
                ArgKind::Enum(&[
                    "idle",
                    "working",
                    "waiting",
                    "needs-input",
                    "done",
                    "failed",
                ]),
                "What the agent in that pane is doing",
            ),
            ArgSpec::optional(
                "detail",
                ArgKind::Text,
                "",
                "Short text shown next to the state",
            ),
            ArgSpec::optional(
                "title",
                ArgKind::Text,
                "",
                "Optional ongoing work or session title shown on the agent card and tab",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "approval.approve",
        category: "approval",
        summary: "Approve and execute a policy-gated agent action",
        args: &[ArgSpec::required("id", ArgKind::Id, "Approval request id")],
        mutates: true,
    },
    CommandSpec {
        name: "approval.deny",
        category: "approval",
        summary: "Deny and discard a policy-gated agent action",
        args: &[ArgSpec::required("id", ArgKind::Id, "Approval request id")],
        mutates: true,
    },
    CommandSpec {
        name: "approval.list",
        category: "approval",
        summary: "List pending policy-gated agent actions",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "approval.policy",
        category: "approval",
        summary: "Enable or disable daemon-level approval gating for destructive actions",
        args: &[ArgSpec::required(
            "enabled",
            ArgKind::Enum(&["true", "false"]),
            "Whether approval policy gating is enabled",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "box.add",
        category: "box",
        summary: "Add a remote SSH box configuration",
        args: &[
            ArgSpec::required("name", ArgKind::Text, "Display name for the remote box"),
            ArgSpec::required(
                "host",
                ArgKind::Text,
                "SSH host (e.g. user@host or SSH config alias)",
            ),
            ArgSpec::optional("port", ArgKind::Number, "22", "SSH port"),
            ArgSpec::optional(
                "identity_file",
                ArgKind::Text,
                "",
                "Optional path to SSH private key (-i)",
            ),
            ArgSpec::optional(
                "ssh_config",
                ArgKind::Text,
                "",
                "Optional OpenSSH config file (-F)",
            ),
            ArgSpec::optional(
                "password",
                ArgKind::Text,
                "",
                "Optional SSH password stored in the OS native keyring",
            ),
            ArgSpec::optional(
                "auto_reconnect",
                ArgKind::Enum(&["true", "false"]),
                "false",
                "Keep SSH ControlMaster alive for automatic relogin",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "box.connect",
        category: "box",
        summary: "Connect to a remote SSH box and focus its space",
        args: &[ArgSpec::required(
            "box_id",
            ArgKind::Id,
            "ID of the remote box to connect",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "box.disconnect",
        category: "box",
        summary: "Disconnect a remote SSH box",
        args: &[ArgSpec::required(
            "box_id",
            ArgKind::Id,
            "ID of the remote box to disconnect",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "box.list",
        category: "box",
        summary: "List configured remote SSH boxes",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "box.remove",
        category: "box",
        summary: "Remove a remote SSH box configuration",
        args: &[ArgSpec::required(
            "box_id",
            ArgKind::Id,
            "ID of the remote box to remove",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "buffer.delete",
        category: "buffer",
        summary: "Delete a named buffer from the snippet stack",
        args: &[ArgSpec::required("name", ArgKind::Text, "Buffer name")],
        mutates: true,
    },
    CommandSpec {
        name: "buffer.get",
        category: "buffer",
        summary: "Read a named buffer from the snippet stack",
        args: &[ArgSpec::required("name", ArgKind::Text, "Buffer name")],
        mutates: false,
    },
    CommandSpec {
        name: "buffer.list",
        category: "buffer",
        summary: "List named buffers in the snippet stack",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "buffer.paste",
        category: "buffer",
        summary: "Paste a named buffer into a pane",
        args: &[
            ArgSpec::required("name", ArgKind::Text, "Buffer name"),
            ArgSpec::optional(
                "pane",
                ArgKind::Id,
                "",
                "Target pane, default the focused one",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "buffer.set",
        category: "buffer",
        summary: "Store text in a named buffer without overwriting the OS clipboard",
        args: &[
            ArgSpec::required("name", ArgKind::Text, "Buffer name"),
            ArgSpec::required("text", ArgKind::Text, "Buffer text"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "client.detach",
        category: "client",
        summary: "Revoke/detach a connected client session by id",
        args: &[ArgSpec::required("id", ArgKind::Id, "Client session id")],
        mutates: true,
    },
    CommandSpec {
        name: "client.list",
        category: "client",
        summary: "List connected CLI, MCP, and UI clients",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "clipboard.get",
        category: "system",
        summary: "Read the workspace clipboard buffer",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "clipboard.set",
        category: "system",
        summary: "Set the workspace clipboard buffer (synced with UI and OSC 52)",
        args: &[ArgSpec::required("text", ArgKind::Text, "Clipboard text")],
        mutates: true,
    },
    CommandSpec {
        name: "commands",
        category: "system",
        summary: "Print the command manifest so clients and agents can discover the surface",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "config.reload",
        category: "system",
        summary: "Reload ~/.config/symbiote/config.toml and apply terminal/shell settings",
        args: &[],
        mutates: true,
    },
    CommandSpec {
        name: "hook.add",
        category: "hook",
        summary: "Register a command hook for a daemon lifecycle event",
        args: &[
            ArgSpec::required(
                "event",
                ArgKind::Enum(&["on-pane-exited", "on-agent-needs-input", "on-pane-activity"]),
                "Lifecycle event name",
            ),
            ArgSpec::required("command", ArgKind::Text, "Shell command to run on trigger"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "hook.list",
        category: "hook",
        summary: "List registered lifecycle hooks",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "hook.remove",
        category: "hook",
        summary: "Remove a registered lifecycle hook by id",
        args: &[ArgSpec::required("id", ArgKind::Id, "Hook id")],
        mutates: true,
    },
    CommandSpec {
        name: "image.open",
        category: "pane",
        summary: "Open an image file in an auto-split viewer pane",
        args: &[
            ArgSpec::required("path", ArgKind::Text, "Path to the image file"),
            ArgSpec::optional(
                "dir",
                ArgKind::Enum(&["right", "down"]),
                "right",
                "Split direction for the image pane",
            ),
            ArgSpec::optional("pane", ArgKind::Id, "", "Pane to split (default: focused)"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "list",
        category: "workspace",
        summary: "Print the workspace as text: spaces, tabs, panes and agent state",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "msg.list",
        category: "bus",
        summary: "Inspect queued inter-pane messages (non-destructive audit view)",
        args: &[ArgSpec::optional(
            "pane",
            ArgKind::Id,
            "",
            "Filter by recipient pane id",
        )],
        mutates: false,
    },
    CommandSpec {
        name: "msg.publish",
        category: "bus",
        summary: "Fan-out a structured message to all other panes in the same space",
        args: &[
            ArgSpec::required("channel", ArgKind::Text, "Channel/topic name"),
            ArgSpec::required("payload", ArgKind::Text, "Message payload (JSON or text)"),
            ArgSpec::optional("from_pane", ArgKind::Id, "", "Sender pane id"),
            ArgSpec::optional("token", ArgKind::Text, "", "Sender SYMBIOTE_BUS_TOKEN"),
            ArgSpec::optional("ttl_secs", ArgKind::Text, "", "Time-to-live in seconds"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "msg.recv",
        category: "bus",
        summary: "Pop queued messages from a pane's daemon mailbox (no PTY injection)",
        args: &[
            ArgSpec::optional("pane", ArgKind::Id, "", "Recipient pane id (default: focused)"),
            ArgSpec::optional("topic", ArgKind::Text, "", "Optional topic/channel filter"),
            ArgSpec::optional("limit", ArgKind::Text, "20", "Max messages to return"),
            ArgSpec::optional("token", ArgKind::Text, "", "Recipient SYMBIOTE_BUS_TOKEN"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "msg.send",
        category: "bus",
        summary: "Send a scoped structured message to another pane's mailbox",
        args: &[
            ArgSpec::required("to", ArgKind::Id, "Recipient pane id"),
            ArgSpec::required("topic", ArgKind::Text, "Message topic"),
            ArgSpec::required("payload", ArgKind::Text, "Message payload (JSON or text)"),
            ArgSpec::optional("from_pane", ArgKind::Id, "", "Sender pane id"),
            ArgSpec::optional("token", ArgKind::Text, "", "Sender SYMBIOTE_BUS_TOKEN"),
            ArgSpec::optional("ttl_secs", ArgKind::Text, "", "Time-to-live in seconds"),
            ArgSpec::optional(
                "allow_cross_space",
                ArgKind::Enum(&["true", "false"]),
                "false",
                "Allow sending across space boundaries",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.break",
        category: "pane",
        summary: "Promote a split pane into its own tab",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to break out"),
            ArgSpec::optional("title", ArgKind::Text, "", "Optional title for the new tab"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.broadcast",
        category: "pane",
        summary: "Send text to multiple panes simultaneously (comma-separated ids, or tab panes)",
        args: &[
            ArgSpec::required("text", ArgKind::Text, "Text to broadcast"),
            ArgSpec::optional(
                "panes",
                ArgKind::Text,
                "",
                "Comma-separated pane ids (defaults to all panes in the active tab)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.clear",
        category: "pane",
        summary: "Clear a pane's visible screen and scrollback history",
        args: &[ArgSpec::required(
            "pane",
            ArgKind::Id,
            "Pane to clear, or the focused pane",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "pane.close",
        category: "pane",
        summary: "Close a pane and give its space back to the sibling",
        args: &[ArgSpec::required(
            "pane",
            ArgKind::Id,
            "Pane to close, or the focused pane",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "pane.dump",
        category: "pane",
        summary: "Read a pane's visible text (or tail lines across scrollback)",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to read, or the focused pane"),
            ArgSpec::optional(
                "format",
                ArgKind::Enum(&["text", "json"]),
                "text",
                "Output format",
            ),
            ArgSpec::optional(
                "lines",
                ArgKind::Number,
                "0",
                "Number of tail lines including scrollback (0 = visible screen)",
            ),
        ],
        mutates: false,
    },
    CommandSpec {
        name: "pane.focus",
        category: "pane",
        summary: "Focus a pane and the tab and space that contain it",
        args: &[ArgSpec::required("pane", ArgKind::Id, "Pane to focus")],
        mutates: true,
    },
    CommandSpec {
        name: "pane.focus_dir",
        category: "pane",
        summary: "Move pane focus geometrically (left/right/up/down/next/prev)",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Origin pane, or the focused pane"),
            ArgSpec::required(
                "dir",
                ArgKind::Enum(&["left", "right", "up", "down", "next", "prev"]),
                "Focus direction",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.handoff",
        category: "pane",
        summary: "Copy tail output from one pane into another pane for agent handoff",
        args: &[
            ArgSpec::required("from", ArgKind::Id, "Source pane id"),
            ArgSpec::required("to", ArgKind::Id, "Destination pane id"),
            ArgSpec::optional("lines", ArgKind::Number, "40", "Tail lines to hand off"),
            ArgSpec::optional(
                "prefix",
                ArgKind::Text,
                "",
                "Optional header text before output",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.join",
        category: "pane",
        summary: "Join a pane into another tab beside a target pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to move"),
            ArgSpec::required("target", ArgKind::Id, "Pane to split beside"),
            ArgSpec::optional(
                "dir",
                ArgKind::Enum(&["left", "right", "up", "down"]),
                "right",
                "Split direction",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.monitor",
        category: "pane",
        summary: "Configure activity and silence monitoring on a pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to monitor"),
            ArgSpec::optional(
                "activity",
                ArgKind::Enum(&["true", "false"]),
                "false",
                "Flag unseen output activity",
            ),
            ArgSpec::optional(
                "silence_ms",
                ArgKind::Number,
                "0",
                "Silence threshold in milliseconds (0 disables)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.move",
        category: "pane",
        summary: "Move a pane into another tab, splitting its focused pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to move"),
            ArgSpec::required("tab", ArgKind::Id, "Destination tab"),
            ArgSpec::optional(
                "dir",
                ArgKind::Enum(&["right", "down"]),
                "right",
                "Split direction in destination tab",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.pipe",
        category: "pane",
        summary: "Stream live PTY output from a pane to a file path",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to pipe"),
            ArgSpec::required("path", ArgKind::Text, "Destination file path"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.rename",
        category: "pane",
        summary: "Set a pane title, which the sidebar and tab strip display",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to rename"),
            ArgSpec::required("title", ArgKind::Text, "New title"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.resize",
        category: "pane",
        summary: "Force a pane's grid size, overriding the client-driven size",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to resize"),
            ArgSpec::required("cols", ArgKind::Number, "Columns"),
            ArgSpec::required("rows", ArgKind::Number, "Rows"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.resize_split",
        category: "pane",
        summary: "Set the split ratio (15..85 percent) of the split containing a pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane in the split to resize"),
            ArgSpec::required(
                "percent",
                ArgKind::Number,
                "First-child percentage (15..85)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.respawn",
        category: "pane",
        summary: "Restart the process inside a pane (optionally with a new command)",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to respawn"),
            ArgSpec::optional("cmd", ArgKind::Text, "", "Optional command line to execute"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.scroll",
        category: "pane",
        summary: "Scroll a pane's scrollback by a signed line count",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to scroll"),
            ArgSpec::required(
                "lines",
                ArgKind::Number,
                "Lines up (positive) or down (negative)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.search",
        category: "pane",
        summary: "Search a pane's scrollback and visible screen for a query",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to search, or the focused pane"),
            ArgSpec::required("query", ArgKind::Text, "Text to search for"),
            ArgSpec::optional(
                "case_sensitive",
                ArgKind::Enum(&["false", "true"]),
                "false",
                "Match case exactly",
            ),
            ArgSpec::optional(
                "limit",
                ArgKind::Number,
                "500",
                "Maximum number of matches to return",
            ),
            ArgSpec::optional(
                "context",
                ArgKind::Number,
                "0",
                "Context lines before/after each match",
            ),
        ],
        mutates: false,
    },
    CommandSpec {
        name: "pane.send",
        category: "pane",
        summary: "Type text into a pane exactly as if the user typed it",
        args: &[
            ArgSpec::required(
                "pane",
                ArgKind::Id,
                "Pane to type into, or the focused pane",
            ),
            ArgSpec::required("text", ArgKind::Text, "Bytes to send to the pty"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.send_keys",
        category: "pane",
        summary: "Send named keys (enter, tab, esc, ctrl-c, up, ...) to a pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to send to, or the focused pane"),
            ArgSpec::required("keys", ArgKind::Text, "Space-separated key names"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.split",
        category: "pane",
        summary: "Split a pane in any direction and start a shell or command in the new pane",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to split, or the focused pane"),
            ArgSpec::required(
                "dir",
                ArgKind::Enum(&["left", "right", "up", "down"]),
                "Split direction",
            ),
            ArgSpec::optional(
                "cwd",
                ArgKind::Text,
                "",
                "Working directory for the new shell",
            ),
            ArgSpec::optional(
                "cmd",
                ArgKind::Text,
                "",
                "Optional command line to exec directly",
            ),
            ArgSpec::optional(
                "env",
                ArgKind::Text,
                "",
                "Extra env vars (KEY=VAL,KEY2=VAL2)",
            ),
            ArgSpec::optional(
                "remain_on_exit",
                ArgKind::Enum(&["false", "true"]),
                "false",
                "Keep pane open with exit code after process exits",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.swap",
        category: "pane",
        summary: "Swap two panes inside a tab layout",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "First pane"),
            ArgSpec::required("other", ArgKind::Id, "Second pane"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "pane.unpipe",
        category: "pane",
        summary: "Stop streaming PTY output for a pane",
        args: &[ArgSpec::required("pane", ArgKind::Id, "Pane to unpipe")],
        mutates: true,
    },
    CommandSpec {
        name: "pane.wait",
        category: "pane",
        summary: "Wait for pane output matching text, agent state, or the next screen update",
        args: &[
            ArgSpec::required("pane", ArgKind::Id, "Pane to watch, or the focused pane"),
            ArgSpec::optional(
                "pattern",
                ArgKind::Text,
                "",
                "Substring to wait for in visible text (empty waits for next update)",
            ),
            ArgSpec::optional(
                "state",
                ArgKind::Enum(&["any", "idle", "working", "needs-input", "done", "failed"]),
                "any",
                "Optional agent state to match",
            ),
            ArgSpec::optional(
                "timeout_ms",
                ArgKind::Number,
                "30000",
                "Maximum milliseconds to wait before returning timeout",
            ),
        ],
        mutates: false,
    },
    CommandSpec {
        name: "pane.zoom",
        category: "pane",
        summary: "Toggle zoom/maximize on a pane within its tab",
        args: &[ArgSpec::required(
            "pane",
            ArgKind::Id,
            "Pane to zoom, or the focused pane",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "plugin.disable",
        category: "plugin",
        summary: "Disable an installed plugin without removing it",
        args: &[ArgSpec::required("id", ArgKind::Text, "Plugin id")],
        mutates: true,
    },
    CommandSpec {
        name: "plugin.enable",
        category: "plugin",
        summary: "Enable an installed plugin",
        args: &[ArgSpec::required("id", ArgKind::Text, "Plugin id")],
        mutates: true,
    },
    CommandSpec {
        name: "plugin.info",
        category: "plugin",
        summary: "Inspect manifest, permissions, commands, and status for one plugin",
        args: &[ArgSpec::required("id", ArgKind::Text, "Plugin id")],
        mutates: false,
    },
    CommandSpec {
        name: "plugin.install",
        category: "plugin",
        summary: "Install a plugin from a local directory containing plugin.toml",
        args: &[ArgSpec::required(
            "path",
            ArgKind::Text,
            "Path to plugin directory",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "plugin.list",
        category: "plugin",
        summary: "List installed plugins discovered in the plugins directory",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "plugin.remove",
        category: "plugin",
        summary: "Uninstall a plugin and remove its directory from the registry",
        args: &[ArgSpec::required("id", ArgKind::Text, "Plugin id")],
        mutates: true,
    },
    CommandSpec {
        name: "plugin.run",
        category: "plugin",
        summary: "Invoke a declared command on an enabled plugin via JSON-RPC",
        args: &[
            ArgSpec::required("id", ArgKind::Text, "Plugin id"),
            ArgSpec::required("command", ArgKind::Text, "Command name declared in plugin.toml"),
            ArgSpec::optional("args", ArgKind::Text, "{}", "JSON object passed to the plugin"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "popup.close",
        category: "popup",
        summary: "Close the currently open ephemeral floating popup overlay",
        args: &[],
        mutates: true,
    },
    CommandSpec {
        name: "popup.open",
        category: "popup",
        summary: "Open an ephemeral floating popup overlay without altering split layouts",
        args: &[
            ArgSpec::required("title", ArgKind::Text, "Popup title"),
            ArgSpec::optional("body", ArgKind::Text, "", "Text body to display"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "session.snapshot",
        category: "workspace",
        summary: "Return the whole workspace: spaces, tabs, panes, layouts and agent states",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "space.close",
        category: "space",
        summary: "Close a space and every pane inside it",
        args: &[ArgSpec::required("space", ArgKind::Id, "Space to close")],
        mutates: true,
    },
    CommandSpec {
        name: "space.cycle",
        category: "space",
        summary: "Switch to the next or previous space",
        args: &[ArgSpec::required(
            "dir",
            ArgKind::Enum(&["next", "prev"]),
            "Cycle direction",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "space.focus",
        category: "space",
        summary: "Switch the active space",
        args: &[ArgSpec::required("space", ArgKind::Id, "Space to focus")],
        mutates: true,
    },
    CommandSpec {
        name: "space.move",
        category: "space",
        summary: "Reorder a space in the sidebar",
        args: &[
            ArgSpec::required("space", ArgKind::Id, "Space to move"),
            ArgSpec::required(
                "index",
                ArgKind::Number,
                "Zero-based target position (-1 moves to end)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "space.new",
        category: "space",
        summary: "Create a space with one shell tab, optional git worktree, or empty when shell=false",
        args: &[
            ArgSpec::required("name", ArgKind::Text, "Space name shown in the sidebar"),
            ArgSpec::optional(
                "shell",
                ArgKind::Enum(&["true", "false"]),
                "true",
                "Start a shell",
            ),
            ArgSpec::optional("cwd", ArgKind::Text, "", "Starting working directory"),
            ArgSpec::optional(
                "worktree",
                ArgKind::Text,
                "",
                "Create and enter an isolated git worktree branch for this space",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "space.rename",
        category: "space",
        summary: "Rename a space",
        args: &[
            ArgSpec::required("space", ArgKind::Id, "Space to rename"),
            ArgSpec::required("name", ArgKind::Text, "New name"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "space.up",
        category: "space",
        summary: "Reconstruct a space layout from a declarative .symbiote.toml recipe file",
        args: &[ArgSpec::optional(
            "path",
            ArgKind::Text,
            ".symbiote.toml",
            "Path to recipe file or directory containing .symbiote.toml",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "tab.close",
        category: "tab",
        summary: "Close a tab and every pane in it",
        args: &[ArgSpec::required(
            "tab",
            ArgKind::Id,
            "Tab to close, or the active tab",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "tab.cycle",
        category: "tab",
        summary: "Switch to the next or previous tab in the active space",
        args: &[
            ArgSpec::required("dir", ArgKind::Enum(&["next", "prev"]), "Cycle direction"),
            ArgSpec::optional(
                "space",
                ArgKind::Id,
                "",
                "Space containing tabs, default active space",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.duplicate",
        category: "tab",
        summary: "Duplicate a tab with a fresh shell",
        args: &[ArgSpec::optional(
            "tab",
            ArgKind::Id,
            "",
            "Tab to duplicate, default the active tab",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "tab.focus",
        category: "tab",
        summary: "Switch the active tab of the focused space",
        args: &[ArgSpec::required("tab", ArgKind::Id, "Tab to focus")],
        mutates: true,
    },
    CommandSpec {
        name: "tab.layout",
        category: "tab",
        summary: "Rearrange panes in a tab using a layout preset",
        args: &[
            ArgSpec::required(
                "preset",
                ArgKind::Enum(&["tiled", "even-h", "even-v", "main-left", "equalize"]),
                "Layout preset",
            ),
            ArgSpec::optional("tab", ArgKind::Id, "", "Tab id, default the active tab"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.layout_resize",
        category: "tab",
        summary: "Batch-resize panes from UI viewport measurements (`pane-1:100x30,...`)",
        args: &[ArgSpec::required(
            "sizes",
            ArgKind::Text,
            "Comma-separated `pane:colsxrows` pairs",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "tab.move",
        category: "tab",
        summary: "Move or reorder a tab within a space or into another space",
        args: &[
            ArgSpec::required("tab", ArgKind::Id, "Tab to move"),
            ArgSpec::optional(
                "space",
                ArgKind::Id,
                "",
                "Destination space, default current space",
            ),
            ArgSpec::optional(
                "index",
                ArgKind::Number,
                "-1",
                "Zero-based position (-1 appends at end)",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.new",
        category: "tab",
        summary: "Add a tab running a shell or command to the focused space",
        args: &[
            ArgSpec::optional(
                "space",
                ArgKind::Id,
                "",
                "Space to add to, default the focused one",
            ),
            ArgSpec::optional("cwd", ArgKind::Text, "", "Working directory for the shell"),
            ArgSpec::optional("group", ArgKind::Id, "", "Optional tab group id"),
            ArgSpec::optional(
                "cmd",
                ArgKind::Text,
                "",
                "Optional command line to exec directly",
            ),
            ArgSpec::optional(
                "env",
                ArgKind::Text,
                "",
                "Extra env vars (KEY=VAL,KEY2=VAL2)",
            ),
            ArgSpec::optional(
                "remain_on_exit",
                ArgKind::Enum(&["false", "true"]),
                "false",
                "Keep pane open with exit code after process exits",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.rename",
        category: "tab",
        summary: "Rename a tab",
        args: &[
            ArgSpec::required("tab", ArgKind::Id, "Tab to rename"),
            ArgSpec::required("title", ArgKind::Text, "New title"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.rotate",
        category: "tab",
        summary: "Rotate pane positions inside a tab layout",
        args: &[
            ArgSpec::optional("tab", ArgKind::Id, "", "Tab id, default the active tab"),
            ArgSpec::optional(
                "dir",
                ArgKind::Enum(&["forward", "backward"]),
                "forward",
                "Rotation direction",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab.sync_panes",
        category: "tab",
        summary: "Enable or disable synchronized/broadcast typing across all panes in a tab",
        args: &[
            ArgSpec::required(
                "enabled",
                ArgKind::Enum(&["true", "false"]),
                "Whether sync panes is enabled",
            ),
            ArgSpec::optional("tab", ArgKind::Id, "", "Tab id, default the active tab"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.add",
        category: "tab_group",
        summary: "Add a tab to a tab group",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group id"),
            ArgSpec::required("tab", ArgKind::Id, "Tab id"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.close",
        category: "tab_group",
        summary: "Close a tab group (optionally keeping its tabs ungrouped)",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group to close"),
            ArgSpec::optional(
                "keep_tabs",
                ArgKind::Enum(&["true", "false"]),
                "true",
                "Keep tabs ungrouped instead of closing them",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.collapse",
        category: "tab_group",
        summary: "Collapse, expand, or toggle a tab group",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group id"),
            ArgSpec::optional(
                "collapsed",
                ArgKind::Enum(&["toggle", "true", "false"]),
                "toggle",
                "Collapsed state",
            ),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.color",
        category: "tab_group",
        summary: "Set a tab group's colour (`blue`, `cyan`, `violet`, `green`, `amber`, `rose`, or `#rrggbb`)",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group id"),
            ArgSpec::required("color", ArgKind::Text, "Colour name or #rrggbb"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.move",
        category: "tab_group",
        summary: "Reorder a tab group (and its tabs) within a space",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group id"),
            ArgSpec::required("index", ArgKind::Number, "Zero-based group position"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.new",
        category: "tab_group",
        summary: "Create a tab group in a space, optionally adding an existing tab",
        args: &[
            ArgSpec::required("name", ArgKind::Text, "Tab group title"),
            ArgSpec::optional(
                "space",
                ArgKind::Id,
                "",
                "Space to add to, default focused space",
            ),
            ArgSpec::optional("color", ArgKind::Text, "blue", "Group accent colour"),
            ArgSpec::optional("tab", ArgKind::Id, "", "Optional initial tab id"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.remove",
        category: "tab_group",
        summary: "Remove a tab from its tab group",
        args: &[ArgSpec::required("tab", ArgKind::Id, "Tab to ungroup")],
        mutates: true,
    },
    CommandSpec {
        name: "tab_group.rename",
        category: "tab_group",
        summary: "Rename a tab group",
        args: &[
            ArgSpec::required("group", ArgKind::Id, "Tab group id"),
            ArgSpec::required("name", ArgKind::Text, "New name"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "theme.font",
        category: "theme",
        summary: "Set the terminal font family and size",
        args: &[
            ArgSpec::required("family", ArgKind::Text, "Monospace family name"),
            ArgSpec::optional("size", ArgKind::Float, "13", "Font size in points"),
        ],
        mutates: true,
    },
    CommandSpec {
        name: "theme.get",
        category: "theme",
        summary: "Print the active theme, with palette indices resolved to RGB",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "theme.import",
        category: "theme",
        summary: "Load a Ghostty-format theme file and make it active",
        args: &[ArgSpec::required(
            "path",
            ArgKind::Text,
            "Absolute path of a theme file",
        )],
        mutates: true,
    },
    CommandSpec {
        name: "theme.list",
        category: "theme",
        summary: "List installed themes",
        args: &[],
        mutates: false,
    },
    CommandSpec {
        name: "theme.set",
        category: "theme",
        summary: "Activate an installed theme by name",
        args: &[ArgSpec::required("name", ArgKind::Text, "Theme name")],
        mutates: true,
    },
    CommandSpec {
        name: "theme.terminal.set",
        category: "theme",
        summary: "Set a supported terminal appearance or behavior option",
        args: &[
            ArgSpec::required(
                "key",
                ArgKind::Enum(&[
                    "cursor-style",
                    "cursor-blink",
                    "padding",
                    "min-contrast",
                    "scrollback",
                    "bold-is-bright",
                    "background-opacity",
                    "bell-mode",
                    "copy-on-select",
                    "option-as-alt",
                    "confirm-on-close",
                    "login-shell",
                    "scroll-multiplier",
                    "line-height",
                ]),
                "Terminal option to change",
            ),
            ArgSpec::required("value", ArgKind::Text, "New option value"),
        ],
        mutates: true,
    },
];

/// Look up a command by name.
pub fn find(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// All command names, in sorted order.
pub fn names() -> Vec<&'static str> {
    COMMANDS.iter().map(|command| command.name).collect()
}

/// The manifest as JSON, the shape `sym commands --json` prints and agents read.
pub fn as_json() -> serde_json::Value {
    serde_json::json!({
        "manifest": MANIFEST_VERSION,
        "commands": COMMANDS.iter().map(|command| {
            serde_json::json!({
                "name": command.name,
                "category": command.category,
                "summary": command.summary,
                "mutates": command.mutates,
                "args": command.args.iter().map(|arg| {
                    serde_json::json!({
                        "name": arg.name,
                        "kind": arg.kind,
                        "values": arg.values(),
                        "required": arg.required,
                        "default": arg.default,
                        "summary": arg.summary,
                    })
                }).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_are_unique_and_sorted() {
        let names = names();
        let unique: HashSet<_> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "duplicate command name");
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, names, "COMMANDS must stay sorted by name");
    }

    #[test]
    fn argument_names_are_unique_within_a_command() {
        for command in COMMANDS {
            let unique: HashSet<_> = command.args.iter().map(|arg| arg.name).collect();
            assert_eq!(
                unique.len(),
                command.args.len(),
                "{} repeats an argument",
                command.name
            );
        }
    }

    #[test]
    fn required_arguments_come_before_optional_ones() {
        for command in COMMANDS {
            let mut seen_optional = false;
            for arg in command.args {
                if arg.required {
                    assert!(!seen_optional, "{}: required after optional", command.name);
                } else {
                    seen_optional = true;
                    assert!(
                        arg.default.is_some(),
                        "{}: optional arg needs a default",
                        command.name
                    );
                }
            }
        }
    }

    #[test]
    fn defaults_validate_against_their_kind() {
        for command in COMMANDS {
            for arg in command.args {
                let Some(default) = arg.default else { continue };
                if let ArgKind::Enum(values) = arg.kind {
                    assert!(
                        values.contains(&default),
                        "{}.{} default not in enum",
                        command.name,
                        arg.name
                    );
                }
            }
        }
    }

    #[test]
    fn json_manifest_reports_version_and_every_command() {
        let json = as_json();
        assert_eq!(json["manifest"], MANIFEST_VERSION);
        let listed = json["commands"].as_array().expect("commands array");
        assert_eq!(listed.len(), COMMANDS.len());
        let split = listed
            .iter()
            .find(|command| command["name"] == "pane.split")
            .expect("pane.split present");
        assert_eq!(split["args"][1]["values"][0], "left");
        assert_eq!(split["args"][1]["values"][1], "right");
        assert_eq!(split["args"][1]["values"][2], "up");
        assert_eq!(split["args"][1]["values"][3], "down");
        assert_eq!(split["args"][1]["required"], true);
    }

    #[test]
    fn find_returns_none_for_unknown_command() {
        assert!(find("pane.split").is_some());
        assert!(find("pane.teleport").is_none());
        assert!(find("").is_none());
    }
}
