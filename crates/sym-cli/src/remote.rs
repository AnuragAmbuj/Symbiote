//! Local-side management of the remote daemon: install, supervision, start,
//! stop, restart, and logs.
//!
//! This deliberately does not add `remote.setup` to the daemon command
//! manifest: it uploads and runs the daemon binary on a different machine.
//! Every step runs from the local CLI with the user's normal OpenSSH
//! configuration, and the daemon itself is only spoken to through the same
//! forwarded socket local clients use.
//!
//! On the server, `symd` runs under a per-user supervisor — a systemd user unit
//! on Linux or a launchd LaunchAgent on macOS — so it survives a reboot and is
//! restarted after a crash. No `nohup` background process is involved.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use sym_protocol::{Client, Response, SshTarget, save_default_remote};

pub const USAGE: &str = "Usage: sym remote setup --host HOST [--name NAME] [--remote-socket PATH] [--binary PATH] [--sym-binary PATH] [--install-dir PATH] [--service-dir PATH] [--port PORT] [--identity-file PATH] [--ssh-config PATH] [--no-cli] [--with-agent] [--no-select] [--no-start]\n       sym remote setup --box ID [same options]\n       sym remote list | use NAME | use local | remove NAME | status | local | start | stop | restart | logs [--lines N]";

const SYSTEMD_UNIT: &str = "symbiote-symd.service";
const LAUNCHD_LABEL: &str = "dev.symbiote.symd";
const READY_TIMEOUT: Duration = Duration::from_secs(12);
/// Unix-socket (stream-local) forwarding appeared in OpenSSH 6.7.
const MIN_STREAM_LOCAL_OPENSSH: (u32, u32) = (6, 7);

/// The server-side agent hook, shipped verbatim with the CLI.
const AGENT_HOOK: &str = include_str!("../../../hooks/sym-agent-hook.sh");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Options {
    pub host: String,
    pub name: Option<String>,
    pub from_box: Option<String>,
    pub socket: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub sym_binary: Option<PathBuf>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
    pub ssh_config: Option<PathBuf>,
    pub install_dir: Option<PathBuf>,
    pub service_dir: Option<PathBuf>,
    pub select: bool,
    pub no_start: bool,
    pub no_cli: bool,
    pub with_agent: bool,
}

/// The per-user supervisor a remote daemon runs under.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Supervisor {
    Systemd,
    Launchd,
}

impl Supervisor {
    fn describe(self) -> &'static str {
        match self {
            Self::Systemd => "systemd user unit symbiote-symd.service",
            Self::Launchd => "launchd LaunchAgent dev.symbiote.symd",
        }
    }
}

/// The installed service definition and the paths it points at.
struct Service {
    supervisor: Supervisor,
    socket: PathBuf,
    log: PathBuf,
    dir: PathBuf,
}

impl Service {
    fn resolve(target: &SshTarget, home: &str, dir: Option<&Path>) -> Result<Self, String> {
        let output = ssh_output(target, "uname -s")?;
        let os = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let supervisor = match os.as_str() {
            "Linux" => Supervisor::Systemd,
            "Darwin" => Supervisor::Launchd,
            other => {
                return Err(format!(
                    "remote host reports `{other}`; supervised symd setup supports Linux (systemd user units) and macOS (launchd)"
                ));
            }
        };
        let dir = dir.map(Path::to_path_buf).unwrap_or_else(|| {
            PathBuf::from(match supervisor {
                Supervisor::Systemd => format!("{home}/.config/systemd/user"),
                Supervisor::Launchd => format!("{home}/Library/LaunchAgents"),
            })
        });
        validate_remote_path("service directory", &dir)?;
        Ok(Self {
            supervisor,
            socket: target.remote_socket.clone(),
            log: PathBuf::from(format!("{home}/.symbiote/symd.log")),
            dir,
        })
    }

    fn unit_path(&self) -> PathBuf {
        self.dir.join(match self.supervisor {
            Supervisor::Systemd => SYSTEMD_UNIT,
            Supervisor::Launchd => "dev.symbiote.symd.plist",
        })
    }

    fn unit_text(&self, binary: &Path) -> String {
        match self.supervisor {
            Supervisor::Systemd => format!(
                "[Unit]\n\
                 Description=Symbiote workspace daemon\n\
                 After=default.target\n\
                 \n\
                 [Service]\n\
                 Type=simple\n\
                 ExecStart={binary} --socket {socket}\n\
                 Restart=on-failure\n\
                 RestartSec=2\n\
                 StandardOutput=append:{log}\n\
                 StandardError=append:{log}\n\
                 \n\
                 [Install]\n\
                 WantedBy=default.target\n",
                binary = systemd_escape(&binary.display().to_string()),
                socket = systemd_escape(&self.socket.display().to_string()),
                log = systemd_escape(&self.log.display().to_string()),
            ),
            Supervisor::Launchd => format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{binary}</string>
    <string>--socket</string>
    <string>{socket}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#,
                label = LAUNCHD_LABEL,
                binary = xml_escape(&binary.display().to_string()),
                socket = xml_escape(&self.socket.display().to_string()),
                log = xml_escape(&self.log.display().to_string()),
            ),
        }
    }

    fn install_command(&self, binary: &Path) -> String {
        let unit = self.unit_path();
        let mut command = format!(
            "mkdir -p {dir} && printf %s {text} > {unit} && chmod 600 {unit}",
            dir = shell_quote(&self.dir.to_string_lossy()),
            text = shell_quote(&self.unit_text(binary)),
            unit = shell_quote(&unit.to_string_lossy()),
        );
        if self.supervisor == Supervisor::Systemd {
            command.push_str(
                " && systemctl --user daemon-reload && systemctl --user enable symbiote-symd.service",
            );
        }
        command
    }

    fn start_command(&self) -> String {
        match self.supervisor {
            Supervisor::Systemd => "systemctl --user start symbiote-symd.service".to_string(),
            Supervisor::Launchd => self.launchctl_command(""),
        }
    }

    fn restart_command(&self) -> String {
        match self.supervisor {
            Supervisor::Systemd => "systemctl --user restart symbiote-symd.service".to_string(),
            // bootout followed by an immediate bootstrap races launchd's
            // teardown and fails with "Bootstrap failed: 5"; kickstart is the
            // reload path for a job that is already loaded.
            Supervisor::Launchd => self.launchctl_command("-k "),
        }
    }

    /// Start (or restart) a loaded launchd agent, bootstrapping it if `remote
    /// stop` unloaded it.
    fn launchctl_command(&self, kickstart_args: &str) -> String {
        format!(
            "launchctl print gui/$(id -u)/{LAUNCHD_LABEL} >/dev/null 2>&1 && launchctl kickstart {kickstart_args}gui/$(id -u)/{LAUNCHD_LABEL} || launchctl bootstrap gui/$(id -u) {plist}",
            plist = shell_quote(&self.unit_path().to_string_lossy())
        )
    }

    fn stop_command(&self) -> String {
        match self.supervisor {
            // A missing unit is not an error; the daemon probe below decides.
            Supervisor::Systemd => {
                "systemctl --user stop symbiote-symd.service 2>/dev/null || true".to_string()
            }
            Supervisor::Launchd => {
                format!("launchctl bootout gui/$(id -u)/{LAUNCHD_LABEL} >/dev/null 2>&1 || true")
            }
        }
    }

    fn logs_command(&self, lines: u32) -> String {
        format!(
            "tail -n {lines} {}",
            shell_quote(&self.log.to_string_lossy())
        )
    }
}

pub fn run(options: Options, out: &mut dyn io::Write) -> Result<(), String> {
    validate_host(&options.host)?;

    let binary_given = options.binary.is_some();
    let local_binary = match &options.binary {
        Some(path) => path.clone(),
        None => find_symd_binary()?,
    };
    if !local_binary.is_file() {
        return Err(format!(
            "symd binary not found at {}; pass --binary PATH to a compatible executable",
            local_binary.display()
        ));
    }
    let sym_binary_given = options.sym_binary.is_some();
    let local_sym = if options.no_cli {
        None
    } else {
        let path = match &options.sym_binary {
            Some(path) => path.clone(),
            None => find_sym_cli_binary(&local_binary)?,
        };
        if !path.is_file() {
            return Err(format!(
                "sym binary not found at {}; pass --sym-binary PATH to a compatible executable or --no-cli to skip it",
                path.display()
            ));
        }
        Some(path)
    };
    if options.with_agent && local_sym.is_none() {
        return Err(
            "--with-agent needs the sym CLI on the server; drop --no-cli or pass --sym-binary PATH"
                .to_string(),
        );
    }

    // Unix-socket forwarding needs OpenSSH >= 6.7; fail before uploading anything.
    ensure_stream_local_supported(&local_ssh_version()?)?;

    let target = SshTarget {
        host: options.host.clone(),
        remote_socket: options.socket.clone().unwrap_or_default(),
        port: options.port,
        identity_file: options.identity_file.clone(),
        ssh_config: options.ssh_config.clone(),
    };
    let remote_home = remote_home(&target)?;
    let mut target = target;
    if target.remote_socket.as_os_str().is_empty() {
        target.remote_socket = PathBuf::from(format!("{remote_home}/.symbiote/symd.sock"));
    }
    let remote_socket = target.remote_socket.clone();
    let install_dir = options
        .install_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{remote_home}/.local/bin")));
    validate_remote_path("remote socket", &remote_socket)?;
    validate_remote_path("remote install directory", &install_dir)?;
    validate_socket(&target.remote_socket)?;

    let auto_sym = local_sym.is_some() && !sym_binary_given;
    if (!binary_given || auto_sym) && !remote_platform_matches(&target)? {
        return Err(format!(
            "local {} built for {}-{} but {} reports a different platform; build/provide matching binaries with --binary PATH or --sym-binary PATH",
            if binary_given {
                "sym"
            } else if auto_sym {
                "symd/sym"
            } else {
                "symd"
            },
            std::env::consts::OS,
            std::env::consts::ARCH,
            target.host
        ));
    }

    let _ = writeln!(
        out,
        "Preparing remote symd on {} at {}",
        target.host,
        remote_socket.display()
    );
    let socket_parent = remote_socket
        .parent()
        .ok_or_else(|| "remote socket path has no parent directory".to_string())?;
    let prepare = format!(
        "mkdir -p {home_symbiote} {install_dir} {socket_parent} && chmod 700 {home_symbiote}",
        home_symbiote = shell_quote(&format!("{remote_home}/.symbiote")),
        install_dir = shell_quote(&install_dir.to_string_lossy()),
        socket_parent = shell_quote(&socket_parent.to_string_lossy())
    );
    ssh_output(&target, &prepare)?;

    let staged = staged_path(&install_dir, std::process::id());
    scp_upload(&target, &local_binary, &staged)?;
    let installed = install_dir.join("symd");
    let install = format!(
        "chmod 755 {staged} && mv -f {staged} {installed}",
        staged = shell_quote(&staged.to_string_lossy()),
        installed = shell_quote(&installed.to_string_lossy())
    );
    ssh_output(&target, &install)?;

    let installed_sym = match &local_sym {
        Some(local_sym) => {
            let staged = staged_binary_path(&install_dir, "sym", std::process::id());
            scp_upload(&target, local_sym, &staged)?;
            let installed_sym = install_dir.join("sym");
            let install = format!(
                "chmod 755 {staged} && mv -f {staged} {installed}",
                staged = shell_quote(&staged.to_string_lossy()),
                installed = shell_quote(&installed_sym.to_string_lossy())
            );
            ssh_output(&target, &install)?;
            let _ = writeln!(out, "Installed sym CLI at {}", installed_sym.display());
            Some(installed_sym)
        }
        None => None,
    };

    let service = Service::resolve(&target, &remote_home, options.service_dir.as_deref())?;
    ssh_output(&target, &service.install_command(&installed))?;
    if service.supervisor == Supervisor::Systemd {
        // Without lingering, a user manager stops when the last session ends.
        let _ = ssh_output(
            &target,
            "(loginctl enable-linger \"$(id -un)\" >/dev/null 2>&1 || true)",
        );
    }

    if daemon_responds(&target) {
        let _ = writeln!(
            out,
            "A daemon is already answering; the {} was installed and enabled, but the running daemon was left as-is. Run `sym remote restart` to put it under supervision.",
            service.supervisor.describe()
        );
    } else if options.no_start {
        let _ = writeln!(
            out,
            "Installed {} and the {} without starting it (--no-start); `sym remote start` starts it.",
            installed.display(),
            service.supervisor.describe()
        );
    } else {
        ssh_output(&target, &service.start_command())?;
        if !wait_until_ready(&target, READY_TIMEOUT) {
            return Err(format!(
                "installed and started symd on {}, but it did not answer at {};{}",
                target.host,
                remote_socket.display(),
                remote_log_tail(&target, &service.log)
            ));
        }
        let _ = writeln!(
            out,
            "Remote symd is ready ({}).",
            service.supervisor.describe()
        );
    }

    let _ = writeln!(
        out,
        "Remote endpoint: SYMBIOTE_SSH_HOST={} SYMBIOTE_REMOTE_SOCKET={}",
        target.host,
        remote_socket.display()
    );

    if options.with_agent {
        let installed_sym = installed_sym
            .as_deref()
            .ok_or_else(|| "--with-agent needs the installed sym CLI".to_string())?;
        configure_agent(&target, &remote_home, installed_sym, &remote_socket, out)?;
    }

    if options.select {
        let saved = match options.name.as_deref() {
            Some(name) => sym_protocol::save_remote_endpoint(
                &sym_protocol::RemoteEndpoint::new(name, target.clone()),
                true,
            ),
            None => save_default_remote(&target),
        };
        saved.map_err(|err| {
            format!("daemon is ready, but saving the default remote failed: {err}")
        })?;
        let _ = writeln!(
            out,
            "Saved this server as the default target for local sym clients; `sym remote local` switches back."
        );
    }
    Ok(())
}

/// Write the server-side agent configuration: an env file, an MCP server entry,
/// the status hook, and the `symbiote-terminal` skill.
///
/// Everything is written over the same SSH connection settings as the daemon
/// install, and only files under the user's home directory are touched.
fn configure_agent(
    target: &SshTarget,
    remote_home: &str,
    installed_sym: &Path,
    socket: &Path,
    out: &mut dyn io::Write,
) -> Result<(), String> {
    let socket_text = socket.to_string_lossy();
    let sym_text = installed_sym.to_string_lossy();
    let env_path = PathBuf::from(format!("{remote_home}/.symbiote/agent-env.sh"));
    let mcp_path = PathBuf::from(format!("{remote_home}/.symbiote/agent-mcp.json"));
    let hook_path = PathBuf::from(format!("{remote_home}/.symbiote/hooks/sym-agent-hook.sh"));
    let skill_path = PathBuf::from(format!(
        "{remote_home}/.agents/skills/symbiote-terminal/SKILL.md"
    ));

    for (what, path) in [
        ("agent env file", &env_path),
        ("agent MCP config", &mcp_path),
        ("agent hook", &hook_path),
        ("agent skill", &skill_path),
    ] {
        validate_remote_path(what, path)?;
    }

    write_remote_file(
        target,
        &env_path,
        "600",
        agent_env_text(&socket_text).as_bytes(),
    )?;
    write_remote_file(
        target,
        &mcp_path,
        "644",
        agent_mcp_text(&sym_text, &socket_text).as_bytes(),
    )?;
    write_remote_file(target, &hook_path, "755", AGENT_HOOK.as_bytes())?;

    let output = ssh_output(target, &format!("{} skill", shell_quote(&sym_text)))
        .map_err(|err| format!("cannot render the agent skill on {}: {err}", target.host))?;
    if output.stdout.is_empty() {
        return Err(format!(
            "`{} skill` on {} printed nothing; cannot write {}",
            installed_sym.display(),
            target.host,
            skill_path.display()
        ));
    }
    write_remote_file(target, &skill_path, "644", &output.stdout)?;

    for line in [
        format!("Agent configuration written on {}:", target.host),
        format!("  env file:   {}", env_path.display()),
        format!("  MCP config: {}", mcp_path.display()),
        format!("  hook:       {}", hook_path.display()),
        format!("  skill:      {}", skill_path.display()),
    ] {
        let _ = writeln!(out, "{line}");
    }
    let _ = writeln!(
        out,
        "Source {} in agent shells to target this daemon.",
        env_path.display()
    );
    Ok(())
}

fn agent_env_text(socket: &str) -> String {
    format!("export SYMBIOTE_SOCKET={}\n", shell_quote(socket))
}

fn agent_mcp_text(sym: &str, socket: &str) -> String {
    let config = serde_json::json!({
        "mcpServers": {
            "symbiote": {
                "command": sym,
                "args": ["mcp"],
                "env": { "SYMBIOTE_SOCKET": socket }
            }
        }
    });
    let mut text = serde_json::to_string_pretty(&config)
        .expect("agent MCP configuration is made only of JSON-safe values");
    text.push('\n');
    text
}

fn write_remote_file(
    target: &SshTarget,
    path: &Path,
    mode: &str,
    content: &[u8],
) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("remote path {} has no parent directory", path.display()))?;
    let command = format!(
        "mkdir -p {parent} && cat > {path} && chmod {mode} {path}",
        parent = shell_quote(&parent.to_string_lossy()),
        path = shell_quote(&path.to_string_lossy()),
    );
    ssh_with_stdin(target, &command, content).map(|_| ())
}

/// Start the remote daemon under its supervisor and wait until it answers.
pub fn start(target: &SshTarget, out: &mut dyn io::Write) -> Result<(), String> {
    let remote_home = remote_home(target)?;
    let service = Service::resolve(target, &remote_home, None)?;
    ssh_output(target, &service.start_command())?;
    if !wait_until_ready(target, READY_TIMEOUT) {
        return Err(format!(
            "started the {} on {}, but symd did not answer at {};{}",
            service.supervisor.describe(),
            target.host,
            target.remote_socket.display(),
            remote_log_tail(target, &service.log)
        ));
    }
    let _ = writeln!(
        out,
        "symd is running on {} under {}.",
        target.host,
        service.supervisor.describe()
    );
    Ok(())
}

/// Stop the remote daemon: the supervisor first, so it cannot restart the
/// daemon, then any daemon that was started outside the supervisor.
pub fn stop(target: &SshTarget, out: &mut dyn io::Write) -> Result<(), String> {
    let remote_home = remote_home(target)?;
    let service = Service::resolve(target, &remote_home, None)?;
    ssh_output(target, &service.stop_command())?;
    if let Ok(mut client) = Client::connect_ssh_quiet(target) {
        let _ = client.shutdown();
    }
    thread::sleep(Duration::from_millis(400));
    if daemon_responds(target) {
        return Err(format!(
            "symd on {} is still answering after stop; check `sym remote logs`",
            target.host
        ));
    }
    let _ = writeln!(
        out,
        "Stopped symd on {} ({}).",
        target.host,
        service.supervisor.describe()
    );
    Ok(())
}

/// Restart the remote daemon under its supervisor.
pub fn restart(target: &SshTarget, out: &mut dyn io::Write) -> Result<(), String> {
    let remote_home = remote_home(target)?;
    let service = Service::resolve(target, &remote_home, None)?;
    // A daemon started by hand (or by the older nohup setup) is not known to
    // the supervisor and still holds the socket, so stop it before starting.
    if let Ok(mut client) = Client::connect_ssh_quiet(target) {
        let _ = client.shutdown();
        thread::sleep(Duration::from_millis(400));
    }
    ssh_output(target, &service.restart_command())?;
    if !wait_until_ready(target, READY_TIMEOUT) {
        return Err(format!(
            "restarted the {} on {}, but symd did not answer at {};{}",
            service.supervisor.describe(),
            target.host,
            target.remote_socket.display(),
            remote_log_tail(target, &service.log)
        ));
    }
    let _ = writeln!(
        out,
        "Restarted symd on {} under {}.",
        target.host,
        service.supervisor.describe()
    );
    Ok(())
}

/// Print the tail of the remote daemon log.
pub fn logs(target: &SshTarget, lines: u32, out: &mut dyn io::Write) -> Result<(), String> {
    let remote_home = remote_home(target)?;
    let service = Service::resolve(target, &remote_home, None)?;
    let output = ssh_output(target, &service.logs_command(lines)).map_err(|err| {
        format!(
            "cannot read the daemon log {} on {}: {err}",
            service.log.display(),
            target.host
        )
    })?;
    out.write_all(&output.stdout).map_err(|err| err.to_string())
}

fn staged_path(install_dir: &Path, pid: u32) -> PathBuf {
    staged_binary_path(install_dir, "symd", pid)
}

fn staged_binary_path(install_dir: &Path, name: &str, pid: u32) -> PathBuf {
    install_dir.join(format!(".{name}-new-{pid}"))
}

fn remote_home(target: &SshTarget) -> Result<String, String> {
    let output = ssh_output(target, "printf %s \"$HOME\"")?;
    let home = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !home.starts_with('/') || home.chars().any(char::is_whitespace) {
        return Err(format!(
            "could not determine a safe absolute remote home directory for {}",
            target.host
        ));
    }
    Ok(home)
}

fn remote_platform_matches(target: &SshTarget) -> Result<bool, String> {
    let output = ssh_output(target, "uname -s; uname -m")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let os = lines.next().unwrap_or_default().trim();
    let arch = lines.next().unwrap_or_default().trim();
    Ok(same_target_platform(os, arch))
}

fn remote_log_tail(target: &SshTarget, log: &Path) -> String {
    let command = format!(
        "tail -n 20 {} 2>/dev/null || true",
        shell_quote(&log.to_string_lossy())
    );
    match ssh_output(target, &command) {
        Ok(output) => {
            let tail = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if tail.is_empty() {
                format!(
                    " inspect {} on the server for the daemon log",
                    log.display()
                )
            } else {
                format!(" daemon log {}:\n{tail}", log.display())
            }
        }
        Err(_) => format!(
            " inspect {} on the server for the daemon log",
            log.display()
        ),
    }
}

fn daemon_responds(target: &SshTarget) -> bool {
    let Ok(mut client) = Client::connect_ssh_quiet(target) else {
        return false;
    };
    let _ = client.set_read_timeout(Some(Duration::from_secs(3)));
    matches!(client.hello("sym-remote"), Ok(Response::Welcome { .. }))
}

fn wait_until_ready(target: &SshTarget, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if daemon_responds(target) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn validate_socket(path: &Path) -> Result<(), String> {
    if path
        .as_os_str()
        .to_string_lossy()
        .chars()
        .any(|c| c.is_whitespace() || c == ':')
    {
        return Err("remote socket paths cannot contain whitespace or ':' with OpenSSH stream-local forwarding".to_string());
    }
    if !path.is_absolute() {
        return Err("remote socket path must be absolute".to_string());
    }
    Ok(())
}

fn validate_remote_path(what: &str, path: &Path) -> Result<(), String> {
    let text = path.as_os_str().to_string_lossy();
    if !path.is_absolute() {
        return Err(format!("{what} must be an absolute path"));
    }
    if text.chars().any(|c| c.is_whitespace() || c == ':') {
        return Err(format!("{what} cannot contain whitespace or ':'"));
    }
    Ok(())
}

fn validate_host(host: &str) -> Result<(), String> {
    if host.trim().is_empty()
        || host.starts_with('-')
        || host.contains(':')
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(
            "host must be a hostname or SSH config alias (not an option or scp path)".into(),
        );
    }
    Ok(())
}

fn normalize_arch(arch: &str) -> &str {
    match arch {
        "x86_64" | "amd64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        other => other,
    }
}

fn same_target_platform(remote_os: &str, remote_arch: &str) -> bool {
    let os_matches = match std::env::consts::OS {
        "macos" => remote_os == "Darwin",
        "linux" => remote_os == "Linux",
        _ => false,
    };
    os_matches && normalize_arch(remote_arch) == normalize_arch(std::env::consts::ARCH)
}

fn find_symd_binary() -> Result<PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|err| format!("cannot locate sym executable: {err}"))?;
    let sibling = exe.with_file_name(if cfg!(windows) { "symd.exe" } else { "symd" });
    if sibling.is_file() {
        return Ok(sibling);
    }
    Err(format!(
        "no symd binary next to {}; build/install symd or pass --binary PATH",
        exe.display()
    ))
}

/// The `sym` binary shipped alongside the resolved `symd` binary.
fn find_sym_cli_binary(symd: &Path) -> Result<PathBuf, String> {
    let sibling = symd.with_file_name(if cfg!(windows) { "sym.exe" } else { "sym" });
    if sibling.is_file() {
        return Ok(sibling);
    }
    Err(format!(
        "no sym binary next to the symd binary at {}; pass --sym-binary PATH or --no-cli",
        symd.display()
    ))
}

/// Read the local OpenSSH version. `ssh -V` writes to stderr on every release.
fn local_ssh_version() -> Result<String, String> {
    let output = Command::new("ssh")
        .arg("-V")
        .output()
        .map_err(|err| format!("cannot run `ssh -V`: {err}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if text.trim().is_empty() {
        return Err(
            "`ssh -V` printed no version; cannot verify OpenSSH stream-local forwarding support"
                .to_string(),
        );
    }
    Ok(text)
}

fn parse_openssh_version(text: &str) -> Result<(u32, u32), String> {
    let detail = text.trim();
    let start = text.find("OpenSSH_").ok_or_else(|| {
        format!(
            "cannot determine the OpenSSH version from `ssh -V` output {detail:?}; stream-local (Unix-socket) forwarding needs OpenSSH >= {}.{}",
            MIN_STREAM_LOCAL_OPENSSH.0, MIN_STREAM_LOCAL_OPENSSH.1
        )
    })?;
    let token = text[start + "OpenSSH_".len()..]
        .split(|character: char| character.is_whitespace() || character == ',')
        .next()
        .unwrap_or_default();
    let numeric = token.split('p').next().unwrap_or_default();
    let mut parts = numeric.split('.');
    let parse = |part: Option<&str>, which: &str| -> Result<u32, String> {
        part.filter(|part| !part.is_empty())
            .ok_or_else(|| {
                format!(
                    "cannot read the {which} number in OpenSSH version {token:?} from `ssh -V` output"
                )
            })?
            .parse::<u32>()
            .map_err(|_| {
                format!(
                    "cannot read the {which} number in OpenSSH version {token:?} from `ssh -V` output"
                )
            })
    };
    let major = parse(parts.next(), "major")?;
    let minor = parse(parts.next(), "minor")?;
    Ok((major, minor))
}

/// Require OpenSSH >= 6.7, the first release with stream-local forwarding.
fn ensure_stream_local_supported(version_text: &str) -> Result<(), String> {
    let (major, minor) = parse_openssh_version(version_text)?;
    if (major, minor) < MIN_STREAM_LOCAL_OPENSSH {
        return Err(format!(
            "OpenSSH {major}.{minor} does not support stream-local (Unix-socket) forwarding; `sym remote setup` tunnels need OpenSSH >= {}.{}. Upgrade OpenSSH and check `ssh -V`",
            MIN_STREAM_LOCAL_OPENSSH.0, MIN_STREAM_LOCAL_OPENSSH.1
        ));
    }
    Ok(())
}

fn ssh_base(target: &SshTarget) -> Command {
    let mut command = Command::new("ssh");
    command.arg("-o").arg("BatchMode=yes");
    if let Some(port) = target.port {
        command.arg("-p").arg(port.to_string());
    }
    if let Some(identity) = &target.identity_file {
        command.arg("-i").arg(identity);
    }
    if let Some(config) = &target.ssh_config {
        command.arg("-F").arg(config);
    }
    command.arg(&target.host);
    command
}

fn ssh_output(target: &SshTarget, remote_command: &str) -> Result<Output, String> {
    let output = ssh_base(target)
        .arg(remote_command)
        .output()
        .map_err(|err| format!("cannot run ssh: {err}"))?;
    check_output("ssh", &target.host, output)
}

/// Run a remote command with `input` piped to its stdin, used to write files
/// without embedding their contents in a command line.
fn ssh_with_stdin(
    target: &SshTarget,
    remote_command: &str,
    input: &[u8],
) -> Result<Output, String> {
    let mut child = ssh_base(target)
        .arg(remote_command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("cannot run ssh: {err}"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "cannot open ssh stdin".to_string())?
        .write_all(input)
        .map_err(|err| format!("cannot write to ssh stdin: {err}"))?;
    let output = child
        .wait_with_output()
        .map_err(|err| format!("cannot wait for ssh: {err}"))?;
    check_output("ssh", &target.host, output)
}

fn scp_upload(target: &SshTarget, local: &Path, remote_path: &Path) -> Result<(), String> {
    let mut command = Command::new("scp");
    command.arg("-o").arg("BatchMode=yes");
    if let Some(port) = target.port {
        command.arg("-P").arg(port.to_string());
    }
    if let Some(identity) = &target.identity_file {
        command.arg("-i").arg(identity);
    }
    if let Some(config) = &target.ssh_config {
        command.arg("-F").arg(config);
    }
    let output = command
        .arg(local)
        .arg(format!("{}:{}", target.host, remote_path.display()))
        .output()
        .map_err(|err| format!("cannot run scp: {err}"))?;
    check_output("scp", &target.host, output).map(|_| ())
}

fn check_output(tool: &str, host: &str, output: Output) -> Result<Output, String> {
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(format!(
        "{tool} to {host} failed ({}): {}",
        output.status,
        if stderr.is_empty() {
            "no details"
        } else {
            &stderr
        }
    ))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `%` starts a specifier in systemd unit values; `%%` is a literal percent.
fn systemd_escape(value: &str) -> String {
    value.replace('%', "%%")
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(supervisor: Supervisor) -> Service {
        Service {
            supervisor,
            socket: PathBuf::from("/home/me/.symbiote/symd.sock"),
            log: PathBuf::from("/home/me/.symbiote/symd.log"),
            dir: PathBuf::from(match supervisor {
                Supervisor::Systemd => "/home/me/.config/systemd/user",
                Supervisor::Launchd => "/home/me/Library/LaunchAgents",
            }),
        }
    }

    #[test]
    fn rejects_option_like_and_scp_ambiguous_hosts() {
        for host in [
            "",
            "-oProxyCommand=bad",
            "host:remote",
            "host name",
            "host\nname",
        ] {
            assert!(validate_host(host).is_err(), "accepted {host:?}");
        }
        assert!(validate_host("deploy@build.example.com").is_ok());
        assert!(validate_host("build-alias").is_ok());
    }

    #[test]
    fn quotes_remote_socket_as_a_single_shell_argument() {
        assert_eq!(shell_quote("/tmp/a'b.sock"), "'/tmp/a'\\''b.sock'");
    }

    #[test]
    fn staged_binary_stays_inside_the_install_directory() {
        let staged = staged_path(Path::new("/home/me/.local/bin"), 4242);
        assert_eq!(staged, PathBuf::from("/home/me/.local/bin/.symd-new-4242"));
        assert_eq!(staged.parent(), Some(Path::new("/home/me/.local/bin")));
    }

    #[test]
    fn rejects_unsafe_remote_paths() {
        assert!(validate_remote_path("socket", Path::new("/run/user/1000/symd.sock")).is_ok());
        assert!(validate_remote_path("socket", Path::new("relative/symd.sock")).is_err());
        assert!(validate_remote_path("dir", Path::new("/home/me/my bin")).is_err());
        assert!(validate_remote_path("dir", Path::new("/home/me/a:b")).is_err());
    }

    #[test]
    fn maps_remote_platform_names_to_rust_target_names() {
        let os = if cfg!(target_os = "macos") {
            "Darwin"
        } else {
            "Linux"
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            other => other,
        };
        assert!(same_target_platform(os, arch));
        assert!(!same_target_platform("Plan9", arch));
    }

    #[test]
    fn systemd_unit_runs_the_installed_daemon_with_a_log_and_restart() {
        let service = service(Supervisor::Systemd);
        let text = service.unit_text(Path::new("/home/me/.local/bin/symd"));
        assert!(
            text.contains(
                "ExecStart=/home/me/.local/bin/symd --socket /home/me/.symbiote/symd.sock"
            )
        );
        assert!(text.contains("Restart=on-failure"));
        assert!(text.contains("StandardOutput=append:/home/me/.symbiote/symd.log"));
        assert!(text.contains("WantedBy=default.target"));
        assert!(!text.contains("nohup"), "{text}");

        let install = service.install_command(Path::new("/home/me/.local/bin/symd"));
        assert!(
            install.contains("systemctl --user daemon-reload"),
            "{install}"
        );
        assert!(
            install.contains("systemctl --user enable symbiote-symd.service"),
            "{install}"
        );
        assert_eq!(
            service.start_command(),
            "systemctl --user start symbiote-symd.service"
        );
        assert_eq!(
            service.restart_command(),
            "systemctl --user restart symbiote-symd.service"
        );
        assert_eq!(
            service.logs_command(25),
            "tail -n 25 '/home/me/.symbiote/symd.log'"
        );
    }

    #[test]
    fn launchd_agent_keeps_the_daemon_alive_and_writes_the_same_log() {
        let service = service(Supervisor::Launchd);
        let text = service.unit_text(Path::new("/Users/me/.local/bin/symd"));
        assert!(
            text.contains("<string>dev.symbiote.symd</string>"),
            "{text}"
        );
        assert!(
            text.contains("<string>/Users/me/.local/bin/symd</string>"),
            "{text}"
        );
        assert!(text.contains("<key>RunAtLoad</key>"), "{text}");
        assert!(text.contains("<key>SuccessfulExit</key>"), "{text}");
        assert!(text.contains("/home/me/.symbiote/symd.log"), "{text}");

        let start = service.start_command();
        assert!(
            start.contains("launchctl print gui/$(id -u)/dev.symbiote.symd"),
            "{start}"
        );
        assert!(
            start.contains("launchctl kickstart gui/$(id -u)/dev.symbiote.symd"),
            "{start}"
        );
        assert!(start.contains("launchctl bootstrap gui/$(id -u) '/home/me/Library/LaunchAgents/dev.symbiote.symd.plist'"), "{start}");
        assert!(
            service
                .restart_command()
                .contains("launchctl kickstart -k gui/$(id -u)/dev.symbiote.symd"),
            "{start}"
        );
        assert!(service.stop_command().contains("launchctl bootout"));
    }

    #[test]
    fn launchd_plist_escapes_paths_that_contain_markup() {
        let mut service = service(Supervisor::Launchd);
        service.socket = PathBuf::from("/Users/me/a&b/symd.sock");
        let text = service.unit_text(Path::new("/Users/me/bin/symd"));
        assert!(text.contains("/Users/me/a&amp;b/symd.sock"), "{text}");
        assert!(!text.contains("a&b"), "{text}");
    }

    #[test]
    fn agent_mcp_config_names_the_installed_sym_and_socket() {
        let text = agent_mcp_text("/home/me/.local/bin/sym", "/home/me/.symbiote/symd.sock");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &value["mcpServers"]["symbiote"];
        assert_eq!(server["command"], "/home/me/.local/bin/sym");
        assert_eq!(server["args"], serde_json::json!(["mcp"]));
        assert_eq!(
            server["env"]["SYMBIOTE_SOCKET"],
            "/home/me/.symbiote/symd.sock"
        );
        assert!(text.ends_with('\n'));
        assert!(
            text.contains("\n  \"mcpServers\""),
            "pretty-printed:\n{text}"
        );
    }

    #[test]
    fn agent_env_file_quotes_the_socket_for_the_shell() {
        assert_eq!(
            agent_env_text("/home/me/.symbiote/symd.sock"),
            "export SYMBIOTE_SOCKET='/home/me/.symbiote/symd.sock'\n"
        );
        assert_eq!(
            agent_env_text("/tmp/a'b.sock"),
            "export SYMBIOTE_SOCKET='/tmp/a'\\''b.sock'\n"
        );
    }

    #[test]
    fn rejects_unsafe_socket_paths_before_writing_agent_files() {
        assert!(validate_socket(Path::new("/home/me/.symbiote/symd.sock")).is_ok());
        assert!(validate_socket(Path::new("/home/me/my symd.sock")).is_err());
        assert!(validate_socket(Path::new("/home/me/a:b.sock")).is_err());
        assert!(validate_socket(Path::new("relative/symd.sock")).is_err());
    }

    #[test]
    fn parses_openssh_versions_from_ssh_v() {
        assert_eq!(
            parse_openssh_version("OpenSSH_9.8p1, LibreSSL 3.3.6").unwrap(),
            (9, 8)
        );
        assert_eq!(
            parse_openssh_version(
                "OpenSSH_7.2p2 Ubuntu-7.2p2-4ubuntu2.10, OpenSSL 1.0.2g  1 Mar 2016"
            )
            .unwrap(),
            (7, 2)
        );
        assert_eq!(parse_openssh_version("OpenSSH_6.6.1").unwrap(), (6, 6));
        assert_eq!(parse_openssh_version("OpenSSH_10.0").unwrap(), (10, 0));
    }

    #[test]
    fn rejects_malformed_or_missing_openssh_versions() {
        for text in [
            "",
            "Sun_SSH_1.1",
            "ssh: unknown option -- V",
            "OpenSSH_",
            "OpenSSH_x.y",
            "OpenSSH_9",
        ] {
            let err = parse_openssh_version(text).expect_err(text);
            assert!(err.contains("ssh -V"), "{err}");
        }
    }

    #[test]
    fn requires_openssh_6_7_for_stream_local_forwarding() {
        assert!(ensure_stream_local_supported("OpenSSH_6.7p1, OpenSSL 1.0.1").is_ok());
        assert!(ensure_stream_local_supported("OpenSSH_9.8p1, LibreSSL 3.3.6").is_ok());

        let old = ensure_stream_local_supported("OpenSSH_6.6.1").expect_err("6.6 is too old");
        assert!(old.contains("6.6"), "{old}");
        assert!(old.contains("ssh -V"), "{old}");
    }
}
