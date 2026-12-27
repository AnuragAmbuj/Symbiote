//! The workspace: spaces, tabs, panes, and the one dispatch table.
//!
//! The model is owned by a single thread (terminal state is not `Send`), and it
//! is reached only by [`Event`]s: bytes from a pty, a pty exiting, or a client
//! request with a reply channel. That is what makes the daemon the single owner
//! of the workspace and lets the UI, the CLI and an agent see the same thing.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use portable_pty::ChildKiller;
use sym_protocol::{
    AgentState, ApprovalRequest, CommandBlock, Invocation, Layout, NamedBuffer, Palette, PaneId,
    PaneSnapshot, PopupSnapshot, RemoteBoxSnapshot, RemoteBoxStatus, Request, Response, SpaceId,
    SplitDir, TabGroupId, TabGroupSnapshot, TabId, Theme, UserConfig, WorkspaceSnapshot,
};

use crate::keys;
use crate::pty::{PtySpawn, SpawnSpec, SystemSpawner};
use crate::term::{Osc7Scanner, Osc133Event, Osc133Scanner, Term};
use crate::themes::{load_theme, save_user_theme, theme_names, themes_dir};

/// What the daemon's thread has to react to.
pub enum Event {
    /// Bytes the child wrote to its pty.
    Output {
        /// Which pane.
        pane: PaneId,
        /// Raw bytes; the grid parses them.
        bytes: Vec<u8>,
    },
    /// The child in a pane exited.
    Exited {
        /// Which pane.
        pane: PaneId,
    },
    /// A client request, to be answered on `reply`.
    Client {
        /// The request.
        request: Request,
        /// Where the answer goes.
        reply: Sender<Response>,
    },
    /// A client subscribed to push snapshot updates.
    Subscribe {
        /// Active tab filter for viewport-scoped snapshots.
        active_tab: Option<TabId>,
        /// Channel over which pushed `Response::Snapshot` frames are sent.
        tx: Sender<Response>,
        /// Channel returning the assigned subscriber id.
        reply_id: Sender<u64>,
    },
    /// Update an active subscription's `active_tab` filter.
    UpdateSubscription {
        /// Subscriber id.
        id: u64,
        /// New active tab filter.
        active_tab: Option<TabId>,
    },
    /// Remove a closed subscriber.
    Unsubscribe {
        /// Subscriber id.
        id: u64,
    },
    /// Register an asynchronous `pane.wait` request without stalling the loop.
    Wait {
        /// Normalized invocation (`pane.wait`).
        invocation: Invocation,
        /// Channel that receives the wait result or timeout JSON.
        reply: Sender<Response>,
    },
    /// Fire a pending `pane.wait` timeout.
    WaitTimeout(u64),
}

/// One pty attached to a pane, as the model sees it.
pub struct SpawnedPane {
    /// Output from the child, when the host can provide a stream.
    pub reader: Option<Box<dyn Read + Send>>,
    /// Input to the child.
    pub writer: Option<Box<dyn Write + Send>>,
    /// Kills the child when a pane is closed.
    pub killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    /// Resizes the kernel's window size alongside the grid.
    pub resize: Option<Box<dyn Fn(u16, u16) + Send + Sync>>,
    /// Child process id, for the snapshot and the log.
    pub pid: Option<u32>,
}

/// Spawns panes. The real host forks a shell; tests inject a fake.
pub trait Host: Send + Sync {
    /// Start one child for `spec`.
    fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String>;
}

/// The real host: a platform pty through `portable-pty`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemHost;

impl Host for SystemHost {
    fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String> {
        let raw = SystemSpawner.spawn(spec)?;
        let master = Arc::new(std::sync::Mutex::new(raw.master));
        let for_resize = Arc::clone(&master);
        Ok(SpawnedPane {
            reader: Some(raw.reader),
            writer: Some(raw.writer),
            killer: Some(raw.killer),
            resize: Some(Box::new(move |cols, rows| {
                if let Ok(master) = for_resize.lock() {
                    let _ = master.resize(portable_pty::PtySize {
                        rows: rows.max(1),
                        cols: cols.max(2),
                        pixel_width: 0,
                        pixel_height: 0,
                    });
                }
            })),
            pid: raw.pid,
        })
    }
}

#[derive(Clone, Debug)]
struct GitCacheEntry {
    cwd: PathBuf,
    head_path: Option<PathBuf>,
    head_mtime: Option<SystemTime>,
    checked_at: Instant,
}

/// One pane: a grid, its child, and what an agent says it is doing.
pub struct Pane {
    /// Title for the tab strip and sidebar.
    pub title: String,
    grid: Term,
    agent: AgentState,
    agent_detail: String,
    agent_session: Option<sym_protocol::PaneAgentSession>,
    /// Where the current agent state came from, so process detection never
    /// overrides an explicit hook report.
    agent_source: AgentSource,
    /// PID of the agent process detected as a descendant of the pane shell.
    detected_agent_pid: Option<u32>,
    running: bool,
    cwd: Option<PathBuf>,
    has_osc7_cwd: bool,
    git_branch: Option<String>,
    git_cache: Option<GitCacheEntry>,
    osc7: Osc7Scanner,
    osc133: Osc133Scanner,
    osc7501: crate::osc7501::Osc7501Scanner,
    commands: Vec<CommandBlock>,
    exit_code: Option<i32>,
    remain_on_exit: bool,
    monitor_activity: bool,
    monitor_silence_ms: Option<u64>,
    has_activity: bool,
    pipe_path: Option<PathBuf>,
    last_cmd: Option<String>,
    last_env: Vec<(String, String)>,
    git_dirty_count: usize,
    git_added: usize,
    git_deleted: usize,
    image_path: Option<String>,
    image_scan: crate::image_scan::InlineImageScanner,
    last_cwd_poll: Option<Instant>,
    writer: Option<Box<dyn Write + Send>>,
    killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    resize: Option<Box<dyn Fn(u16, u16) + Send + Sync>>,
    pid: Option<u32>,
}

/// Clock source for a pane's agent state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AgentSource {
    /// Nothing has reported yet; process detection may fill this in.
    Unset,
    /// An explicit `agent.status` hook report owns the state.
    Hook,
    /// A program reported status via OSC 7501 (Program Status Protocol).
    Osc7501,
    /// The daemon inferred the state from a known agent process.
    Process,
}

impl Pane {
    fn new(title: String, grid: Term, cwd: Option<PathBuf>, spawned: SpawnedPane) -> Self {
        let initial_cwd = cwd.or_else(|| spawned.pid.and_then(child_cwd));
        let mut pane = Self {
            title,
            grid,
            agent: AgentState::Idle,
            agent_detail: String::new(),
            agent_session: None,
            agent_source: AgentSource::Unset,
            detected_agent_pid: None,
            running: true,
            cwd: initial_cwd,
            has_osc7_cwd: false,
            git_branch: None,
            git_cache: None,
            osc7: Osc7Scanner::default(),
            osc133: Osc133Scanner::default(),
            osc7501: crate::osc7501::Osc7501Scanner::default(),
            commands: Vec::new(),
            exit_code: None,
            remain_on_exit: false,
            monitor_activity: false,
            monitor_silence_ms: None,
            has_activity: false,
            pipe_path: None,
            last_cmd: None,
            last_env: Vec::new(),
            git_dirty_count: 0,
            git_added: 0,
            git_deleted: 0,
            image_path: None,
            image_scan: crate::image_scan::InlineImageScanner::default(),
            last_cwd_poll: None,
            writer: spawned.writer,
            killer: spawned.killer,
            resize: spawned.resize,
            pid: spawned.pid,
        };
        pane.refresh_git_branch(true);
        pane
    }

    /// Reconcile the pane's agent state with a detected descendant process.
    ///
    /// Explicit hook reports always win. Detection only fills the silence for
    /// agents launched by hand (or agents with no hook integration), and it
    /// clears only the state it set itself.
    fn observe_agent_process(&mut self, detected: Option<(u32, &'static str)>) -> bool {
        let Some((pid, label)) = detected else {
            if self.detected_agent_pid.take().is_some() && self.agent_source == AgentSource::Process
            {
                self.agent_source = AgentSource::Unset;
                self.agent = AgentState::Idle;
                self.agent_detail.clear();
                return true;
            }
            return false;
        };

        let is_new_process = self.detected_agent_pid != Some(pid);
        self.detected_agent_pid = Some(pid);
        if is_new_process && self.agent_source == AgentSource::Process {
            self.agent_source = AgentSource::Unset;
            self.agent = AgentState::Idle;
            self.agent_detail.clear();
        }
        if self.agent_source != AgentSource::Unset {
            return false;
        }

        let detail = format!("{label} running");
        if self.agent != AgentState::Working || self.agent_detail != detail {
            self.agent = AgentState::Working;
            self.agent_detail = detail;
            self.agent_source = AgentSource::Process;
            return true;
        }
        false
    }

    fn refresh_git_branch(&mut self, force: bool) {
        let Some(cwd) = self.cwd.as_ref() else {
            self.git_branch = None;
            self.git_cache = None;
            return;
        };
        let now = Instant::now();
        if !force
            && let Some(cache) = &mut self.git_cache
            && cache.cwd == *cwd
        {
            if now.duration_since(cache.checked_at) < Duration::from_millis(250) {
                return;
            }
            if let Some(head_path) = &cache.head_path
                && let Ok(meta) = std::fs::metadata(head_path)
                && meta.modified().ok() == cache.head_mtime
            {
                cache.checked_at = now;
                return;
            }
        }
        let (head_path, head_mtime, branch) = resolve_git_head(cwd);
        self.git_branch = branch;
        if self.git_branch.is_some() {
            let (dirty, added, deleted) = count_git_diff_stats(cwd);
            self.git_dirty_count = dirty;
            self.git_added = added;
            self.git_deleted = deleted;
        } else {
            self.git_dirty_count = 0;
            self.git_added = 0;
            self.git_deleted = 0;
        }
        self.git_cache = Some(GitCacheEntry {
            cwd: cwd.clone(),
            head_path,
            head_mtime,
            checked_at: now,
        });
    }

    /// Build the wire form of this pane.
    pub fn snapshot(&self, id: &PaneId) -> PaneSnapshot {
        let mut snap = self.grid.snapshot(
            id.clone(),
            self.title.clone(),
            self.agent,
            self.agent_detail.clone(),
            self.running,
        );
        snap.cwd = self.cwd.as_ref().map(|p| p.display().to_string());
        snap.git_branch = self.git_branch.clone();
        snap.agent_session = self.agent_session.clone();
        snap.exit_code = self.exit_code;
        snap.remain_on_exit = self.remain_on_exit;
        snap.monitor_activity = self.monitor_activity;
        snap.monitor_silence_ms = self.monitor_silence_ms;
        snap.has_activity = self.has_activity;
        snap.commands = self.commands.clone();
        snap.git_dirty_count = self.git_dirty_count;
        snap.git_added = self.git_added;
        snap.git_deleted = self.git_deleted;
        snap.image_path = self.image_path.clone();
        snap
    }

    /// Lightweight metadata-only snapshot for background tabs.
    pub fn metadata_snapshot(&self, id: &PaneId) -> PaneSnapshot {
        let (mouse_mode, mouse_sgr) = self.grid.mouse_reporting();
        PaneSnapshot {
            id: id.clone(),
            title: self.title.clone(),
            cwd: self.cwd.as_ref().map(|p| p.display().to_string()),
            git_branch: self.git_branch.clone(),
            cols: self.grid.cols(),
            rows: self.grid.rows(),
            cells: Vec::new(),
            cursor_col: 0,
            cursor_row: 0,
            cursor_visible: false,
            cursor_shape: sym_protocol::CursorShape::Block,
            scrollback: self.grid.scrollback_len(),
            scrolled_up: self.grid.scrolled_up(),
            mouse_mode,
            mouse_sgr,
            agent: self.agent,
            agent_detail: self.agent_detail.clone(),
            agent_session: self.agent_session.clone(),
            running: self.running,
            bell_count: 0,
            hyperlinks: Vec::new(),
            exit_code: self.exit_code,
            remain_on_exit: self.remain_on_exit,
            monitor_activity: self.monitor_activity,
            monitor_silence_ms: self.monitor_silence_ms,
            has_activity: self.has_activity,
            commands: self.commands.clone(),
            git_dirty_count: self.git_dirty_count,
            git_added: self.git_added,
            git_deleted: self.git_deleted,
            image_path: self.image_path.clone(),
        }
    }

    fn kill(&mut self) {
        if let Some(mut killer) = self.killer.take() {
            let _ = killer.kill();
        }
        self.writer = None;
        self.running = false;
    }
}

impl std::fmt::Debug for Pane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pane")
            .field("title", &self.title)
            .field("agent", &self.agent)
            .field("running", &self.running)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// One tab.
#[derive(Debug)]
pub struct Tab {
    /// Identity.
    pub id: TabId,
    /// Title for the strip.
    pub title: String,
    /// Whether the title follows the active pane until a user or agent renames it.
    pub auto_title: bool,
    /// Optional tab group owning this tab.
    pub group: Option<TabGroupId>,
    /// Optional zoomed pane occupying the tab.
    pub zoomed: Option<PaneId>,
    /// Where the panes sit.
    pub layout: Layout,
    /// The pane keys go to.
    pub focused: PaneId,
    /// The panes, by id.
    pub panes: BTreeMap<PaneId, Pane>,
    /// When true, keystrokes broadcast to all panes in this tab.
    pub sync_panes: bool,
}

impl Tab {
    fn snapshot(&self, include_cells: bool) -> sym_protocol::TabSnapshot {
        let mut panes = Vec::with_capacity(self.panes.len());
        for id in self.layout.panes() {
            if let Some(pane) = self.panes.get(&id) {
                panes.push(if include_cells {
                    pane.snapshot(&id)
                } else {
                    pane.metadata_snapshot(&id)
                });
            }
        }
        sym_protocol::TabSnapshot {
            id: self.id.clone(),
            title: self.title.clone(),
            group: self.group.clone(),
            zoomed: self.zoomed.clone(),
            layout: self.layout.clone(),
            focused: self.focused.clone(),
            panes,
            sync_panes: self.sync_panes,
        }
    }

    fn kill_all(&mut self) {
        for pane in self.panes.values_mut() {
            pane.kill();
        }
        self.panes.clear();
    }
}

/// One space: a named group of tabs.
#[derive(Debug)]
pub struct Space {
    /// Identity.
    pub id: SpaceId,
    /// Name in the sidebar.
    pub name: String,
    /// Tab groups defined inside this space.
    pub groups: Vec<TabGroupSnapshot>,
    /// Tabs in strip order.
    pub tabs: Vec<Tab>,
    /// The visible tab.
    pub active_tab: Option<TabId>,
    /// Remote box ID if this space is bound to a remote SSH box.
    pub remote_box: Option<String>,
}

impl Space {
    fn snapshot(&self, cell_tab: Option<&TabId>) -> sym_protocol::SpaceSnapshot {
        sym_protocol::SpaceSnapshot {
            id: self.id.clone(),
            name: self.name.clone(),
            groups: self.groups.clone(),
            tabs: self
                .tabs
                .iter()
                .map(|tab| {
                    let include = match cell_tab {
                        Some(target) => &tab.id == target,
                        None => true,
                    };
                    tab.snapshot(include)
                })
                .collect(),
            active_tab: self.active_tab.clone(),
            remote_box: self.remote_box.clone(),
        }
    }

    fn find_tab(&self, id: &TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| &tab.id == id)
    }
}

/// Where a command's structured answer travels.
pub enum Outcome {
    /// A one-liner for the CLI.
    Text(String),
    /// A structured value.
    Json(serde_json::Value),
    /// The whole workspace.
    Snapshot(Box<WorkspaceSnapshot>),
}

impl From<Outcome> for Response {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Text(output) => Response::Ok { output },
            Outcome::Json(value) => Response::Json { value },
            Outcome::Snapshot(snapshot) => Response::Snapshot {
                snapshot: *snapshot,
            },
        }
    }
}

const DEFAULT_COLS: usize = 100;
const DEFAULT_ROWS: usize = 30;

struct Subscriber {
    id: u64,
    active_tab: Option<TabId>,
    tx: Sender<Response>,
}

struct Waiter {
    id: u64,
    pane: PaneId,
    pattern: String,
    state: Option<AgentState>,
    reply: Sender<Response>,
}

#[derive(Clone, Debug)]
struct HookEntry {
    id: String,
    event: String,
    command: String,
}

/// The whole workspace, owned by one thread.
pub struct Workspace {
    spaces: Vec<Space>,
    active_space: Option<SpaceId>,
    focused_pane: Option<PaneId>,
    theme: Theme,
    user_config: UserConfig,
    clipboard: Option<String>,
    clipboard_seq: u64,
    boxes: Vec<RemoteBoxSnapshot>,
    buffers: Vec<NamedBuffer>,
    popup: Option<PopupSnapshot>,
    pending_approvals: Vec<ApprovalRequest>,
    hooks: Vec<HookEntry>,
    bus: crate::bus::MessageBus,
    plugins: crate::plugins::PluginRegistry,
    approval_policy_enabled: bool,
    shared_palette: Arc<Mutex<Palette>>,
    shared_clipboard: Arc<Mutex<Option<String>>>,
    subscribers: Vec<Subscriber>,
    waiters: Vec<Waiter>,
    next_sub_id: u64,
    revision: u64,
    next: u64,
    last_agent_poll: Option<Instant>,
    host: Arc<dyn Host>,
    events: Sender<Event>,
    socket: PathBuf,
}

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace")
            .field("spaces", &self.spaces.len())
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Workspace {
    /// An empty workspace with the default theme.
    pub fn new(host: Arc<dyn Host>, events: Sender<Event>, theme: Theme, socket: PathBuf) -> Self {
        let shared_palette = Arc::new(Mutex::new(theme.palette.clone()));
        let shared_clipboard = Arc::new(Mutex::new(None));
        Self {
            spaces: Vec::new(),
            active_space: None,
            focused_pane: None,
            theme,
            user_config: UserConfig::default(),
            clipboard: None,
            clipboard_seq: 0,
            boxes: Vec::new(),
            buffers: Vec::new(),
            popup: None,
            pending_approvals: Vec::new(),
            hooks: Vec::new(),
            bus: crate::bus::MessageBus::new(),
            plugins: {
                let mut reg = crate::plugins::PluginRegistry::default();
                let _ = reg.discover();
                reg
            },
            approval_policy_enabled: false,
            shared_palette,
            shared_clipboard,
            subscribers: Vec::new(),
            waiters: Vec::new(),
            next_sub_id: 0,
            revision: 0,
            next: 0,
            last_agent_poll: None,
            host,
            events,
            socket,
        }
    }

    /// A workspace with one space holding one shell, which is what a terminal
    /// looks like the moment it starts.
    pub fn with_default_space(mut self) -> Self {
        let args = [("name".to_string(), "main".to_string())];
        if let Err(err) = self.dispatch_builtin("space.new", &args) {
            eprintln!("symd: could not start the first shell: {err}");
        }
        self
    }

    /// Attach a loaded `config.toml` and apply its explicit overrides to the active theme.
    pub fn with_user_config(mut self, config: UserConfig) -> Self {
        self.apply_user_config(config);
        self
    }

    fn apply_user_config(&mut self, config: UserConfig) {
        let mut theme = config
            .theme
            .as_deref()
            .and_then(load_theme)
            .unwrap_or_else(|| self.theme.clone());
        config.apply_to_theme(&mut theme);
        self.user_config = config;
        self.apply_theme(theme);
    }

    /// Snapshot the workspace structure for persistence.
    pub fn to_persisted(&self) -> crate::persist::PersistedState {
        use crate::persist::{
            PersistedBox, PersistedPane, PersistedSpace, PersistedState, PersistedTab,
            current_version,
        };
        let spaces = self
            .spaces
            .iter()
            .map(|space| PersistedSpace {
                id: space.id.clone(),
                name: space.name.clone(),
                groups: space.groups.clone(),
                active_tab: space.active_tab.clone(),
                remote_box: space.remote_box.clone(),
                tabs: space
                    .tabs
                    .iter()
                    .map(|tab| PersistedTab {
                        id: tab.id.clone(),
                        title: tab.title.clone(),
                        auto_title: tab.auto_title,
                        group: tab.group.clone(),
                        zoomed: tab.zoomed.clone(),
                        layout: tab.layout.clone(),
                        focused: tab.focused.clone(),
                        panes: tab
                            .panes
                            .iter()
                            .map(|(id, pane)| PersistedPane {
                                id: id.clone(),
                                title: pane.title.clone(),
                                cwd: pane.cwd.clone(),
                                agent_session: pane.agent_session.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect();
        let boxes = self
            .boxes
            .iter()
            .map(|b| PersistedBox {
                id: b.id.clone(),
                name: b.name.clone(),
                host: b.host.clone(),
                port: b.port,
                identity_file: b.identity_file.clone(),
                ssh_config: b.ssh_config.clone(),
                has_password: b.has_password,
                auto_reconnect: b.auto_reconnect,
            })
            .collect();
        PersistedState {
            version: current_version(),
            theme: self.theme.clone(),
            active_space: self.active_space.clone(),
            spaces,
            boxes,
        }
    }

    /// Restore a workspace from persisted state, spawning shells in each
    /// pane's saved `cwd` and preserving layout, tab groups, and theme.
    pub fn from_persisted(
        host: Arc<dyn Host>,
        events: Sender<Event>,
        socket: PathBuf,
        persisted: crate::persist::PersistedState,
    ) -> Self {
        let mut ws = Self::new(host, events, persisted.theme, socket);
        let mut max_id: u64 = 0;
        let bump = |raw: &str, max: &mut u64| {
            if let Some(n) = raw.rsplit('-').next().and_then(|s| s.parse::<u64>().ok()) {
                *max = (*max).max(n);
            }
        };

        for p_box in persisted.boxes {
            bump(&p_box.id, &mut max_id);
            ws.boxes.push(sym_protocol::RemoteBoxSnapshot {
                id: p_box.id,
                name: p_box.name,
                host: p_box.host,
                port: p_box.port,
                status: sym_protocol::RemoteBoxStatus::Disconnected,
                detail: String::new(),
                identity_file: p_box.identity_file,
                ssh_config: p_box.ssh_config,
                has_password: p_box.has_password,
                auto_reconnect: p_box.auto_reconnect,
            });
        }

        for p_space in persisted.spaces {
            bump(&p_space.id.0, &mut max_id);
            for g in &p_space.groups {
                bump(&g.id.0, &mut max_id);
            }
            let mut tabs = Vec::with_capacity(p_space.tabs.len());
            for p_tab in p_space.tabs {
                bump(&p_tab.id.0, &mut max_id);
                let mut panes = BTreeMap::new();
                for p_pane in p_tab.panes {
                    bump(&p_pane.id.0, &mut max_id);
                    match ws.spawn_shell_for_box(
                        &p_pane.id,
                        p_pane.cwd.clone(),
                        p_space.remote_box.as_deref(),
                    ) {
                        Ok(mut pane) => {
                            pane.title = p_pane.title;
                            if let Some(session) = p_pane.agent_session {
                                if let Some(cmd_line) =
                                    session.agent.resume_shell_line(&session.session_id)
                                    && let Some(writer) = pane.writer.as_mut()
                                {
                                    let _ = writeln!(writer, "{cmd_line}");
                                    let _ = writer.flush();
                                }
                                pane.agent_session = Some(session);
                            }
                            panes.insert(p_pane.id, pane);
                        }
                        Err(err) => {
                            eprintln!("symd: failed to restore pane {}: {err}", p_pane.id);
                        }
                    }
                }
                if panes.is_empty() {
                    continue;
                }
                let focused = if panes.contains_key(&p_tab.focused) {
                    p_tab.focused
                } else {
                    panes.keys().next().unwrap().clone()
                };
                let auto_title = p_tab.auto_title || p_tab.title.starts_with("tab ");
                tabs.push(Tab {
                    id: p_tab.id,
                    title: p_tab.title,
                    auto_title,
                    group: p_tab.group,
                    zoomed: p_tab.zoomed.filter(|z| panes.contains_key(z)),
                    layout: p_tab.layout,
                    focused,
                    panes,
                    sync_panes: false,
                });
            }
            if tabs.is_empty() {
                continue;
            }
            if let Some(box_id) = p_space.remote_box.as_deref()
                && let Some(b) = ws.boxes.iter_mut().find(|b| b.id == box_id)
            {
                b.status = sym_protocol::RemoteBoxStatus::Connecting;
                b.detail = format!("connecting to {}", b.host);
            }
            let active_tab = p_space
                .active_tab
                .filter(|id| tabs.iter().any(|t| &t.id == id))
                .or_else(|| tabs.first().map(|t| t.id.clone()));
            ws.spaces.push(Space {
                id: p_space.id,
                name: p_space.name,
                groups: p_space.groups,
                tabs,
                active_tab,
                remote_box: p_space.remote_box,
            });
        }

        ws.next = max_id;
        if ws.spaces.is_empty() {
            return ws.with_default_space();
        }
        ws.active_space = persisted
            .active_space
            .filter(|id| ws.spaces.iter().any(|s| &s.id == id))
            .or_else(|| ws.spaces.first().map(|s| s.id.clone()));
        ws.focused_pane = ws
            .active_space
            .as_ref()
            .and_then(|sid| ws.spaces.iter().find(|s| &s.id == sid))
            .and_then(|s| {
                let tid = s.active_tab.as_ref()?;
                s.tabs.iter().find(|t| &t.id == tid)
            })
            .map(|t| t.focused.clone());
        ws
    }

    /// The socket the daemon listens on, so `Welcome` can report it.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Current revision, for clients that poll.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Bytes a child wrote to its pty, parsed into that pane's grid.
    ///
    /// Missing panes are ignored: a reader thread can outlive the pane it was
    /// started for by one event.
    pub fn feed(&mut self, pane_id: &PaneId, bytes: &[u8]) {
        let mut clipboard_update = None;
        let mut detected_images = Vec::new();
        let mut needs_input_hook = false;
        let is_focused = self.focused_pane.as_ref() == Some(pane_id);
        let found = if let Some(pane) = self.pane_mut(pane_id) {
            detected_images = pane.image_scan.scan(bytes);
            for st in pane.osc7501.scan(bytes) {
                // Precedence: explicit Hook > OSC 7501 > Process detection.
                if pane.agent_source != AgentSource::Hook {
                    let prev = pane.agent;
                    pane.agent = st.state;
                    pane.agent_detail = st.format_detail();
                    pane.agent_source = if st.state == AgentState::Idle {
                        AgentSource::Unset
                    } else {
                        AgentSource::Osc7501
                    };
                    if st.state == AgentState::NeedsInput && prev != AgentState::NeedsInput {
                        needs_input_hook = true;
                    }
                }
            }
            if let Some(new_cwd) = pane.osc7.scan(bytes) {
                if pane.cwd.as_ref() != Some(&new_cwd) {
                    pane.cwd = Some(new_cwd);
                    pane.refresh_git_branch(true);
                }
                pane.has_osc7_cwd = true;
            } else if !pane.has_osc7_cwd
                && pane.running
                && looks_like_command_boundary(bytes)
                && pane
                    .last_cwd_poll
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
            {
                pane.last_cwd_poll = Some(Instant::now());
                if let Some(os_cwd) = pane.pid.and_then(child_cwd) {
                    if pane.cwd.as_ref() != Some(&os_cwd) {
                        pane.cwd = Some(os_cwd);
                        pane.refresh_git_branch(true);
                    } else {
                        pane.refresh_git_branch(false);
                    }
                } else {
                    pane.refresh_git_branch(false);
                }
            } else {
                pane.refresh_git_branch(false);
            }

            pane.grid.advance(bytes);
            if let Some(pipe_path) = pane.pipe_path.clone()
                && let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&pipe_path)
            {
                let _ = file.write_all(bytes);
            }
            let now_secs = unix_now_secs();
            for ev in pane.osc133.scan(bytes) {
                match ev {
                    Osc133Event::CommandStart => {
                        let cmd_line = pane.grid.tail_text(1).trim().to_string();
                        pane.commands.push(CommandBlock {
                            command: cmd_line,
                            exit_code: None,
                            started_at: now_secs,
                            finished_at: None,
                            summary: "running".to_string(),
                        });
                        if pane.commands.len() > 20 {
                            pane.commands.remove(0);
                        }
                    }
                    Osc133Event::CommandFinished(code) => {
                        if let Some(last) = pane.commands.last_mut()
                            && last.finished_at.is_none()
                        {
                            last.exit_code = code;
                            last.finished_at = Some(now_secs);
                            last.summary = match code {
                                Some(0) => "ok".to_string(),
                                Some(c) => format!("exit {c}"),
                                None => "done".to_string(),
                            };
                        }
                    }
                    Osc133Event::PromptStart | Osc133Event::CommandInputStart => {}
                }
            }
            let mut fired_activity = false;
            if pane.monitor_activity && !is_focused && !pane.has_activity {
                pane.has_activity = true;
                fired_activity = true;
            }
            let osc_title = pane.grid.title();
            if !osc_title.trim().is_empty() {
                pane.title = osc_title.trim().to_string();
            }
            clipboard_update = pane.grid.take_clipboard_update();
            let replies = pane.grid.take_pty_writes();
            if !replies.is_empty()
                && let Some(writer) = pane.writer.as_mut()
            {
                for reply in replies {
                    let _ = writer.write_all(reply.as_bytes());
                }
                let _ = writer.flush();
            }
            fired_activity
        } else {
            false
        };
        if found {
            self.fire_hooks("on-pane-activity", Some(pane_id));
        }
        if needs_input_hook {
            self.fire_hooks("on-agent-needs-input", Some(pane_id));
        }
        let found = self.pane_mut(pane_id).is_some();
        if found {
            if !bytes.is_empty()
                && let Some((s, _)) = self.locate(pane_id)
                && let Some(box_id) = self.spaces[s].remote_box.clone()
                && let Some(tail) = self.pane_mut(pane_id).map(|p| p.grid.tail_text(6))
                && let Some(b) = self.boxes.iter_mut().find(|b| b.id == box_id)
                && b.status == RemoteBoxStatus::Connecting
            {
                if let Some(err_line) = extract_ssh_error_line(&tail) {
                    b.status = RemoteBoxStatus::Error;
                    b.detail = err_line;
                } else {
                    let has_live_output = tail.lines().map(str::trim).any(|line| {
                        !line.is_empty()
                            && !line.starts_with("Connecting to ")
                            && !line.to_ascii_lowercase().starts_with("ssh:")
                    });
                    if has_live_output {
                        b.status = RemoteBoxStatus::Connected;
                        b.detail = format!("connected to {}", b.host);
                    }
                }
            }
            self.refresh_auto_tab_title(pane_id);
            if let Some(clip) = clipboard_update {
                self.clipboard = Some(clip);
                self.clipboard_seq += 1;
            }
            for img in detected_images {
                let _ = self.open_image_pane(pane_id, img.title, img.path, SplitDir::Right);
            }
            self.touch();
        }
    }

    fn open_image_pane(
        &mut self,
        target: &PaneId,
        title: String,
        abs_path: PathBuf,
        dir: SplitDir,
    ) -> Result<PaneId, String> {
        let (s, t) = self
            .locate(target)
            .ok_or_else(|| format!("no pane `{target}`"))?;
        let id = PaneId(self.id("pane"));
        let pane = Pane {
            title,
            grid: Term::new(80, 24, 0),
            agent: AgentState::Idle,
            agent_detail: String::new(),
            agent_session: None,
            agent_source: AgentSource::Unset,
            detected_agent_pid: None,
            running: true,
            cwd: abs_path.parent().map(Path::to_path_buf),
            has_osc7_cwd: false,
            git_branch: None,
            git_cache: None,
            osc7: Osc7Scanner::default(),
            osc133: Osc133Scanner::default(),
            osc7501: crate::osc7501::Osc7501Scanner::default(),
            commands: Vec::new(),
            exit_code: None,
            remain_on_exit: false,
            monitor_activity: false,
            monitor_silence_ms: None,
            has_activity: false,
            pipe_path: None,
            last_cmd: None,
            last_env: Vec::new(),
            git_dirty_count: 0,
            git_added: 0,
            git_deleted: 0,
            image_path: Some(abs_path.display().to_string()),
            image_scan: crate::image_scan::InlineImageScanner::default(),
            last_cwd_poll: None,
            writer: None,
            killer: None,
            resize: None,
            pid: None,
        };
        let tab = &mut self.spaces[s].tabs[t];
        if !tab.layout.split_oriented(target, dir, false, id.clone()) {
            return Err(format!("`{target}` is not in the layout it belongs to"));
        }
        tab.zoomed = None;
        tab.panes.insert(id.clone(), pane);
        tab.focused = id.clone();
        self.focused_pane = Some(id.clone());
        Ok(id)
    }

    /// Look for a known coding-agent process under each pane shell and fill in
    /// agent status when no hook has reported one. This is what makes an agent
    /// launched by typing `claude` (or `agy`) into a pane show up in the UI.
    pub fn poll_agent_processes(&mut self) {
        if self
            .last_agent_poll
            .is_some_and(|last| last.elapsed() < Duration::from_millis(900))
        {
            return;
        }
        self.last_agent_poll = Some(Instant::now());

        let mut changed = false;
        for space in &mut self.spaces {
            for tab in &mut space.tabs {
                for pane in tab.panes.values_mut() {
                    if !pane.running {
                        continue;
                    }
                    let Some(pid) = pane.pid else {
                        continue;
                    };
                    changed |= pane.observe_agent_process(detect_agent_process(pid));
                }
            }
        }
        if changed {
            self.touch();
        }
    }

    fn refresh_auto_tab_title(&mut self, pane_id: &PaneId) {
        let Some(tab) = self
            .spaces
            .iter_mut()
            .flat_map(|space| &mut space.tabs)
            .find(|tab| tab.focused == *pane_id)
        else {
            return;
        };
        if !tab.auto_title {
            return;
        }
        let Some(pane) = tab.panes.get(pane_id) else {
            return;
        };
        if matches!(pane.agent, AgentState::Working | AgentState::NeedsInput) {
            return;
        }
        let osc_title = pane.grid.title();
        let title = if !osc_title.trim().is_empty() {
            osc_title.trim().to_string()
        } else if pane.title != "shell" {
            pane.title.clone()
        } else {
            let project = pane
                .cwd
                .as_ref()
                .and_then(|cwd| cwd.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Terminal");
            match pane.git_branch.as_deref() {
                Some(branch) => format!("{project} · {branch}"),
                None => project.to_string(),
            }
        };
        if !title.is_empty() {
            tab.title = title;
        }
    }

    /// Register a push subscriber and immediately send an initial viewport snapshot.
    pub fn add_subscriber(&mut self, active_tab: Option<TabId>, tx: Sender<Response>) -> u64 {
        self.next_sub_id += 1;
        let id = self.next_sub_id;
        let snapshot = self.viewport_snapshot(active_tab.as_ref());
        if tx.send(Response::Snapshot { snapshot }).is_ok() {
            self.subscribers.push(Subscriber { id, active_tab, tx });
        }
        id
    }

    /// Update a subscriber's `active_tab` and push a fresh viewport snapshot.
    pub fn update_subscriber(&mut self, id: u64, active_tab: Option<TabId>) {
        let Some(pos) = self.subscribers.iter().position(|sub| sub.id == id) else {
            return;
        };
        self.subscribers[pos].active_tab = active_tab.clone();
        let snapshot = self.viewport_snapshot(active_tab.as_ref());
        if self.subscribers[pos]
            .tx
            .send(Response::Snapshot { snapshot })
            .is_err()
        {
            self.subscribers.remove(pos);
        }
    }

    /// Remove a subscriber when its socket closes.
    pub fn remove_subscriber(&mut self, id: u64) {
        self.subscribers.retain(|sub| sub.id != id);
    }

    fn wait_payload(
        revision: u64,
        pane: &PaneId,
        snapshot: Option<PaneSnapshot>,
        timed_out: bool,
    ) -> Response {
        match snapshot {
            Some(snap) => {
                let text = snap.text();
                Response::Json {
                    value: serde_json::json!({
                        "pane": pane.0,
                        "revision": revision,
                        "agent": snap.agent,
                        "running": snap.running,
                        "timed_out": timed_out,
                        "text": text,
                    }),
                }
            }
            None => Response::Json {
                value: serde_json::json!({
                    "pane": pane.0,
                    "revision": revision,
                    "running": false,
                    "timed_out": timed_out,
                    "closed": true,
                    "text": "",
                }),
            },
        }
    }

    /// Register an asynchronous `pane.wait` waiter, replying immediately when its
    /// pattern/state condition is already satisfied or spawning a timeout timer.
    pub fn register_waiter(&mut self, invocation: &Invocation, reply: Sender<Response>) {
        let normalized = match invocation.clone().normalized() {
            Ok(inv) => inv,
            Err(err) => {
                let _ = reply.send(Response::Error {
                    message: err.to_string(),
                });
                return;
            }
        };
        let arg = |name: &str| -> String { normalized.get(name).unwrap_or_default().to_string() };
        let pane_id = match self.resolve_pane(&arg("pane")) {
            Ok(id) => id,
            Err(err) => {
                let _ = reply.send(Response::Error { message: err });
                return;
            }
        };
        let pattern = arg("pattern");
        let state = match arg("state").as_str() {
            "" | "any" => None,
            "idle" => Some(AgentState::Idle),
            "working" => Some(AgentState::Working),
            "waiting" | "needs-input" => Some(AgentState::NeedsInput),
            "done" => Some(AgentState::Done),
            "failed" => Some(AgentState::Failed),
            other => {
                let _ = reply.send(Response::Error {
                    message: format!("`{other}` is not an agent state"),
                });
                return;
            }
        };
        let timeout_ms = arg("timeout_ms")
            .parse::<u64>()
            .unwrap_or(30_000)
            .clamp(1, 300_000);

        let snap = match self.pane_mut(&pane_id) {
            Some(pane) => pane.snapshot(&pane_id),
            None => {
                let _ = reply.send(Response::Error {
                    message: format!("no pane `{pane_id}`"),
                });
                return;
            }
        };

        let text = snap.text();
        let immediate = (!pattern.is_empty() && text.contains(&pattern))
            || state.is_some_and(|wanted| snap.agent == wanted)
            || (!snap.running && pattern.is_empty() && state.is_none());
        if immediate {
            let _ = reply.send(Self::wait_payload(
                self.revision,
                &pane_id,
                Some(snap),
                false,
            ));
            return;
        }

        self.next_sub_id += 1;
        let waiter_id = self.next_sub_id;
        self.waiters.push(Waiter {
            id: waiter_id,
            pane: pane_id,
            pattern,
            state,
            reply,
        });
        let events = self.events.clone();
        let _ = std::thread::Builder::new()
            .name(format!("symd-wait-{waiter_id}"))
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(timeout_ms));
                let _ = events.send(Event::WaitTimeout(waiter_id));
            });
    }

    /// Resolve a waiter when its timeout expires before its condition matches.
    pub fn timeout_waiter(&mut self, id: u64) {
        let Some(pos) = self.waiters.iter().position(|w| w.id == id) else {
            return;
        };
        let waiter = self.waiters.remove(pos);
        let snap = self
            .pane_mut(&waiter.pane)
            .map(|p| p.snapshot(&waiter.pane));
        let _ = waiter
            .reply
            .send(Self::wait_payload(self.revision, &waiter.pane, snap, true));
    }

    fn resolve_waiters(&mut self) {
        if self.waiters.is_empty() {
            return;
        }
        let revision = self.revision;
        let pending = std::mem::take(&mut self.waiters);
        let mut remaining = Vec::with_capacity(pending.len());
        for waiter in pending {
            let Some(snap) = self
                .pane_mut(&waiter.pane)
                .map(|p| p.snapshot(&waiter.pane))
            else {
                let _ = waiter
                    .reply
                    .send(Self::wait_payload(revision, &waiter.pane, None, false));
                continue;
            };
            let matches = if (waiter.pattern.is_empty() && waiter.state.is_none()) || !snap.running
            {
                true
            } else {
                let pattern_ok = waiter.pattern.is_empty() || snap.text().contains(&waiter.pattern);
                let state_ok = waiter.state.is_none_or(|wanted| snap.agent == wanted);
                pattern_ok && state_ok
            };
            if matches {
                let _ = waiter.reply.send(Self::wait_payload(
                    revision,
                    &waiter.pane,
                    Some(snap),
                    false,
                ));
            } else {
                remaining.push(waiter);
            }
        }
        self.waiters = remaining;
    }

    /// The child in `pane` exited. Keep it open when `remain_on_exit` is set;
    /// otherwise close the pane (and its tab if empty).
    pub fn mark_exited(&mut self, pane_id: &PaneId) {
        self.fire_hooks("on-pane-exited", Some(pane_id));
        let Some((s, t)) = self.locate(pane_id) else {
            return;
        };
        if self.spaces[s].tabs[t]
            .panes
            .get(pane_id)
            .is_some_and(|p| p.remain_on_exit)
        {
            if let Some(pane) = self.spaces[s].tabs[t].panes.get_mut(pane_id) {
                pane.running = false;
                pane.writer = None;
                pane.killer = None;
                if pane.exit_code.is_none() {
                    pane.exit_code = Some(0);
                }
            }
            self.touch();
            return;
        }
        let space_id = self.spaces[s].id.clone();
        let remote_box = self.spaces[s].remote_box.clone();
        let tab = &mut self.spaces[s].tabs[t];
        let tail = tab
            .panes
            .remove(pane_id)
            .map(|mut pane| {
                let tail = pane.grid.tail_text(6);
                pane.running = false;
                pane.writer = None;
                pane.killer = None;
                tail
            })
            .unwrap_or_default();
        if tab.panes.is_empty() {
            self.close_tab(s, t);
            if let Some(box_id) = remote_box
                && !self.spaces.iter().any(|sp| sp.id == space_id)
                && let Some(b) = self.boxes.iter_mut().find(|b| b.id == box_id)
            {
                if let Some(err_line) = extract_ssh_error_line(&tail) {
                    b.status = RemoteBoxStatus::Error;
                    b.detail = err_line;
                } else {
                    b.status = RemoteBoxStatus::Disconnected;
                    b.detail.clear();
                }
            }
            self.touch();
            return;
        }
        tab.layout.remove(pane_id);
        if tab.zoomed.as_ref() == Some(pane_id) {
            tab.zoomed = None;
        }
        if &tab.focused == pane_id {
            tab.focused = tab
                .layout
                .panes()
                .first()
                .cloned()
                .unwrap_or_else(|| pane_id.clone());
        }
        self.focused_pane = Some(tab.focused.clone());
        self.touch();
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}-{}", self.next)
    }

    fn touch(&mut self) {
        self.revision += 1;
        self.resolve_waiters();
        if self.subscribers.is_empty() {
            return;
        }
        let mut cache: Vec<(Option<TabId>, WorkspaceSnapshot)> = Vec::new();
        let mut subscribers = std::mem::take(&mut self.subscribers);
        subscribers.retain(|sub| {
            let snapshot =
                if let Some((_, cached)) = cache.iter().find(|(tab, _)| *tab == sub.active_tab) {
                    cached.clone()
                } else {
                    let built = self.viewport_snapshot(sub.active_tab.as_ref());
                    cache.push((sub.active_tab.clone(), built.clone()));
                    built
                };
            sub.tx.send(Response::Snapshot { snapshot }).is_ok()
        });
        self.subscribers = subscribers;
    }

    /// The whole workspace, ready to paint.
    pub fn snapshot(&self) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            revision: self.revision,
            spaces: self
                .spaces
                .iter()
                .map(|space| space.snapshot(None))
                .collect(),
            active_space: self.active_space.clone(),
            focused_pane: self.focused_pane.clone(),
            theme: self.theme.clone(),
            clipboard: self.clipboard.clone(),
            clipboard_seq: self.clipboard_seq,
            boxes: self.boxes.clone(),
            buffers: self.buffers.clone(),
            popup: self.popup.clone(),
            pending_approvals: self.pending_approvals.clone(),
        }
    }

    /// Viewport-scoped snapshot: full cell grids only for `active_tab` (falling
    /// back to the daemon's active space's active tab), and metadata-only for
    /// background tabs so multiplexed workspaces stay compact.
    pub fn viewport_snapshot(&self, active_tab: Option<&TabId>) -> WorkspaceSnapshot {
        let fallback_tab = self
            .active_space
            .as_ref()
            .and_then(|id| self.spaces.iter().find(|space| &space.id == id))
            .and_then(|space| space.active_tab.clone());
        let target_tab = active_tab.cloned().or(fallback_tab);
        WorkspaceSnapshot {
            revision: self.revision,
            spaces: self
                .spaces
                .iter()
                .map(|space| space.snapshot(target_tab.as_ref()))
                .collect(),
            active_space: self.active_space.clone(),
            focused_pane: self.focused_pane.clone(),
            theme: self.theme.clone(),
            clipboard: self.clipboard.clone(),
            clipboard_seq: self.clipboard_seq,
            boxes: self.boxes.clone(),
            buffers: self.buffers.clone(),
            popup: self.popup.clone(),
            pending_approvals: self.pending_approvals.clone(),
        }
    }

    // ---- lookups -------------------------------------------------------

    fn space_index(&self, needle: &str) -> Option<usize> {
        if needle.is_empty() {
            return match &self.active_space {
                Some(id) => self.spaces.iter().position(|space| &space.id == id),
                None => (!self.spaces.is_empty()).then_some(0),
            };
        }
        self.spaces
            .iter()
            .position(|space| space.id.0 == needle)
            .or_else(|| self.spaces.iter().position(|space| space.name == needle))
    }

    fn locate(&self, pane: &PaneId) -> Option<(usize, usize)> {
        for (s, space) in self.spaces.iter().enumerate() {
            for (t, tab) in space.tabs.iter().enumerate() {
                if tab.panes.contains_key(pane) {
                    return Some((s, t));
                }
            }
        }
        None
    }

    fn resolve_pane(&self, needle: &str) -> Result<PaneId, String> {
        if needle.is_empty() {
            return self.focused_pane.clone().ok_or_else(|| {
                "there is no focused pane; start one with `sym space.new --name main`".to_string()
            });
        }
        let id = PaneId(needle.to_string());
        if self.locate(&id).is_some() {
            Ok(id)
        } else {
            Err(format!(
                "no pane `{needle}`; `sym list` shows the ids that exist"
            ))
        }
    }

    fn resolve_tab(&self, needle: &str) -> Result<(SpaceId, TabId), String> {
        if needle.is_empty() {
            let space = self
                .active_space
                .clone()
                .or_else(|| self.spaces.first().map(|space| space.id.clone()))
                .ok_or_else(|| "there are no spaces yet".to_string())?;
            let found = self
                .spaces
                .iter()
                .find(|candidate| candidate.id == space)
                .and_then(|candidate| candidate.active_tab.clone())
                .ok_or_else(|| "the active space has no tabs".to_string())?;
            return Ok((space, found));
        }
        for space in &self.spaces {
            if let Some(tab) = space.find_tab(&TabId(needle.to_string())) {
                return Ok((space.id.clone(), tab.id.clone()));
            }
        }
        Err(format!("no tab `{needle}`"))
    }

    fn pane_mut(&mut self, id: &PaneId) -> Option<&mut Pane> {
        let (s, t) = self.locate(id)?;
        self.spaces[s].tabs[t].panes.get_mut(id)
    }

    // ---- spawning ------------------------------------------------------

    /// Start one shell for the pane `id` and hand its output stream to a reader
    /// thread that reports back into this workspace's event channel.
    fn spawn_shell_for_box(
        &mut self,
        id: &PaneId,
        cwd: Option<PathBuf>,
        remote_box: Option<&str>,
    ) -> Result<Pane, String> {
        self.spawn_shell_with_options(id, cwd, remote_box, None, Vec::new(), false)
    }

    fn spawn_shell_with_options(
        &mut self,
        id: &PaneId,
        cwd: Option<PathBuf>,
        remote_box: Option<&str>,
        cmd: Option<String>,
        extra_env: Vec<(String, String)>,
        remain_on_exit: bool,
    ) -> Result<Pane, String> {
        let (mut program, mut args, mut env) = match remote_box {
            Some(box_id) => {
                let b = self
                    .boxes
                    .iter()
                    .find(|b| b.id == box_id)
                    .ok_or_else(|| format!("unknown box `{box_id}`"))?;
                let mut args = vec![
                    "-tt".to_string(),
                    "-o".to_string(),
                    "ConnectTimeout=10".to_string(),
                ];
                if let Some(port) = b.port {
                    args.push("-p".to_string());
                    args.push(port.to_string());
                }
                if let Some(key) = b.identity_file.as_deref().filter(|s| !s.trim().is_empty()) {
                    args.push("-i".to_string());
                    args.push(expand_tilde(key));
                }
                if let Some(config) = b.ssh_config.as_deref().filter(|s| !s.trim().is_empty()) {
                    args.push("-F".to_string());
                    args.push(expand_tilde(config));
                }
                if b.auto_reconnect {
                    let ctrl_dir = crate::keyring::ensure_control_dir();
                    args.extend([
                        "-o".to_string(),
                        "ServerAliveInterval=30".to_string(),
                        "-o".to_string(),
                        "ServerAliveCountMax=3".to_string(),
                        "-o".to_string(),
                        "ControlMaster=auto".to_string(),
                        "-o".to_string(),
                        format!("ControlPath={}/%C", ctrl_dir.display()),
                        "-o".to_string(),
                        "ControlPersist=10m".to_string(),
                    ]);
                }
                args.push(b.host.clone());
                let mut env = Vec::new();
                if b.has_password
                    && let Ok(askpass) = crate::keyring::ensure_askpass_script()
                {
                    env.push((
                        "SSH_ASKPASS".to_string(),
                        askpass.to_string_lossy().into_owned(),
                    ));
                    env.push(("SSH_ASKPASS_REQUIRE".to_string(), "force".to_string()));
                    env.push(("DISPLAY".to_string(), "symbiote:0".to_string()));
                    env.push(("SYMBIOTE_KEYRING_BOX".to_string(), b.id.clone()));
                }
                (Some("ssh".to_string()), args, env)
            }
            None => {
                let program = self
                    .user_config
                    .shell
                    .clone()
                    .filter(|s| !s.trim().is_empty());
                let args = if !self.user_config.shell_args.is_empty() {
                    self.user_config.shell_args.clone()
                } else if self.theme.terminal.login_shell {
                    vec!["-l".to_string()]
                } else {
                    Vec::new()
                };
                let mut env: Vec<(String, String)> = self
                    .user_config
                    .env
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if !self.user_config.term.trim().is_empty()
                    && !self.user_config.env.contains_key("TERM")
                {
                    env.push(("TERM".to_string(), self.user_config.term.clone()));
                }
                (program, args, env)
            }
        };
        if let Some(cmd_line) = cmd.as_deref().filter(|s| !s.trim().is_empty())
            && remote_box.is_none()
        {
            program = Some("/bin/sh".to_string());
            args = vec!["-lc".to_string(), cmd_line.to_string()];
        }
        env.extend(extra_env.clone());
        let bus_token = self.bus.register_pane(id);
        env.push(("SYMBIOTE_PANE_ID".to_string(), id.0.clone()));
        env.push(("SYMBIOTE_BUS_TOKEN".to_string(), bus_token));
        let cwd = cwd.or_else(|| {
            self.user_config
                .cwd
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|raw| PathBuf::from(expand_tilde(raw)))
        });
        let spec = SpawnSpec {
            cols: DEFAULT_COLS as u16,
            rows: DEFAULT_ROWS as u16,
            cwd: cwd.clone(),
            program,
            args,
            pane_id: Some(id.0.clone()),
            socket: Some(self.socket.clone()),
            env,
        };
        let mut spawned = self.host.spawn(&spec)?;
        let reader = spawned.reader.take();
        let grid = Term::with_shared(
            DEFAULT_COLS,
            DEFAULT_ROWS,
            self.theme.terminal.scrollback,
            Arc::clone(&self.shared_palette),
            Arc::clone(&self.shared_clipboard),
        );
        let title = cmd
            .as_deref()
            .and_then(|c| c.split_whitespace().next())
            .filter(|s| !s.is_empty())
            .unwrap_or("shell")
            .to_string();
        let mut pane = Pane::new(title, grid, cwd, spawned);
        pane.remain_on_exit = remain_on_exit;
        pane.last_cmd = cmd.filter(|s| !s.trim().is_empty());
        pane.last_env = extra_env;
        if let Some(reader) = reader {
            self.attach_reader(id.clone(), reader);
        }
        Ok(pane)
    }

    fn attach_reader(&self, id: PaneId, mut reader: Box<dyn Read + Send>) {
        let events = self.events.clone();
        std::thread::Builder::new()
            .name(format!("symd-read-{id}"))
            .spawn(move || {
                let mut buffer = [0u8; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => {
                            if events
                                .send(Event::Output {
                                    pane: id.clone(),
                                    bytes: buffer[..n].to_vec(),
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                let _ = events.send(Event::Exited { pane: id });
            })
            .expect("spawn the pty reader thread");
    }

    fn new_tab(
        &mut self,
        space: usize,
        cwd: Option<PathBuf>,
        group: Option<TabGroupId>,
    ) -> Result<TabId, String> {
        self.new_tab_with_options(space, cwd, group, None, Vec::new(), false)
    }

    fn new_tab_with_options(
        &mut self,
        space: usize,
        cwd: Option<PathBuf>,
        group: Option<TabGroupId>,
        cmd: Option<String>,
        extra_env: Vec<(String, String)>,
        remain_on_exit: bool,
    ) -> Result<TabId, String> {
        let pane_id = PaneId(self.id("pane"));
        let tab_id = TabId(self.id("tab"));
        let remote_box = self.spaces.get(space).and_then(|s| s.remote_box.clone());
        let pane = self.spawn_shell_with_options(
            &pane_id,
            cwd,
            remote_box.as_deref(),
            cmd,
            extra_env,
            remain_on_exit,
        )?;
        let mut panes = BTreeMap::new();
        panes.insert(pane_id.clone(), pane);
        let tab = Tab {
            id: tab_id.clone(),
            title: format!("tab {}", self.spaces[space].tabs.len() + 1),
            auto_title: true,
            group,
            zoomed: None,
            sync_panes: false,
            layout: Layout::Leaf {
                pane: pane_id.clone(),
            },
            focused: pane_id.clone(),
            panes,
        };
        self.spaces[space].tabs.push(tab);
        self.spaces[space].active_tab = Some(tab_id.clone());
        self.active_space = Some(self.spaces[space].id.clone());
        self.focused_pane = Some(pane_id);
        Ok(tab_id)
    }

    // ---- dispatch ------------------------------------------------------

    /// Answer one request. Errors become [`Response::Error`], never a panic.
    pub fn handle(&mut self, request: &Request) -> Response {
        match request {
            Request::Hello { client } => Response::Welcome {
                version: sym_protocol::MANIFEST_VERSION.to_string(),
                socket: self.socket.display().to_string(),
                pid: std::process::id(),
            }
            .tap_hello(client),
            Request::Snapshot => Response::Snapshot {
                snapshot: self.snapshot(),
            },
            Request::Subscribe { active_tab } => Response::Snapshot {
                snapshot: self.viewport_snapshot(active_tab.as_ref()),
            },
            Request::SetSubscriptionTab { .. } => Response::Ok {
                output: "ok".into(),
            },
            Request::ViewportSnapshot {
                since_revision,
                active_tab,
            } => {
                if *since_revision == self.revision && self.revision > 0 {
                    Response::Unchanged {
                        revision: self.revision,
                    }
                } else {
                    Response::Snapshot {
                        snapshot: self.viewport_snapshot(active_tab.as_ref()),
                    }
                }
            }
            Request::Shutdown => Response::Ok {
                output: "shutting down".into(),
            },
            Request::Invoke { invocation } => {
                let invocation = match invocation.normalized() {
                    Ok(invocation) => invocation,
                    Err(err) => {
                        return Response::Error {
                            message: err.to_string(),
                        };
                    }
                };
                match self.run(&invocation) {
                    Ok(outcome) => outcome.into(),
                    Err(message) => Response::Error { message },
                }
            }
        }
    }

    fn run(&mut self, invocation: &Invocation) -> Result<Outcome, String> {
        let command = invocation.command();
        let mut args: Vec<(String, String)> = invocation
            .args()
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let outcome = match command {
            "commands" => Outcome::Json(manifest_json()),
            "session.snapshot" => Outcome::Snapshot(Box::new(self.snapshot())),
            "list" => Outcome::Text(self.list_text()),
            _ => self.dispatch_builtin(command, &args)?,
        };
        args.clear();
        Ok(outcome)
    }

    fn dispatch_builtin(
        &mut self,
        command: &str,
        args: &[(String, String)],
    ) -> Result<Outcome, String> {
        let arg = |name: &str| {
            args.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        match command {
            "clipboard.get" => Ok(Outcome::Json(serde_json::json!({
                "text": self.clipboard.clone().unwrap_or_default(),
                "seq": self.clipboard_seq,
            }))),
            "clipboard.set" => {
                let text = arg("text");
                self.clipboard = Some(text.clone());
                self.clipboard_seq = self.clipboard_seq.saturating_add(1);
                if let Ok(mut guard) = self.shared_clipboard.lock() {
                    *guard = Some(text.clone());
                }
                self.touch();
                Ok(Outcome::Text(format!(
                    "clipboard set ({} bytes)",
                    text.len()
                )))
            }
            "box.add" => {
                let name = arg("name");
                let host = arg("host");
                let port_str = arg("port");
                let port = if port_str.is_empty() {
                    Some(22)
                } else {
                    Some(
                        port_str
                            .parse::<u16>()
                            .map_err(|_| format!("invalid port `{port_str}`"))?,
                    )
                };
                let identity_raw = arg("identity_file");
                let identity_file = if identity_raw.trim().is_empty() {
                    None
                } else {
                    Some(identity_raw.trim().to_string())
                };
                let ssh_config_raw = arg("ssh_config");
                let ssh_config = if ssh_config_raw.trim().is_empty() {
                    None
                } else {
                    Some(ssh_config_raw.trim().to_string())
                };
                let password = arg("password");
                let auto_reconnect = arg("auto_reconnect") == "true";
                let id = self.id("box");
                let has_password = if !password.is_empty() {
                    crate::keyring::store_password(&id, &password)?;
                    true
                } else {
                    false
                };
                let entry = RemoteBoxSnapshot {
                    id: id.clone(),
                    name,
                    host,
                    port,
                    status: RemoteBoxStatus::Disconnected,
                    detail: String::new(),
                    identity_file,
                    ssh_config,
                    has_password,
                    auto_reconnect,
                };
                self.boxes.push(entry);
                self.touch();
                Ok(Outcome::Text(id))
            }
            "box.list" => {
                let json = serde_json::to_value(&self.boxes)
                    .map_err(|e| format!("cannot serialize boxes: {e}"))?;
                Ok(Outcome::Json(json))
            }
            "box.remove" => {
                let box_id = arg("box_id");
                let idx = self
                    .boxes
                    .iter()
                    .position(|b| b.id == box_id)
                    .ok_or_else(|| format!("unknown box `{box_id}`"))?;
                let removed = self.boxes.remove(idx);
                crate::keyring::delete_password(&box_id);
                self.close_spaces_for_box(&box_id);
                if removed.auto_reconnect {
                    close_ssh_control_master(
                        &removed.host,
                        removed.port,
                        removed.identity_file.as_deref(),
                    );
                }
                self.touch();
                Ok(Outcome::Text(format!("removed {box_id}")))
            }
            "box.connect" => {
                let box_id = arg("box_id");
                if self.approval_policy_enabled {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "box.connect".to_string(),
                        args: vec![("box_id".to_string(), box_id.clone())],
                        pane_id: None,
                        reason: format!("remote box connect `{box_id}` gated by policy"),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for box.connect {box_id}"
                    )));
                }
                let (box_name, box_host) = {
                    let b = self
                        .boxes
                        .iter()
                        .find(|b| b.id == box_id)
                        .ok_or_else(|| format!("unknown box `{box_id}`"))?;
                    (b.name.clone(), b.host.clone())
                };
                if let Some(idx) = self
                    .spaces
                    .iter()
                    .position(|s| s.remote_box.as_deref() == Some(box_id.as_str()))
                {
                    let opened_fresh = if self.spaces[idx].tabs.is_empty() {
                        self.new_tab(idx, None, None)?;
                        true
                    } else {
                        false
                    };
                    let space = &self.spaces[idx];
                    let space_id = space.id.clone();
                    let focused = space
                        .active_tab
                        .as_ref()
                        .and_then(|tid| space.find_tab(tid))
                        .map(|t| t.focused.clone());
                    self.active_space = Some(space_id.clone());
                    if focused.is_some() {
                        self.focused_pane = focused;
                    }
                    if let Some(b) = self.boxes.iter_mut().find(|b| b.id == box_id)
                        && (opened_fresh
                            || matches!(
                                b.status,
                                RemoteBoxStatus::Disconnected | RemoteBoxStatus::Error
                            ))
                    {
                        b.status = RemoteBoxStatus::Connecting;
                        b.detail = format!("connecting to {box_host}…");
                    }
                    self.touch();
                    return Ok(Outcome::Text(space_id.0));
                }

                let space_id = SpaceId(self.id("space"));
                let index = self.spaces.len();
                self.spaces.push(Space {
                    id: space_id.clone(),
                    name: box_name,
                    groups: Vec::new(),
                    tabs: Vec::new(),
                    active_tab: None,
                    remote_box: Some(box_id.clone()),
                });
                match self.new_tab(index, None, None) {
                    Ok(tab_id) => {
                        self.active_space = Some(space_id.clone());
                        if let Some(tab) =
                            self.spaces[index].tabs.iter_mut().find(|t| t.id == tab_id)
                            && let Some(pane) = tab.panes.get_mut(&tab.focused)
                        {
                            let msg = format!("\x1b[2mConnecting to {box_host}…\x1b[0m\r\n");
                            pane.grid.advance(msg.as_bytes());
                        }
                        if let Some(b) = self.boxes.iter_mut().find(|b| b.id == box_id) {
                            b.status = RemoteBoxStatus::Connecting;
                            b.detail = format!("connecting to {box_host}…");
                        }
                        self.touch();
                        Ok(Outcome::Text(space_id.0))
                    }
                    Err(err) => {
                        self.spaces.pop();
                        if let Some(b) = self.boxes.iter_mut().find(|b| b.id == box_id) {
                            b.status = RemoteBoxStatus::Error;
                            b.detail = err.clone();
                        }
                        self.touch();
                        Err(err)
                    }
                }
            }
            "box.disconnect" => {
                let box_id = arg("box_id");
                let (box_host, box_port, box_key, auto_reconnect) = {
                    let b = self
                        .boxes
                        .iter_mut()
                        .find(|b| b.id == box_id)
                        .ok_or_else(|| format!("unknown box `{box_id}`"))?;
                    b.status = RemoteBoxStatus::Disconnected;
                    b.detail.clear();
                    (
                        b.host.clone(),
                        b.port,
                        b.identity_file.clone(),
                        b.auto_reconnect,
                    )
                };
                self.close_spaces_for_box(&box_id);
                if auto_reconnect {
                    close_ssh_control_master(&box_host, box_port, box_key.as_deref());
                }
                self.touch();
                Ok(Outcome::Text(format!("disconnected {box_id}")))
            }
            "space.new" => {
                let name = arg("name");
                let requested_cwd = arg("cwd");
                let worktree_branch = arg("worktree");
                let mut start_cwd =
                    (!requested_cwd.is_empty()).then(|| PathBuf::from(&requested_cwd));
                if !worktree_branch.is_empty() {
                    let base = start_cwd.clone().unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                    start_cwd = Some(create_git_worktree(&base, &worktree_branch)?);
                }
                let id = SpaceId(self.id("space"));
                let index = self.spaces.len();
                self.spaces.push(Space {
                    id: id.clone(),
                    name: if name.is_empty() {
                        format!("space {}", index + 1)
                    } else {
                        name
                    },
                    groups: Vec::new(),
                    tabs: Vec::new(),
                    active_tab: None,
                    remote_box: None,
                });
                self.active_space = Some(id.clone());
                if arg("shell") != "false" {
                    self.new_tab(index, start_cwd, None)?;
                }
                self.touch();
                Ok(Outcome::Text(format!("created {}", id.0)))
            }
            "space.close" => {
                let index = self
                    .space_index(&arg("space"))
                    .ok_or_else(|| format!("no space `{}`", arg("space")))?;
                let mut space = self.spaces.remove(index);
                for tab in &mut space.tabs {
                    tab.kill_all();
                }
                self.active_space = self.spaces.first().map(|space| space.id.clone());
                self.focused_pane = self
                    .active_space
                    .clone()
                    .and_then(|id| self.spaces.iter().find(|space| space.id == id))
                    .and_then(|space| space.tabs.first())
                    .map(|tab| tab.focused.clone());
                self.touch();
                Ok(Outcome::Text(format!("closed space {}", space.id.0)))
            }
            "space.focus" => {
                let index = self
                    .space_index(&arg("space"))
                    .ok_or_else(|| format!("no space `{}`", arg("space")))?;
                let id = self.spaces[index].id.clone();
                self.focused_pane = self.spaces[index]
                    .tabs
                    .first()
                    .map(|tab| tab.focused.clone());
                self.active_space = Some(id.clone());
                self.touch();
                Ok(Outcome::Text(format!("focused {}", id.0)))
            }
            "space.move" => {
                let space_needle = arg("space");
                let src_idx = self
                    .space_index(&space_needle)
                    .ok_or_else(|| format!("no space `{space_needle}`"))?;
                let target_index = arg("index")
                    .parse::<i64>()
                    .map_err(|_| "index must be a number".to_string())?;
                let space = self.spaces.remove(src_idx);
                let id = space.id.clone();
                let len = self.spaces.len();
                let insert_at = if target_index < 0 {
                    len
                } else {
                    (target_index as usize).min(len)
                };
                self.spaces.insert(insert_at, space);
                self.touch();
                Ok(Outcome::Text(format!("moved {} to {insert_at}", id.0)))
            }
            "space.rename" => {
                let index = self
                    .space_index(&arg("space"))
                    .ok_or_else(|| format!("no space `{}`", arg("space")))?;
                let name = arg("name");
                self.spaces[index].name = name.clone();
                self.touch();
                Ok(Outcome::Text(format!("renamed to {name}")))
            }
            "space.cycle" => {
                if self.spaces.is_empty() {
                    return Err("no spaces exist yet".to_string());
                }
                let forward = arg("dir") != "prev";
                let cur = self
                    .active_space
                    .as_ref()
                    .and_then(|id| self.spaces.iter().position(|s| &s.id == id))
                    .unwrap_or(0);
                let len = self.spaces.len();
                let next_idx = if forward {
                    (cur + 1) % len
                } else {
                    (cur + len - 1) % len
                };
                let space = &self.spaces[next_idx];
                let id = space.id.clone();
                self.focused_pane = space
                    .active_tab
                    .as_ref()
                    .and_then(|tid| space.find_tab(tid))
                    .map(|tab| tab.focused.clone());
                self.active_space = Some(id.clone());
                self.touch();
                Ok(Outcome::Text(format!("focused {}", id.0)))
            }
            "tab.new" => {
                let index = match arg("space").is_empty() {
                    true => self.space_index(""),
                    false => self.space_index(&arg("space")),
                }
                .ok_or_else(|| {
                    "there are no spaces yet; create one with `sym space.new`".to_string()
                })?;
                let cwd = match arg("cwd") {
                    cwd if cwd.is_empty() => self
                        .focused_pane
                        .as_ref()
                        .and_then(|id| self.locate(id).map(|(s, t)| (s, t, id.clone())))
                        .and_then(|(s, t, id)| self.spaces[s].tabs[t].panes.get(&id))
                        .and_then(|pane| pane.cwd.clone()),
                    cwd => Some(PathBuf::from(cwd)),
                };
                let group = match arg("group") {
                    group if group.is_empty() => None,
                    group => {
                        let gid = TabGroupId(group.clone());
                        if !self.spaces[index].groups.iter().any(|g| g.id == gid) {
                            return Err(format!("no tab group `{group}` in that space"));
                        }
                        Some(gid)
                    }
                };
                let id = self.new_tab_with_options(
                    index,
                    cwd,
                    group,
                    (!arg("cmd").is_empty()).then(|| arg("cmd")),
                    parse_env_list(&arg("env")),
                    arg("remain_on_exit") == "true",
                )?;
                self.touch();
                Ok(Outcome::Text(format!("created {}", id.0)))
            }
            "tab.duplicate" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let space_idx = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let (group, cwd) = {
                    let tab = self.spaces[space_idx]
                        .find_tab(&tab_id)
                        .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                    let cwd = tab.panes.get(&tab.focused).and_then(|p| p.cwd.clone());
                    (tab.group.clone(), cwd)
                };
                let id = self.new_tab(space_idx, cwd, group)?;
                self.touch();
                Ok(Outcome::Text(format!("duplicated into {}", id.0)))
            }
            "tab.rename" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let title = arg("title");
                let space_idx = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let tab = self.spaces[space_idx]
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                tab.title = title.clone();
                tab.auto_title = false;
                self.touch();
                Ok(Outcome::Text(format!("renamed {tab_id} to {title}")))
            }
            "tab.move" => {
                let (src_space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let src_idx = self
                    .space_index(&src_space_id.0)
                    .ok_or_else(|| format!("no space `{src_space_id}`"))?;
                let dst_idx = if arg("space").is_empty() {
                    src_idx
                } else {
                    self.space_index(&arg("space"))
                        .ok_or_else(|| format!("no space `{}`", arg("space")))?
                };
                let target_index = arg("index")
                    .parse::<i64>()
                    .map_err(|_| "index must be a number".to_string())?;
                let src_pos = self.spaces[src_idx]
                    .tabs
                    .iter()
                    .position(|tab| tab.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                let mut tab = self.spaces[src_idx].tabs.remove(src_pos);
                if src_idx != dst_idx {
                    tab.group = None;
                    if self.spaces[src_idx].active_tab.as_ref() == Some(&tab_id) {
                        self.spaces[src_idx].active_tab =
                            self.spaces[src_idx].tabs.first().map(|t| t.id.clone());
                    }
                }
                let dst_len = self.spaces[dst_idx].tabs.len();
                let insert_at = if target_index < 0 {
                    dst_len
                } else {
                    (target_index as usize).min(dst_len)
                };
                self.spaces[dst_idx].tabs.insert(insert_at, tab);
                self.spaces[dst_idx].active_tab = Some(tab_id.clone());
                self.active_space = Some(self.spaces[dst_idx].id.clone());
                self.touch();
                Ok(Outcome::Text(format!("moved {tab_id}")))
            }
            "tab.layout_resize" => {
                let sizes = arg("sizes");
                let mut changed = 0usize;
                for entry in sizes.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let (pane_str, dims) = entry.split_once(':').ok_or_else(|| {
                        format!("invalid entry `{entry}`; expected pane:colsxrows")
                    })?;
                    let (cols_s, rows_s) = dims
                        .split_once('x')
                        .ok_or_else(|| format!("invalid size `{dims}`; expected colsxrows"))?;
                    let cols = cols_s
                        .parse::<usize>()
                        .map_err(|_| format!("invalid cols `{cols_s}`"))?;
                    let rows = rows_s
                        .parse::<usize>()
                        .map_err(|_| format!("invalid rows `{rows_s}`"))?;
                    let target = PaneId(pane_str.to_string());
                    if let Some(pane) = self.pane_mut(&target)
                        && (pane.grid.cols() != cols.max(2) || pane.grid.rows() != rows.max(1))
                    {
                        pane.grid.resize(cols, rows);
                        if let Some(resize) = &pane.resize {
                            resize(cols.max(2) as u16, rows.max(1) as u16);
                        }
                        changed += 1;
                    }
                }
                if changed > 0 {
                    self.touch();
                }
                Ok(Outcome::Text(format!("resized {changed} panes")))
            }
            "tab_group.new" => {
                let space_idx = match arg("space").is_empty() {
                    true => self.space_index(""),
                    false => self.space_index(&arg("space")),
                }
                .ok_or_else(|| "no spaces exist yet".to_string())?;
                let id = TabGroupId(self.id("group"));
                let name = arg("name");
                let color_arg = arg("color");
                let color = if color_arg.trim().is_empty() {
                    const COLORS: &[&str] = &["blue", "cyan", "violet", "green", "amber", "rose"];
                    let nanos = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos() as usize)
                        .unwrap_or(0);
                    let idx =
                        (nanos.wrapping_add(self.spaces[space_idx].groups.len())) % COLORS.len();
                    COLORS[idx].to_string()
                } else {
                    normalize_group_color(&color_arg)
                };
                let title = if name.is_empty() {
                    format!("group {}", self.spaces[space_idx].groups.len() + 1)
                } else {
                    name
                };
                self.spaces[space_idx].groups.push(TabGroupSnapshot {
                    id: id.clone(),
                    title,
                    color,
                    collapsed: false,
                });
                let initial_tab = arg("tab");
                if !initial_tab.is_empty() {
                    let tab_id = TabId(initial_tab);
                    let tab = self.spaces[space_idx]
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == tab_id)
                        .ok_or_else(|| format!("no tab `{tab_id}` in that space"))?;
                    tab.group = Some(id.clone());
                }
                self.touch();
                Ok(Outcome::Text(format!("created {}", id.0)))
            }
            "tab_group.add" => {
                let group_id = TabGroupId(arg("group"));
                let tab_id = TabId(arg("tab"));
                let (g_space, _) = self.locate_group(&group_id)?;
                let (t_space, t_idx) = self.locate_tab_index(&tab_id)?;
                if g_space != t_space {
                    let mut tab = self.spaces[t_space].tabs.remove(t_idx);
                    tab.group = Some(group_id.clone());
                    self.spaces[g_space].tabs.push(tab);
                    self.spaces[g_space].active_tab = Some(tab_id.clone());
                } else {
                    self.spaces[t_space].tabs[t_idx].group = Some(group_id.clone());
                }
                self.touch();
                Ok(Outcome::Text(format!("added {tab_id} to {group_id}")))
            }
            "tab_group.remove" => {
                let tab_id = TabId(arg("tab"));
                let (s, t) = self.locate_tab_index(&tab_id)?;
                self.spaces[s].tabs[t].group = None;
                self.touch();
                Ok(Outcome::Text(format!("removed {tab_id} from group")))
            }
            "tab_group.rename" => {
                let group_id = TabGroupId(arg("group"));
                let name = arg("name");
                let (s, g) = self.locate_group(&group_id)?;
                self.spaces[s].groups[g].title = name.clone();
                self.touch();
                Ok(Outcome::Text(format!("renamed {group_id} to {name}")))
            }
            "tab_group.color" => {
                let group_id = TabGroupId(arg("group"));
                let color = normalize_group_color(&arg("color"));
                let (s, g) = self.locate_group(&group_id)?;
                self.spaces[s].groups[g].color = color.clone();
                self.touch();
                Ok(Outcome::Text(format!("{group_id} colour is {color}")))
            }
            "tab_group.move" => {
                let group_id = TabGroupId(arg("group"));
                let target_index = arg("index")
                    .parse::<i64>()
                    .map_err(|_| "index must be a number".to_string())?;
                let (s, src_g) = self.locate_group(&group_id)?;
                let group = self.spaces[s].groups.remove(src_g);
                let len = self.spaces[s].groups.len();
                let insert_at = if target_index < 0 {
                    len
                } else {
                    (target_index as usize).min(len)
                };
                self.spaces[s].groups.insert(insert_at, group);
                self.touch();
                Ok(Outcome::Text(format!("moved {group_id} to {insert_at}")))
            }
            "tab_group.collapse" => {
                let group_id = TabGroupId(arg("group"));
                let (s, g) = self.locate_group(&group_id)?;
                let next = match arg("collapsed").as_str() {
                    "true" => true,
                    "false" => false,
                    _ => !self.spaces[s].groups[g].collapsed,
                };
                self.spaces[s].groups[g].collapsed = next;
                self.touch();
                Ok(Outcome::Text(format!("{group_id} collapsed={next}")))
            }
            "tab_group.close" => {
                let group_id = TabGroupId(arg("group"));
                let keep_tabs = arg("keep_tabs") != "false";
                let (s, g) = self.locate_group(&group_id)?;
                self.spaces[s].groups.remove(g);
                if keep_tabs {
                    for tab in &mut self.spaces[s].tabs {
                        if tab.group.as_ref() == Some(&group_id) {
                            tab.group = None;
                        }
                    }
                } else {
                    let mut remaining = Vec::with_capacity(self.spaces[s].tabs.len());
                    for mut tab in self.spaces[s].tabs.drain(..) {
                        if tab.group.as_ref() == Some(&group_id) {
                            tab.kill_all();
                        } else {
                            remaining.push(tab);
                        }
                    }
                    self.spaces[s].tabs = remaining;
                    if let Some(active) = &self.spaces[s].active_tab
                        && !self.spaces[s].tabs.iter().any(|t| &t.id == active)
                    {
                        let next = self.spaces[s]
                            .tabs
                            .first()
                            .map(|t| (t.id.clone(), t.focused.clone()));
                        self.spaces[s].active_tab = next.as_ref().map(|(id, _)| id.clone());
                        self.focused_pane = next.map(|(_, f)| f);
                    }
                }
                self.touch();
                Ok(Outcome::Text(format!("closed {group_id}")))
            }
            "tab.close" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let index = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let space = &mut self.spaces[index];
                let position = space
                    .tabs
                    .iter()
                    .position(|tab| tab.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                let mut tab = space.tabs.remove(position);
                tab.kill_all();
                let next = space
                    .tabs
                    .get(position.saturating_sub(1))
                    .or_else(|| space.tabs.first())
                    .map(|tab| (tab.id.clone(), tab.focused.clone()));
                space.active_tab = next.as_ref().map(|(id, _)| id.clone());
                self.focused_pane = next.map(|(_, focused)| focused);
                self.touch();
                Ok(Outcome::Text(format!("closed {tab_id}")))
            }
            "tab.focus" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let index = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let space = &mut self.spaces[index];
                let focused = space
                    .find_tab(&tab_id)
                    .map(|tab| tab.focused.clone())
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                space.active_tab = Some(tab_id.clone());
                self.active_space = Some(space_id);
                self.focused_pane = Some(focused);
                self.touch();
                Ok(Outcome::Text(format!("focused {tab_id}")))
            }
            "tab.cycle" => {
                let space_idx = if arg("space").is_empty() {
                    self.space_index("")
                } else {
                    self.space_index(&arg("space"))
                }
                .ok_or_else(|| "no spaces exist yet".to_string())?;
                let tabs_len = self.spaces[space_idx].tabs.len();
                if tabs_len == 0 {
                    return Err("that space has no tabs".to_string());
                }
                let forward = arg("dir") != "prev";
                let cur = self.spaces[space_idx]
                    .active_tab
                    .as_ref()
                    .and_then(|id| self.spaces[space_idx].tabs.iter().position(|t| &t.id == id))
                    .unwrap_or(0);
                let next_idx = if forward {
                    (cur + 1) % tabs_len
                } else {
                    (cur + tabs_len - 1) % tabs_len
                };
                let space_id = self.spaces[space_idx].id.clone();
                let tab_id = self.spaces[space_idx].tabs[next_idx].id.clone();
                let focused = self.spaces[space_idx].tabs[next_idx].focused.clone();
                self.spaces[space_idx].active_tab = Some(tab_id.clone());
                self.active_space = Some(space_id);
                self.focused_pane = Some(focused);
                self.touch();
                Ok(Outcome::Text(format!("focused {tab_id}")))
            }
            "pane.split" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let (dir, new_first) = match arg("dir").as_str() {
                    "left" => (SplitDir::Right, true),
                    "up" => (SplitDir::Down, true),
                    "down" => (SplitDir::Down, false),
                    _ => (SplitDir::Right, false),
                };
                let cwd = match arg("cwd") {
                    cwd if cwd.is_empty() => self.spaces[s].tabs[t]
                        .panes
                        .get(&target)
                        .and_then(|pane| pane.cwd.clone()),
                    cwd => Some(PathBuf::from(cwd)),
                };
                let cmd = (!arg("cmd").is_empty()).then(|| arg("cmd"));
                let extra_env = parse_env_list(&arg("env"));
                let remain_on_exit = arg("remain_on_exit") == "true";
                let id = PaneId(self.id("pane"));
                let remote_box = self.spaces[s].remote_box.clone();
                let mut pane = self.spawn_shell_with_options(
                    &id,
                    cwd,
                    remote_box.as_deref(),
                    cmd,
                    extra_env,
                    remain_on_exit,
                )?;
                let tab = &mut self.spaces[s].tabs[t];
                if !tab
                    .layout
                    .split_oriented(&target, dir, new_first, id.clone())
                {
                    pane.kill();
                    return Err(format!("`{target}` is not in the layout it belongs to"));
                }
                tab.zoomed = None;
                tab.panes.insert(id.clone(), pane);
                tab.focused = id.clone();
                self.focused_pane = Some(id.clone());
                self.touch();
                Ok(Outcome::Text(format!("split into {}", id.0)))
            }
            "pane.close" => {
                let target = self.resolve_pane(&arg("pane"))?;
                if self.approval_policy_enabled {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "pane.close".to_string(),
                        args: vec![("pane".to_string(), target.0.clone())],
                        pane_id: Some(target.clone()),
                        reason: format!("pane.close `{target}` gated by policy"),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for pane.close {target}"
                    )));
                }
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let tab = &mut self.spaces[s].tabs[t];
                if let Some(mut pane) = tab.panes.remove(&target) {
                    pane.kill();
                    self.bus.remove_pane(&target);
                }
                if tab.panes.is_empty() {
                    self.close_tab(s, t);
                    self.touch();
                    return Ok(Outcome::Text(format!("closed {target}")));
                }
                tab.layout.remove(&target);
                if tab.zoomed.as_ref() == Some(&target) {
                    tab.zoomed = None;
                }
                if tab.focused == target {
                    tab.focused = tab
                        .layout
                        .panes()
                        .first()
                        .cloned()
                        .unwrap_or_else(|| target.clone());
                }
                self.focused_pane = Some(tab.focused.clone());
                self.touch();
                Ok(Outcome::Text(format!("closed {target}")))
            }
            "pane.move" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let dst_tab_id = TabId(arg("tab"));
                let (src_s, src_t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let (dst_s, dst_t) = self.locate_tab_index(&dst_tab_id)?;
                if src_s == dst_s && src_t == dst_t {
                    return Err(format!("{target} is already in {dst_tab_id}"));
                }
                let dir = match arg("dir").as_str() {
                    "down" => SplitDir::Down,
                    _ => SplitDir::Right,
                };
                let pane = self.spaces[src_s].tabs[src_t]
                    .panes
                    .remove(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                if self.spaces[src_s].tabs[src_t].panes.is_empty() {
                    self.close_tab(src_s, src_t);
                } else {
                    let src_tab = &mut self.spaces[src_s].tabs[src_t];
                    src_tab.layout.remove(&target);
                    if src_tab.zoomed.as_ref() == Some(&target) {
                        src_tab.zoomed = None;
                    }
                    if src_tab.focused == target {
                        src_tab.focused = src_tab
                            .layout
                            .panes()
                            .first()
                            .cloned()
                            .unwrap_or_else(|| target.clone());
                    }
                }
                // Re-locate destination tab in case closing `src_t` shifted indices.
                let (dst_s, dst_t) = self.locate_tab_index(&dst_tab_id)?;
                let dst_tab = &mut self.spaces[dst_s].tabs[dst_t];
                let anchor = dst_tab.focused.clone();
                if !dst_tab.layout.split(&anchor, dir, target.clone()) {
                    return Err(format!("could not place {target} in {dst_tab_id}"));
                }
                dst_tab.zoomed = None;
                dst_tab.panes.insert(target.clone(), pane);
                dst_tab.focused = target.clone();
                self.spaces[dst_s].active_tab = Some(dst_tab_id.clone());
                self.active_space = Some(self.spaces[dst_s].id.clone());
                self.focused_pane = Some(target.clone());
                self.touch();
                Ok(Outcome::Text(format!("moved {target} to {dst_tab_id}")))
            }
            "pane.swap" => {
                let first = self.resolve_pane(&arg("pane"))?;
                let second = self.resolve_pane(&arg("other"))?;
                let (s1, t1) = self
                    .locate(&first)
                    .ok_or_else(|| format!("no pane `{first}`"))?;
                let (s2, t2) = self
                    .locate(&second)
                    .ok_or_else(|| format!("no pane `{second}`"))?;
                if s1 != s2 || t1 != t2 {
                    return Err("panes must be in the same tab to swap".to_string());
                }
                let tab = &mut self.spaces[s1].tabs[t1];
                if !tab.layout.swap(&first, &second) {
                    return Err(format!("could not swap {first} and {second}"));
                }
                self.touch();
                Ok(Outcome::Text(format!("swapped {first} and {second}")))
            }
            "pane.resize_split" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let percent = arg("percent")
                    .parse::<i64>()
                    .map_err(|_| "percent must be a number".to_string())?
                    .clamp(15, 85) as f32
                    / 100.0;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let tab = &mut self.spaces[s].tabs[t];
                if !tab.layout.set_ratio(&target, percent) {
                    return Err(format!("{target} is not inside a split"));
                }
                self.touch();
                Ok(Outcome::Text(format!(
                    "resized split around {target} to {}%",
                    (percent * 100.0).round() as i64
                )))
            }
            "pane.zoom" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let tab = &mut self.spaces[s].tabs[t];
                let zoomed = if tab.zoomed.as_ref() == Some(&target) {
                    tab.zoomed = None;
                    false
                } else {
                    tab.zoomed = Some(target.clone());
                    tab.focused = target.clone();
                    self.focused_pane = Some(target.clone());
                    true
                };
                self.touch();
                Ok(Outcome::Text(if zoomed {
                    format!("zoomed {target}")
                } else {
                    format!("unzoomed {target}")
                }))
            }
            "pane.focus" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let tab = &mut self.spaces[s].tabs[t];
                tab.focused = target.clone();
                if let Some(p) = tab.panes.get_mut(&target) {
                    p.has_activity = false;
                }
                let tab_id = tab.id.clone();
                let space_id = self.spaces[s].id.clone();
                self.spaces[s].active_tab = Some(tab_id);
                self.active_space = Some(space_id);
                self.focused_pane = Some(target.clone());
                self.touch();
                Ok(Outcome::Text(format!("focused {target}")))
            }
            "pane.focus_dir" => {
                let origin = self.resolve_pane(&arg("pane"))?;
                let dir = arg("dir");
                let (s, t) = self
                    .locate(&origin)
                    .ok_or_else(|| format!("no pane `{origin}`"))?;
                let target = self.spaces[s].tabs[t]
                    .layout
                    .neighbor(&origin, &dir)
                    .ok_or_else(|| format!("no pane {dir} of {origin}"))?;
                let tab = &mut self.spaces[s].tabs[t];
                tab.focused = target.clone();
                if let Some(p) = tab.panes.get_mut(&target) {
                    p.has_activity = false;
                }
                let tab_id = tab.id.clone();
                let space_id = self.spaces[s].id.clone();
                self.spaces[s].active_tab = Some(tab_id);
                self.active_space = Some(space_id);
                self.focused_pane = Some(target.clone());
                self.touch();
                Ok(Outcome::Text(format!("focused {target}")))
            }
            "pane.clear" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.grid.clear();
                self.touch();
                Ok(Outcome::Text(format!("cleared {target}")))
            }
            "pane.rename" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let title = arg("title");
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.title = title.clone();
                self.touch();
                Ok(Outcome::Text(format!("renamed {target} to {title}")))
            }
            "pane.resize" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let cols = arg("cols")
                    .parse::<usize>()
                    .map_err(|_| "cols must be a number".to_string())?;
                let rows = arg("rows")
                    .parse::<usize>()
                    .map_err(|_| "rows must be a number".to_string())?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.grid.resize(cols, rows);
                if let Some(resize) = &pane.resize {
                    resize(cols.max(2) as u16, rows.max(1) as u16);
                }
                self.touch();
                Ok(Outcome::Text(format!("{target} is now {cols}x{rows}")))
            }
            "pane.scroll" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let lines = arg("lines")
                    .parse::<i64>()
                    .map_err(|_| "lines must be a number".to_string())?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let before = pane.grid.scrolled_up();
                pane.grid.scroll(lines);
                let after = pane.grid.scrolled_up();
                if after != before {
                    self.touch();
                }
                Ok(Outcome::Text(format!("{target} scrolled {lines}")))
            }
            "pane.send" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let text = arg("text");
                if self.approval_policy_enabled && is_destructive_command(&text) {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "pane.send".to_string(),
                        args: vec![
                            ("pane".to_string(), target.0.clone()),
                            ("text".to_string(), text.clone()),
                        ],
                        pane_id: Some(target.clone()),
                        reason: "destructive command gated by policy".to_string(),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for {target}"
                    )));
                }
                let broadcast_targets = self
                    .locate(&target)
                    .filter(|&(s, t)| self.spaces[s].tabs[t].sync_panes)
                    .map(|(s, t)| self.spaces[s].tabs[t].layout.panes())
                    .unwrap_or_else(|| vec![target.clone()]);
                let mut wrote_any = false;
                for pid in &broadcast_targets {
                    if let Some(pane) = self.pane_mut(pid)
                        && let Some(writer) = &mut pane.writer
                    {
                        writer
                            .write_all(text.as_bytes())
                            .and_then(|()| writer.flush())
                            .map_err(|err| format!("cannot write to {pid}: {err}"))?;
                        wrote_any = true;
                    }
                }
                if !wrote_any {
                    return Err(format!("the shell in {target} has exited"));
                }
                Ok(Outcome::Text(format!(
                    "sent {} bytes to {target}",
                    text.len()
                )))
            }
            "pane.send_keys" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let bytes = keys::encode(&arg("keys"))?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                match &mut pane.writer {
                    Some(writer) => {
                        writer
                            .write_all(&bytes)
                            .and_then(|()| writer.flush())
                            .map_err(|err| format!("cannot write to {target}: {err}"))?;
                    }
                    None => return Err(format!("the shell in {target} has exited")),
                }
                Ok(Outcome::Text(format!(
                    "sent {} key bytes to {target}",
                    bytes.len()
                )))
            }
            "pane.dump" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let lines = arg("lines").parse::<usize>().unwrap_or(0);
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let snapshot = pane.snapshot(&target);
                match arg("format").as_str() {
                    "json" => {
                        let mut value =
                            serde_json::to_value(&snapshot).map_err(|err| err.to_string())?;
                        if lines > 0
                            && let Some(obj) = value.as_object_mut()
                        {
                            obj.insert(
                                "tail_text".to_string(),
                                serde_json::Value::String(pane.grid.tail_text(lines)),
                            );
                        }
                        Ok(Outcome::Json(value))
                    }
                    _ if lines > 0 => Ok(Outcome::Text(pane.grid.tail_text(lines))),
                    _ => Ok(Outcome::Text(snapshot.text())),
                }
            }
            "pane.search" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let query = arg("query");
                let case_sensitive = matches!(
                    arg("case_sensitive").to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                );
                let limit = arg("limit").parse::<usize>().unwrap_or(500);
                let context = arg("context").parse::<usize>().unwrap_or(0);
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let rows = pane.grid.rows();
                let scrollback = pane.grid.scrollback_len();
                let matches = pane.grid.search_scrollback(&query, case_sensitive, limit);
                let all_lines: Vec<String> = if context > 0 {
                    pane.grid.tail_text(0).lines().map(str::to_string).collect()
                } else {
                    Vec::new()
                };
                let total_lines = all_lines.len();
                let json_matches: Vec<serde_json::Value> = matches
                    .into_iter()
                    .map(|(lines_from_bottom, start_col, end_col, text)| {
                        let mut obj = serde_json::json!({
                            "lines_from_bottom": lines_from_bottom,
                            "start_col": start_col,
                            "end_col": end_col,
                            "text": text,
                        });
                        if context > 0 && total_lines > lines_from_bottom {
                            let idx = total_lines - 1 - lines_from_bottom;
                            let lo = idx.saturating_sub(context);
                            let hi = (idx + context + 1).min(total_lines);
                            obj.as_object_mut().unwrap().insert(
                                "context".to_string(),
                                serde_json::json!(&all_lines[lo..hi]),
                            );
                        }
                        obj
                    })
                    .collect();
                Ok(Outcome::Json(serde_json::json!({
                    "pane": target.0,
                    "query": query,
                    "rows": rows,
                    "scrollback": scrollback,
                    "matches": json_matches,
                })))
            }
            "agent.status" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let state = match arg("state").as_str() {
                    "idle" => AgentState::Idle,
                    "working" => AgentState::Working,
                    "waiting" | "needs-input" => AgentState::NeedsInput,
                    "done" => AgentState::Done,
                    "failed" => AgentState::Failed,
                    other => return Err(format!("`{other}` is not an agent state")),
                };
                let detail = arg("detail");
                let title = arg("title").trim().to_string();
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.agent = state;
                let needs_input = state == AgentState::NeedsInput;
                pane.agent_detail = detail.clone();
                pane.agent_source = if state == AgentState::Idle {
                    AgentSource::Unset
                } else {
                    AgentSource::Hook
                };
                if !title.is_empty()
                    && let Some(session) = pane.agent_session.as_mut()
                {
                    session.title = Some(title.clone());
                }
                if !title.is_empty()
                    && let Some((s, t)) = self.locate(&target)
                {
                    let tab = &mut self.spaces[s].tabs[t];
                    tab.title = title;
                    tab.auto_title = false;
                }
                self.touch();
                if needs_input {
                    self.fire_hooks("on-agent-needs-input", Some(&target));
                }
                Ok(Outcome::Text(if detail.is_empty() {
                    format!("{target} is {state:?}")
                } else {
                    format!("{target} is {state:?}: {detail}")
                }))
            }
            "agent.history" => {
                let agent_arg = arg("agent");
                let filter = if agent_arg.is_empty() || agent_arg == "all" {
                    None
                } else {
                    Some(
                        sym_protocol::AgentKind::from_str_loose(&agent_arg)
                            .ok_or_else(|| format!("unknown agent `{agent_arg}`"))?,
                    )
                };
                let limit = arg("limit").parse::<usize>().unwrap_or(50).clamp(1, 200);
                let sessions = crate::agent_history::discover_sessions(filter, limit);
                Ok(Outcome::Json(serde_json::json!({ "sessions": sessions })))
            }
            "agent.resume" => {
                let agent_raw = arg("agent");
                let agent = sym_protocol::AgentKind::from_str_loose(&agent_raw)
                    .ok_or_else(|| format!("unknown agent `{agent_raw}`"))?;
                let session_id = arg("session").trim().to_string();
                let cmd_line = agent.resume_shell_line(&session_id).ok_or_else(|| {
                    format!(
                        "cannot resume {} session `{session_id}`",
                        agent.display_name()
                    )
                })?;
                let index = match arg("space").is_empty() {
                    true => self.space_index(""),
                    false => self.space_index(&arg("space")),
                }
                .ok_or_else(|| {
                    "there are no spaces yet; create one with `sym space.new`".to_string()
                })?;
                let cwd = match arg("cwd") {
                    cwd if cwd.trim().is_empty() => self
                        .focused_pane
                        .as_ref()
                        .and_then(|id| self.locate(id).map(|(s, t)| (s, t, id.clone())))
                        .and_then(|(s, t, id)| self.spaces[s].tabs[t].panes.get(&id))
                        .and_then(|pane| pane.cwd.clone()),
                    cwd => Some(PathBuf::from(expand_tilde(cwd.trim()))),
                };
                let tab_id = self.new_tab(index, cwd, None)?;
                let title_arg = arg("title").trim().to_string();
                let tab_title = if title_arg.is_empty() {
                    format!(
                        "{}: {}",
                        agent.as_str(),
                        &session_id[..session_id.len().min(12)]
                    )
                } else {
                    title_arg.clone()
                };
                let pane_id = {
                    let tab = self.spaces[index]
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id)
                        .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                    tab.title = tab_title;
                    tab.auto_title = false;
                    let pid = tab.focused.clone();
                    if let Some(pane) = tab.panes.get_mut(&pid) {
                        pane.agent_session = Some(sym_protocol::PaneAgentSession {
                            agent,
                            session_id: session_id.clone(),
                            title: (!title_arg.is_empty()).then_some(title_arg),
                        });
                        pane.agent = AgentState::Working;
                        pane.agent_detail = format!("resuming {}", agent.display_name());
                        if let Some(writer) = pane.writer.as_mut() {
                            let _ = writeln!(writer, "{cmd_line}");
                            let _ = writer.flush();
                        }
                    }
                    pid
                };
                self.touch();
                Ok(Outcome::Json(serde_json::json!({
                    "tab": tab_id.0,
                    "pane": pane_id.0,
                    "agent": agent.as_str(),
                    "session": session_id,
                    "command": cmd_line,
                })))
            }
            "list" => Ok(Outcome::Text(self.list_text())),
            "theme.list" => {
                let active = self.theme.name.clone();
                let mut out = String::new();
                for name in theme_names() {
                    let marker = if name == active { "*" } else { " " };
                    out.push_str(&format!("{marker} {name}\n"));
                }
                Ok(Outcome::Text(out))
            }
            "theme.get" => Ok(Outcome::Json(
                serde_json::to_value(&self.theme).map_err(|err| err.to_string())?,
            )),
            "theme.set" => {
                let name = arg("name");
                let theme = load_theme(&name).ok_or_else(|| {
                    format!("no theme `{name}`; `sym theme.list` shows the installed ones")
                })?;
                self.apply_theme(theme);
                Ok(Outcome::Text(format!("theme is now {name}")))
            }
            "theme.import" => {
                let path = PathBuf::from(arg("path"));
                let text = std::fs::read_to_string(&path)
                    .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
                let name = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().to_string())
                    .ok_or_else(|| "the path has no file name".to_string())?;
                let mut theme = Theme::parse(&name, &text).map_err(|err| err.to_string())?;
                theme.name = name.clone();
                let target = themes_dir().join(format!("{name}.conf"));
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
                }
                std::fs::write(&target, &text)
                    .map_err(|err| format!("cannot write {}: {err}", target.display()))?;
                self.apply_theme(theme);
                Ok(Outcome::Text(format!(
                    "imported {name} into {}",
                    target.display()
                )))
            }
            "theme.font" => {
                let requested = arg("family");
                let family = if requested.trim().is_empty() {
                    self.theme.fonts.mono.clone()
                } else {
                    requested
                };
                let size = arg("size")
                    .parse::<f32>()
                    .map_err(|_| "size must be a number".to_string())?
                    .clamp(9.0, 32.0);
                let mut theme = self.theme.clone();
                theme.fonts.mono = family.clone();
                theme.fonts.mono_size = size;
                theme.validate().map_err(|err| err.to_string())?;
                save_user_theme(&theme)?;
                self.apply_theme(theme);
                Ok(Outcome::Text(format!("terminal font is {family} {size}")))
            }
            "config.reload" => {
                let path = sym_protocol::config::config_path();
                let cfg = sym_protocol::config::load_or_init_config(&path)?;
                self.apply_user_config(cfg);
                save_user_theme(&self.theme)?;
                Ok(Outcome::Text(format!("reloaded {}", path.display())))
            }
            "theme.terminal.set" => {
                let key = arg("key");
                let value = arg("value");
                let mut theme = self.theme.clone();
                theme
                    .set_terminal_option(&key, &value)
                    .map_err(|err| err.to_string())?;
                save_user_theme(&theme)?;
                self.apply_theme(theme);
                Ok(Outcome::Text(format!("terminal {key} is now {value}")))
            }
            "approval.list" => Ok(Outcome::Json(
                serde_json::to_value(&self.pending_approvals).map_err(|e| e.to_string())?,
            )),
            "approval.policy" => {
                let enabled = arg("enabled") == "true";
                self.approval_policy_enabled = enabled;
                Ok(Outcome::Text(format!("approval policy enabled={enabled}")))
            }
            "approval.approve" => {
                let id = arg("id");
                let pos = self
                    .pending_approvals
                    .iter()
                    .position(|a| a.id == id)
                    .ok_or_else(|| format!("no pending approval `{id}`"))?;
                let req = self.pending_approvals.remove(pos);
                let prev = self.approval_policy_enabled;
                self.approval_policy_enabled = false;
                let result = self.dispatch_builtin(&req.command, &req.args);
                self.approval_policy_enabled = prev;
                self.touch();
                result
            }
            "approval.deny" => {
                let id = arg("id");
                let before = self.pending_approvals.len();
                self.pending_approvals.retain(|a| a.id != id);
                if self.pending_approvals.len() == before {
                    return Err(format!("no pending approval `{id}`"));
                }
                self.touch();
                Ok(Outcome::Text(format!("denied {id}")))
            }
            "buffer.set" => {
                let name = arg("name");
                let text = arg("text");
                if name.trim().is_empty() {
                    return Err("buffer name cannot be empty".to_string());
                }
                let updated_at = unix_now_secs();
                if let Some(existing) = self.buffers.iter_mut().find(|b| b.name == name) {
                    existing.text = text;
                    existing.updated_at = updated_at;
                } else {
                    self.buffers.push(NamedBuffer {
                        name: name.clone(),
                        text,
                        updated_at,
                    });
                }
                self.touch();
                Ok(Outcome::Text(format!("saved buffer `{name}`")))
            }
            "buffer.get" => {
                let name = arg("name");
                let buf = self
                    .buffers
                    .iter()
                    .find(|b| b.name == name)
                    .ok_or_else(|| format!("no buffer `{name}`"))?;
                Ok(Outcome::Text(buf.text.clone()))
            }
            "buffer.list" => Ok(Outcome::Json(
                serde_json::to_value(&self.buffers).map_err(|e| e.to_string())?,
            )),
            "buffer.paste" => {
                let name = arg("name");
                let text = self
                    .buffers
                    .iter()
                    .find(|b| b.name == name)
                    .ok_or_else(|| format!("no buffer `{name}`"))?
                    .text
                    .clone();
                let target = self.resolve_pane(&arg("pane"))?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                match &mut pane.writer {
                    Some(writer) => {
                        writer
                            .write_all(text.as_bytes())
                            .and_then(|()| writer.flush())
                            .map_err(|err| format!("cannot write to {target}: {err}"))?;
                    }
                    None => return Err(format!("the shell in {target} has exited")),
                }
                Ok(Outcome::Text(format!(
                    "pasted buffer `{name}` ({} bytes) into {target}",
                    text.len()
                )))
            }
            "buffer.delete" => {
                let name = arg("name");
                let before = self.buffers.len();
                self.buffers.retain(|b| b.name != name);
                if self.buffers.len() == before {
                    return Err(format!("no buffer `{name}`"));
                }
                self.touch();
                Ok(Outcome::Text(format!("deleted buffer `{name}`")))
            }
            "client.list" => {
                let clients: Vec<serde_json::Value> = self
                    .subscribers
                    .iter()
                    .map(|s| {
                        serde_json::json!({
                            "id": format!("sub-{}", s.id),
                            "kind": "subscriber",
                            "active_tab": s.active_tab.as_ref().map(|t| t.0.as_str()),
                        })
                    })
                    .collect();
                Ok(Outcome::Json(serde_json::Value::Array(clients)))
            }
            "client.detach" => {
                let id = arg("id");
                let before = self.subscribers.len();
                self.subscribers.retain(|s| format!("sub-{}", s.id) != id);
                if self.subscribers.len() == before {
                    return Err(format!("no client `{id}`"));
                }
                Ok(Outcome::Text(format!("detached {id}")))
            }
            "hook.add" => {
                let event = arg("event");
                let command = arg("command");
                if command.trim().is_empty() {
                    return Err("hook command cannot be empty".to_string());
                }
                let id = self.id("hook");
                self.hooks.push(HookEntry {
                    id: id.clone(),
                    event: event.clone(),
                    command,
                });
                Ok(Outcome::Text(format!("added hook {id} for {event}")))
            }
            "hook.list" => {
                let items: Vec<serde_json::Value> = self
                    .hooks
                    .iter()
                    .map(|h| {
                        serde_json::json!({
                            "id": h.id,
                            "event": h.event,
                            "command": h.command,
                        })
                    })
                    .collect();
                Ok(Outcome::Json(serde_json::Value::Array(items)))
            }
            "hook.remove" => {
                let id = arg("id");
                let before = self.hooks.len();
                self.hooks.retain(|h| h.id != id);
                if self.hooks.len() == before {
                    return Err(format!("no hook `{id}`"));
                }
                Ok(Outcome::Text(format!("removed hook {id}")))
            }
            "image.open" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let raw_path = arg("path");
                if raw_path.trim().is_empty() {
                    return Err("image path cannot be empty".to_string());
                }
                let base_cwd = self.spaces[s].tabs[t]
                    .panes
                    .get(&target)
                    .and_then(|pane| pane.cwd.clone())
                    .or_else(|| std::env::current_dir().ok());
                let candidate = {
                    let p = PathBuf::from(raw_path.trim());
                    if p.is_absolute() {
                        p
                    } else if let Some(cwd) = base_cwd {
                        cwd.join(p)
                    } else {
                        p
                    }
                };
                if !candidate.is_file() {
                    return Err(format!("image file not found: {}", candidate.display()));
                }
                let abs_path = std::fs::canonicalize(&candidate).unwrap_or(candidate);
                let title = abs_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image")
                    .to_string();
                let dir = match arg("dir").as_str() {
                    "down" => SplitDir::Down,
                    _ => SplitDir::Right,
                };
                let id = self.open_image_pane(&target, title.clone(), abs_path, dir)?;
                self.touch();
                Ok(Outcome::Text(format!("opened {title} in {}", id.0)))
            }
            "msg.list" => {
                let filter = (!arg("pane").is_empty()).then(|| PaneId(arg("pane")));
                let items = self.bus.list(filter.as_ref());
                Ok(Outcome::Json(
                    serde_json::to_value(items).unwrap_or(serde_json::Value::Array(Vec::new())),
                ))
            }
            "plugin.list" => {
                let _ = self.plugins.discover();
                let items = self.plugins.list();
                Ok(Outcome::Json(
                    serde_json::to_value(items).unwrap_or(serde_json::Value::Array(Vec::new())),
                ))
            }
            "plugin.info" => {
                let id = arg("id");
                let rec = self
                    .plugins
                    .info(&id)
                    .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
                Ok(Outcome::Json(
                    serde_json::to_value(rec).unwrap_or(serde_json::Value::Null),
                ))
            }
            "plugin.install" => {
                let path = arg("path");
                if self.approval_policy_enabled {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "plugin.install".to_string(),
                        args: vec![("path".to_string(), path.clone())],
                        pane_id: None,
                        reason: format!("plugin install from `{path}` gated by policy"),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for plugin.install {path}"
                    )));
                }
                let rec = self.plugins.install_from_path(Path::new(&path))?;
                Ok(Outcome::Json(
                    serde_json::to_value(rec).unwrap_or(serde_json::Value::Null),
                ))
            }
            "plugin.remove" => {
                let id = arg("id");
                if self.approval_policy_enabled {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "plugin.remove".to_string(),
                        args: vec![("id".to_string(), id.clone())],
                        pane_id: None,
                        reason: format!("plugin removal `{id}` gated by policy"),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for plugin.remove {id}"
                    )));
                }
                let rec = self.plugins.remove(&id)?;
                Ok(Outcome::Json(
                    serde_json::to_value(rec).unwrap_or(serde_json::Value::Null),
                ))
            }
            "plugin.enable" => {
                let rec = self.plugins.set_enabled(&arg("id"), true)?;
                Ok(Outcome::Json(
                    serde_json::to_value(rec).unwrap_or(serde_json::Value::Null),
                ))
            }
            "plugin.disable" => {
                let rec = self.plugins.set_enabled(&arg("id"), false)?;
                Ok(Outcome::Json(
                    serde_json::to_value(rec).unwrap_or(serde_json::Value::Null),
                ))
            }
            "plugin.run" => {
                let id = arg("id");
                let command = arg("command");
                let raw_args = arg("args");
                let parsed_args: serde_json::Value = if raw_args.trim().is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::from_str(&raw_args)
                        .map_err(|e| format!("invalid JSON args for plugin.run: {e}"))?
                };
                if self.approval_policy_enabled {
                    let req_id = self.id("apr");
                    self.pending_approvals.push(ApprovalRequest {
                        id: req_id.clone(),
                        command: "plugin.run".to_string(),
                        args: vec![
                            ("id".to_string(), id.clone()),
                            ("command".to_string(), command.clone()),
                            ("args".to_string(), raw_args),
                        ],
                        pane_id: None,
                        reason: format!("plugin command `{id}.{command}` gated by policy"),
                        created_at: unix_now_secs(),
                    });
                    self.touch();
                    return Ok(Outcome::Text(format!(
                        "queued approval {req_id} for plugin.run {id} {command}"
                    )));
                }
                let result = self.plugins.invoke_command(&id, &command, parsed_args)?;
                Ok(Outcome::Json(result))
            }
            "msg.send" => {
                let to = PaneId(arg("to"));
                let (to_s, _) = self
                    .locate(&to)
                    .ok_or_else(|| format!("no recipient pane `{to}`"))?;
                let from_id = (!arg("from_pane").is_empty()).then(|| PaneId(arg("from_pane")));
                let tok = arg("token");
                self.bus
                    .verify_sender(from_id.as_ref(), (!tok.is_empty()).then_some(tok.as_str()))?;
                let allow_cross = arg("allow_cross_space") == "true";
                if let Some(ref sender) = from_id {
                    let (from_s, _) = self
                        .locate(sender)
                        .ok_or_else(|| format!("no sender pane `{sender}`"))?;
                    if from_s != to_s && !allow_cross {
                        return Err(format!(
                            "cross-space send from `{sender}` to `{to}` blocked (pass --allow_cross_space true to override)"
                        ));
                    }
                }
                let ttl = (!arg("ttl_secs").is_empty())
                    .then(|| arg("ttl_secs").parse::<u64>().ok())
                    .flatten();
                let msg = self
                    .bus
                    .send(from_id.as_ref(), &to, arg("topic"), arg("payload"), ttl)?;
                Ok(Outcome::Json(
                    serde_json::to_value(msg).unwrap_or(serde_json::Value::Null),
                ))
            }
            "msg.publish" => {
                let from_id = (!arg("from_pane").is_empty()).then(|| PaneId(arg("from_pane")));
                let tok = arg("token");
                self.bus
                    .verify_sender(from_id.as_ref(), (!tok.is_empty()).then_some(tok.as_str()))?;
                let space_idx = if let Some(ref sender) = from_id {
                    self.locate(sender)
                        .map(|(s, _)| s)
                        .ok_or_else(|| format!("no sender pane `{sender}`"))?
                } else {
                    let focused = self.resolve_pane("")?;
                    self.locate(&focused)
                        .map(|(s, _)| s)
                        .ok_or_else(|| "no active space".to_string())?
                };
                let targets: Vec<PaneId> = self.spaces[space_idx]
                    .tabs
                    .iter()
                    .flat_map(|t| t.panes.keys().cloned())
                    .collect();
                let ttl = (!arg("ttl_secs").is_empty())
                    .then(|| arg("ttl_secs").parse::<u64>().ok())
                    .flatten();
                let delivered = self.bus.publish(
                    from_id.as_ref(),
                    &targets,
                    arg("channel"),
                    arg("payload"),
                    ttl,
                )?;
                Ok(Outcome::Json(serde_json::json!({
                    "delivered": delivered.len(),
                    "messages": delivered,
                })))
            }
            "msg.recv" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let tok = arg("token");
                self.bus
                    .verify_sender(Some(&target), (!tok.is_empty()).then_some(tok.as_str()))?;
                let topic = (!arg("topic").is_empty()).then(|| arg("topic"));
                let limit = arg("limit").parse::<usize>().unwrap_or(20);
                let items = self.bus.recv(&target, topic.as_deref(), limit);
                Ok(Outcome::Json(
                    serde_json::to_value(items).unwrap_or(serde_json::Value::Array(Vec::new())),
                ))
            }
            "pane.break" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                if self.spaces[s].tabs[t].panes.len() <= 1 {
                    return Err(format!(
                        "pane `{target}` is already the only pane in its tab"
                    ));
                }
                let pane = self.spaces[s].tabs[t]
                    .panes
                    .remove(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                self.spaces[s].tabs[t].layout.remove(&target);
                if self.spaces[s].tabs[t].zoomed.as_ref() == Some(&target) {
                    self.spaces[s].tabs[t].zoomed = None;
                }
                if self.spaces[s].tabs[t].focused == target
                    && let Some(next) = self.spaces[s].tabs[t].layout.panes().into_iter().next()
                {
                    self.spaces[s].tabs[t].focused = next;
                }
                let tab_id = TabId(self.id("tab"));
                let title = if arg("title").is_empty() {
                    pane.title.clone()
                } else {
                    arg("title")
                };
                let mut panes = BTreeMap::new();
                panes.insert(target.clone(), pane);
                self.spaces[s].tabs.push(Tab {
                    id: tab_id.clone(),
                    title,
                    auto_title: false,
                    group: None,
                    zoomed: None,
                    sync_panes: false,
                    layout: Layout::Leaf {
                        pane: target.clone(),
                    },
                    focused: target.clone(),
                    panes,
                });
                self.spaces[s].active_tab = Some(tab_id.clone());
                self.focused_pane = Some(target.clone());
                self.touch();
                Ok(Outcome::Text(format!("broke {target} into {}", tab_id.0)))
            }
            "pane.handoff" => {
                let from_id = self.resolve_pane(&arg("from"))?;
                let to_id = self.resolve_pane(&arg("to"))?;
                let lines = arg("lines").parse::<usize>().unwrap_or(40).max(1);
                let prefix = arg("prefix");
                let text = self
                    .pane_mut(&from_id)
                    .ok_or_else(|| format!("no pane `{from_id}`"))?
                    .grid
                    .tail_text(lines);
                let payload = if prefix.is_empty() {
                    text
                } else {
                    format!("{prefix}\n{text}")
                };
                let dst = self
                    .pane_mut(&to_id)
                    .ok_or_else(|| format!("no pane `{to_id}`"))?;
                match &mut dst.writer {
                    Some(writer) => {
                        writer
                            .write_all(payload.as_bytes())
                            .and_then(|()| writer.flush())
                            .map_err(|err| format!("cannot write to {to_id}: {err}"))?;
                    }
                    None => return Err(format!("the shell in {to_id} has exited")),
                }
                Ok(Outcome::Text(format!(
                    "handed off {} bytes from {from_id} to {to_id}",
                    payload.len()
                )))
            }
            "pane.join" => {
                let pane_id = self.resolve_pane(&arg("pane"))?;
                let target_id = self.resolve_pane(&arg("target"))?;
                if pane_id == target_id {
                    return Err("cannot join a pane with itself".to_string());
                }
                let (src_s, src_t) = self
                    .locate(&pane_id)
                    .ok_or_else(|| format!("no pane `{pane_id}`"))?;
                let (dst_s, dst_t) = self
                    .locate(&target_id)
                    .ok_or_else(|| format!("no pane `{target_id}`"))?;
                let (dir, new_first) = match arg("dir").as_str() {
                    "left" => (SplitDir::Right, true),
                    "up" => (SplitDir::Down, true),
                    "down" => (SplitDir::Down, false),
                    _ => (SplitDir::Right, false),
                };
                let pane = self.spaces[src_s].tabs[src_t]
                    .panes
                    .remove(&pane_id)
                    .ok_or_else(|| format!("no pane `{pane_id}`"))?;
                if self.spaces[src_s].tabs[src_t].panes.is_empty() {
                    self.spaces[src_s].tabs.remove(src_t);
                } else {
                    self.spaces[src_s].tabs[src_t].layout.remove(&pane_id);
                    if self.spaces[src_s].tabs[src_t].focused == pane_id
                        && let Some(next) = self.spaces[src_s].tabs[src_t]
                            .layout
                            .panes()
                            .into_iter()
                            .next()
                    {
                        self.spaces[src_s].tabs[src_t].focused = next;
                    }
                }
                // Re-locate destination in case removing an empty source tab shifted indices.
                let (_dst_s, _dst_t) = self
                    .locate(&target_id)
                    .ok_or_else(|| format!("no target pane `{target_id}`"))?;
                let _ = dst_s;
                let dst_tab = &mut self.spaces[dst_s].tabs[dst_t];
                dst_tab
                    .layout
                    .split_oriented(&target_id, dir, new_first, pane_id.clone());
                dst_tab.panes.insert(pane_id.clone(), pane);
                dst_tab.focused = pane_id.clone();
                dst_tab.zoomed = None;
                self.spaces[dst_s].active_tab = Some(dst_tab.id.clone());
                self.active_space = Some(self.spaces[dst_s].id.clone());
                self.focused_pane = Some(pane_id.clone());
                self.touch();
                Ok(Outcome::Text(format!(
                    "joined {pane_id} beside {target_id}"
                )))
            }
            "pane.broadcast" => {
                let text = arg("text");
                let raw_panes = arg("panes");
                let targets: Vec<PaneId> = if raw_panes.trim().is_empty() {
                    self.active_space
                        .as_ref()
                        .and_then(|sid| self.spaces.iter().find(|s| &s.id == sid))
                        .and_then(|s| s.active_tab.as_ref().and_then(|tid| s.find_tab(tid)))
                        .map(|t| t.layout.panes())
                        .unwrap_or_default()
                } else {
                    raw_panes
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| PaneId(s.to_string()))
                        .collect()
                };
                if targets.is_empty() {
                    return Err("no target panes for broadcast".to_string());
                }
                let mut sent = 0usize;
                for pid in &targets {
                    if let Some(pane) = self.pane_mut(pid)
                        && let Some(writer) = pane.writer.as_mut()
                        && writer.write_all(text.as_bytes()).is_ok()
                        && writer.flush().is_ok()
                    {
                        sent += 1;
                    }
                }
                Ok(Outcome::Text(format!(
                    "broadcast {} bytes to {sent} pane(s)",
                    text.len()
                )))
            }
            "pane.monitor" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let activity = arg("activity") == "true";
                let silence_ms = arg("silence_ms").parse::<u64>().ok().filter(|&v| v > 0);
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.monitor_activity = activity;
                pane.monitor_silence_ms = silence_ms;
                if !activity && silence_ms.is_none() {
                    pane.has_activity = false;
                }
                self.touch();
                Ok(Outcome::Text(format!("updated monitor on {target}")))
            }
            "pane.pipe" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let path = arg("path");
                if path.trim().is_empty() {
                    return Err("pipe path cannot be empty".to_string());
                }
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.pipe_path = Some(PathBuf::from(expand_tilde(&path)));
                Ok(Outcome::Text(format!("piping {target} to {path}")))
            }
            "pane.unpipe" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let pane = self
                    .pane_mut(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                pane.pipe_path = None;
                Ok(Outcome::Text(format!("stopped piping {target}")))
            }
            "pane.respawn" => {
                let target = self.resolve_pane(&arg("pane"))?;
                let (s, t) = self
                    .locate(&target)
                    .ok_or_else(|| format!("no pane `{target}`"))?;
                let remote_box = self.spaces[s].remote_box.clone();
                let (cwd, prev_cmd, prev_env, remain) = {
                    let old = self.spaces[s].tabs[t]
                        .panes
                        .get(&target)
                        .ok_or_else(|| format!("no pane `{target}`"))?;
                    (
                        old.cwd.clone(),
                        old.last_cmd.clone(),
                        old.last_env.clone(),
                        old.remain_on_exit,
                    )
                };
                let cmd = if arg("cmd").is_empty() {
                    prev_cmd
                } else {
                    Some(arg("cmd"))
                };
                if let Some(old) = self.spaces[s].tabs[t].panes.get_mut(&target) {
                    old.kill();
                }
                let fresh = self.spawn_shell_with_options(
                    &target,
                    cwd,
                    remote_box.as_deref(),
                    cmd,
                    prev_env,
                    remain,
                )?;
                self.spaces[s].tabs[t].panes.insert(target.clone(), fresh);
                self.touch();
                Ok(Outcome::Text(format!("respawned {target}")))
            }
            "popup.open" => {
                let title = arg("title");
                let body = arg("body");
                self.popup = Some(PopupSnapshot {
                    title: title.clone(),
                    body,
                    pane_id: None,
                    opened_at: unix_now_secs(),
                });
                self.touch();
                Ok(Outcome::Text(format!("opened popup `{title}`")))
            }
            "popup.close" => {
                self.popup = None;
                self.touch();
                Ok(Outcome::Text("closed popup".to_string()))
            }
            "tab.layout" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let preset = arg("preset");
                let s = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let tab = self.spaces[s]
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                tab.layout = tab.layout.arrange(&preset)?;
                tab.zoomed = None;
                self.touch();
                Ok(Outcome::Text(format!(
                    "applied layout `{preset}` to {tab_id}"
                )))
            }
            "tab.rotate" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let forward = arg("dir") != "backward";
                let s = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let tab = self.spaces[s]
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                tab.layout = tab.layout.rotate_panes(forward);
                self.touch();
                Ok(Outcome::Text(format!("rotated panes in {tab_id}")))
            }
            "tab.sync_panes" => {
                let (space_id, tab_id) = self.resolve_tab(&arg("tab"))?;
                let enabled = arg("enabled") == "true";
                let s = self
                    .space_index(&space_id.0)
                    .ok_or_else(|| format!("no space `{space_id}`"))?;
                let tab = self.spaces[s]
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                    .ok_or_else(|| format!("no tab `{tab_id}`"))?;
                tab.sync_panes = enabled;
                self.touch();
                Ok(Outcome::Text(format!(
                    "sync_panes for {tab_id} is now {enabled}"
                )))
            }
            "space.up" => {
                let raw_path = arg("path");
                let candidate = if raw_path.trim().is_empty() {
                    PathBuf::from(".symbiote.toml")
                } else {
                    PathBuf::from(expand_tilde(&raw_path))
                };
                let recipe_path = if candidate.is_dir() {
                    candidate.join(".symbiote.toml")
                } else {
                    candidate
                };
                let contents = std::fs::read_to_string(&recipe_path)
                    .map_err(|err| format!("cannot read {}: {err}", recipe_path.display()))?;
                let base_dir = recipe_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."));
                let space_id = self.apply_recipe_toml(&contents, &base_dir)?;
                self.touch();
                Ok(Outcome::Text(format!(
                    "started recipe space {}",
                    space_id.0
                )))
            }
            other => Err(format!(
                "`{other}` is in the manifest but not implemented yet: {other}"
            )),
        }
    }

    fn apply_theme(&mut self, theme: Theme) {
        let warnings = theme.contrast_warnings();
        if let Ok(mut palette) = self.shared_palette.lock() {
            *palette = theme.palette.clone();
        }
        for space in &self.spaces {
            for tab in &space.tabs {
                for pane in tab.panes.values() {
                    pane.grid.set_palette(&theme.palette);
                }
            }
        }
        self.theme = theme;
        self.touch();
        for warning in warnings {
            eprintln!("symd: theme warning: {warning}");
        }
    }

    fn close_tab(&mut self, space: usize, tab: usize) {
        let mut closed = self.spaces[space].tabs.remove(tab);
        closed.kill_all();
        let remaining = &mut self.spaces[space];
        let neighbour = tab.saturating_sub(1);
        let chosen = remaining
            .tabs
            .get(neighbour)
            .or_else(|| remaining.tabs.first())
            .map(|tab| (tab.id.clone(), tab.focused.clone()));
        remaining.active_tab = chosen.as_ref().map(|(id, _)| id.clone());
        if remaining.tabs.is_empty() {
            self.spaces.remove(space);
            let next_space = self
                .spaces
                .get(space.saturating_sub(1))
                .or_else(|| self.spaces.first());
            self.active_space = next_space.map(|s| s.id.clone());
            self.focused_pane = next_space.and_then(|s| {
                s.active_tab
                    .as_ref()
                    .and_then(|tid| s.find_tab(tid))
                    .map(|t| t.focused.clone())
            });
        } else if let Some((_, focused)) = chosen {
            self.focused_pane = Some(focused);
        }
    }

    fn close_spaces_for_box(&mut self, box_id: &str) {
        let mut closed_active = false;
        let mut i = 0;
        while i < self.spaces.len() {
            if self.spaces[i].remote_box.as_deref() == Some(box_id) {
                let mut removed = self.spaces.remove(i);
                if self.active_space.as_ref() == Some(&removed.id) {
                    closed_active = true;
                }
                for tab in &mut removed.tabs {
                    tab.kill_all();
                }
            } else {
                i += 1;
            }
        }
        if closed_active {
            self.active_space = self.spaces.first().map(|s| s.id.clone());
            self.focused_pane = self
                .active_space
                .as_ref()
                .and_then(|sid| self.spaces.iter().find(|s| &s.id == sid))
                .and_then(|s| s.active_tab.as_ref().and_then(|tid| s.find_tab(tid)))
                .map(|t| t.focused.clone());
        }
    }

    fn locate_tab_index(&self, id: &TabId) -> Result<(usize, usize), String> {
        for (s, space) in self.spaces.iter().enumerate() {
            if let Some(t) = space.tabs.iter().position(|tab| &tab.id == id) {
                return Ok((s, t));
            }
        }
        Err(format!("no tab `{id}`"))
    }

    fn locate_group(&self, id: &TabGroupId) -> Result<(usize, usize), String> {
        for (s, space) in self.spaces.iter().enumerate() {
            if let Some(g) = space.groups.iter().position(|group| &group.id == id) {
                return Ok((s, g));
            }
        }
        Err(format!("no tab group `{id}`"))
    }

    /// A human-readable listing: what `sym list` prints.
    pub fn list_text(&self) -> String {
        if self.spaces.is_empty() {
            return "no spaces yet; create one with `sym space.new --name main`\n".to_string();
        }
        let mut out = String::new();
        for space in &self.spaces {
            let marker = match &self.active_space {
                Some(id) if id == &space.id => "*",
                _ => " ",
            };
            let attention = space.snapshot(None).panes_needing_input();
            out.push_str(&format!(
                "{marker} {} ({}){} \n",
                space.id.0,
                space.name,
                if attention > 0 {
                    format!("  {attention} needs you")
                } else {
                    String::new()
                }
            ));
            for tab in &space.tabs {
                let tab_marker = match &space.active_tab {
                    Some(id) if id == &tab.id => ">",
                    _ => " ",
                };
                let group_tag = tab
                    .group
                    .as_ref()
                    .and_then(|gid| space.groups.iter().find(|g| &g.id == gid))
                    .map(|g| format!(" [{}]", g.title))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "    {tab_marker} {} ({}){}\n",
                    tab.id.0, tab.title, group_tag
                ));
                for id in tab.layout.panes() {
                    let Some(pane) = tab.panes.get(&id) else {
                        continue;
                    };
                    let focus = match &self.focused_pane {
                        Some(focused) if focused == &id => "*",
                        _ => " ",
                    };
                    let state = match pane.snapshot(&id).agent {
                        AgentState::Idle => String::new(),
                        other => format!("  [{other:?}]"),
                    };
                    out.push_str(&format!(
                        "        {focus} {} ({}){}{}\n",
                        id.0,
                        pane.title,
                        state,
                        if pane.agent_detail.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", pane.agent_detail)
                        }
                    ));
                }
            }
        }
        out
    }
}

fn looks_like_command_boundary(bytes: &[u8]) -> bool {
    bytes.contains(&b'\n') || bytes.contains(&b'\r') || bytes.windows(6).any(|w| w == b"\x1b]133;")
}

#[cfg(target_os = "macos")]
fn child_cwd(pid: u32) -> Option<PathBuf> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let ret = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast::<libc::c_void>(),
            size,
        )
    };
    if ret <= 0 {
        return None;
    }
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(
            info.pvi_cdir.vip_path.as_ptr().cast::<u8>(),
            std::mem::size_of_val(&info.pvi_cdir.vip_path),
        )
    };
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    if len == 0 {
        return None;
    }
    let text = std::str::from_utf8(&bytes[..len]).ok()?;
    Some(PathBuf::from(text))
}

#[cfg(target_os = "linux")]
fn child_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn child_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

/// Command names the daemon recognizes as coding agents for manual launches.
fn agent_label_for_command(path: &str) -> Option<&'static str> {
    let name = Path::new(path).file_name()?.to_str()?.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    match name {
        "claude" => Some("claude"),
        "opencode" => Some("opencode"),
        "agy" | "antigravity" => Some("agy"),
        "gemini" => Some("gemini"),
        "codex" => Some("codex"),
        "cursor-agent" | "cursor" => Some("cursor"),
        _ => None,
    }
}

/// Find a known agent among the descendants of a pane's shell.
fn detect_agent_process(pane_pid: u32) -> Option<(u32, &'static str)> {
    let mut frontier = vec![pane_pid];
    for _ in 0..3 {
        let mut next = Vec::new();
        for pid in frontier {
            for child in child_pids(pid) {
                if let Some(path) = process_command(child)
                    && let Some(label) = agent_label_for_command(&path)
                {
                    return Some((child, label));
                }
                next.push(child);
            }
        }
        if next.is_empty() {
            break;
        }
        next.truncate(64);
        frontier = next;
    }
    None
}

#[cfg(target_os = "macos")]
fn child_pids(pid: u32) -> Vec<u32> {
    let mut buf = [0i32; 64];
    let count = unsafe {
        libc::proc_listchildpids(
            pid as libc::pid_t,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as libc::c_int,
        )
    };
    if count <= 0 {
        return Vec::new();
    }
    buf[..(count as usize).min(buf.len())]
        .iter()
        .filter(|pid| **pid > 0)
        .map(|pid| *pid as u32)
        .collect()
}

#[cfg(target_os = "linux")]
fn child_pids(pid: u32) -> Vec<u32> {
    let mut children = Vec::new();

    // `children` is per-thread on Linux, so a daemon that spawns panes from a
    // worker thread would miss them if we only read the main thread's file.
    if let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) {
        for task in tasks.flatten() {
            let Ok(text) = std::fs::read_to_string(task.path().join("children")) else {
                continue;
            };
            for child in text.split_whitespace().filter_map(|raw| raw.parse().ok()) {
                if !children.contains(&child) {
                    children.push(child);
                }
            }
        }
    }

    // Fallback for kernels or containers that do not expose `children`.
    if children.is_empty()
        && let Ok(entries) = std::fs::read_dir("/proc")
    {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(child) = name.parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let ppid = stat
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().nth(1))
                .and_then(|raw| raw.parse::<u32>().ok());
            if ppid == Some(pid) && !children.contains(&child) {
                children.push(child);
            }
        }
    }

    children
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn child_pids(_pid: u32) -> Vec<u32> {
    Vec::new()
}

/// The command a process was started with, preferring `argv[0]` so symlinked
/// launchers (for example `~/.local/bin/claude` -> `versions/2.1.81`) still
/// report the name the user typed.
#[cfg(target_os = "macos")]
fn process_command(pid: u32) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    let mut size: libc::size_t = 0;
    let queried = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    if queried && size > 4 {
        let mut buf = vec![0u8; size as usize];
        let mut actual = size;
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr().cast(),
                &mut actual,
                std::ptr::null_mut(),
                0,
            )
        } == 0;
        if read && actual >= 4 {
            let argc = i32::from_ne_bytes(buf[..4].try_into().ok()?);
            if argc > 0 {
                let mut pos = 4;
                while pos < actual && buf[pos] != 0 {
                    pos += 1;
                }
                while pos < actual && buf[pos] == 0 {
                    pos += 1;
                }
                let start = pos;
                while pos < actual && buf[pos] != 0 {
                    pos += 1;
                }
                if start < pos
                    && let Ok(argv0) = std::str::from_utf8(&buf[start..pos])
                {
                    return Some(argv0.to_string());
                }
            }
        }
    }
    process_path(pid)
}

#[cfg(target_os = "macos")]
fn process_path(pid: u32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
        )
    };
    if len <= 0 {
        return None;
    }
    std::str::from_utf8(&buf[..len as usize])
        .ok()
        .map(str::to_string)
}

#[cfg(target_os = "linux")]
fn process_command(pid: u32) -> Option<String> {
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let argv0 = cmdline.split(|byte| *byte == 0).next()?;
    if !argv0.is_empty()
        && let Ok(text) = std::str::from_utf8(argv0)
    {
        return Some(text.to_string());
    }
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|path| path.display().to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_command(_pid: u32) -> Option<String> {
    None
}

fn resolve_git_head(cwd: &Path) -> (Option<PathBuf>, Option<SystemTime>, Option<String>) {
    let mut dir = Some(cwd);
    while let Some(current) = dir {
        let dot_git = current.join(".git");
        let head_path = if dot_git.is_dir() {
            Some(dot_git.join("HEAD"))
        } else if dot_git.is_file() {
            std::fs::read_to_string(&dot_git).ok().and_then(|content| {
                let raw = content.trim().strip_prefix("gitdir:")?.trim();
                let gitdir = if Path::new(raw).is_absolute() {
                    PathBuf::from(raw)
                } else {
                    current.join(raw)
                };
                Some(gitdir.join("HEAD"))
            })
        } else {
            None
        };
        if let Some(head_path) = head_path
            && let Ok(head_text) = std::fs::read_to_string(&head_path)
        {
            let mtime = std::fs::metadata(&head_path)
                .ok()
                .and_then(|m| m.modified().ok());
            let branch = parse_git_head(&head_text);
            return (Some(head_path), mtime, branch);
        }
        dir = current.parent();
    }
    (None, None, None)
}

fn parse_git_head(head_text: &str) -> Option<String> {
    let trimmed = head_text.trim();
    if let Some(target) = trimmed.strip_prefix("ref:") {
        let ref_name = target.trim();
        if let Some(branch) = ref_name.strip_prefix("refs/heads/") {
            return (!branch.is_empty()).then(|| branch.to_string());
        }
        return (!ref_name.is_empty()).then(|| ref_name.to_string());
    }
    if trimmed.len() >= 7 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(trimmed[..7].to_string());
    }
    None
}

fn normalize_group_color(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "blue".to_string();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "blue" | "cyan" | "violet" | "green" | "amber" | "rose" => trimmed.to_ascii_lowercase(),
        _ if sym_protocol::theme::Rgb::parse(trimmed).is_ok() => trimmed.to_string(),
        _ => "blue".to_string(),
    }
}

trait TapHello {
    fn tap_hello(self, client: &str) -> Self;
}

impl TapHello for Response {
    fn tap_hello(self, client: &str) -> Self {
        if let Response::Welcome {
            version,
            socket,
            pid,
        } = self
        {
            if !client.is_empty() {
                eprintln!("symd: client connected: {client}");
            }
            return Response::Welcome {
                version,
                socket,
                pid,
            };
        }
        self
    }
}

/// The manifest as JSON, which is what an agent reads to learn the surface.
pub fn manifest_json() -> serde_json::Value {
    serde_json::json!({
        "version": sym_protocol::MANIFEST_VERSION,
        "commands": sym_protocol::COMMANDS
            .iter()
            .map(|command| serde_json::json!({
                "name": command.name,
                "category": command.category,
                "summary": command.summary,
                "mutates": command.mutates,
                "args": command.args.iter().map(|arg| serde_json::json!({
                    "name": arg.name,
                    "kind": arg.kind.name(),
                    "required": arg.required,
                    "default": arg.default,
                    "values": arg.values(),
                    "summary": arg.summary,
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

fn expand_tilde(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        return format!("{home}/{rest}");
    }
    if raw == "~" {
        return std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    }
    raw.to_string()
}

fn extract_ssh_error_line(tail: &str) -> Option<String> {
    const MARKERS: &[&str] = &[
        "permission denied",
        "could not resolve",
        "connection refused",
        "connection timed out",
        "operation timed out",
        "host key verification failed",
        "kex_exchange_identification",
        "no route to host",
        "network is unreachable",
        "bad port",
        "connection closed by",
        "ssh:",
        "error:",
    ];
    tail.lines()
        .rev()
        .map(str::trim)
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            !lower.is_empty() && MARKERS.iter().any(|m| lower.contains(m))
        })
        .map(|s| {
            if s.len() > 80 {
                format!("{}…", &s[..77])
            } else {
                s.to_string()
            }
        })
}

fn close_ssh_control_master(host: &str, port: Option<u16>, identity_file: Option<&str>) {
    let ctrl_dir = crate::keyring::ensure_control_dir();
    let mut cmd = std::process::Command::new("ssh");
    cmd.args(["-O", "exit"]);
    if let Some(p) = port {
        cmd.args(["-p", &p.to_string()]);
    }
    if let Some(key) = identity_file.filter(|s| !s.trim().is_empty()) {
        cmd.args(["-i", &expand_tilde(key)]);
    }
    cmd.args([
        "-o",
        &format!("ControlPath={}/%C", ctrl_dir.display()),
        host,
    ])
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    let _ = cmd.status();
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn parse_env_list(raw: &str) -> Vec<(String, String)> {
    raw.split(',')
        .filter_map(|pair| {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (k, v) = trimmed.split_once('=')?;
            let k = k.trim();
            if k.is_empty() {
                return None;
            }
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

fn is_destructive_command(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("rm -rf")
        || lower.contains("git push --force")
        || lower.contains("git reset --hard")
        || lower.contains("drop table")
}

fn count_git_diff_stats(cwd: &Path) -> (usize, usize, usize) {
    let cwd_str = cwd.to_string_lossy();
    let dirty = std::process::Command::new("git")
        .args(["-C", &cwd_str, "status", "--porcelain"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
        })
        .unwrap_or(0);
    if dirty == 0 {
        return (0, 0, 0);
    }
    let (added, deleted) = std::process::Command::new("git")
        .args(["-C", &cwd_str, "diff", "--numstat", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            let mut a = 0usize;
            let mut d = 0usize;
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut parts = line.split_whitespace();
                if let (Some(add_s), Some(del_s)) = (parts.next(), parts.next()) {
                    a += add_s.parse::<usize>().unwrap_or(0);
                    d += del_s.parse::<usize>().unwrap_or(0);
                }
            }
            (a, d)
        })
        .unwrap_or((0, 0));
    (dirty, added, deleted)
}

fn create_git_worktree(base_dir: &Path, branch: &str) -> Result<PathBuf, String> {
    let sanitized: String = branch
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let parent = base_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| base_dir.to_path_buf());
    let base_name = base_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo");
    let wt_path = parent.join(format!("{base_name}-{sanitized}"));
    if wt_path.exists() {
        return Ok(wt_path);
    }
    let output = std::process::Command::new("git")
        .args([
            "-C",
            &base_dir.to_string_lossy(),
            "worktree",
            "add",
            "-B",
            branch,
            &wt_path.to_string_lossy(),
        ])
        .output()
        .map_err(|err| format!("failed to run git worktree: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git worktree failed: {}", stderr.trim()));
    }
    Ok(wt_path)
}

impl Workspace {
    fn fire_hooks(&self, event: &str, pane: Option<&PaneId>) {
        for hook in &self.hooks {
            if hook.event != event {
                continue;
            }
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.arg("-lc").arg(&hook.command);
            cmd.env("SYMBIOTE_EVENT", event);
            if let Some(pid) = pane {
                cmd.env("SYMBIOTE_PANE_ID", &pid.0);
            }
            let _ = cmd.spawn();
        }
    }

    /// Parse a minimal declarative `.symbiote.toml` workspace recipe and spawn its space/tabs/panes.
    fn apply_recipe_toml(&mut self, raw: &str, base_dir: &Path) -> Result<SpaceId, String> {
        let recipe = parse_recipe_toml(raw)?;
        let name = recipe.name.unwrap_or_else(|| {
            base_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("recipe")
                .to_string()
        });
        let space_id = SpaceId(self.id("space"));
        let space_idx = self.spaces.len();
        self.spaces.push(Space {
            id: space_id.clone(),
            name,
            groups: Vec::new(),
            tabs: Vec::new(),
            active_tab: None,
            remote_box: None,
        });
        self.active_space = Some(space_id.clone());

        if recipe.tabs.is_empty() {
            self.new_tab(space_idx, Some(base_dir.to_path_buf()), None)?;
            return Ok(space_id);
        }

        for (i, rtab) in recipe.tabs.iter().enumerate() {
            let tab_title = rtab
                .title
                .clone()
                .unwrap_or_else(|| format!("tab {}", i + 1));
            let tab_cwd = rtab
                .cwd
                .as_deref()
                .map(|p| {
                    let pb = PathBuf::from(expand_tilde(p));
                    if pb.is_absolute() {
                        pb
                    } else {
                        base_dir.join(pb)
                    }
                })
                .unwrap_or_else(|| base_dir.to_path_buf());
            let first_cmd = rtab.panes.first().and_then(|p| p.cmd.clone());
            let tab_id = self.new_tab_with_options(
                space_idx,
                Some(tab_cwd.clone()),
                None,
                first_cmd,
                Vec::new(),
                false,
            )?;
            if let Some(t) = self.spaces[space_idx]
                .tabs
                .iter_mut()
                .find(|t| t.id == tab_id)
            {
                t.title = tab_title;
                t.auto_title = false;
            }
            for rpane in rtab.panes.iter().skip(1) {
                let (dir, new_first) = match rpane.dir.as_deref().unwrap_or("right") {
                    "left" => (SplitDir::Right, true),
                    "up" => (SplitDir::Down, true),
                    "down" => (SplitDir::Down, false),
                    _ => (SplitDir::Right, false),
                };
                let new_pid = PaneId(self.id("pane"));
                let new_pane = self.spawn_shell_with_options(
                    &new_pid,
                    Some(tab_cwd.clone()),
                    None,
                    rpane.cmd.clone(),
                    Vec::new(),
                    false,
                )?;
                if let Some(t) = self.spaces[space_idx]
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                {
                    let target = t.focused.clone();
                    t.layout
                        .split_oriented(&target, dir, new_first, new_pid.clone());
                    t.panes.insert(new_pid.clone(), new_pane);
                    t.focused = new_pid.clone();
                    self.focused_pane = Some(new_pid);
                }
            }
            if let Some(layout_preset) = rtab.layout.as_deref()
                && let Some(t) = self.spaces[space_idx]
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                && let Ok(next_layout) = t.layout.arrange(layout_preset)
            {
                t.layout = next_layout;
            }
        }
        Ok(space_id)
    }
}

#[derive(Default)]
struct RecipeDoc {
    name: Option<String>,
    tabs: Vec<RecipeTab>,
}

#[derive(Default)]
struct RecipeTab {
    title: Option<String>,
    cwd: Option<String>,
    layout: Option<String>,
    panes: Vec<RecipePane>,
}

#[derive(Default)]
struct RecipePane {
    cmd: Option<String>,
    dir: Option<String>,
}

fn parse_recipe_toml(raw: &str) -> Result<RecipeDoc, String> {
    let mut doc = RecipeDoc::default();
    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "[[tabs]]" {
            doc.tabs.push(RecipeTab::default());
            section = "tab";
            continue;
        }
        if trimmed == "[[tabs.panes]]" {
            if doc.tabs.is_empty() {
                doc.tabs.push(RecipeTab::default());
            }
            if let Some(tab) = doc.tabs.last_mut() {
                tab.panes.push(RecipePane::default());
            }
            section = "pane";
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("invalid recipe line: `{trimmed}`"));
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        match (section, key) {
            ("", "name") => doc.name = Some(val),
            ("tab", "title") => {
                if let Some(tab) = doc.tabs.last_mut() {
                    tab.title = Some(val);
                }
            }
            ("tab", "cwd") => {
                if let Some(tab) = doc.tabs.last_mut() {
                    tab.cwd = Some(val);
                }
            }
            ("tab", "layout") => {
                if let Some(tab) = doc.tabs.last_mut() {
                    tab.layout = Some(val);
                }
            }
            ("pane", "cmd") => {
                if let Some(pane) = doc.tabs.last_mut().and_then(|t| t.panes.last_mut()) {
                    pane.cmd = Some(val);
                }
            }
            ("pane", "dir") => {
                if let Some(pane) = doc.tabs.last_mut().and_then(|t| t.panes.last_mut()) {
                    pane.dir = Some(val);
                }
            }
            _ => {}
        }
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_git_branch_detached_sha_and_worktree_gitdir() {
        let base = std::env::temp_dir().join(format!("symd-git-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let nested = base.join("repo/src/nested");
        let git_dir = base.join("repo/.git");
        std::fs::create_dir_all(&nested).expect("mkdir nested");
        std::fs::create_dir_all(&git_dir).expect("mkdir .git");

        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/feat/osc7\n").expect("write HEAD");
        assert_eq!(resolve_git_head(&nested).2, Some("feat/osc7".to_string()));

        std::fs::write(
            git_dir.join("HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .expect("write detached");
        assert_eq!(resolve_git_head(&nested).2, Some("0123456".to_string()));

        // Worktree `.git` file pointing to external gitdir
        let wt = base.join("worktree");
        let wt_gitdir = base.join("real-gitdir");
        std::fs::create_dir_all(&wt).expect("mkdir wt");
        std::fs::create_dir_all(&wt_gitdir).expect("mkdir wt_gitdir");
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", wt_gitdir.display()),
        )
        .expect("write .git file");
        std::fs::write(wt_gitdir.join("HEAD"), "ref: refs/heads/wt-branch\n").expect("wt HEAD");
        assert_eq!(resolve_git_head(&wt).2, Some("wt-branch".to_string()));

        let non_git = base.join("plain");
        std::fs::create_dir_all(&non_git).expect("mkdir plain");
        assert_eq!(resolve_git_head(&non_git).2, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn detected_agent_process_fills_silent_pane_without_overriding_hooks() {
        let spawned = SpawnedPane {
            reader: None,
            writer: None,
            killer: None,
            resize: None,
            pid: None,
        };
        let mut pane = Pane::new("shell".to_string(), Term::new(80, 24, 1_000), None, spawned);

        // A known agent typed into the pane fills an otherwise silent status.
        assert!(pane.observe_agent_process(Some((42, "claude"))));
        assert_eq!(pane.agent, AgentState::Working);
        assert_eq!(pane.agent_detail, "claude running");
        assert_eq!(pane.agent_source, AgentSource::Process);

        // The same process is stable and does not churn the snapshot.
        assert!(!pane.observe_agent_process(Some((42, "claude"))));

        // An explicit hook report owns the state.
        pane.agent = AgentState::Done;
        pane.agent_detail = "finished".to_string();
        pane.agent_source = AgentSource::Hook;
        assert!(!pane.observe_agent_process(Some((42, "claude"))));
        assert_eq!(pane.agent, AgentState::Done);
        assert_eq!(pane.agent_detail, "finished");

        // Detection only clears the state it set itself.
        pane.agent_source = AgentSource::Process;
        pane.agent = AgentState::Working;
        assert!(pane.observe_agent_process(None));
        assert_eq!(pane.agent, AgentState::Idle);
        assert!(pane.agent_detail.is_empty());
    }

    #[test]
    fn agent_command_names_match_manual_launches() {
        assert_eq!(
            agent_label_for_command("/usr/local/bin/claude"),
            Some("claude")
        );
        assert_eq!(agent_label_for_command("/opt/opencode"), Some("opencode"));
        assert_eq!(
            agent_label_for_command("/Users/me/.local/bin/agy"),
            Some("agy")
        );
        assert_eq!(agent_label_for_command("/bin/zsh"), None);
        assert_eq!(agent_label_for_command("/usr/bin/ssh"), None);
    }

    #[cfg(unix)]
    #[test]
    fn detect_agent_process_finds_a_symlinked_launcher() {
        use std::os::unix::fs::symlink;

        let sleep = Path::new("/bin/sleep");
        if !sleep.is_file() {
            return;
        }
        let base = std::env::temp_dir().join(format!("symd-agent-detect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let launcher = base.join("claude");
        symlink(sleep, &launcher).unwrap();

        let mut child = std::process::Command::new(&launcher)
            .arg("5")
            .spawn()
            .expect("spawn fake agent");
        let child_pid = child.id();

        let mut found = None;
        for _ in 0..50 {
            if let Some(hit) = detect_agent_process(std::process::id())
                && hit.0 == child_pid
            {
                found = Some(hit);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&base);

        let (pid, label) = found.expect("detect the fake claude process");
        assert_eq!(pid, child_pid);
        assert_eq!(label, "claude");
    }

    #[test]
    fn remote_box_lifecycle_and_ssh_spawn_inheritance() {
        use std::sync::{Arc, Mutex};

        struct RecordingHost {
            specs: Arc<Mutex<Vec<SpawnSpec>>>,
        }

        impl Host for RecordingHost {
            fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String> {
                self.specs.lock().unwrap().push(spec.clone());
                struct DummyWriter;
                impl std::io::Write for DummyWriter {
                    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                        Ok(buf.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                Ok(SpawnedPane {
                    reader: None,
                    writer: Some(Box::new(DummyWriter)),
                    resize: None,
                    killer: None,
                    pid: None,
                })
            }
        }

        let specs = Arc::new(Mutex::new(Vec::new()));
        let host: Arc<dyn Host> = Arc::new(RecordingHost {
            specs: Arc::clone(&specs),
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut ws = Workspace::new(host, tx, Theme::default(), PathBuf::from("/tmp/symd.sock"));

        // 1. Add a remote box
        let out = ws
            .dispatch_builtin(
                "box.add",
                &[
                    ("name".into(), "prod".into()),
                    ("host".into(), "ubuntu@10.0.0.5".into()),
                    ("port".into(), "2222".into()),
                    ("ssh_config".into(), "/etc/symbiote/build_ssh_config".into()),
                ],
            )
            .expect("box.add");
        let box_id = match out {
            Outcome::Text(id) => id,
            _ => panic!("expected text id"),
        };
        assert_eq!(ws.snapshot().boxes.len(), 1);
        assert_eq!(ws.snapshot().boxes[0].status, RemoteBoxStatus::Disconnected);
        assert_eq!(
            ws.snapshot().boxes[0].ssh_config.as_deref(),
            Some("/etc/symbiote/build_ssh_config")
        );

        // 2. Connect spawns ssh -tt -o ConnectTimeout=10 -p 2222 -F <config> ubuntu@10.0.0.5
        // and binds the space to the box.
        ws.dispatch_builtin("box.connect", &[("box_id".into(), box_id.clone())])
            .expect("box.connect");
        assert_eq!(ws.snapshot().boxes[0].status, RemoteBoxStatus::Connecting);
        let first_pane = ws.spaces[0].tabs[0].focused.clone();
        ws.feed(&first_pane, b"Welcome to Ubuntu\r\n");
        assert_eq!(ws.snapshot().boxes[0].status, RemoteBoxStatus::Connected);
        assert_eq!(
            ws.snapshot().spaces[0].remote_box.as_deref(),
            Some(box_id.as_str())
        );
        {
            let recorded = specs.lock().unwrap();
            assert_eq!(recorded.len(), 1);
            assert_eq!(recorded[0].program.as_deref(), Some("ssh"));
            assert_eq!(
                recorded[0].args,
                vec![
                    "-tt",
                    "-o",
                    "ConnectTimeout=10",
                    "-p",
                    "2222",
                    "-F",
                    "/etc/symbiote/build_ssh_config",
                    "ubuntu@10.0.0.5"
                ]
            );
        }

        // 3. tab.new and pane.split inside that space inherit the SSH spawn spec
        ws.dispatch_builtin("tab.new", &[]).expect("tab.new");
        ws.dispatch_builtin("pane.split", &[("dir".into(), "right".into())])
            .expect("pane.split");
        let active_tab_id = ws.spaces[0]
            .active_tab
            .clone()
            .expect("active tab after split");
        let active_pane_id = ws.spaces[0]
            .tabs
            .iter()
            .find(|tab| tab.id == active_tab_id)
            .expect("active tab")
            .focused
            .clone();
        let pane = ws.pane_mut(&active_pane_id).expect("focused pane exists");
        pane.cwd = Some(PathBuf::from("/tmp/project"));
        ws.feed(&active_pane_id, b"working");
        assert_eq!(
            ws.spaces[0]
                .tabs
                .iter()
                .find(|tab| tab.id == active_tab_id)
                .expect("active tab")
                .title,
            "project"
        );
        ws.feed(&active_pane_id, b"\x1b]0;editor\x07");
        assert_eq!(
            ws.spaces[0]
                .tabs
                .iter()
                .find(|tab| tab.id == active_tab_id)
                .expect("active tab")
                .title,
            "editor"
        );
        ws.dispatch_builtin(
            "agent.status",
            &[
                ("pane".into(), active_pane_id.0.clone()),
                ("state".into(), "working".into()),
            ],
        )
        .expect("agent.status");
        ws.feed(&active_pane_id, b"\x1b]0;agent review\x07");
        assert_eq!(
            ws.spaces[0]
                .tabs
                .iter()
                .find(|tab| tab.id == active_tab_id)
                .expect("active tab")
                .title,
            "editor"
        );
        ws.dispatch_builtin(
            "tab.rename",
            &[
                ("tab".into(), active_tab_id.0.clone()),
                ("title".into(), "Agent review".into()),
            ],
        )
        .expect("agent tab.rename");
        ws.feed(&active_pane_id, b"\x1b]0;later title\x07");
        assert_eq!(
            ws.spaces[0]
                .tabs
                .iter()
                .find(|tab| tab.id == active_tab_id)
                .expect("active tab")
                .title,
            "Agent review"
        );
        ws.theme.name = format!("model-test-{}", std::process::id());
        ws.dispatch_builtin(
            "theme.terminal.set",
            &[
                ("key".into(), "padding".into()),
                ("value".into(), "12".into()),
            ],
        )
        .expect("set terminal padding");
        assert_eq!(ws.theme.terminal.padding, 12.0);
        assert_eq!(ws.to_persisted().theme.terminal.padding, 12.0);
        assert!(
            ws.dispatch_builtin(
                "theme.terminal.set",
                &[
                    ("key".into(), "padding".into()),
                    ("value".into(), "NaN".into()),
                ],
            )
            .is_err(),
            "invalid runtime setting should be rejected"
        );
        assert_eq!(ws.theme.terminal.padding, 12.0);
        {
            let recorded = specs.lock().unwrap();
            assert_eq!(recorded.len(), 3);
            for spec in recorded.iter() {
                assert_eq!(spec.program.as_deref(), Some("ssh"));
                assert_eq!(
                    spec.args,
                    vec![
                        "-tt",
                        "-o",
                        "ConnectTimeout=10",
                        "-p",
                        "2222",
                        "-F",
                        "/etc/symbiote/build_ssh_config",
                        "ubuntu@10.0.0.5"
                    ]
                );
            }
        }

        // 4. Persistence preserves boxes and space.remote_box
        let persisted = ws.to_persisted();
        assert_eq!(persisted.boxes.len(), 1);
        assert_eq!(
            persisted.boxes[0].ssh_config.as_deref(),
            Some("/etc/symbiote/build_ssh_config")
        );
        assert_eq!(
            persisted.spaces[0].remote_box.as_deref(),
            Some(box_id.as_str())
        );

        // 5. Disconnect tears down the remote space and panes, and remove cleans up box
        ws.dispatch_builtin("box.disconnect", &[("box_id".into(), box_id.clone())])
            .expect("box.disconnect");
        assert_eq!(ws.snapshot().boxes[0].status, RemoteBoxStatus::Disconnected);
        assert!(ws.snapshot().spaces.is_empty());
        ws.dispatch_builtin("box.remove", &[("box_id".into(), box_id.clone())])
            .expect("box.remove");
        assert!(ws.snapshot().boxes.is_empty());

        // 6. Re-add, connect, and simulate SSH failure on exit -> RemoteBoxStatus::Error
        let out2 = ws
            .dispatch_builtin(
                "box.add",
                &[
                    ("name".into(), "bad".into()),
                    ("host".into(), "bad.invalid".into()),
                ],
            )
            .expect("box.add bad");
        let bad_id = match out2 {
            Outcome::Text(id) => id,
            _ => panic!("expected text id"),
        };
        ws.dispatch_builtin("box.connect", &[("box_id".into(), bad_id.clone())])
            .expect("box.connect bad");
        let ssh_pane = ws.spaces[0].tabs[0].focused.clone();
        ws.feed(
            &ssh_pane,
            b"ssh: Could not resolve hostname bad.invalid: nodename nor servname provided\r\n",
        );
        ws.mark_exited(&ssh_pane);
        assert!(ws.snapshot().spaces.is_empty());
        assert_eq!(ws.snapshot().boxes[0].status, RemoteBoxStatus::Error);
        assert!(ws.snapshot().boxes[0].detail.contains("Could not resolve"));
    }

    #[test]
    fn user_config_applies_to_local_spawns_and_runtime_options() {
        use std::sync::{Arc, Mutex};

        struct RecordingHost {
            specs: Arc<Mutex<Vec<SpawnSpec>>>,
        }

        impl Host for RecordingHost {
            fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String> {
                self.specs.lock().unwrap().push(spec.clone());
                struct DummyWriter;
                impl std::io::Write for DummyWriter {
                    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                        Ok(buf.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                Ok(SpawnedPane {
                    reader: None,
                    writer: Some(Box::new(DummyWriter)),
                    resize: None,
                    killer: None,
                    pid: None,
                })
            }
        }

        let cfg = UserConfig::parse(
            r#"
[appearance]
background_opacity = 0.85

[fonts]
line_height = 1.35

[terminal]
shell = "/bin/zsh"
shell_args = ["-l", "-i"]
cwd = "/tmp"
term = "xterm-ghostty"
bold_is_bright = false
bell_mode = "flash"
copy_on_select = true
option_as_alt = false
scroll_multiplier = 1.5

[terminal.env]
EDITOR = "nvim"
"#,
        )
        .expect("parse UserConfig");

        let specs = Arc::new(Mutex::new(Vec::new()));
        let host: Arc<dyn Host> = Arc::new(RecordingHost {
            specs: Arc::clone(&specs),
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut ws = Workspace::new(host, tx, Theme::default(), PathBuf::from("/tmp/symd.sock"))
            .with_user_config(cfg);

        assert!((ws.theme.terminal.background_opacity - 0.85).abs() < 0.01);
        assert!((ws.theme.fonts.line_height - 1.35).abs() < 0.01);
        assert!(!ws.theme.terminal.bold_is_bright);
        assert_eq!(ws.theme.terminal.bell_mode, "flash");
        assert!(ws.theme.terminal.copy_on_select);
        assert!(!ws.theme.terminal.option_as_alt);

        ws.dispatch_builtin("space.new", &[("name".into(), "work".into())])
            .expect("space.new");

        let recorded = specs.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].program.as_deref(), Some("/bin/zsh"));
        assert_eq!(recorded[0].args, vec!["-l", "-i"]);
        assert_eq!(recorded[0].cwd, Some(PathBuf::from("/tmp")));
        assert!(recorded[0].env.contains(&("EDITOR".into(), "nvim".into())));
        assert!(
            recorded[0]
                .env
                .contains(&("TERM".into(), "xterm-ghostty".into()))
        );
        drop(recorded);

        ws.dispatch_builtin(
            "theme.terminal.set",
            &[
                ("key".into(), "bold-is-bright".into()),
                ("value".into(), "true".into()),
            ],
        )
        .expect("set bold-is-bright");
        assert!(ws.theme.terminal.bold_is_bright);
    }

    #[test]
    fn scoped_message_bus_enforces_tokens_and_space_boundaries() {
        struct RecordingHost {
            specs: Arc<Mutex<Vec<SpawnSpec>>>,
        }
        impl Host for RecordingHost {
            fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String> {
                self.specs.lock().unwrap().push(spec.clone());
                Ok(SpawnedPane {
                    reader: None,
                    writer: None,
                    resize: None,
                    killer: None,
                    pid: None,
                })
            }
        }

        let specs = Arc::new(Mutex::new(Vec::new()));
        let host: Arc<dyn Host> = Arc::new(RecordingHost {
            specs: Arc::clone(&specs),
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut ws = Workspace::new(host, tx, Theme::default(), PathBuf::from("/tmp/symd.sock"));

        // Space 1 with two panes (p1, p2)
        ws.dispatch_builtin("space.new", &[("name".into(), "app".into())])
            .expect("space app");
        ws.dispatch_builtin("pane.split", &[("dir".into(), "right".into())])
            .expect("split p2");
        // Space 2 with one pane (p3)
        ws.dispatch_builtin("space.new", &[("name".into(), "other".into())])
            .expect("space other");

        let recorded = specs.lock().unwrap();
        assert_eq!(recorded.len(), 3);
        let env_of = |idx: usize, key: &str| {
            recorded[idx]
                .env
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .expect("env var present")
        };
        let p1 = env_of(0, "SYMBIOTE_PANE_ID");
        let tok1 = env_of(0, "SYMBIOTE_BUS_TOKEN");
        let p2 = env_of(1, "SYMBIOTE_PANE_ID");
        let tok2 = env_of(1, "SYMBIOTE_BUS_TOKEN");
        let p3 = env_of(2, "SYMBIOTE_PANE_ID");
        drop(recorded);

        // Wrong token is rejected (spoofing prevention).
        assert!(
            ws.dispatch_builtin(
                "msg.send",
                &[
                    ("to".into(), p2.clone()),
                    ("topic".into(), "build".into()),
                    ("payload".into(), "spoof".into()),
                    ("from_pane".into(), p1.clone()),
                    ("token".into(), "bad-token".into()),
                ],
            )
            .is_err()
        );

        // Same-space send succeeds with valid token and delivers to p2's mailbox.
        ws.dispatch_builtin(
            "msg.send",
            &[
                ("to".into(), p2.clone()),
                ("topic".into(), "build.ready".into()),
                ("payload".into(), "ok".into()),
                ("from_pane".into(), p1.clone()),
                ("token".into(), tok1.clone()),
            ],
        )
        .expect("same-space msg.send");

        let recvd = ws
            .dispatch_builtin(
                "msg.recv",
                &[
                    ("pane".into(), p2.clone()),
                    ("topic".into(), "build.ready".into()),
                    ("token".into(), tok2.clone()),
                ],
            )
            .expect("msg.recv");
        match recvd {
            Outcome::Json(v) => {
                let arr = v.as_array().expect("array");
                assert_eq!(arr.len(), 1);
                assert_eq!(arr[0]["from_pane"], p1);
                assert_eq!(arr[0]["payload"], "ok");
            }
            _ => panic!("expected json"),
        }

        // Cross-space send is blocked by default.
        assert!(
            ws.dispatch_builtin(
                "msg.send",
                &[
                    ("to".into(), p3.clone()),
                    ("topic".into(), "leak".into()),
                    ("payload".into(), "nope".into()),
                    ("from_pane".into(), p1.clone()),
                    ("token".into(), tok1.clone()),
                ],
            )
            .is_err()
        );

        // Cross-space send succeeds when explicitly opted in.
        ws.dispatch_builtin(
            "msg.send",
            &[
                ("to".into(), p3.clone()),
                ("topic".into(), "handoff".into()),
                ("payload".into(), "allowed".into()),
                ("from_pane".into(), p1.clone()),
                ("token".into(), tok1.clone()),
                ("allow_cross_space".into(), "true".into()),
            ],
        )
        .expect("explicit cross-space send");

        // Publish fans out only within sender's space (p2 gets it, p3 does not).
        ws.dispatch_builtin(
            "msg.publish",
            &[
                ("channel".into(), "db:ready".into()),
                ("payload".into(), "5432".into()),
                ("from_pane".into(), p1.clone()),
                ("token".into(), tok1),
            ],
        )
        .expect("msg.publish");

        let p2_list = ws
            .dispatch_builtin("msg.list", &[("pane".into(), p2)])
            .expect("msg.list p2");
        let p3_list = ws
            .dispatch_builtin("msg.list", &[("pane".into(), p3)])
            .expect("msg.list p3");
        match (p2_list, p3_list) {
            (Outcome::Json(v2), Outcome::Json(v3)) => {
                assert_eq!(v2.as_array().unwrap().len(), 1);
                assert_eq!(v2[0]["topic"], "db:ready");
                // p3 only has the explicit cross-space message, not `db:ready`.
                let arr3 = v3.as_array().unwrap();
                assert_eq!(arr3.len(), 1);
                assert_eq!(arr3[0]["topic"], "handoff");
            }
            _ => panic!("expected json lists"),
        }
    }
}
