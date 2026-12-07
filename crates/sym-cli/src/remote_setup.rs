//! Local-only setup for installing `symd` on an SSH server.
//!
//! This deliberately does not add `remote.setup` to the daemon command
//! manifest: it uploads and starts the daemon binary on a different machine.
//! Every step runs from the local CLI with the user's normal OpenSSH
//! configuration, and the daemon itself is only spoken to through the same
//! forwarded socket local clients use.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

use sym_protocol::{Client, Response, SshTarget, save_default_remote};

pub const USAGE: &str = "Usage: sym remote setup --host HOST [--remote-socket PATH] [--binary PATH] [--install-dir PATH] [--port PORT] [--identity-file PATH] [--ssh-config PATH] [--no-select] [--no-start]";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Options {
    pub host: String,
    pub socket: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
    pub ssh_config: Option<PathBuf>,
    pub install_dir: Option<PathBuf>,
    pub select: bool,
    pub no_start: bool,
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

    let remote_home = remote_home(&options)?;
    let remote_socket = options
        .socket
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{remote_home}/.symbiote/symd.sock")));
    let install_dir = options
        .install_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{remote_home}/.local/bin")));
    validate_remote_path("remote socket", &remote_socket)?;
    validate_remote_path("remote install directory", &install_dir)?;

    let target = SshTarget {
        host: options.host.clone(),
        remote_socket: remote_socket.clone(),
        port: options.port,
        identity_file: options.identity_file.clone(),
        ssh_config: options.ssh_config.clone(),
    };
    validate_socket(&target.remote_socket)?;

    if !binary_given && !remote_platform_matches(&options)? {
        return Err(format!(
            "local symd is built for {}-{} but {} reports a different platform; build/provide a matching binary with --binary PATH",
            std::env::consts::OS,
            std::env::consts::ARCH,
            options.host
        ));
    }

    let _ = writeln!(
        out,
        "Preparing remote symd on {} at {}",
        options.host,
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
    ssh_output(&options, &prepare)?;

    let staged = staged_path(&install_dir, std::process::id());
    scp_upload(&options, &local_binary, &staged)?;
    let installed = install_dir.join("symd");
    let install = format!(
        "chmod 755 {staged} && mv -f {staged} {installed}",
        staged = shell_quote(&staged.to_string_lossy()),
        installed = shell_quote(&installed.to_string_lossy())
    );
    ssh_output(&options, &install)?;

    let running = daemon_responds(&target);
    if running {
        let _ = writeln!(out, "A daemon is already responding; it was left running.");
    } else if options.no_start {
        let _ = writeln!(
            out,
            "Installed {} without starting it (--no-start).",
            installed.display()
        );
    } else {
        let launch = format!(
            "(umask 077; nohup {binary} --socket {socket} </dev/null >>{log} 2>&1 &)",
            binary = shell_quote(&installed.to_string_lossy()),
            socket = shell_quote(&remote_socket.to_string_lossy()),
            log = shell_quote(&format!("{remote_home}/.symbiote/symd.log"))
        );
        ssh_output(&options, &launch)?;

        let deadline = Instant::now() + Duration::from_secs(12);
        let mut ready = false;
        while Instant::now() < deadline {
            if daemon_responds(&target) {
                ready = true;
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        if !ready {
            return Err(format!(
                "uploaded and started symd on {}, but it did not answer at {};{}",
                options.host,
                remote_socket.display(),
                remote_log_tail(&options, &remote_home)
            ));
        }
        let _ = writeln!(out, "Remote symd is ready.");
    }

    let _ = writeln!(
        out,
        "Remote endpoint: SYMBIOTE_SSH_HOST={} SYMBIOTE_REMOTE_SOCKET={}",
        options.host,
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

fn staged_path(install_dir: &Path, pid: u32) -> PathBuf {
    install_dir.join(format!(".symd-new-{pid}"))
}

fn remote_home(options: &Options) -> Result<String, String> {
    let output = ssh_output(options, "printf %s \"$HOME\"")?;
    let home = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !home.starts_with('/') || home.chars().any(char::is_whitespace) {
        return Err(format!(
            "could not determine a safe absolute remote home directory for {}",
            options.host
        ));
    }
    Ok(home)
}

fn remote_platform_matches(options: &Options) -> Result<bool, String> {
    let output = ssh_output(options, "uname -s; uname -m")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let os = lines.next().unwrap_or_default().trim();
    let arch = lines.next().unwrap_or_default().trim();
    Ok(same_target_platform(os, arch))
}

fn remote_log_tail(options: &Options, remote_home: &str) -> String {
    let log = format!("{remote_home}/.symbiote/symd.log");
    let command = format!("tail -n 20 {} 2>/dev/null || true", shell_quote(&log));
    match ssh_output(options, &command) {
        Ok(output) => {
            let tail = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if tail.is_empty() {
                format!(" inspect {log} on the server for the daemon log")
            } else {
                format!(" daemon log {log}:\n{tail}")
            }
        }
        Err(_) => format!(" inspect {log} on the server for the daemon log"),
    }
}

fn daemon_responds(target: &SshTarget) -> bool {
    let Ok(mut client) = Client::connect_ssh_quiet(target) else {
        return false;
    };
    let _ = client.set_read_timeout(Some(Duration::from_secs(3)));
    matches!(
        client.hello("sym-remote-setup"),
        Ok(Response::Welcome { .. })
    )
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

fn ssh_base(options: &Options) -> Command {
    let mut command = Command::new("ssh");
    command.arg("-o").arg("BatchMode=yes");
    if let Some(port) = options.port {
        command.arg("-p").arg(port.to_string());
    }
    if let Some(identity) = &options.identity_file {
        command.arg("-i").arg(identity);
    }
    if let Some(config) = &options.ssh_config {
        command.arg("-F").arg(config);
    }
    command.arg(&options.host);
    command
}

fn ssh_output(options: &Options, remote_command: &str) -> Result<Output, String> {
    let output = ssh_base(options)
        .arg(remote_command)
        .output()
        .map_err(|err| format!("cannot run ssh: {err}"))?;
    check_output("ssh", &options.host, output)
}

fn scp_upload(options: &Options, local: &Path, remote_path: &Path) -> Result<(), String> {
    let mut command = Command::new("scp");
    command.arg("-o").arg("BatchMode=yes");
    if let Some(port) = options.port {
        command.arg("-P").arg(port.to_string());
    }
    if let Some(identity) = &options.identity_file {
        command.arg("-i").arg(identity);
    }
    if let Some(config) = &options.ssh_config {
        command.arg("-F").arg(config);
    }
    let output = command
        .arg(local)
        .arg(format!("{}:{}", options.host, remote_path.display()))
        .output()
        .map_err(|err| format!("cannot run scp: {err}"))?;
    check_output("scp", &options.host, output).map(|_| ())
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
