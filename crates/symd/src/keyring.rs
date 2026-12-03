//! OS-native credential storage for Remote Box SSH passwords.
//!
//! Uses Keychain (`/usr/bin/security`) on macOS and Freedesktop Secret
//! Service (`secret-tool`) on Linux so passwords are never written to JSON
//! state or shell command lines.

use std::path::PathBuf;
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
const SERVICE: &str = "symbiote.ssh";

/// Store or update a password in the OS native keyring/keychain.
pub fn store_password(box_id: &str, password: &str) -> Result<(), String> {
    if box_id.is_empty() || password.is_empty() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/security")
            .args([
                "add-generic-password",
                "-U",
                "-a",
                box_id,
                "-s",
                SERVICE,
                "-w",
                password,
            ])
            .output()
            .map_err(|e| format!("macOS security CLI unavailable: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            return Err(format!("keychain store failed: {}", msg.trim()));
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label=Symbiote SSH",
                "service",
                "symbiote.ssh",
                "account",
                box_id,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("secret-tool unavailable: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(password.as_bytes());
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("secret-tool wait failed: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            return Err(format!("keyring store failed: {}", msg.trim()));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (box_id, password, Stdio::null());
        Err("OS keyring is not supported on this platform".to_string())
    }
}

/// Remove a stored password from the OS native keyring/keychain (best-effort).
pub fn delete_password(box_id: &str) {
    if box_id.is_empty() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-a", box_id, "-s", SERVICE])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", "symbiote.ssh", "account", box_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn symbiote_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".symbiote")
}

/// Ensure `~/.symbiote/ssh` exists for SSH ControlMaster sockets and return its path.
pub fn ensure_control_dir() -> PathBuf {
    let dir = symbiote_dir().join("ssh");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Write a `0700` `SSH_ASKPASS` helper script in `~/.symbiote/ssh-askpass.sh`
/// that fetches the password from the OS Keychain / Keyring using `$SYMBIOTE_KEYRING_BOX`.
pub fn ensure_askpass_script() -> Result<PathBuf, String> {
    let dir = symbiote_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("create symbiote dir {}: {e}", dir.display()))?;
    let path = dir.join("ssh-askpass.sh");

    #[cfg(target_os = "macos")]
    let script = "#!/bin/sh\nexec /usr/bin/security find-generic-password -a \"$SYMBIOTE_KEYRING_BOX\" -s \"symbiote.ssh\" -w 2>/dev/null\n";
    #[cfg(target_os = "linux")]
    let script = "#!/bin/sh\nexec secret-tool lookup service \"symbiote.ssh\" account \"$SYMBIOTE_KEYRING_BOX\" 2>/dev/null\n";
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let script = "#!/bin/sh\nexit 1\n";

    std::fs::write(&path, script)
        .map_err(|e| format!("write askpass script {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(path)
}
