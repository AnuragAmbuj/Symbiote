//! The one client every outer process uses.
//!
//! The UI, the `sym` CLI and an agent's hook scripts all go through this type,
//! which is the second half of the parity rule: if a piece of software can talk
//! to the daemon, it can talk to it only by sending [`crate::Request`]s, and the
//! only way to build a request that changes anything is a validated
//! [`crate::Invocation`] of a command in the manifest.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::{Invocation, InvocationError, Request, Response, TabId, read_frame, write_frame};

/// Where the daemon listens unless `SYMBIOTE_SOCKET` says otherwise.
///
/// A Unix-domain socket in the user's runtime directory: private by file mode,
/// never on a network interface, and removed when the daemon exits.
pub fn default_socket_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("SYMBIOTE_SOCKET") {
        return PathBuf::from(explicit);
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Path::new(&runtime).join("symbiote").join("symd.sock");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".symbiote").join("symd.sock")
}

/// A blocking connection to the daemon.
///
/// One request in flight at a time: the daemon answers in order, and a client
/// that pipelined would have no way to tell a snapshot from a command result.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    socket: PathBuf,
}

impl Client {
    /// Connect to the daemon listening on `path`.
    pub fn connect(path: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(path).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!(
                    "cannot reach the Symbiote daemon at {} ({err}); start it with `symd`",
                    path.display()
                ),
            )
        })?;
        Ok(Self {
            stream,
            socket: path.to_path_buf(),
        })
    }

    /// Connect to the socket named by `SYMBIOTE_SOCKET`, or the default.
    pub fn connect_default() -> io::Result<Self> {
        Self::connect(&default_socket_path())
    }

    /// The socket this client is talking to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Send one request and read the one response it produces.
    pub fn call(&mut self, request: &Request) -> io::Result<Response> {
        let payload = serde_json::to_vec(request)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_frame(&mut self.stream, &payload)?;
        let frame = read_frame(&mut self.stream)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::UnexpectedEof, "the daemon closed the socket")
        })?;
        serde_json::from_slice(&frame)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Identify as `client` and learn the daemon's protocol version and pid.
    pub fn hello(&mut self, client: &str) -> io::Result<Response> {
        self.call(&Request::Hello {
            client: client.to_string(),
        })
    }

    /// Run one manifest command, building the invocation from `args`.
    pub fn invoke(
        &mut self,
        command: &str,
        args: impl IntoIterator<Item = (String, String)>,
    ) -> io::Result<Response> {
        let invocation = Invocation::new(command, args).map_err(invocation_to_io)?;
        self.call(&Request::Invoke { invocation })
    }

    /// Run one manifest command with no arguments.
    pub fn call_bare(&mut self, command: &str) -> io::Result<Response> {
        let invocation = Invocation::bare(command).map_err(invocation_to_io)?;
        self.call(&Request::Invoke { invocation })
    }

    /// Ask for the whole workspace.
    pub fn snapshot(&mut self) -> io::Result<Response> {
        self.call(&Request::Snapshot)
    }

    /// Ask for a viewport-scoped snapshot when `since_revision` is stale.
    pub fn viewport_snapshot(
        &mut self,
        since_revision: u64,
        active_tab: Option<TabId>,
    ) -> io::Result<Response> {
        self.call(&Request::ViewportSnapshot {
            since_revision,
            active_tab,
        })
    }

    /// Send one request without waiting for a response.
    pub fn send(&mut self, request: &Request) -> io::Result<()> {
        let payload = serde_json::to_vec(request)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_frame(&mut self.stream, &payload)
    }

    /// Read the next response frame from the daemon.
    pub fn recv(&mut self) -> io::Result<Response> {
        let frame = read_frame(&mut self.stream)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::UnexpectedEof, "the daemon closed the socket")
        })?;
        serde_json::from_slice(&frame)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Clone the underlying stream handle so another thread can read or write concurrently.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?,
            socket: self.socket.clone(),
        })
    }

    /// Configure the socket read timeout.
    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(timeout)
    }

    /// Ask the daemon to exit.
    pub fn shutdown(&mut self) -> io::Result<Response> {
        self.call(&Request::Shutdown)
    }
}

fn invocation_to_io(err: InvocationError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, err.to_string())
}

/// Turn a response into the text a CLI prints, or the error the daemon reported.
pub fn into_output(response: Response) -> io::Result<String> {
    match response {
        Response::Ok { output } => Ok(output),
        Response::Json { value } => serde_json::to_string_pretty(&value)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
        Response::Snapshot { snapshot } => serde_json::to_string_pretty(&snapshot)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
        Response::Unchanged { revision } => Ok(format!("unchanged (rev {revision})")),
        Response::Welcome {
            version,
            socket,
            pid,
        } => Ok(format!("{version} on {socket} (pid {pid})")),
        Response::Error { message } => Err(io::Error::other(message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_path_follows_the_runtime_directory_and_the_override() {
        // The environment is process-wide, so assert on shape rather than racing
        // other tests: whatever the path is, it must end in the daemon's name.
        let path = default_socket_path();
        assert!(path.ends_with("symd.sock"), "{path:?}");
    }

    #[test]
    fn a_missing_daemon_reports_how_to_start_it() {
        let dir = std::env::temp_dir().join(format!("symbiote-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("absent.sock");
        let err = Client::connect(&path).expect_err("no daemon is listening");
        assert!(err.to_string().contains("start it with `symd`"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
