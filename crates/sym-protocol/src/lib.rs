//! Wire protocol shared by the Symbiote daemon, the `sym` CLI and the desktop UI.
//!
//! Three things live here and nowhere else:
//!
//! * [`manifest`] — the one command registry (`manifest/v1`). The UI, the CLI and
//!   an agent driving the terminal all go through the same commands, so parity is
//!   structural rather than a promise.
//! * [`framing`] — length-prefixed JSON frames on a Unix-domain socket.
//! * [`theme`] — the single appearance document, and the palette resolution that
//!   turns the palette indices carried by terminal cells into pixels.

pub mod client;
pub mod config;
pub mod crash_report;
pub mod framing;
pub mod invocation;
pub mod manifest;
pub mod snapshot;
pub mod theme;

pub use client::{
    Client, RemoteEndpoint, RemoteFailure, SshTarget, active_remote_endpoint, clear_default_remote,
    configured_default_remote, default_remote_target, default_socket_path, into_output,
    list_remote_endpoints, remote_config_path, remote_failure, remove_remote_endpoint,
    save_default_remote, save_remote_endpoint, select_remote_endpoint,
};
pub use config::{ProfileConfig, UserConfig};
pub use framing::{MAX_FRAME, read_frame, write_frame};
pub use invocation::{Invocation, InvocationError};
pub use manifest::{ArgSpec, COMMANDS, CommandSpec, MANIFEST_VERSION, names};
pub use snapshot::{
    AgentKind, AgentSessionSummary, AgentState, ApprovalRequest, Attrs, Cell, ColorSpec,
    CommandBlock, CursorShape, HyperlinkSpan, Layout, MouseMode, NamedBuffer, PaneAgentSession,
    PaneId, PaneSnapshot, PopupSnapshot, RemoteBoxSnapshot, RemoteBoxStatus, SpaceId,
    SpaceSnapshot, SplitDir, TabGroupId, TabGroupSnapshot, TabId, TabSnapshot, WorkspaceSnapshot,
};
pub use theme::{Palette, Rgb, Theme};

use serde::{Deserialize, Serialize};

/// A request from a client to the daemon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Identify the client and learn the protocol version.
    Hello {
        /// Client name, for the audit log ("sym-cli", "sym-ui", "agent").
        client: String,
    },
    /// Run one manifest command.
    Invoke {
        /// The command and its arguments, already validated against the manifest.
        invocation: Invocation,
    },
    /// Ask for a fresh snapshot of the whole workspace.
    Snapshot,
    /// Ask for an incremental viewport snapshot: returns `Unchanged` when the
    /// daemon revision matches `since_revision`, and includes full cell grids
    /// only for `active_tab` (when specified) so multiplexed workspaces stay
    /// compact and well below `MAX_FRAME`.
    ViewportSnapshot {
        /// Last revision the client already painted.
        since_revision: u64,
        /// Tab currently visible in the client's viewport.
        #[serde(default)]
        active_tab: Option<TabId>,
    },
    /// Subscribe to push snapshot updates whenever the workspace changes.
    Subscribe {
        /// Tab currently visible in the client's viewport.
        #[serde(default)]
        active_tab: Option<TabId>,
    },
    /// Update the active tab filter on an active subscription stream.
    SetSubscriptionTab {
        /// Tab currently visible in the client's viewport.
        #[serde(default)]
        active_tab: Option<TabId>,
    },
    /// Stop the daemon.
    Shutdown,
}

/// A response from the daemon.
///
/// `Snapshot` is far larger than the other variants because it carries a whole
/// workspace. Responses are sent one at a time over a socket and never stored in
/// a collection, so the difference costs nothing worth boxing for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum Response {
    /// Handshake reply.
    Welcome {
        /// Protocol version (currently `manifest/v1`).
        version: String,
        /// Socket path the daemon is listening on.
        socket: String,
        /// Process id, so clients can detect a restarted daemon.
        pid: u32,
    },
    /// Result of a command.
    Ok {
        /// Human-readable one-liner for the CLI.
        output: String,
    },
    /// Result of a command that produces structured data.
    Json {
        /// The value, e.g. a pane dump or the command manifest.
        value: serde_json::Value,
    },
    /// Workspace snapshot.
    Snapshot {
        /// The snapshot itself.
        snapshot: WorkspaceSnapshot,
    },
    /// Incremental poll reply when nothing changed since `since_revision`.
    Unchanged {
        /// Current daemon revision.
        revision: u64,
    },
    /// Command failed. The workspace is unchanged.
    Error {
        /// What went wrong, in a form a human can act on.
        message: String,
    },
}
