//! Exercise the real SystemHost/SystemSpawner path against a private daemon.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sym_protocol::{Client, PaneId, Request, Response, Theme, WorkspaceSnapshot};
use symd::model::{Host, SpawnedPane, SystemHost, Workspace};
use symd::pty::SpawnSpec;
use symd::server;

static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct ScriptHost;

impl Host for ScriptHost {
    fn spawn(&self, spec: &SpawnSpec) -> Result<SpawnedPane, String> {
        let mut spec = spec.clone();
        spec.program = Some("/bin/sh".into());
        spec.args = vec![
            "-c".into(),
            "printf 'REAL_PTY_OUTPUT_MARKER\\n'; stty size; IFS= read -r _; stty size; IFS= read -r _"
                .into(),
        ];
        SystemHost.spawn(&spec)
    }
}

struct RealPtyDaemon {
    dir: PathBuf,
    socket: PathBuf,
    pane: PaneId,
    server: Option<JoinHandle<()>>,
}

impl RealPtyDaemon {
    fn start() -> Self {
        let sequence = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sym-real-pty-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create isolated real-pty test directory");
        let socket = dir.join("symd.sock");
        let state_file = dir.join("state.json");
        let listener = UnixListener::bind(&socket).expect("bind the test daemon socket");
        let (events, inbox) = std::sync::mpsc::channel();
        let workspace = Workspace::new(
            Arc::new(ScriptHost),
            events.clone(),
            Theme::default(),
            socket.clone(),
        )
        .with_default_space();
        let daemon_socket = socket.clone();
        let server = std::thread::spawn(move || {
            server::run_workspace_with_state_path(
                listener,
                workspace,
                inbox,
                events,
                daemon_socket,
                state_file,
            )
            .expect("run the real-pty test daemon");
        });

        let mut client = Client::connect(&socket).expect("connect to the test daemon");
        let snapshot = snapshot(&mut client);
        let Some(pane) = snapshot.focused_pane else {
            let _ = client.call(&Request::Shutdown);
            let _ = server.join();
            let _ = std::fs::remove_dir_all(&dir);
            panic!("SystemSpawner should create the test shell");
        };
        Self {
            dir,
            socket,
            pane,
            server: Some(server),
        }
    }

    fn client(&self) -> Client {
        Client::connect(&self.socket).expect("connect to the test daemon")
    }
}

impl Drop for RealPtyDaemon {
    fn drop(&mut self) {
        if let Ok(mut client) = Client::connect(&self.socket) {
            let _ = client.invoke("pane.close", [("pane".to_string(), self.pane.0.clone())]);
            let _ = client.call(&Request::Shutdown);
        }
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn invoke(client: &mut Client, command: &str, args: &[(&str, &str)]) -> Response {
    client
        .invoke(
            command,
            args.iter()
                .map(|(key, value)| (key.to_string(), value.to_string())),
        )
        .unwrap_or_else(|err| panic!("invoke {command}: {err}"))
}

fn ok_text(client: &mut Client, command: &str, args: &[(&str, &str)]) -> String {
    match invoke(client, command, args) {
        Response::Ok { output } => output,
        other => panic!("{command} answered {other:?}"),
    }
}

fn snapshot(client: &mut Client) -> WorkspaceSnapshot {
    match client.snapshot().expect("read daemon snapshot") {
        Response::Snapshot { snapshot } => snapshot,
        other => panic!("snapshot answered {other:?}"),
    }
}

fn wait_for_output(client: &mut Client, pane: &PaneId, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = ok_text(client, "pane.dump", &[("pane", pane.0.as_str())]);
        if text.contains(expected) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "PTY output {expected:?} did not arrive; pane contains {text:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn system_pty_delivers_output_resize_and_exit_through_the_daemon() {
    let daemon = RealPtyDaemon::start();
    let mut client = daemon.client();

    let initial_text = wait_for_output(&mut client, &daemon.pane, "30 100");
    assert!(
        initial_text.contains("REAL_PTY_OUTPUT_MARKER"),
        "child output should reach the terminal grid: {initial_text:?}"
    );
    let initial_snapshot = snapshot(&mut client);
    let initial = initial_snapshot
        .find_pane(&daemon.pane)
        .expect("live test pane");
    assert_eq!((initial.2.cols, initial.2.rows), (100, 30));

    ok_text(
        &mut client,
        "pane.resize",
        &[
            ("pane", daemon.pane.0.as_str()),
            ("cols", "80"),
            ("rows", "24"),
        ],
    );
    let resized_snapshot = snapshot(&mut client);
    let resized = resized_snapshot
        .find_pane(&daemon.pane)
        .expect("resized test pane");
    assert_eq!((resized.2.cols, resized.2.rows), (80, 24));

    ok_text(
        &mut client,
        "pane.send",
        &[("pane", daemon.pane.0.as_str()), ("text", "resized\n")],
    );
    let resized_text = wait_for_output(&mut client, &daemon.pane, "24 80");
    assert!(
        resized_text.contains("REAL_PTY_OUTPUT_MARKER"),
        "the original child output should remain in scrollback: {resized_text:?}"
    );

    ok_text(
        &mut client,
        "pane.send",
        &[("pane", daemon.pane.0.as_str()), ("text", "exit\n")],
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let exited = snapshot(&mut client);
        if exited.find_pane(&daemon.pane).is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not remove the pane after its PTY child exited"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
