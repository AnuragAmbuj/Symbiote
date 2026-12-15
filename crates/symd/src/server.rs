//! The Unix-socket server: one thread accepts, one thread per client, and a
//! single event loop that owns the workspace.
//!
//! Nothing here decides anything about the workspace: a client's request is
//! forwarded to the model through an [`Event`] and the answer travels back on a
//! channel. That is why `sym`, the desktop UI and an agent's hook script are all
//! equally privileged — there is exactly one path in.

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use sym_protocol::{Request, Response, read_frame, write_frame};

use crate::model::{Event, SystemHost, Workspace};

/// Take the socket path, refusing to steal one that a live daemon owns.
pub fn bind(path: &Path, assume_yes: bool) -> Result<UnixListener, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    if path.exists() {
        match UnixStream::connect(path) {
            Ok(_) if !assume_yes => {
                return Err(format!(
                    "a daemon is already listening on {}; pass --yes to replace it",
                    path.display()
                ));
            }
            Ok(_) => {
                let _ = std::fs::remove_file(path);
            }
            Err(_) => {
                // A stale file from a daemon that died.
                let _ = std::fs::remove_file(path);
            }
        }
    }
    UnixListener::bind(path).map_err(|err| format!("cannot bind {}: {err}", path.display()))
}

/// Run the daemon until a client shuts it down.
///
/// The theme is `$SYMBIOTE_THEME` when set, so a test can pick one without a
/// config file.
pub fn run(socket: PathBuf, assume_yes: bool) -> Result<(), String> {
    let listener = bind(&socket, assume_yes)?;
    let theme = crate::themes::load_theme(
        &std::env::var("SYMBIOTE_THEME").unwrap_or_else(|_| "symbiote-night".to_string()),
    )
    .unwrap_or_default();
    run_on(listener, socket, theme)
}

/// Run the daemon on a listener that is already bound.
///
/// A caller that binds the socket itself can report the real path before the
/// event loop starts.
pub fn run_on(
    listener: UnixListener,
    socket: PathBuf,
    theme: sym_protocol::Theme,
) -> Result<(), String> {
    let (events, inbox) = mpsc::channel::<Event>();
    let state_file = crate::persist::state_path();
    let user_config =
        sym_protocol::config::load_or_init_config(&sym_protocol::config::config_path())
            .unwrap_or_default();
    let workspace = match crate::persist::load_state(&state_file) {
        Some(persisted) => Workspace::from_persisted(
            Arc::new(SystemHost),
            events.clone(),
            socket.clone(),
            persisted,
        )
        .with_user_config(user_config),
        None => Workspace::new(Arc::new(SystemHost), events.clone(), theme, socket.clone())
            .with_user_config(user_config)
            .with_default_space(),
    };
    run_workspace(listener, workspace, inbox, events, socket)
}

/// Run the event loop over a workspace someone else built.
///
/// This is the seam an integration test uses: a real socket, a real client, and a
/// workspace whose panes come from a fake host, so a whole session can be driven
/// without forking a shell per assertion.
pub fn run_workspace(
    listener: UnixListener,
    workspace: Workspace,
    inbox: Receiver<Event>,
    events: Sender<Event>,
    socket: PathBuf,
) -> Result<(), String> {
    run_workspace_with_state_path(
        listener,
        workspace,
        inbox,
        events,
        socket,
        crate::persist::state_path(),
    )
}

/// Run a workspace while persisting to an explicit state path.
///
/// The test seam keeps real-daemon integration tests isolated from user state.
pub fn run_workspace_with_state_path(
    listener: UnixListener,
    workspace: Workspace,
    inbox: Receiver<Event>,
    events: Sender<Event>,
    socket: PathBuf,
    state_file: PathBuf,
) -> Result<(), String> {
    eprintln!("symd: listening on {}", socket.display());
    spawn_acceptor(listener, events);
    serve_loop(inbox, workspace, &socket, &state_file);
    Ok(())
}

/// Accept connections forever; each one gets a thread that only ever talks to
/// the workspace through the event channel.
pub fn spawn_acceptor(listener: UnixListener, events: Sender<Event>) {
    std::thread::Builder::new()
        .name("symd-accept".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let events = events.clone();
                        let _ = std::thread::Builder::new()
                            .name("symd-client".to_string())
                            .spawn(move || serve(stream, events));
                    }
                    Err(err) => {
                        eprintln!("symd: accept failed: {err}");
                        break;
                    }
                }
            }
        })
        .expect("spawn the accept thread");
}

/// The single owner's loop: react to output, exits and client requests, in order.
fn serve_loop(inbox: Receiver<Event>, mut workspace: Workspace, socket: &Path, state_file: &Path) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    static SIGNAL_STOP: AtomicBool = AtomicBool::new(false);
    extern "C" fn handle_stop_signal(_sig: libc::c_int) {
        SIGNAL_STOP.store(true, Ordering::SeqCst);
    }
    SIGNAL_STOP.store(false, Ordering::SeqCst);
    unsafe {
        libc::signal(
            libc::SIGTERM,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
    }

    let mut shutdown = false;
    let mut last_saved_revision = workspace.revision();
    let mut last_dirty_at: Option<Instant> = None;

    loop {
        if SIGNAL_STOP.load(Ordering::SeqCst) {
            if let Err(err) = crate::persist::save_state(state_file, &workspace.to_persisted()) {
                eprintln!("symd: failed to save state on signal: {err}");
            }
            shutdown = true;
            break;
        }
        let timeout = if last_dirty_at.is_some() {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(500)
        };
        let recv = inbox.recv_timeout(timeout);
        match recv {
            Ok(event) => match event {
                Event::Output { pane, bytes } => workspace.feed(&pane, &bytes),
                Event::Exited { pane } => workspace.mark_exited(&pane),
                Event::Subscribe {
                    active_tab,
                    tx,
                    reply_id,
                } => {
                    let id = workspace.add_subscriber(active_tab, tx);
                    let _ = reply_id.send(id);
                }
                Event::UpdateSubscription { id, active_tab } => {
                    workspace.update_subscriber(id, active_tab);
                }
                Event::Unsubscribe { id } => {
                    workspace.remove_subscriber(id);
                }
                Event::Wait { invocation, reply } => {
                    workspace.register_waiter(&invocation, reply);
                }
                Event::WaitTimeout(id) => {
                    workspace.timeout_waiter(id);
                }
                Event::Client { request, reply } => {
                    let stopping = matches!(request, Request::Shutdown);
                    let response = workspace.handle(&request);
                    let _ = reply.send(response);
                    if stopping {
                        if let Err(err) =
                            crate::persist::save_state(state_file, &workspace.to_persisted())
                        {
                            eprintln!("symd: failed to save state on shutdown: {err}");
                        }
                        shutdown = true;
                        break;
                    }
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if workspace.revision() != last_saved_revision {
            last_dirty_at.get_or_insert_with(Instant::now);
        }
        workspace.poll_agent_processes();
        if let Some(dirty_at) = last_dirty_at
            && dirty_at.elapsed() >= Duration::from_secs(2)
        {
            if let Err(err) = crate::persist::save_state(state_file, &workspace.to_persisted()) {
                eprintln!("symd: failed to save state: {err}");
            } else {
                last_saved_revision = workspace.revision();
                last_dirty_at = None;
            }
        }
    }
    if shutdown {
        let _ = std::fs::remove_file(socket);
        eprintln!("symd: stopped");
    }
}

/// One connection: read a frame, ask the workspace, write the answer.
fn serve(mut stream: UnixStream, events: Sender<Event>) {
    loop {
        let payload = match read_frame(&mut stream) {
            Ok(Some(payload)) => payload,
            Ok(None) => return,
            Err(err) => {
                let _ = send(
                    &mut stream,
                    &Response::Error {
                        message: err.to_string(),
                    },
                );
                return;
            }
        };
        let request: Request = match serde_json::from_slice(&payload) {
            Ok(request) => request,
            Err(err) => {
                let _ = send(
                    &mut stream,
                    &Response::Error {
                        message: format!("malformed request: {err}"),
                    },
                );
                continue;
            }
        };
        if let Request::Subscribe { active_tab } = request {
            serve_subscribed(stream, events, active_tab);
            return;
        }
        let stopping = matches!(request, Request::Shutdown);
        let (reply, answer) = mpsc::channel();
        let queued = match request {
            Request::Invoke { ref invocation } if invocation.command() == "pane.wait" => {
                Event::Wait {
                    invocation: invocation.clone(),
                    reply,
                }
            }
            other => Event::Client {
                request: other,
                reply,
            },
        };
        if events.send(queued).is_err() {
            let _ = send(
                &mut stream,
                &Response::Error {
                    message: "the daemon is stopping".to_string(),
                },
            );
            return;
        }
        match answer.recv() {
            Ok(response) => {
                if send(&mut stream, &response).is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
        if stopping {
            return;
        }
    }
}

fn serve_subscribed(
    mut stream: UnixStream,
    events: Sender<Event>,
    initial_tab: Option<sym_protocol::TabId>,
) {
    let mut writer_stream = match stream.try_clone() {
        Ok(cloned) => cloned,
        Err(err) => {
            let _ = send(
                &mut stream,
                &Response::Error {
                    message: format!("cannot clone subscription socket: {err}"),
                },
            );
            return;
        }
    };
    let (push_tx, push_rx) = mpsc::channel::<Response>();
    let writer_tx = push_tx.clone();
    let (id_tx, id_rx) = mpsc::channel::<u64>();
    if events
        .send(Event::Subscribe {
            active_tab: initial_tab,
            tx: push_tx,
            reply_id: id_tx,
        })
        .is_err()
    {
        let _ = send(
            &mut stream,
            &Response::Error {
                message: "the daemon is stopping".to_string(),
            },
        );
        return;
    }
    let Ok(sub_id) = id_rx.recv() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name(format!("symd-push-{sub_id}"))
        .spawn(move || {
            while let Ok(response) = push_rx.recv() {
                if send(&mut writer_stream, &response).is_err() {
                    let _ = writer_stream.shutdown(std::net::Shutdown::Read);
                    break;
                }
            }
        });

    loop {
        let payload = match read_frame(&mut stream) {
            Ok(Some(payload)) => payload,
            Ok(None) | Err(_) => {
                let _ = events.send(Event::Unsubscribe { id: sub_id });
                return;
            }
        };
        let request: Request = match serde_json::from_slice(&payload) {
            Ok(request) => request,
            Err(err) => {
                let _ = writer_tx.send(Response::Error {
                    message: format!("malformed request: {err}"),
                });
                continue;
            }
        };
        match request {
            Request::SetSubscriptionTab { active_tab } | Request::Subscribe { active_tab } => {
                if events
                    .send(Event::UpdateSubscription {
                        id: sub_id,
                        active_tab,
                    })
                    .is_err()
                {
                    return;
                }
            }
            Request::Shutdown => {
                let _ = events.send(Event::Unsubscribe { id: sub_id });
                let (reply, _) = mpsc::channel();
                let _ = events.send(Event::Client {
                    request: Request::Shutdown,
                    reply,
                });
                return;
            }
            other => {
                let (reply, answer) = mpsc::channel();
                if events
                    .send(Event::Client {
                        request: other,
                        reply,
                    })
                    .is_err()
                {
                    return;
                }
                if let Ok(response) = answer.recv() {
                    let _ = writer_tx.send(response);
                }
            }
        }
    }
}

fn send(stream: &mut UnixStream, response: &Response) -> std::io::Result<()> {
    let payload = serde_json::to_vec(response)?;
    write_frame(stream, &payload)?;
    stream.flush()
}
