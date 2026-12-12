//! The one client every outer process uses.
//!
//! The UI, the `sym` CLI and an agent's hook scripts all go through this type,
//! which is the second half of the parity rule: if a piece of software can talk
//! to the daemon, it can talk to it only by sending [`crate::Request`]s, and the
//! only way to build a request that changes anything is a validated
//! [`crate::Invocation`] of a command in the manifest.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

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

/// SSH configuration for forwarding a local Unix socket to a remote `symd`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SshTarget {
    /// Host or alias from the user's OpenSSH config.
    pub host: String,
    /// Absolute path to `symd`'s Unix socket on the server.
    pub remote_socket: PathBuf,
    /// Optional SSH port override.
    pub port: Option<u16>,
    /// Optional SSH identity file.
    pub identity_file: Option<PathBuf>,
    /// Optional OpenSSH config file (primarily useful for managed/test setups).
    #[serde(default)]
    pub ssh_config: Option<PathBuf>,
}

/// A named remote daemon endpoint kept in the user's remote profile list.
///
/// The SSH target is flattened into the profile JSON so a saved profile has the
/// same shape as the legacy single-endpoint file plus a `name`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteEndpoint {
    /// User-facing profile name (`build`, `staging`, …).
    pub name: String,
    /// SSH host, socket, port, identity and config for this endpoint.
    #[serde(flatten)]
    pub target: SshTarget,
}

impl RemoteEndpoint {
    /// Build a profile from its parts.
    pub fn new(name: impl Into<String>, target: SshTarget) -> Self {
        Self {
            name: name.into(),
            target,
        }
    }
}

/// On-disk shape for the remote profile list.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct RemoteStore {
    #[serde(default = "remote_store_version")]
    version: u32,
    #[serde(default)]
    active: Option<String>,
    #[serde(default)]
    endpoints: Vec<RemoteEndpoint>,
}

impl Default for RemoteStore {
    fn default() -> Self {
        Self {
            version: remote_store_version(),
            active: None,
            endpoints: Vec::new(),
        }
    }
}

const fn remote_store_version() -> u32 {
    1
}

/// How often OpenSSH probes the server, and how many missed probes end the
/// tunnel. Without keepalives a link that dies silently (laptop suspend, NAT or
/// VPN timeout, a server reboot) leaves a forwarded socket that never reports
/// EOF, so clients wait forever instead of reconnecting.
const SSH_SERVER_ALIVE_INTERVAL_SECS: u64 = 15;
const SSH_SERVER_ALIVE_COUNT_MAX: u32 = 3;

/// Why a client connected through SSH lost its workspace.
///
/// A forwarded socket reports the same EOF whether the tunnel process exited or
/// the remote daemon stopped answering, which makes the two indistinguishable to
/// the caller unless the transport records which one happened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteFailure {
    /// The local OpenSSH forward exited, so nothing is listening on the
    /// forwarded socket any more. Reconnecting starts a new tunnel.
    TunnelDropped { host: String, detail: String },
    /// OpenSSH is still forwarding, but the remote `symd` did not answer: it
    /// stopped, crashed, or its socket was removed.
    DaemonUnreachable { host: String, detail: String },
}

impl fmt::Display for RemoteFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TunnelDropped { host, detail } => {
                write!(f, "SSH tunnel to {host} dropped ({detail})")
            }
            Self::DaemonUnreachable { host, detail } => {
                write!(f, "remote symd on {host} did not answer ({detail})")
            }
        }
    }
}

impl std::error::Error for RemoteFailure {}

/// Classify an I/O error returned by a remote client or SSH connection attempt.
pub fn remote_failure(err: &io::Error) -> Option<&RemoteFailure> {
    err.get_ref()?.downcast_ref::<RemoteFailure>()
}

/// Where `sym remote setup` persists its active remote endpoint.
pub fn remote_config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SYMBIOTE_REMOTE_CONFIG") {
        return PathBuf::from(path);
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return Path::new(&config).join("symbiote").join("remote.json");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("symbiote").join("remote.json")
}

/// Save this endpoint as the active profile for local `sym` and `sym-ui` clients.
///
/// The profile name is derived from the host so repeated setup calls update the
/// same entry instead of creating duplicates.
pub fn save_default_remote(target: &SshTarget) -> io::Result<()> {
    let name = endpoint_name_for_host(&target.host);
    save_remote_endpoint(&RemoteEndpoint::new(name, target.clone()), true)
}

/// List every saved remote endpoint in profile order.
pub fn list_remote_endpoints() -> io::Result<Vec<RemoteEndpoint>> {
    Ok(load_remote_store_from(&remote_config_path())?.endpoints)
}

/// Read the active remote endpoint, if one is selected.
pub fn active_remote_endpoint() -> io::Result<Option<RemoteEndpoint>> {
    let store = load_remote_store_from(&remote_config_path())?;
    Ok(store.active.and_then(|name| {
        store
            .endpoints
            .into_iter()
            .find(|endpoint| endpoint.name == name)
    }))
}

/// Read the configured default remote endpoint, if any.
pub fn configured_default_remote() -> io::Result<Option<SshTarget>> {
    Ok(active_remote_endpoint()?.map(|endpoint| endpoint.target))
}

/// Save a named endpoint, replacing a profile with the same name. When
/// `select` is true it also becomes the active target.
pub fn save_remote_endpoint(endpoint: &RemoteEndpoint, select: bool) -> io::Result<()> {
    save_remote_endpoint_to(&remote_config_path(), endpoint, select)
}

/// Remove a named endpoint. Returns whether it existed. Removing the active
/// endpoint leaves the other profiles intact and selects the local daemon.
pub fn remove_remote_endpoint(name: &str) -> io::Result<bool> {
    remove_remote_endpoint_at(&remote_config_path(), name)
}

fn remove_remote_endpoint_at(path: &Path, name: &str) -> io::Result<bool> {
    let mut store = load_remote_store_from(path)?;
    let before = store.endpoints.len();
    store.endpoints.retain(|endpoint| endpoint.name != name);
    let removed = store.endpoints.len() != before;
    if store.active.as_deref() == Some(name) {
        store.active = None;
    }
    if removed {
        write_remote_store(path, &store)?;
    }
    Ok(removed)
}

/// Select a saved endpoint by name, or `None` for the local daemon. Existing
/// profiles are kept; only the active selection changes.
pub fn select_remote_endpoint(name: Option<&str>) -> io::Result<()> {
    select_remote_endpoint_at(&remote_config_path(), name)
}

fn select_remote_endpoint_at(path: &Path, name: Option<&str>) -> io::Result<()> {
    let mut store = load_remote_store_from(path)?;
    if let Some(name) = name {
        validate_endpoint_name(name)?;
        if !store.endpoints.iter().any(|endpoint| endpoint.name == name) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no saved remote endpoint named `{name}`"),
            ));
        }
    }
    store.active = name.map(str::to_string);
    write_remote_store(path, &store)
}

/// Remove the active remote endpoint, restoring the normal local socket
/// default. Named profiles are preserved; a legacy single-endpoint file is
/// removed entirely because it has no profile list to keep.
pub fn clear_default_remote() -> io::Result<()> {
    clear_default_remote_at(&remote_config_path())
}

/// Return the effective SSH endpoint selected by environment or saved config.
pub fn default_remote_target() -> io::Result<Option<SshTarget>> {
    if std::env::var_os("SYMBIOTE_SOCKET").is_some() {
        return Ok(None);
    }
    match ssh_target_from_env()? {
        Some(target) => Ok(Some(target)),
        None => configured_default_remote(),
    }
}

fn clear_default_remote_at(path: &Path) -> io::Result<()> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_store_document(&bytes) {
        let mut store = parse_remote_store(&bytes, path)?;
        store.active = None;
        write_remote_store(path, &store)
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }
}

fn load_remote_store_from(path: &Path) -> io::Result<RemoteStore> {
    match std::fs::read(path) {
        Ok(bytes) => parse_remote_store(&bytes, path),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(RemoteStore::default()),
        Err(err) => Err(err),
    }
}

fn parse_remote_store(bytes: &[u8], path: &Path) -> io::Result<RemoteStore> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|err| invalid_remote_config(path, err.to_string()))?;
    let store = if value.get("endpoints").is_some() {
        serde_json::from_value::<RemoteStore>(value)
            .map_err(|err| invalid_remote_config(path, err.to_string()))?
    } else {
        // Legacy `remote.json` is one bare `SshTarget`; keep reading it and
        // migrate it in memory to a single named profile.
        let target: SshTarget = serde_json::from_value(value)
            .map_err(|err| invalid_remote_config(path, err.to_string()))?;
        let name = endpoint_name_for_host(&target.host);
        RemoteStore {
            version: remote_store_version(),
            active: Some(name.clone()),
            endpoints: vec![RemoteEndpoint::new(name, target)],
        }
    };
    validate_remote_store(&store, path)?;
    Ok(store)
}

fn is_store_document(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes)
        .map(|value| value.get("endpoints").is_some())
        .unwrap_or(false)
}

fn save_remote_endpoint_to(path: &Path, endpoint: &RemoteEndpoint, select: bool) -> io::Result<()> {
    validate_endpoint(endpoint)?;
    let mut store = load_remote_store_from(path)?;
    match store
        .endpoints
        .iter_mut()
        .find(|existing| existing.name == endpoint.name)
    {
        Some(existing) => *existing = endpoint.clone(),
        None => store.endpoints.push(endpoint.clone()),
    }
    if select {
        store.active = Some(endpoint.name.clone());
    }
    write_remote_store(path, &store)
}

fn write_remote_store(path: &Path, store: &RemoteStore) -> io::Result<()> {
    validate_remote_store(store, path)?;
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote config path has no parent",
        )
    })?;
    let mut dirs = std::fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.create(parent)?;
    let bytes = serde_json::to_vec_pretty(store)
        .map_err(|err| invalid_remote_config(path, err.to_string()))?;
    // Publish a complete private file, even while other clients are reading.
    use std::io::Write;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    pending.write_all(&bytes)?;
    pending.as_file().sync_all()?;
    pending.persist(path).map_err(|err| err.error)?;
    Ok(())
}

fn validate_remote_store(store: &RemoteStore, path: &Path) -> io::Result<()> {
    let mut names = std::collections::BTreeSet::new();
    for endpoint in &store.endpoints {
        validate_endpoint(endpoint).map_err(|err| invalid_remote_config(path, err.to_string()))?;
        if !names.insert(endpoint.name.as_str()) {
            return Err(invalid_remote_config(
                path,
                format!("duplicate endpoint name `{}`", endpoint.name),
            ));
        }
    }
    Ok(())
}

fn validate_endpoint(endpoint: &RemoteEndpoint) -> io::Result<()> {
    validate_endpoint_name(&endpoint.name)?;
    validate_target(&endpoint.target)?;
    Ok(())
}

fn validate_target(target: &SshTarget) -> io::Result<()> {
    if target.host.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "SSH host cannot be empty",
        ));
    }
    if !target.remote_socket.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote symd socket must be an absolute path",
        ));
    }
    if target
        .remote_socket
        .as_os_str()
        .to_string_lossy()
        .chars()
        .any(|character| character.is_whitespace() || character == ':')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote symd socket path cannot contain whitespace or ':' for OpenSSH forwarding",
        ));
    }
    Ok(())
}

fn validate_endpoint_name(name: &str) -> io::Result<()> {
    if name.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote endpoint name cannot be empty",
        ));
    }
    if name != name.trim() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote endpoint name cannot start or end with whitespace",
        ));
    }
    if name.chars().count() > 64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote endpoint name must be 64 characters or fewer",
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote endpoint name cannot contain control characters",
        ));
    }
    Ok(())
}

fn endpoint_name_for_host(host: &str) -> String {
    let host = host.trim();
    if host.is_empty() {
        "remote".to_string()
    } else {
        host.chars().take(64).collect()
    }
}

fn invalid_remote_config(path: &Path, detail: String) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "invalid remote endpoint config {}: {detail}",
            path.display()
        ),
    )
}

static TUNNEL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A blocking connection to the daemon.
///
/// One request in flight at a time: the daemon answers in order, and a client
/// that pipelined would have no way to tell a snapshot from a command result.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    socket: PathBuf,
    remote_host: Option<String>,
    // The final client clone owns the SSH process and its private socket dir.
    tunnel: Option<Arc<SshTunnel>>,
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
            remote_host: None,
            tunnel: None,
        })
    }

    /// Connect through an OpenSSH local Unix-socket forward.
    ///
    /// OpenSSH handles host-key verification and authentication using the
    /// user's normal configuration. The forward is a private local socket,
    /// never a network listener. The SSH process lives as long as this client
    /// and any clones made with [`Client::try_clone`].
    pub fn connect_ssh(target: &SshTarget) -> io::Result<Self> {
        Self::connect_ssh_with_stderr(target, Stdio::inherit())
    }

    /// Like [`Client::connect_ssh`], with caller-selected SSH stderr handling.
    /// Probe code uses a null stderr so failed connection attempts do not spam a
    /// setup transcript while it is still waiting for a freshly started daemon.
    pub fn connect_ssh_with_stderr(target: &SshTarget, stderr: Stdio) -> io::Result<Self> {
        if target.host.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "SSH host cannot be empty",
            ));
        }
        if target.host.starts_with('-') || target.host.chars().any(char::is_whitespace) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "SSH host must be a hostname or OpenSSH config alias",
            ));
        }
        if !target.remote_socket.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote symd socket must be an absolute path",
            ));
        }
        if target
            .remote_socket
            .as_os_str()
            .to_string_lossy()
            .chars()
            .any(|character| character.is_whitespace() || character == ':')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote symd socket path cannot contain whitespace or ':' for OpenSSH forwarding",
            ));
        }

        let (directory, local_socket) = create_tunnel_paths()?;
        let mut command = Command::new("ssh");
        command
            .args(ssh_forward_args(target, &local_socket))
            // Never let SSH prompts consume an MCP/CLI process's stdin.
            // Users should verify the host and configure key/agent auth first.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr);

        let child = command.spawn().map_err(|err| {
            let _ = std::fs::remove_dir_all(&directory);
            io::Error::new(
                err.kind(),
                format!("cannot start OpenSSH for {}: {err}", target.host),
            )
        })?;
        let tunnel = Arc::new(SshTunnel {
            child: Mutex::new(child),
            directory,
        });

        let deadline = Instant::now() + Duration::from_secs(8);
        let stream = loop {
            match UnixStream::connect(&local_socket) {
                Ok(stream) => break stream,
                Err(_err) if Instant::now() < deadline => {
                    let exited = tunnel
                        .child
                        .lock()
                        .map_err(|_| io::Error::other("SSH tunnel process lock poisoned"))?
                        .try_wait()?;
                    if let Some(status) = exited {
                        return Err(classified(RemoteFailure::TunnelDropped {
                            host: target.host.clone(),
                            detail: format!(
                                "OpenSSH exited with {status} while the forward started; check the host, socket path, and OpenSSH authentication"
                            ),
                        }));
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(err) => {
                    return Err(classified(RemoteFailure::DaemonUnreachable {
                        host: target.host.clone(),
                        detail: format!(
                            "no local forward to {}:{} after 8s ({err})",
                            target.host,
                            target.remote_socket.display()
                        ),
                    }));
                }
            }
        };

        Ok(Self {
            stream,
            socket: target.remote_socket.clone(),
            remote_host: Some(target.host.clone()),
            tunnel: Some(tunnel),
        })
    }

    /// Connect to the socket named by `SYMBIOTE_SOCKET`, or the default.
    pub fn connect_default() -> io::Result<Self> {
        // An explicit local socket override always wins over SSH target vars.
        if let Some(path) = std::env::var_os("SYMBIOTE_SOCKET") {
            return Self::connect(Path::new(&path));
        }
        if let Some(target) = default_remote_target()? {
            return Self::connect_ssh(&target);
        }
        Self::connect(&default_socket_path())
    }

    /// The socket this client is talking to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// SSH host when connected to a remote daemon, otherwise `None`.
    pub fn remote_host(&self) -> Option<&str> {
        self.remote_host.as_deref()
    }

    /// Explain an I/O failure on a remote client.
    ///
    /// The forwarded socket reports the same EOF whether OpenSSH exited or the
    /// remote daemon stopped, so ask the tunnel process. A short grace period
    /// covers the moment between the socket closing and the process becoming
    /// reapable. Local clients return `None`.
    fn remote_failure(&self, err: &io::Error) -> Option<RemoteFailure> {
        if let Some(failure) = remote_failure(err) {
            return Some(failure.clone());
        }
        let tunnel = self.tunnel.as_ref()?;
        let host = self.remote_host.clone().unwrap_or_default();
        let mut status = tunnel.exit_status();
        if status.is_none() {
            std::thread::sleep(Duration::from_millis(30));
            status = tunnel.exit_status();
        }
        Some(match status {
            Some(status) => RemoteFailure::TunnelDropped {
                host,
                detail: format!("OpenSSH exited with {status}"),
            },
            None => RemoteFailure::DaemonUnreachable {
                host,
                detail: err.to_string(),
            },
        })
    }

    /// Attach the tunnel/daemon distinction to a remote client's I/O error.
    fn classify(&self, err: io::Error) -> io::Error {
        match self.remote_failure(&err) {
            Some(failure) => io::Error::new(err.kind(), failure),
            None => err,
        }
    }

    /// Whether the default target resolves to an SSH-forwarded daemon.
    pub fn default_uses_ssh() -> bool {
        if std::env::var_os("SYMBIOTE_SOCKET").is_some() {
            return false;
        }
        default_remote_target().ok().flatten().is_some()
    }

    /// Like [`Client::connect_ssh`], discarding OpenSSH diagnostics.
    pub fn connect_ssh_quiet(target: &SshTarget) -> io::Result<Self> {
        Self::connect_ssh_with_stderr(target, Stdio::null())
    }

    /// Return the SSH host selected by the default target, if remote.
    pub fn default_remote_host() -> Option<String> {
        if std::env::var_os("SYMBIOTE_SOCKET").is_some() {
            return None;
        }
        default_remote_target()
            .ok()
            .flatten()
            .map(|target| target.host)
    }

    /// Send one request and read the one response it produces.
    pub fn call(&mut self, request: &Request) -> io::Result<Response> {
        let payload = serde_json::to_vec(request)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_frame(&mut self.stream, &payload).map_err(|err| self.classify(err))?;
        let frame = match read_frame(&mut self.stream) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                return Err(self.classify(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the daemon closed the socket",
                )));
            }
            Err(err) => return Err(self.classify(err)),
        };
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
        write_frame(&mut self.stream, &payload).map_err(|err| self.classify(err))
    }

    /// Read the next response frame from the daemon.
    pub fn recv(&mut self) -> io::Result<Response> {
        let frame = match read_frame(&mut self.stream) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                return Err(self.classify(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the daemon closed the socket",
                )));
            }
            Err(err) => return Err(self.classify(err)),
        };
        serde_json::from_slice(&frame)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Clone the underlying stream handle so another thread can read or write concurrently.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?,
            socket: self.socket.clone(),
            remote_host: self.remote_host.clone(),
            tunnel: self.tunnel.clone(),
        })
    }

    /// Configure the socket read timeout.
    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(timeout)
    }

    /// Disconnect this client and wake any cloned readers without stopping the daemon.
    pub fn disconnect(&self) -> io::Result<()> {
        self.stream.shutdown(std::net::Shutdown::Both)
    }

    /// Ask the daemon to exit.
    pub fn shutdown(&mut self) -> io::Result<Response> {
        self.call(&Request::Shutdown)
    }
}

fn ssh_target_from_env() -> io::Result<Option<SshTarget>> {
    let Some(host) = std::env::var_os("SYMBIOTE_SSH_HOST") else {
        return Ok(None);
    };
    let host = host.into_string().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "SYMBIOTE_SSH_HOST is not valid UTF-8",
        )
    })?;
    let remote_socket = std::env::var_os("SYMBIOTE_REMOTE_SOCKET")
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "SYMBIOTE_REMOTE_SOCKET must name the absolute symd socket when SYMBIOTE_SSH_HOST is set",
            )
        })?;
    let port = match std::env::var("SYMBIOTE_SSH_PORT") {
        Ok(value) => Some(value.parse::<u16>().map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid SYMBIOTE_SSH_PORT `{value}`: {err}"),
            )
        })?),
        Err(std::env::VarError::NotPresent) => None,
        Err(err) => return Err(io::Error::new(io::ErrorKind::InvalidInput, err)),
    };
    let identity_file = std::env::var_os("SYMBIOTE_SSH_IDENTITY_FILE").map(PathBuf::from);
    Ok(Some(SshTarget {
        host,
        remote_socket,
        port,
        identity_file,
        ssh_config: std::env::var_os("SYMBIOTE_SSH_CONFIG").map(PathBuf::from),
    }))
}

/// OpenSSH arguments for a private stream-local forward.
///
/// `ExitOnForwardFailure` makes a failed `-L` bind exit instead of leaving a
/// silent tunnel, and the keepalives end the process when the link dies, so a
/// client can tell a dropped tunnel from a daemon that stopped answering.
fn ssh_forward_args(target: &SshTarget, local_socket: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-N".into(),
        "-T".into(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        "-o".into(),
        "StreamLocalBindUnlink=yes".into(),
        "-o".into(),
        format!("ServerAliveInterval={SSH_SERVER_ALIVE_INTERVAL_SECS}").into(),
        "-o".into(),
        format!("ServerAliveCountMax={SSH_SERVER_ALIVE_COUNT_MAX}").into(),
    ];
    if let Some(port) = target.port {
        args.push("-p".into());
        args.push(port.to_string().into());
    }
    if let Some(identity) = &target.identity_file {
        args.push("-i".into());
        args.push(identity.as_os_str().to_os_string());
    }
    if let Some(config) = &target.ssh_config {
        args.push("-F".into());
        args.push(config.as_os_str().to_os_string());
    }
    // OpenSSH's stream-local forwarding form is local_socket:remote_socket.
    args.push("-L".into());
    args.push(
        format!(
            "{}:{}",
            local_socket.display(),
            target.remote_socket.display()
        )
        .into(),
    );
    args.push(target.host.clone().into());
    args
}

/// Wrap a classified failure in an `io::Error` callers can inspect.
fn classified(failure: RemoteFailure) -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, failure)
}

fn create_tunnel_paths() -> io::Result<(PathBuf, PathBuf)> {
    for _ in 0..32 {
        let id = TUNNEL_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        // macOS TMPDIR commonly contains a long per-user path. Unix-domain
        // socket addresses are short, so prefer the conventional /tmp prefix.
        let directory = Path::new("/tmp").join(format!("sd-{}-{id}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&directory) {
            Ok(()) => {
                let socket = directory.join("f");
                if socket.as_os_str().len() > 100 {
                    let _ = std::fs::remove_dir_all(&directory);
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "temporary directory path is too long for an SSH Unix-socket forward",
                    ));
                }
                return Ok((directory, socket));
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot allocate a private SSH tunnel directory",
    ))
}

#[derive(Debug)]
struct SshTunnel {
    child: Mutex<Child>,
    directory: PathBuf,
}

impl SshTunnel {
    /// The exit status once the forwarding process has ended.
    fn exit_status(&self) -> Option<ExitStatus> {
        let mut child = self.child.lock().ok()?;
        child.try_wait().ok().flatten()
    }
}

impl Drop for SshTunnel {
    fn drop(&mut self) {
        if let Ok(child) = self.child.get_mut()
            && child.try_wait().ok().flatten().is_none()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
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

    #[test]
    fn ssh_target_requires_host_and_absolute_remote_socket() {
        let empty_host = SshTarget {
            host: "  ".to_string(),
            remote_socket: PathBuf::from("/run/user/1000/symd.sock"),
            port: None,
            identity_file: None,
            ssh_config: None,
        };
        assert_eq!(
            Client::connect_ssh(&empty_host)
                .expect_err("empty host rejected")
                .kind(),
            io::ErrorKind::InvalidInput
        );

        let relative_socket = SshTarget {
            host: "build".to_string(),
            remote_socket: PathBuf::from(".symbiote/symd.sock"),
            port: None,
            identity_file: None,
            ssh_config: None,
        };
        assert_eq!(
            Client::connect_ssh(&relative_socket)
                .expect_err("relative socket rejected")
                .kind(),
            io::ErrorKind::InvalidInput
        );

        let option_like_host = SshTarget {
            host: "-oProxyCommand=evil".to_string(),
            remote_socket: PathBuf::from("/run/user/1000/symd.sock"),
            port: None,
            identity_file: None,
            ssh_config: None,
        };
        assert_eq!(
            Client::connect_ssh(&option_like_host)
                .expect_err("option-like host rejected")
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    fn ssh_target(host: &str) -> SshTarget {
        SshTarget {
            host: host.to_string(),
            remote_socket: PathBuf::from("/home/me/.symbiote/symd.sock"),
            port: None,
            identity_file: None,
            ssh_config: None,
        }
    }

    fn remote_client(host: &str, child: Child, directory: PathBuf) -> Client {
        let (stream, _peer) = UnixStream::pair().expect("socket pair");
        Client {
            stream,
            socket: PathBuf::from("/home/me/.symbiote/symd.sock"),
            remote_host: Some(host.to_string()),
            tunnel: Some(Arc::new(SshTunnel {
                child: Mutex::new(child),
                directory,
            })),
        }
    }

    fn tunnel_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("symbiote-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

    #[test]
    fn ssh_forward_keeps_the_tunnel_alive_and_reports_forwarding() {
        let args = ssh_forward_args(&ssh_target("build.example.com"), Path::new("/tmp/sd-1-0/f"));
        let rendered: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(rendered.contains(&"-N".to_string()));
        assert!(rendered.contains(&"ExitOnForwardFailure=yes".to_string()));
        assert!(rendered.contains(&format!(
            "ServerAliveInterval={SSH_SERVER_ALIVE_INTERVAL_SECS}"
        )));
        assert!(rendered.contains(&format!("ServerAliveCountMax={SSH_SERVER_ALIVE_COUNT_MAX}")));
        assert!(
            rendered
                .windows(2)
                .any(|pair| pair[0] == "-L"
                    && pair[1] == "/tmp/sd-1-0/f:/home/me/.symbiote/symd.sock"),
            "{rendered:?}"
        );
        assert_eq!(
            rendered.last().map(String::as_str),
            Some("build.example.com")
        );
    }

    #[test]
    fn an_exited_tunnel_is_a_dropped_tunnel() {
        let dir = tunnel_dir("tunnel-dropped");
        let mut child = Command::new("true").spawn().expect("spawn true");
        child.wait().expect("reap true");
        let client = remote_client("build.example.com", child, dir);
        let err = io::Error::new(io::ErrorKind::UnexpectedEof, "eof");
        match client.remote_failure(&err) {
            Some(RemoteFailure::TunnelDropped { host, .. }) => {
                assert_eq!(host, "build.example.com");
            }
            other => panic!("expected a dropped tunnel, got {other:?}"),
        }
    }

    #[test]
    fn a_live_tunnel_reports_the_daemon_instead_of_the_tunnel() {
        let dir = tunnel_dir("tunnel-alive");
        let child = Command::new("sleep").arg("5").spawn().expect("spawn sleep");
        let client = remote_client("build.example.com", child, dir.clone());
        let err = io::Error::new(io::ErrorKind::ConnectionReset, "reset");
        match client.remote_failure(&err) {
            Some(RemoteFailure::DaemonUnreachable { host, detail }) => {
                assert_eq!(host, "build.example.com");
                assert!(detail.contains("reset"), "{detail}");
            }
            other => panic!("expected an unreachable daemon, got {other:?}"),
        }
        // Dropping the client kills the tunnel and removes its directory.
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_errors_are_not_mistaken_for_remote_failures() {
        let err = io::Error::other("plain");
        assert!(remote_failure(&err).is_none());
    }

    #[test]
    fn ssh_forward_uses_private_short_socket_path() {
        let (directory, socket) = create_tunnel_paths().expect("tunnel paths");
        assert!(socket.as_os_str().len() <= 100);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&directory)
                .expect("directory metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }
        std::fs::remove_dir_all(directory).expect("remove temp dir");
    }

    fn remote_store_path(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "symbiote-remote-store-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("remote.json")
    }

    fn endpoint(name: &str) -> RemoteEndpoint {
        RemoteEndpoint::new(
            name,
            SshTarget {
                host: format!("{name}.example.com"),
                remote_socket: PathBuf::from("/home/me/.symbiote/symd.sock"),
                port: None,
                identity_file: None,
                ssh_config: None,
            },
        )
    }

    #[test]
    fn legacy_single_endpoint_migrates_to_a_named_profile() {
        let path = remote_store_path("legacy");
        let target = ssh_target("build.example.com");
        std::fs::write(&path, serde_json::to_vec(&target).expect("serialize"))
            .expect("write legacy config");

        let store = load_remote_store_from(&path).expect("load legacy config");
        assert_eq!(store.active.as_deref(), Some("build.example.com"));
        assert_eq!(store.endpoints.len(), 1);
        assert_eq!(store.endpoints[0].target, target);
        assert_eq!(store.endpoints[0].name, "build.example.com");

        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn profiles_persist_selection_and_removal() {
        let path = remote_store_path("profiles");

        save_remote_endpoint_to(&path, &endpoint("build"), true).expect("save build");
        save_remote_endpoint_to(&path, &endpoint("staging"), false).expect("save staging");
        let store = load_remote_store_from(&path).expect("load profiles");
        assert_eq!(store.active.as_deref(), Some("build"));
        assert_eq!(store.endpoints.len(), 2);

        select_remote_endpoint_at(&path, Some("staging")).expect("select staging");
        assert_eq!(
            load_remote_store_from(&path)
                .expect("reload")
                .active
                .as_deref(),
            Some("staging")
        );

        assert!(remove_remote_endpoint_at(&path, "build").expect("remove build"));
        let store = load_remote_store_from(&path).expect("reload after remove");
        assert_eq!(store.endpoints.len(), 1);
        assert_eq!(store.active.as_deref(), Some("staging"));

        assert!(remove_remote_endpoint_at(&path, "staging").expect("remove active"));
        let store = load_remote_store_from(&path).expect("reload after removing active");
        assert!(store.endpoints.is_empty());
        assert_eq!(store.active, None);

        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn clearing_keeps_named_profiles_but_removes_a_legacy_file() {
        let legacy = remote_store_path("clear-legacy");
        std::fs::write(
            &legacy,
            serde_json::to_vec(&ssh_target("build.example.com")).expect("serialize"),
        )
        .expect("write legacy config");
        clear_default_remote_at(&legacy).expect("clear legacy");
        assert!(!legacy.exists(), "legacy file should be removed");

        let profiles = remote_store_path("clear-profiles");
        save_remote_endpoint_to(&profiles, &endpoint("build"), true).expect("save");
        clear_default_remote_at(&profiles).expect("clear profiles");
        let store = load_remote_store_from(&profiles).expect("reload");
        assert_eq!(store.active, None);
        assert_eq!(store.endpoints.len(), 1, "profile must survive");

        let _ = std::fs::remove_dir_all(legacy.parent().expect("parent"));
        let _ = std::fs::remove_dir_all(profiles.parent().expect("parent"));
    }

    #[test]
    fn invalid_endpoint_profiles_are_rejected() {
        let path = remote_store_path("invalid");

        let empty_name = RemoteEndpoint::new("  ", ssh_target("build.example.com").clone());
        let err =
            save_remote_endpoint_to(&path, &empty_name, true).expect_err("empty name rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let mut relative = endpoint("relative");
        relative.target.remote_socket = PathBuf::from(".symbiote/symd.sock");
        let err =
            save_remote_endpoint_to(&path, &relative, true).expect_err("relative socket rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        // A hand-edited duplicate name is rejected when the file is read.
        let duplicate = r#"{"version":1,"active":"a","endpoints":[
                {"name":"a","host":"a.example.com","remote_socket":"/tmp/symd.sock"},
                {"name":"a","host":"b.example.com","remote_socket":"/tmp/symd.sock"}
            ]}"#;
        std::fs::write(&path, duplicate).expect("write duplicate file");
        let err = load_remote_store_from(&path).expect_err("duplicate names rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn selecting_an_unknown_endpoint_fails() {
        let path = remote_store_path("unknown");
        save_remote_endpoint_to(&path, &endpoint("build"), true).expect("save");
        let err = select_remote_endpoint_at(&path, Some("nope")).expect_err("unknown rejected");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[cfg(unix)]
    #[test]
    fn profile_store_is_private_on_disk() {
        use std::os::unix::fs::PermissionsExt;

        let path = remote_store_path("permissions");
        std::fs::remove_dir(path.parent().expect("parent")).expect("start without directory");
        save_remote_endpoint_to(&path, &endpoint("build"), true).expect("save");
        let file_mode = std::fs::metadata(&path)
            .expect("file metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "profile store must not be world readable");
        let dir_mode = std::fs::metadata(path.parent().expect("parent"))
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "config directory must be private");
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn endpoint_names_reject_control_characters_and_long_values() {
        let path = remote_store_path("names");
        let long = "x".repeat(65);
        for bad in ["bad\nname", " leading", "trailing ", long.as_str()] {
            let mut profile = endpoint("ok");
            profile.name = bad.to_string();
            assert!(
                save_remote_endpoint_to(&path, &profile, true).is_err(),
                "name {bad:?} should be rejected"
            );
        }
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }
}
