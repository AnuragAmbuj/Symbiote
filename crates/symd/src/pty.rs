//! The one place that touches the operating system's pseudo-terminals.
//!
//! Everything above this module talks to the [`PtySpawn`] trait, so the workspace
//! model can be tested without forking a shell per test.

use std::io::{Read, Write};
use std::path::PathBuf;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// What to start in a new pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnSpec {
    /// Grid width in cells.
    pub cols: u16,
    /// Grid height in cells.
    pub rows: u16,
    /// Working directory; the daemon's own when `None`.
    pub cwd: Option<PathBuf>,
    /// Program to run; the user's `$SHELL` when `None`.
    pub program: Option<String>,
    /// Arguments passed to `program`.
    pub args: Vec<String>,
    /// Pane identifier exposed to the child process as `SYMBIOTE_PANE_ID`.
    pub pane_id: Option<String>,
    /// Daemon socket path exposed to the child process as `SYMBIOTE_SOCKET`.
    pub socket: Option<PathBuf>,
    /// Extra environment variables (e.g. `SSH_ASKPASS` for Remote Box auth).
    pub env: Vec<(String, String)>,
}

/// A spawned pty, split into the handles the daemon needs.
pub struct RawPty {
    /// Output from the child. Read on a dedicated thread.
    pub reader: Box<dyn Read + Send>,
    /// Input to the child.
    pub writer: Box<dyn Write + Send>,
    /// The master handle, kept for resizes.
    pub master: Box<dyn MasterPty + Send>,
    /// Kills the child from another thread.
    pub killer: Box<dyn ChildKiller + Send + Sync>,
    /// Child process id, for the audit log.
    pub pid: Option<u32>,
}

impl std::fmt::Debug for RawPty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawPty")
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// Spawns ptys. The real implementation forks a shell; tests inject a fake.
pub trait PtySpawn: Send + Sync {
    /// Start one child.
    fn spawn(&self, spec: &SpawnSpec) -> Result<RawPty, String>;
}

/// The real spawner: `portable-pty` over the platform's own pty.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemSpawner;

impl PtySpawn for SystemSpawner {
    fn spawn(&self, spec: &SpawnSpec) -> Result<RawPty, String> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: spec.rows.max(1),
                cols: spec.cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| format!("cannot open a pty: {err}"))?;

        let program = spec
            .program
            .clone()
            .or_else(|| std::env::var("SHELL").ok())
            .unwrap_or_else(|| "/bin/sh".to_string());
        let mut command = CommandBuilder::new(program);
        if !spec.args.is_empty() {
            command.args(&spec.args);
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "Symbiote");
        if let Some(sym_bin) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("sym")))
            .filter(|path| path.is_file())
        {
            command.env("SYM_BIN", sym_bin);
        }
        if let Some(pane_id) = &spec.pane_id {
            command.env("SYMBIOTE_PANE_ID", pane_id);
        }
        if let Some(socket) = &spec.socket {
            command.env("SYMBIOTE_SOCKET", socket);
        }
        for (k, v) in &spec.env {
            command.env(k, v);
        }
        if let Some(cwd) = &spec.cwd {
            if cwd.is_dir() {
                command.cwd(cwd);
            } else {
                return Err(format!("{} is not a directory", cwd.display()));
            }
        }
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| format!("cannot start the shell: {err}"))?;
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| format!("no reader: {err}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|err| format!("no writer: {err}"))?;
        let pid = child.process_id();
        let killer = child.clone_killer();
        Ok(RawPty {
            reader,
            writer,
            master: pair.master,
            killer,
            pid,
        })
    }
}
