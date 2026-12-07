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

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

use sym_protocol::{Client, Response, SshTarget, save_default_remote};

pub const USAGE: &str = "Usage: sym remote setup --host HOST [--remote-socket PATH] [--binary PATH] [--install-dir PATH] [--service-dir PATH] [--port PORT] [--identity-file PATH] [--ssh-config PATH] [--no-select] [--no-start]";

const SYSTEMD_UNIT: &str = "symbiote-symd.service";
const LAUNCHD_LABEL: &str = "dev.symbiote.symd";
const READY_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Options {
    pub host: String,
    pub socket: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
    pub ssh_config: Option<PathBuf>,
    pub install_dir: Option<PathBuf>,
    pub service_dir: Option<PathBuf>,
    pub select: bool,
    pub no_start: bool,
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

    if !binary_given && !remote_platform_matches(&target)? {
        return Err(format!(
            "local symd is built for {}-{} but {} reports a different platform; build/provide a matching binary with --binary PATH",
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
    if options.select {
        save_default_remote(&target).map_err(|err| {
            format!("daemon is ready, but saving the default remote failed: {err}")
        })?;
        let _ = writeln!(
            out,
            "Saved this server as the default target for local sym clients; `sym remote local` switches back."
        );
    }
    Ok(())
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
    install_dir.join(format!(".symd-new-{pid}"))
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
}
