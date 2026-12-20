//! Non-blocking background daemon bridge for `sym-ui`.
//!
//! All Unix-socket I/O runs on a dedicated worker thread so typing, scrolling,
//! and split dragging never stall the GPUI render thread.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

use sym_protocol::{
    AgentSessionSummary, Client, RemoteFailure, Request, Response, SshTarget, TabId, Theme,
    WorkspaceSnapshot,
};

const IDLE_POLL: Duration = Duration::from_millis(24);
const SUB_HEALTH_POLL: Duration = Duration::from_millis(200);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(800);

/// One scrollback search hit returned by `pane.search`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub lines_from_bottom: usize,
    pub start_col: usize,
    pub end_col: usize,
}

/// Latest scrollback search response published by the daemon worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub pane: sym_protocol::PaneId,
    pub query: String,
    pub case_sensitive: bool,
    pub rows: usize,
    pub hits: Vec<SearchHit>,
}

/// Messages sent from the GPUI thread to the daemon worker.
#[derive(Debug)]
pub enum WorkerMsg {
    Invoke {
        command: String,
        args: Vec<(String, String)>,
    },
    SetViewportTab(Option<TabId>),
    RefreshThemes,
    RefreshAgentHistory {
        agent: String,
        limit: usize,
    },
    SearchPane {
        pane: sym_protocol::PaneId,
        query: String,
        case_sensitive: bool,
    },
    RefreshNow,
    /// Drop the current daemon/tunnel and resolve the target again.
    Reconnect,
}

/// Shared state produced by the daemon worker and read by `Shell`.
#[derive(Clone)]
pub struct DaemonState {
    pub seq: u64,
    pub connected: bool,
    pub snapshot: WorkspaceSnapshot,
    pub themes: Vec<String>,
    pub agent_history: Vec<AgentSessionSummary>,
    pub search_result: Option<SearchResult>,
    pub status: String,
    pub status_is_error: bool,
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            seq: 0,
            connected: false,
            snapshot: WorkspaceSnapshot::empty(Theme::default()),
            themes: vec!["symbiote-night".into(), "symbiote-day".into()],
            agent_history: Vec::new(),
            search_result: None,
            status: "connecting…".into(),
            status_is_error: false,
        }
    }
}

pub struct DaemonHandle {
    tx: Sender<WorkerMsg>,
    state: Arc<Mutex<DaemonState>>,
}

impl DaemonHandle {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(DaemonState::default()));
        let shared = Arc::clone(&state);
        std::thread::Builder::new()
            .name("sym-ui-daemon".to_string())
            .spawn(move || run_worker(rx, shared))
            .expect("spawn sym-ui daemon thread");
        Self { tx, state }
    }

    #[doc(hidden)]
    pub fn mock(snapshot: WorkspaceSnapshot) -> (Self, Receiver<WorkerMsg>) {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(DaemonState {
            seq: 1,
            connected: true,
            snapshot,
            themes: vec!["symbiote-night".into(), "symbiote-day".into()],
            agent_history: Vec::new(),
            search_result: None,
            status: "connected".into(),
            status_is_error: false,
        }));
        (Self { tx, state }, rx)
    }

    pub fn invoke(&self, command: &str, args: Vec<(String, String)>) {
        let _ = self.tx.send(WorkerMsg::Invoke {
            command: command.to_string(),
            args,
        });
    }

    pub fn set_viewport_tab(&self, tab: Option<TabId>) {
        let _ = self.tx.send(WorkerMsg::SetViewportTab(tab));
    }

    pub fn refresh_themes(&self) {
        let _ = self.tx.send(WorkerMsg::RefreshThemes);
    }

    pub fn refresh_agent_history(&self, agent: &str, limit: usize) {
        let _ = self.tx.send(WorkerMsg::RefreshAgentHistory {
            agent: agent.to_string(),
            limit,
        });
    }

    pub fn search_pane(&self, pane: sym_protocol::PaneId, query: String, case_sensitive: bool) {
        let _ = self.tx.send(WorkerMsg::SearchPane {
            pane,
            query,
            case_sensitive,
        });
    }

    /// Reconnect to the target selected by the current environment/config.
    ///
    /// Used after the user selects a different server in Settings; the worker
    /// drops any live tunnel and resolves the target from scratch.
    pub fn reconnect(&self) {
        let _ = self.tx.send(WorkerMsg::Reconnect);
    }

    #[doc(hidden)]
    pub fn set_mock_agent_history(&self, sessions: Vec<AgentSessionSummary>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.agent_history = sessions;
            guard.seq += 1;
        }
    }

    pub fn refresh_now(&self) {
        let _ = self.tx.send(WorkerMsg::RefreshNow);
    }

    pub fn read_if_newer(&self, seen_seq: u64) -> Option<DaemonState> {
        let guard = self.state.lock().ok()?;
        if guard.seq != seen_seq {
            Some(guard.clone())
        } else {
            None
        }
    }
}

fn publish(state: &Arc<Mutex<DaemonState>>, f: impl FnOnce(&mut DaemonState)) {
    if let Ok(mut guard) = state.lock() {
        f(&mut guard);
        guard.seq += 1;
    }
}

fn find_symd_binary() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        for dir in [exe.parent(), exe.parent().and_then(|p| p.parent())]
            .into_iter()
            .flatten()
        {
            let candidate = dir.join("symd");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from("symd")
}

/// The SSH host when the effective default target is a remote workspace.
///
/// This consults the saved endpoint as well as the environment (in the same
/// precedence order as `Client::connect_default`), so a saved remote endpoint
/// is never silently replaced by a daemon spawned on this machine. An explicit
/// local socket (`SYMBIOTE_SOCKET`, `sym remote local`) still resolves to
/// `None`, which keeps local-daemon usage working.
fn selected_remote_host() -> Option<String> {
    let socket_override = std::env::var_os("SYMBIOTE_SOCKET").is_some();
    let env_host = std::env::var("SYMBIOTE_SSH_HOST").ok();
    let saved = sym_protocol::configured_default_remote();
    resolve_remote_host(socket_override, env_host.as_deref(), &saved)
}

fn resolve_remote_host(
    socket_override: bool,
    env_host: Option<&str>,
    saved: &Result<Option<SshTarget>, io::Error>,
) -> Option<String> {
    if socket_override {
        return None;
    }
    if let Some(host) = env_host.filter(|host| !host.trim().is_empty()) {
        return Some(host.to_string());
    }
    match saved {
        Ok(Some(target)) => Some(target.host.clone()),
        Ok(None) => None,
        // A remote endpoint was selected but its config cannot be read; still
        // remote, so do not fall back to starting a local daemon.
        Err(_) => Some("the saved remote endpoint".to_string()),
    }
}

fn unreachable_remote(host: &str, err: &str) -> String {
    format!(
        "remote workspace on {host} is unreachable: {err}; run `sym remote status` to inspect the endpoint, or `sym remote local` to use this machine's daemon"
    )
}

/// The status line for a classified remote failure.
fn remote_failure_status(failure: &RemoteFailure) -> String {
    match failure {
        RemoteFailure::TunnelDropped { host, detail } => {
            format!("SSH tunnel to {host} dropped ({detail}); retrying…")
        }
        RemoteFailure::DaemonUnreachable { host, detail } => {
            format!("remote workspace on {host}: daemon error ({detail}); retrying…")
        }
    }
}

/// Build the status shown after a connection failure.
fn connection_status(host: Option<&str>, err: &io::Error) -> String {
    if let Some(failure) = sym_protocol::remote_failure(err) {
        return remote_failure_status(failure);
    }
    match host {
        Some(host) => unreachable_remote(host, &err.to_string()),
        None => format!("daemon disconnected: {err}"),
    }
}

fn daemon_log_stdio() -> (Stdio, Stdio) {
    let Some(dir) = sym_protocol::default_socket_path()
        .parent()
        .map(Path::to_path_buf)
    else {
        return (Stdio::null(), Stdio::null());
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return (Stdio::null(), Stdio::null());
    }
    let log_path = dir.join("symd.log");
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        Ok(file) => {
            let err_stdio = file
                .try_clone()
                .map(Stdio::from)
                .unwrap_or_else(|_| Stdio::null());
            (Stdio::from(file), err_stdio)
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    }
}

fn try_spawn_daemon() -> Result<(), String> {
    let bin = find_symd_binary();
    let (stdout, stderr) = daemon_log_stdio();
    Command::new(&bin)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch {}: {e}", bin.display()))
}

fn connect_and_hello() -> io::Result<(Client, Vec<String>)> {
    let mut client = Client::connect_default()?;
    let _ = client.hello("sym-ui");
    let themes = fetch_themes(&mut client);
    Ok((client, themes))
}

fn fetch_themes(client: &mut Client) -> Vec<String> {
    match client.call_bare("theme.list") {
        Ok(Response::Ok { output }) => output
            .lines()
            .map(|line| line.trim_start_matches('*').trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn fetch_agent_history(client: &mut Client, agent: &str, limit: usize) -> Vec<AgentSessionSummary> {
    let args = vec![
        ("agent".to_string(), agent.to_string()),
        ("limit".to_string(), limit.to_string()),
    ];
    match client.invoke("agent.history", args) {
        Ok(Response::Json { value }) => value
            .get("sessions")
            .and_then(|v| serde_json::from_value::<Vec<AgentSessionSummary>>(v.clone()).ok())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

struct Subscription {
    writer: Client,
    reader_thread: Option<std::thread::JoinHandle<()>>,
    alive: Arc<AtomicBool>,
    /// Why the push stream ended, when the error can be classified.
    failure: Arc<Mutex<Option<RemoteFailure>>>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // Finish publishing any in-flight snapshot before switching workspaces.
        let _ = self.writer.disconnect();
        if let Some(reader) = self.reader_thread.take() {
            let _ = reader.join();
        }
    }
}

fn open_subscription(
    socket: &Path,
    remote: bool,
    active_tab: Option<TabId>,
    state: Arc<Mutex<DaemonState>>,
) -> Option<Subscription> {
    let mut writer = if remote {
        Client::connect_default().ok()?
    } else {
        Client::connect(socket).ok()?
    };
    let _ = writer.set_read_timeout(Some(Duration::from_secs(2)));
    writer.send(&Request::Subscribe { active_tab }).ok()?;
    let initial = match writer.recv().ok()? {
        Response::Snapshot { snapshot } => snapshot,
        _ => return None,
    };
    let _ = writer.set_read_timeout(None);
    publish(&state, |s| {
        s.connected = true;
        s.snapshot = initial;
    });
    let mut reader = writer.try_clone().ok()?;
    let alive = Arc::new(AtomicBool::new(true));
    let alive_flag = Arc::clone(&alive);
    let failure: Arc<Mutex<Option<RemoteFailure>>> = Arc::new(Mutex::new(None));
    let failure_slot = Arc::clone(&failure);
    let reader_thread = std::thread::Builder::new()
        .name("sym-ui-push".to_string())
        .spawn(move || {
            loop {
                match reader.recv() {
                    Ok(Response::Snapshot { snapshot }) => {
                        publish(&state, |s| {
                            s.connected = true;
                            s.snapshot = snapshot;
                        });
                    }
                    Ok(Response::Error { message }) => {
                        publish(&state, |s| {
                            s.status = message;
                            s.status_is_error = true;
                        });
                    }
                    Ok(_) => {}
                    Err(err) => {
                        if let Ok(mut slot) = failure_slot.lock() {
                            *slot = sym_protocol::remote_failure(&err).cloned();
                        }
                        alive_flag.store(false, Ordering::Relaxed);
                        return;
                    }
                }
            }
        })
        .ok()?;
    Some(Subscription {
        writer,
        reader_thread: Some(reader_thread),
        alive,
        failure,
    })
}

fn run_worker(rx: Receiver<WorkerMsg>, state: Arc<Mutex<DaemonState>>) {
    let mut client: Option<Client> = None;
    let mut sub: Option<Subscription> = None;
    let mut active_tab: Option<TabId> = None;
    let mut last_rev: u64 = 0;
    let mut last_reconnect = Instant::now() - RECONNECT_INTERVAL;
    let mut spawned_once = false;

    loop {
        if let Some(active_sub) = &sub
            && !active_sub.alive.load(Ordering::Relaxed)
        {
            let failure = active_sub.failure.lock().ok().and_then(|slot| slot.clone());
            sub = None;
            client = None;
            last_rev = 0;
            let status = match failure {
                Some(failure) => remote_failure_status(&failure),
                None => match selected_remote_host() {
                    Some(host) => format!("remote workspace on {host} disconnected"),
                    None => "daemon disconnected".to_string(),
                },
            };
            publish(&state, |s| {
                s.connected = false;
                s.status = status;
                s.status_is_error = true;
            });
        }

        if client.is_none() && last_reconnect.elapsed() >= RECONNECT_INTERVAL {
            last_reconnect = Instant::now();
            let remote_host = selected_remote_host();
            let attempt = match connect_and_hello() {
                Ok(ok) => Ok(ok),
                // A selected remote workspace is never replaced by a daemon
                // spawned on this machine. A dropped tunnel and a daemon that
                // stopped answering are reported differently; `sym remote local`
                // or `SYMBIOTE_SOCKET` still switches back.
                Err(err) => match remote_host.as_deref() {
                    Some(host) => Err(connection_status(Some(host), &err)),
                    None if !spawned_once => {
                        spawned_once = true;
                        match try_spawn_daemon() {
                            Ok(()) => {
                                let mut connected = Err(err.to_string());
                                for _ in 0..15 {
                                    std::thread::sleep(Duration::from_millis(40));
                                    if let Ok(ok) = connect_and_hello() {
                                        connected = Ok(ok);
                                        break;
                                    }
                                }
                                connected
                            }
                            Err(spawn_err) => Err(spawn_err),
                        }
                    }
                    None => Err(connection_status(None, &err)),
                },
            };
            match attempt {
                Ok((c, themes)) => {
                    let socket = c.socket().to_path_buf();
                    let remote = Client::default_uses_ssh();
                    sub =
                        open_subscription(&socket, remote, active_tab.clone(), Arc::clone(&state));
                    client = Some(c);
                    spawned_once = false;
                    last_rev = 0;
                    publish(&state, |s| {
                        s.connected = true;
                        s.status_is_error = false;
                        if !themes.is_empty() {
                            s.themes = themes;
                        }
                        s.status = if let Some(host) = Client::default_remote_host() {
                            format!("connected to remote · {host}")
                        } else {
                            "connected".into()
                        };
                    });
                    if let Some(c) = client.as_mut() {
                        let history = fetch_agent_history(c, "all", 50);
                        if !history.is_empty() {
                            publish(&state, |s| s.agent_history = history);
                        }
                    }
                }
                Err(err) => {
                    sub = None;
                    publish(&state, |s| {
                        s.connected = false;
                        s.status = err;
                        s.status_is_error = true;
                    });
                }
            }
        }

        let mut force_poll = false;
        let wait = if sub.is_some() {
            SUB_HEALTH_POLL
        } else {
            IDLE_POLL
        };
        match rx.recv_timeout(wait) {
            Ok(first) => {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                for msg in batch {
                    match msg {
                        WorkerMsg::SetViewportTab(tab) => {
                            if active_tab != tab {
                                active_tab = tab.clone();
                                if let Some(active_sub) = sub.as_mut() {
                                    if active_sub
                                        .writer
                                        .send(&Request::SetSubscriptionTab { active_tab: tab })
                                        .is_err()
                                    {
                                        sub = None;
                                        last_rev = 0;
                                        force_poll = true;
                                    }
                                } else {
                                    // Force a fresh grid fetch for the newly focused tab.
                                    last_rev = 0;
                                    force_poll = true;
                                }
                            }
                        }
                        WorkerMsg::RefreshNow => {
                            if let Some(active_sub) = sub.as_mut() {
                                if active_sub
                                    .writer
                                    .send(&Request::SetSubscriptionTab {
                                        active_tab: active_tab.clone(),
                                    })
                                    .is_err()
                                {
                                    sub = None;
                                    last_rev = 0;
                                    force_poll = true;
                                }
                            } else {
                                force_poll = true;
                            }
                        }
                        WorkerMsg::Reconnect => {
                            sub = None;
                            client = None;
                            active_tab = None;
                            last_rev = 0;
                            spawned_once = false;
                            last_reconnect = Instant::now() - RECONNECT_INTERVAL;
                            publish(&state, |s| {
                                *s = DaemonState {
                                    seq: s.seq,
                                    status: "reconnecting…".into(),
                                    ..DaemonState::default()
                                };
                            });
                        }
                        WorkerMsg::RefreshThemes => {
                            if let Some(c) = client.as_mut() {
                                let themes = fetch_themes(c);
                                if !themes.is_empty() {
                                    publish(&state, |s| s.themes = themes);
                                }
                            }
                        }
                        WorkerMsg::RefreshAgentHistory { agent, limit } => {
                            if let Some(c) = client.as_mut() {
                                let history = fetch_agent_history(c, &agent, limit);
                                publish(&state, |s| s.agent_history = history);
                            }
                        }
                        WorkerMsg::SearchPane {
                            pane,
                            query,
                            case_sensitive,
                        } => {
                            if let Some(c) = client.as_mut() {
                                let args = vec![
                                    ("pane".to_string(), pane.0.clone()),
                                    ("query".to_string(), query.clone()),
                                    (
                                        "case_sensitive".to_string(),
                                        if case_sensitive { "true" } else { "false" }.to_string(),
                                    ),
                                ];
                                if let Ok(Response::Json { value }) = c.invoke("pane.search", args) {
                                    let rows = value
                                        .get("rows")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(24)
                                        as usize;
                                    let hits = value
                                        .get("matches")
                                        .and_then(|v| v.as_array())
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|item| {
                                                    Some(SearchHit {
                                                        lines_from_bottom: item
                                                            .get("lines_from_bottom")?
                                                            .as_u64()?
                                                            as usize,
                                                        start_col: item
                                                            .get("start_col")?
                                                            .as_u64()?
                                                            as usize,
                                                        end_col: item
                                                            .get("end_col")?
                                                            .as_u64()?
                                                            as usize,
                                                    })
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    publish(&state, |s| {
                                        s.search_result = Some(SearchResult {
                                            pane,
                                            query,
                                            case_sensitive,
                                            rows,
                                            hits,
                                        });
                                    });
                                }
                            }
                        }
                        WorkerMsg::Invoke { command, args } => {
                            let Some(c) = client.as_mut() else {
                                publish(&state, |s| {
                                    s.status = "no daemon: start it with `symd`".into();
                                    s.status_is_error = true;
                                });
                                continue;
                            };
                            match c.invoke(&command, args) {
                                Ok(Response::Ok { output }) => {
                                    let trimmed = output.trim();
                                    let msg = trimmed.to_string();
                                    publish(&state, |s| {
                                        s.status_is_error = false;
                                        if !msg.is_empty()
                                            && !command.starts_with("pane.send")
                                            && command != "pane.scroll"
                                        {
                                            s.status = msg;
                                        }
                                    });
                                    if sub.is_none() {
                                        force_poll = true;
                                    }
                                }
                                Ok(Response::Error { message }) => {
                                    publish(&state, |s| {
                                        s.status = message;
                                        s.status_is_error = true;
                                    });
                                }
                                Ok(_) => {
                                    if sub.is_none() {
                                        force_poll = true;
                                    }
                                }
                                Err(err) if err.kind() == io::ErrorKind::InvalidInput => {
                                    publish(&state, |s| {
                                        s.status = err.to_string();
                                        s.status_is_error = true;
                                    });
                                }
                                Err(err) => {
                                    let status =
                                        connection_status(selected_remote_host().as_deref(), &err);
                                    client = None;
                                    sub = None;
                                    last_rev = 0;
                                    publish(&state, |s| {
                                        s.connected = false;
                                        s.status = status;
                                        s.status_is_error = true;
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }

        if sub.is_none()
            && let Some(c) = client.as_mut()
        {
            let req_rev = if force_poll { 0 } else { last_rev };
            match c.viewport_snapshot(req_rev, active_tab.clone()) {
                Ok(Response::Unchanged { .. }) => {}
                Ok(Response::Snapshot { snapshot }) => {
                    if snapshot.revision != last_rev || force_poll {
                        last_rev = snapshot.revision;
                        publish(&state, |s| {
                            s.connected = true;
                            s.snapshot = snapshot;
                        });
                    }
                }
                Ok(Response::Error { message }) => {
                    publish(&state, |s| {
                        s.status = message;
                        s.status_is_error = true;
                    });
                }
                Ok(_) => {}
                Err(err) => {
                    let status = connection_status(selected_remote_host().as_deref(), &err);
                    client = None;
                    sub = None;
                    last_rev = 0;
                    publish(&state, |s| {
                        s.connected = false;
                        s.status = status;
                        s.status_is_error = true;
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use sym_protocol::{read_frame, write_frame};

    fn target(host: &str) -> SshTarget {
        SshTarget {
            host: host.to_string(),
            remote_socket: PathBuf::from("/home/me/.symbiote/symd.sock"),
            port: None,
            identity_file: None,
            ssh_config: None,
        }
    }

    #[test]
    fn reconnect_sends_a_worker_message() {
        let snapshot = WorkspaceSnapshot::empty(Theme::default());
        let (handle, rx) = DaemonHandle::mock(snapshot);
        handle.reconnect();
        assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Reconnect)));
    }

    #[test]
    fn saved_remote_endpoint_blocks_local_daemon_spawn() {
        // The saved endpoint selects a remote workspace even when no SSH env
        // vars are set, so the UI must not fall back to a local daemon.
        let saved: Result<Option<SshTarget>, io::Error> = Ok(Some(target("build.example.com")));
        assert_eq!(
            resolve_remote_host(false, None, &saved).as_deref(),
            Some("build.example.com")
        );
    }

    #[test]
    fn explicit_local_socket_and_local_default_still_use_local_daemon() {
        let saved: Result<Option<SshTarget>, io::Error> = Ok(Some(target("build.example.com")));
        assert_eq!(resolve_remote_host(true, None, &saved), None);

        let none: Result<Option<SshTarget>, io::Error> = Ok(None);
        assert_eq!(resolve_remote_host(false, None, &none), None);
        assert_eq!(resolve_remote_host(false, Some("   "), &none), None);
    }

    #[test]
    fn ssh_environment_host_beats_saved_endpoint() {
        let saved: Result<Option<SshTarget>, io::Error> = Ok(Some(target("saved.example.com")));
        assert_eq!(
            resolve_remote_host(false, Some("env.example.com"), &saved).as_deref(),
            Some("env.example.com")
        );
    }

    #[test]
    fn unreadable_saved_endpoint_is_treated_as_remote() {
        let saved: Result<Option<SshTarget>, io::Error> =
            Err(io::Error::new(io::ErrorKind::InvalidData, "bad config"));
        assert!(resolve_remote_host(false, None, &saved).is_some());
    }

    #[test]
    fn unreachable_remote_reports_host_and_how_to_switch_back() {
        let message = unreachable_remote("build.example.com", "ssh exited 255");
        assert!(message.contains("build.example.com"));
        assert!(message.contains("unreachable"));
        assert!(message.contains("sym remote local"));
    }

    #[test]
    fn a_dropped_tunnel_and_a_dead_daemon_get_different_statuses() {
        let dropped = io::Error::new(
            io::ErrorKind::ConnectionAborted,
            RemoteFailure::TunnelDropped {
                host: "build.example.com".into(),
                detail: "OpenSSH exited with exit status 255".into(),
            },
        );
        let status = connection_status(Some("build.example.com"), &dropped);
        assert!(status.contains("SSH tunnel"), "{status}");
        assert!(status.contains("retrying"), "{status}");

        let dead = io::Error::new(
            io::ErrorKind::UnexpectedEof,
            RemoteFailure::DaemonUnreachable {
                host: "build.example.com".into(),
                detail: "the daemon closed the socket".into(),
            },
        );
        let status = connection_status(Some("build.example.com"), &dead);
        assert!(status.contains("daemon error"), "{status}");
        assert!(!status.contains("tunnel"), "{status}");
    }

    #[test]
    fn open_subscription_falls_back_cleanly_on_error_response() {
        let dir = std::env::temp_dir().join(format!("sym-ui-sub-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sock = dir.join("s.sock");
        let listener = UnixListener::bind(&sock).expect("bind");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = read_frame(&mut stream);
            let payload = serde_json::to_vec(&Response::Error {
                message: "unknown request".into(),
            })
            .expect("json");
            let _ = write_frame(&mut stream, &payload);
        });
        let state = Arc::new(Mutex::new(DaemonState::default()));
        assert!(open_subscription(&sock, false, None, Arc::clone(&state)).is_none());
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_subscription_publishes_pushed_snapshots_immediately() {
        let dir = std::env::temp_dir().join(format!("sym-ui-sub-push-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sock = dir.join("s.sock");
        let listener = UnixListener::bind(&sock).expect("bind");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let first_req = read_frame(&mut stream).expect("read").expect("frame");
            let req: Request = serde_json::from_slice(&first_req).expect("req");
            assert!(matches!(req, Request::Subscribe { active_tab: None }));

            let mut snap1 = WorkspaceSnapshot::empty(Theme::default());
            snap1.revision = 1;
            write_frame(
                &mut stream,
                &serde_json::to_vec(&Response::Snapshot { snapshot: snap1 }).expect("json"),
            )
            .expect("write1");

            let mut snap2 = WorkspaceSnapshot::empty(Theme::default());
            snap2.revision = 2;
            write_frame(
                &mut stream,
                &serde_json::to_vec(&Response::Snapshot { snapshot: snap2 }).expect("json"),
            )
            .expect("write2");

            let second_req = read_frame(&mut stream).expect("read2").expect("frame2");
            let req2: Request = serde_json::from_slice(&second_req).expect("req2");
            assert_eq!(
                req2,
                Request::SetSubscriptionTab {
                    active_tab: Some(TabId("tab-9".into()))
                }
            );
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            assert!(
                read_frame(&mut stream)
                    .expect("unsubscribe by closing the stream")
                    .is_none()
            );
        });

        let state = Arc::new(Mutex::new(DaemonState::default()));
        let mut sub =
            open_subscription(&sock, false, None, Arc::clone(&state)).expect("subscribed");
        sub.writer
            .send(&Request::SetSubscriptionTab {
                active_tab: Some(TabId("tab-9".into())),
            })
            .expect("send tab");

        let deadline = Instant::now() + Duration::from_secs(2);
        while state.lock().expect("lock").snapshot.revision < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.lock().expect("lock").snapshot.revision, 2);

        drop(sub);
        handle.join().expect("subscription server");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
