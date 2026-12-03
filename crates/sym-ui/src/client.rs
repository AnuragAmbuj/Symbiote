//! Non-blocking background daemon bridge for `sym-ui`.
//!
//! All Unix-socket I/O runs on a dedicated worker thread so typing, scrolling,
//! and split dragging never stall the GPUI render thread.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

use sym_protocol::{Client, Request, Response, TabId, Theme, WorkspaceSnapshot};

const IDLE_POLL: Duration = Duration::from_millis(24);
const SUB_HEALTH_POLL: Duration = Duration::from_millis(200);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(800);

/// Messages sent from the GPUI thread to the daemon worker.
pub enum WorkerMsg {
    Invoke {
        command: String,
        args: Vec<(String, String)>,
    },
    SetViewportTab(Option<TabId>),
    RefreshThemes,
    RefreshNow,
}

/// Shared state produced by the daemon worker and read by `Shell`.
#[derive(Clone)]
pub struct DaemonState {
    pub seq: u64,
    pub connected: bool,
    pub snapshot: WorkspaceSnapshot,
    pub themes: Vec<String>,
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

fn try_spawn_daemon() -> Result<(), String> {
    let bin = find_symd_binary();
    Command::new(&bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch {}: {e}", bin.display()))
}

fn connect_and_hello() -> Result<(Client, Vec<String>), String> {
    let mut client = Client::connect_default().map_err(|e| e.to_string())?;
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

struct Subscription {
    writer: Client,
    alive: Arc<AtomicBool>,
}

fn open_subscription(
    socket: &Path,
    active_tab: Option<TabId>,
    state: Arc<Mutex<DaemonState>>,
) -> Option<Subscription> {
    let mut writer = Client::connect(socket).ok()?;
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
    let _ = std::thread::Builder::new()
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
                    Err(_) => {
                        alive_flag.store(false, Ordering::Relaxed);
                        return;
                    }
                }
            }
        });
    Some(Subscription { writer, alive })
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
            sub = None;
            client = None;
            last_rev = 0;
            publish(&state, |s| {
                s.connected = false;
                s.status = "daemon disconnected".into();
                s.status_is_error = true;
            });
        }

        if client.is_none() && last_reconnect.elapsed() >= RECONNECT_INTERVAL {
            last_reconnect = Instant::now();
            let first_try = connect_and_hello();
            let attempt = match first_try {
                Ok(ok) => Ok(ok),
                Err(_) if !spawned_once => {
                    spawned_once = true;
                    match try_spawn_daemon() {
                        Ok(()) => {
                            let mut connected = Err("starting symd daemon…".to_string());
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
                Err(err) => Err(err),
            };
            match attempt {
                Ok((c, themes)) => {
                    sub = open_subscription(c.socket(), active_tab.clone(), Arc::clone(&state));
                    client = Some(c);
                    spawned_once = false;
                    last_rev = 0;
                    publish(&state, |s| {
                        s.connected = true;
                        s.status_is_error = false;
                        if !themes.is_empty() {
                            s.themes = themes;
                        }
                        s.status = "connected".into();
                    });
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
                        WorkerMsg::RefreshThemes => {
                            if let Some(c) = client.as_mut() {
                                let themes = fetch_themes(c);
                                if !themes.is_empty() {
                                    publish(&state, |s| s.themes = themes);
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
                                        if !msg.is_empty() && !command.starts_with("pane.send") {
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
                                Err(err) => {
                                    client = None;
                                    sub = None;
                                    last_rev = 0;
                                    publish(&state, |s| {
                                        s.connected = false;
                                        s.status = format!("daemon disconnected: {err}");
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
                    client = None;
                    sub = None;
                    last_rev = 0;
                    publish(&state, |s| {
                        s.connected = false;
                        s.status = format!("daemon disconnected: {err}");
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
        assert!(open_subscription(&sock, None, Arc::clone(&state)).is_none());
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
        });

        let state = Arc::new(Mutex::new(DaemonState::default()));
        let mut sub = open_subscription(&sock, None, Arc::clone(&state)).expect("subscribed");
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
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
