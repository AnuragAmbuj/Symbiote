//! A whole session against a live daemon, over a real Unix socket.
//!
//! This host cannot allocate a pty (`openpty` returns "out of pty devices"), so
//! the panes here come from a fake host that hands the daemon a pipe instead of a
//! shell. Everything above the pty boundary is real: the socket, the framing, the
//! request loop, the workspace model, the grid that `pane.dump` reads back.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sym_protocol::{Client, Request, Response, Theme, WorkspaceSnapshot};

use symd::model::{Host, SpawnedPane, Workspace};
use symd::pty::SpawnSpec;
use symd::server;

/// One pane as the test sees it: the ends the daemon does not own.
struct FakePane {
    /// Test-side end of the daemon's *output* stream: bytes written here appear in
    /// the pane's grid, exactly like a program printing.
    screen: PipeWriter,
    /// Test-side end of the daemon's *input* stream: bytes an agent or a person
    /// types into the pane land here.
    typed: PipeReader,
}

/// Hands out pipes where a real host would fork a shell.
#[derive(Clone, Default)]
struct FakeHost {
    panes: Arc<Mutex<Vec<FakePane>>>,
}

impl Host for FakeHost {
    fn spawn(&self, _spec: &SpawnSpec) -> Result<SpawnedPane, String> {
        let (screen_read, screen) = std::io::pipe().map_err(|err| err.to_string())?;
        let (typed, typed_write) = std::io::pipe().map_err(|err| err.to_string())?;
        self.panes
            .lock()
            .expect("fake host mutex")
            .push(FakePane { screen, typed });
        Ok(SpawnedPane {
            reader: Some(Box::new(screen_read)),
            writer: Some(Box::new(typed_write)),
            killer: None,
            resize: None,
            pid: Some(std::process::id()),
        })
    }
}

impl FakeHost {
    fn len(&self) -> usize {
        self.panes.lock().expect("fake host mutex").len()
    }

    /// Bytes the daemon wrote into pane `index`.
    fn typed(&self, index: usize) -> Vec<u8> {
        let mut guard = self.panes.lock().expect("fake host mutex");
        let mut buffer = [0u8; 4096];
        let read = guard[index].typed.read(&mut buffer).unwrap_or(0);
        buffer[..read].to_vec()
    }

    /// Print `bytes` from the program running in pane `index`.
    fn print(&self, index: usize, bytes: &[u8]) {
        let mut guard = self.panes.lock().expect("fake host mutex");
        guard[index]
            .screen
            .write_all(bytes)
            .expect("write the fake screen");
        guard[index].screen.flush().expect("flush the fake screen");
    }
}

/// A daemon listening on a private socket, and the host behind it.
struct Sandbox {
    socket: PathBuf,
    host: FakeHost,
}

impl Sandbox {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sym-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let socket = dir.join("s.sock");
        // `Client::connect` needs the socket to exist; bind here so the test can
        // report the path before the event loop starts.
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        let host = FakeHost::default();
        let (events, inbox) = std::sync::mpsc::channel();
        let workspace = Workspace::new(
            Arc::new(host.clone()),
            events.clone(),
            Theme::default(),
            socket.clone(),
        )
        .with_default_space();
        let reply = events.clone();
        let listening = socket.clone();
        std::thread::spawn(move || {
            server::run_workspace(listener, workspace, inbox, reply, listening)
                .expect("daemon loop");
        });
        Sandbox { socket, host }
    }

    fn client(&self) -> Client {
        Client::connect(&self.socket).expect("connect to the daemon")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.socket.parent().unwrap_or(Path::new("/tmp")));
    }
}

fn ok_text(client: &mut Client, command: &str, args: &[(&str, &str)]) -> String {
    let response = client
        .invoke(
            command,
            args.iter()
                .map(|(key, value)| (key.to_string(), value.to_string())),
        )
        .expect("send the request");
    match response {
        Response::Ok { output } => output,
        other => panic!("{command} answered {other:?}"),
    }
}

fn snapshot(client: &mut Client) -> WorkspaceSnapshot {
    match client.snapshot().expect("snapshot") {
        Response::Snapshot { snapshot } => snapshot,
        other => panic!("snapshot answered {other:?}"),
    }
}

/// Poll a pane's text until it contains `needle`: output reaches the grid on the
/// daemon's own thread, so the test waits for the effect rather than guessing.
fn wait_for(client: &mut Client, pane: &str, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = ok_text(client, "pane.dump", &[("pane", pane)]);
        if text.contains(needle) {
            return text;
        }
        if Instant::now() > deadline {
            panic!("{pane} never showed {needle:?}; it holds {text:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_session_creates_splits_types_and_reads_back() {
    let sandbox = Sandbox::start("session");
    let mut client = sandbox.client();

    // Handshake: the daemon identifies itself and the protocol it speaks.
    match client.hello("session-test").expect("hello") {
        Response::Welcome {
            version,
            socket,
            pid,
        } => {
            assert_eq!(version, "manifest/v1", "protocol version");
            assert_eq!(PathBuf::from(socket), sandbox.socket, "socket echoed back");
            assert_eq!(pid, std::process::id(), "daemon pid");
        }
        other => panic!("hello answered {other:?}"),
    }

    // The daemon starts with one space holding one shell, like a fresh terminal.
    let first = snapshot(&mut client);
    assert_eq!(first.spaces.len(), 1, "one space at start");
    assert_eq!(first.spaces[0].tabs.len(), 1, "one tab at start");
    let first_pane = first.focused_pane.clone().expect("a focused pane").0;
    assert_eq!(sandbox.host.len(), 1, "one child spawned");

    // A program prints; the grid holds it, revision advances, and `pane.dump` reads it back.
    let before_print = snapshot(&mut client);
    sandbox.host.print(0, b"$ ls -1\r\nalpha\r\nbeta\r\n");
    let text = wait_for(&mut client, &first_pane, "beta");
    assert!(text.contains("alpha"), "{text:?}");
    assert!(text.starts_with("$ ls -1"), "{text:?}");
    let after_print = snapshot(&mut client);
    assert!(
        after_print.revision > before_print.revision,
        "pty output must bump snapshot revision ({} -> {})",
        before_print.revision,
        after_print.revision
    );

    // Typing goes to the child, byte for byte.
    ok_text(
        &mut client,
        "pane.send",
        &[("pane", &first_pane), ("text", "echo hi\n")],
    );
    assert_eq!(sandbox.host.typed(0), b"echo hi\n");

    // Named keys are translated the way a terminal expects.
    ok_text(
        &mut client,
        "pane.send_keys",
        &[("pane", &first_pane), ("keys", "enter ctrl-c")],
    );
    assert_eq!(sandbox.host.typed(0), b"\r\x03");

    // Splitting adds a pane to the same tab and starts a child for it.
    ok_text(
        &mut client,
        "pane.split",
        &[("pane", &first_pane), ("dir", "down")],
    );
    assert_eq!(sandbox.host.len(), 2, "a second child was spawned");
    let after_split = snapshot(&mut client);
    let tab = &after_split.spaces[0].tabs[0];
    assert_eq!(tab.panes.len(), 2, "both panes in one tab");
    let second = after_split
        .focused_pane
        .clone()
        .expect("split pane focused")
        .0;
    assert_ne!(second, first_pane, "the new pane takes focus");

    // The two panes are independent: what one prints does not appear in the other.
    sandbox.host.print(1, b"only the second pane\r\n");
    let second_text = wait_for(&mut client, &second, "only the second");
    assert!(!second_text.contains("alpha"), "{second_text:?}");
    let first_text = ok_text(&mut client, "pane.dump", &[("pane", &first_pane)]);
    assert!(!first_text.contains("only the second"), "{first_text:?}");

    // Agent state is a first-class field, readable from the snapshot.
    ok_text(
        &mut client,
        "agent.status",
        &[("pane", &second), ("state", "needs-input")],
    );
    let labelled = snapshot(&mut client);
    let pane = labelled
        .find_pane(&sym_protocol::PaneId(second.clone()))
        .expect("pane");
    assert_eq!(pane.2.agent, sym_protocol::AgentState::NeedsInput);
    assert_eq!(labelled.needing_input(), 1, "one pane wants a person");

    // Scrolling is bounded by the scrollback, never unbounded state.
    ok_text(
        &mut client,
        "pane.scroll",
        &[("pane", &second), ("lines", "5")],
    );
    ok_text(
        &mut client,
        "pane.scroll",
        &[("pane", &second), ("lines", "-5")],
    );

    // A second space leaves the first one intact.
    ok_text(&mut client, "space.new", &[("name", "agents")]);
    let two_spaces = snapshot(&mut client);
    assert_eq!(two_spaces.spaces.len(), 2);
    assert_eq!(
        two_spaces.spaces[0].tabs[0].panes.len(),
        2,
        "space one kept its panes"
    );
    assert_eq!(two_spaces.spaces[1].name, "agents");

    // `list` renders the whole workspace as text for a human.
    let listing = ok_text(&mut client, "list", &[]);
    assert!(listing.contains("agents"), "{listing}");
    assert!(listing.contains("main"), "{listing}");
}

#[test]
fn bad_input_is_refused_and_changes_nothing() {
    let sandbox = Sandbox::start("errors");
    let mut client = sandbox.client();
    let before = snapshot(&mut client);

    let missing = client
        .invoke("pane.dump", [("pane".to_string(), "pane-404".to_string())])
        .expect("send");
    match missing {
        Response::Error { message } => assert!(message.contains("no pane"), "{message}"),
        other => panic!("an unknown pane answered {other:?}"),
    }

    // An unknown command is refused by the client before it reaches the socket.
    let unknown = client.invoke("pane.teleport", Vec::<(String, String)>::new());
    assert!(unknown.is_err(), "an unknown command must not be sent");

    // An enum argument outside its set is refused the same way.
    let bad_state = client.invoke(
        "agent.status",
        [
            ("pane".to_string(), before.focused_pane.clone().unwrap().0),
            ("state".to_string(), "sleeping".to_string()),
        ],
    );
    assert!(bad_state.is_err(), "an invalid state must not be sent");

    // Closing the last space is allowed, but closing one that does not exist is not.
    let no_space = client
        .invoke(
            "space.close",
            [("space".to_string(), "space-999".to_string())],
        )
        .expect("send");
    assert!(matches!(no_space, Response::Error { .. }), "{no_space:?}");

    let after = snapshot(&mut client);
    assert_eq!(
        after.revision, before.revision,
        "a refused command bumps nothing"
    );
    assert_eq!(after.spaces.len(), before.spaces.len());
    assert_eq!(after.pane_count(), before.pane_count());
}

#[test]
fn the_manifest_reaches_clients_and_shutdown_removes_the_socket() {
    let sandbox = Sandbox::start("manifest");
    let mut client = sandbox.client();

    let manifest = client.call_bare("commands").expect("commands");
    let Response::Json { value } = manifest else {
        panic!("commands answered {manifest:?}");
    };
    assert_eq!(value["version"], "manifest/v1");
    let commands = value["commands"].as_array().expect("a command list");
    assert!(
        commands
            .iter()
            .any(|command| command["name"] == "pane.dump")
    );
    assert!(
        commands
            .iter()
            .any(|command| command["name"] == "theme.set")
    );

    // A theme switch through the public surface is visible in the next snapshot.
    let names = ok_text(&mut client, "theme.list", &[]);
    assert!(names.contains("symbiote-night"), "{names}");
    assert!(names.contains("tokyo-night"), "{names}");
    assert!(names.contains("catppuccin-mocha"), "{names}");

    let socket = sandbox.socket.clone();
    assert!(
        socket.exists(),
        "the socket file exists while the daemon runs"
    );
    match client.call(&Request::Shutdown).expect("shutdown") {
        Response::Ok { .. } => {}
        other => panic!("shutdown answered {other:?}"),
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!socket.exists(), "the socket file is gone after shutdown");
}

#[test]
fn tab_groups_multiplexing_and_viewport_snapshots_work() {
    let sandbox = Sandbox::start("multiplex");
    let mut client = sandbox.client();
    let initial = snapshot(&mut client);
    let space_id = initial.spaces[0].id.0.clone();
    let tab1 = initial.spaces[0].tabs[0].id.0.clone();
    let pane1 = initial.focused_pane.clone().expect("pane").0;

    // Create a second tab, rename both, and organize them into a tab group.
    let tab2_out = ok_text(&mut client, "tab.new", &[("space", &space_id)]);
    let tab2 = tab2_out
        .strip_prefix("created ")
        .expect("tab id")
        .to_string();
    ok_text(
        &mut client,
        "tab.rename",
        &[("tab", &tab1), ("title", "api")],
    );
    ok_text(
        &mut client,
        "tab.rename",
        &[("tab", &tab2), ("title", "web")],
    );

    let grp_out = ok_text(
        &mut client,
        "tab_group.new",
        &[("name", "backend"), ("color", "violet"), ("tab", &tab1)],
    );
    let group_id = grp_out
        .strip_prefix("created ")
        .expect("group id")
        .to_string();
    ok_text(
        &mut client,
        "tab_group.add",
        &[("group", &group_id), ("tab", &tab2)],
    );
    ok_text(
        &mut client,
        "tab_group.collapse",
        &[("group", &group_id), ("collapsed", "true")],
    );

    // Split, resize split, zoom, swap, and batch layout resize on tab2.
    let split_out = ok_text(&mut client, "pane.split", &[("pane", ""), ("dir", "right")]);
    let pane3 = split_out
        .strip_prefix("split into ")
        .expect("pane id")
        .to_string();
    let pane2 = {
        let snap = snapshot(&mut client);
        snap.spaces[0].tabs[1].layout.panes()[0].0.clone()
    };
    ok_text(
        &mut client,
        "pane.resize_split",
        &[("pane", &pane2), ("percent", "65")],
    );
    ok_text(
        &mut client,
        "pane.swap",
        &[("pane", &pane2), ("other", &pane3)],
    );
    ok_text(&mut client, "pane.zoom", &[("pane", &pane3)]);
    ok_text(
        &mut client,
        "tab.layout_resize",
        &[("sizes", &format!("{pane2}:80x24,{pane3}:40x24"))],
    );

    let snap = snapshot(&mut client);
    assert_eq!(snap.spaces[0].groups.len(), 1);
    assert!(snap.spaces[0].groups[0].collapsed);
    assert_eq!(snap.spaces[0].groups[0].color, "violet");
    assert_eq!(
        snap.spaces[0].tabs[0].group.as_ref().map(|g| g.0.as_str()),
        Some(group_id.as_str())
    );
    assert_eq!(
        snap.spaces[0].tabs[1].zoomed.as_ref().map(|p| p.0.as_str()),
        Some(pane3.as_str())
    );
    assert_eq!(snap.spaces[0].tabs[1].layout.panes()[0].0, pane3);

    // ViewportSnapshot sends `Unchanged` when revision matches, and skips cells on background tabs.
    let vp = match client
        .viewport_snapshot(0, Some(sym_protocol::TabId(tab2.clone())))
        .expect("vp")
    {
        Response::Snapshot { snapshot } => snapshot,
        other => panic!("unexpected {other:?}"),
    };
    assert!(
        vp.spaces[0].tabs[0].panes[0].cells.is_empty(),
        "background tab omits cells"
    );
    assert!(
        !vp.spaces[0].tabs[1].panes[0].cells.is_empty(),
        "active tab keeps cells"
    );
    let unchanged = client
        .viewport_snapshot(vp.revision, Some(sym_protocol::TabId(tab2)))
        .expect("unchanged");
    assert!(
        matches!(unchanged, Response::Unchanged { .. }),
        "{unchanged:?}"
    );
    let _ = pane1;
}

#[test]
fn push_subscriptions_stream_initial_pty_updates_and_tab_switches() {
    let sandbox = Sandbox::start("push-sub");
    let mut cmd = sandbox.client();
    let initial = snapshot(&mut cmd);
    let space_id = initial.spaces[0].id.0.clone();
    let tab1 = initial.spaces[0].tabs[0].id.clone();
    let tab2_out = ok_text(&mut cmd, "tab.new", &[("space", &space_id)]);
    let tab2 = sym_protocol::TabId(tab2_out.strip_prefix("created ").expect("tab2").to_string());

    let mut sub = sandbox.client();
    sub.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    sub.send(&Request::Subscribe {
        active_tab: Some(tab1.clone()),
    })
    .expect("subscribe");

    let first_push = match sub.recv().expect("initial push") {
        Response::Snapshot { snapshot } => snapshot,
        other => panic!("expected Snapshot, got {other:?}"),
    };
    assert!(
        !first_push.spaces[0].tabs[0].panes[0].cells.is_empty(),
        "tab1 cells included"
    );
    assert!(
        first_push.spaces[0].tabs[1].panes[0].cells.is_empty(),
        "background tab2 omits cells"
    );

    // PTY output triggers an immediate pushed Snapshot without polling.
    sandbox.host.print(0, b"pushed-line\r\n");
    let pushed = loop {
        match sub.recv().expect("pushed snapshot") {
            Response::Snapshot { snapshot }
                if snapshot.spaces[0].tabs[0].panes[0]
                    .text()
                    .contains("pushed-line") =>
            {
                break snapshot;
            }
            Response::Snapshot { .. } => continue,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert!(pushed.revision > first_push.revision);

    // Switching subscription active_tab immediately pushes a snapshot for tab2.
    sub.send(&Request::SetSubscriptionTab {
        active_tab: Some(tab2.clone()),
    })
    .expect("set tab");
    let switched = loop {
        match sub.recv().expect("switched push") {
            Response::Snapshot { snapshot }
                if !snapshot.spaces[0].tabs[1].panes[0].cells.is_empty() =>
            {
                break snapshot;
            }
            Response::Snapshot { .. } => continue,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert!(
        switched.spaces[0].tabs[0].panes[0].cells.is_empty(),
        "tab1 now omits cells"
    );

    // Dropping subscriber is cleaned up automatically when daemon keeps running.
    drop(sub);
    sandbox.host.print(1, b"after-drop\r\n");
    let tab2_pane = switched.spaces[0].tabs[1].panes[0].id.0.clone();
    let text = wait_for(&mut cmd, &tab2_pane, "after-drop");
    assert!(text.contains("after-drop"));
}

#[test]
fn osc7_git_branch_osc52_color_queries_mouse_mode_and_space_move() {
    let sandbox = Sandbox::start("proto-features");
    let mut client = sandbox.client();
    let initial = snapshot(&mut client);
    let space1 = initial.spaces[0].id.clone();

    // Prepare a git repo directory with a space in its name to verify OSC 7 percent-decoding.
    let repo_dir = std::env::temp_dir().join(format!("sym-repo {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&repo_dir);
    std::fs::create_dir_all(repo_dir.join(".git")).expect("create .git");
    std::fs::write(repo_dir.join(".git/HEAD"), "ref: refs/heads/feat/push\n").expect("write HEAD");

    let encoded = repo_dir.to_string_lossy().replace(' ', "%20");
    let osc7 = format!("\x1b]7;file://localhost{encoded}\x07");
    sandbox.host.print(0, osc7.as_bytes());
    sandbox.host.print(0, b"cwd-ready\r\n");
    let pane1 = initial.focused_pane.clone().expect("pane1").0;
    wait_for(&mut client, &pane1, "cwd-ready");

    let after_osc7 = snapshot(&mut client);
    let (_, _, p1_snap) = after_osc7
        .find_pane(&sym_protocol::PaneId(pane1.clone()))
        .expect("p1");
    assert_eq!(
        p1_snap.cwd.as_deref(),
        Some(repo_dir.to_string_lossy().as_ref())
    );
    assert_eq!(p1_snap.git_branch.as_deref(), Some("feat/push"));

    // OSC 52 store + load
    sandbox
        .host
        .print(0, b"\x1b]52;c;c3ltYmlvdGU=\x07\x1b]52;c;?\x07ready52\r\n");
    wait_for(&mut client, &pane1, "ready52");
    let after_52 = snapshot(&mut client);
    assert_eq!(after_52.clipboard.as_deref(), Some("symbiote"));
    assert_eq!(after_52.clipboard_seq, 1);
    let reply_52 = String::from_utf8_lossy(&sandbox.host.typed(0)).to_string();
    assert!(
        reply_52.contains("\x1b]52;c;c3ltYmlvdGU=\x07"),
        "expected OSC 52 reply, got {reply_52:?}"
    );

    // Switch theme and query OSC 10/11/4
    ok_text(&mut client, "theme.set", &[("name", "symbiote-day")]);
    let themed = snapshot(&mut client);
    let fg = themed.theme.palette.foreground;
    let bg = themed.theme.palette.background;
    let c1 = themed.theme.palette.get(1);
    sandbox
        .host
        .print(0, b"\x1b]10;?\x07\x1b]11;?\x07\x1b]4;1;?\x07readycol\r\n");
    wait_for(&mut client, &pane1, "readycol");
    let reply_col = String::from_utf8_lossy(&sandbox.host.typed(0)).to_string();
    let expected_fg = format!(
        "\x1b]10;rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x07",
        fg.r, fg.g, fg.b
    );
    let expected_bg = format!(
        "\x1b]11;rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x07",
        bg.r, bg.g, bg.b
    );
    let expected_c1 = format!(
        "\x1b]4;1;rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x07",
        c1.r, c1.g, c1.b
    );
    assert!(reply_col.contains(&expected_fg), "{reply_col:?}");
    assert!(reply_col.contains(&expected_bg), "{reply_col:?}");
    assert!(reply_col.contains(&expected_c1), "{reply_col:?}");

    // Mouse mode + SGR flags
    sandbox
        .host
        .print(0, b"\x1b[?1002h\x1b[?1006hreadymouse\r\n");
    wait_for(&mut client, &pane1, "readymouse");
    let after_mouse = snapshot(&mut client);
    let (_, _, p1_mouse) = after_mouse
        .find_pane(&sym_protocol::PaneId(pane1))
        .expect("p1");
    assert_eq!(p1_mouse.mouse_mode, sym_protocol::MouseMode::Drag);
    assert!(p1_mouse.mouse_sgr);

    // space.move reordering
    let space2_out = ok_text(&mut client, "space.new", &[("name", "second")]);
    let space2 = space2_out
        .strip_prefix("created ")
        .expect("space2")
        .to_string();
    ok_text(
        &mut client,
        "space.move",
        &[("space", &space2), ("index", "0")],
    );
    let reordered = snapshot(&mut client);
    assert_eq!(reordered.spaces[0].id.0, space2);
    assert_eq!(reordered.spaces[1].id, space1);

    let _ = std::fs::remove_dir_all(&repo_dir);
}

#[test]
fn directional_splits_wait_clear_cycle_and_clipboard_work() {
    let sandbox = Sandbox::start("agent-parity");
    let mut client = sandbox.client();
    let initial = snapshot(&mut client);
    let p1 = initial.focused_pane.clone().expect("p1").0;
    let s1 = initial.spaces[0].id.0.clone();

    // 4-way directional split (`left`, `up`) and geometric focus_dir.
    let left_out = ok_text(&mut client, "pane.split", &[("pane", &p1), ("dir", "left")]);
    let p_left = left_out
        .strip_prefix("split into ")
        .expect("left id")
        .to_string();
    let up_out = ok_text(&mut client, "pane.split", &[("pane", &p1), ("dir", "up")]);
    let p_up = up_out
        .strip_prefix("split into ")
        .expect("up id")
        .to_string();

    ok_text(
        &mut client,
        "pane.focus_dir",
        &[("pane", &p1), ("dir", "left")],
    );
    assert_eq!(
        snapshot(&mut client).focused_pane.map(|id| id.0),
        Some(p_left.clone())
    );
    ok_text(
        &mut client,
        "pane.focus_dir",
        &[("pane", &p1), ("dir", "up")],
    );
    assert_eq!(
        snapshot(&mut client).focused_pane.map(|id| id.0),
        Some(p_up)
    );

    // Async `pane.wait` resolves when matching PTY output arrives.
    let p1_clone = p1.clone();
    let wait_sock = sandbox.socket.clone();
    let waiter = std::thread::spawn(move || {
        let mut c = Client::connect(&wait_sock).expect("connect wait client");
        c.invoke(
            "pane.wait",
            [
                ("pane".into(), p1_clone),
                ("pattern".into(), "WAIT_DONE".into()),
                ("timeout_ms".into(), "2000".into()),
            ],
        )
        .expect("invoke pane.wait")
    });
    // The waiter may still be registering when the first line is printed. Output
    // already present is matched immediately, so keep printing until it answers
    // rather than sleeping a fixed time and hoping the ordering held.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !waiter.is_finished() && Instant::now() < deadline {
        sandbox.host.print(0, b"WAIT_DONE\r\n");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(waiter.is_finished(), "pane.wait never resolved");
    match waiter.join().expect("waiter join") {
        Response::Json { value } => {
            assert_eq!(value["timed_out"], false);
            assert!(
                value["text"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("WAIT_DONE")
            );
        }
        other => panic!("expected Json from pane.wait, got {other:?}"),
    }

    // `pane.clear` wipes visible text.
    ok_text(&mut client, "pane.clear", &[("pane", &p1)]);
    assert_eq!(ok_text(&mut client, "pane.dump", &[("pane", &p1)]), "");

    // `tab.cycle` and `space.cycle` and `tab_group.move`.
    let t2 = ok_text(&mut client, "tab.new", &[("space", &s1)])
        .strip_prefix("created ")
        .expect("t2")
        .to_string();
    ok_text(&mut client, "tab.cycle", &[("dir", "prev")]);
    assert_ne!(
        snapshot(&mut client).spaces[0]
            .active_tab
            .as_ref()
            .map(|id| id.0.as_str()),
        Some(t2.as_str())
    );
    ok_text(&mut client, "tab.cycle", &[("dir", "next")]);
    assert_eq!(
        snapshot(&mut client).spaces[0]
            .active_tab
            .as_ref()
            .map(|id| id.0.as_str()),
        Some(t2.as_str())
    );

    let g1 = ok_text(
        &mut client,
        "tab_group.new",
        &[("name", "g1"), ("space", &s1)],
    )
    .strip_prefix("created ")
    .expect("g1")
    .to_string();
    let g2 = ok_text(
        &mut client,
        "tab_group.new",
        &[("name", "g2"), ("space", &s1)],
    )
    .strip_prefix("created ")
    .expect("g2")
    .to_string();
    ok_text(
        &mut client,
        "tab_group.move",
        &[("group", &g2), ("index", "0")],
    );
    let after_g = snapshot(&mut client);
    assert_eq!(after_g.spaces[0].groups[0].id.0, g2);
    assert_eq!(after_g.spaces[0].groups[1].id.0, g1);

    ok_text(&mut client, "space.new", &[("name", "two")]);
    let before_cycle = snapshot(&mut client).active_space.unwrap();
    ok_text(&mut client, "space.cycle", &[("dir", "next")]);
    let after_cycle = snapshot(&mut client).active_space.unwrap();
    assert_ne!(before_cycle, after_cycle);

    // `clipboard.set` and `clipboard.get`
    ok_text(&mut client, "clipboard.set", &[("text", "agent-clip")]);
    match client.call_bare("clipboard.get").expect("clipboard.get") {
        Response::Json { value } => assert_eq!(value["text"], "agent-clip"),
        other => panic!("expected Json, got {other:?}"),
    }
}
