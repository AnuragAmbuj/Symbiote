//! Mandatory crash reporting for Symbiote binaries (`sym-ui`, `symd`).
//!
//! Always enabled in both debug and release builds:
//! - Captures every Rust panic (location, thread, payload, full backtrace) to
//!   `~/.symbiote/crashes/<app>-panic-<ts>-<pid>.log`.
//! - Captures fatal Unix signals (`SIGSEGV`, `SIGABRT`, `SIGBUS`, `SIGILL`,
//!   `SIGTRAP`) to `~/.symbiote/crashes/<app>-signal-<sig>-<pid>.log` with
//!   native stack frames before re-raising the default signal action.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const GITHUB_REPO: &str = "AnuragAmbuj/Symbiote";

static INSTALLED: OnceLock<()> = OnceLock::new();
static BREADCRUMBS: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
#[cfg(unix)]
static SIGNAL_CRASH_PATH: OnceLock<std::ffi::CString> = OnceLock::new();

/// Record a user/UI action breadcrumb included automatically in crash reports.
pub fn record_breadcrumb(action: &str) {
    let buf = BREADCRUMBS.get_or_init(|| Mutex::new(VecDeque::with_capacity(16)));
    let Ok(mut guard) = buf.lock() else {
        return;
    };
    if guard.len() >= 15 {
        guard.pop_front();
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    guard.push_back(format!("[{ts}] {action}"));
}

fn recent_breadcrumbs() -> String {
    let Some(buf) = BREADCRUMBS.get() else {
        return String::new();
    };
    let Ok(guard) = buf.lock() else {
        return String::new();
    };
    guard.iter().cloned().collect::<Vec<_>>().join("\n")
}

/// Directory where crash reports are written (`$SYMBIOTE_CRASH_DIR` or `~/.symbiote/crashes`).
pub fn crashes_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SYMBIOTE_CRASH_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".symbiote").join("crashes")
}

/// Install mandatory panic and fatal-signal crash handlers for `app_name`.
/// Safe to call multiple times; subsequent calls are no-ops.
pub fn install(app_name: &'static str) {
    INSTALLED.get_or_init(|| {
        let dir = crashes_dir();
        let _ = fs::create_dir_all(&dir);

        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown>".to_string());
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "<non-string panic payload>".to_string()
            };
            let thread = std::thread::current();
            let thread_name = thread.name().unwrap_or("unnamed").to_string();
            let bt = std::backtrace::Backtrace::force_capture();
            let _ = write_panic_report(
                &crashes_dir(),
                app_name,
                &thread_name,
                &location,
                &payload,
                &bt.to_string(),
            );
            prev(info);
        }));

        #[cfg(unix)]
        install_signal_handlers(&dir, app_name);
    });
}

/// Write a panic crash report file into `dir` and return its path.
pub fn write_panic_report(
    dir: &Path,
    app_name: &str,
    thread_name: &str,
    location: &str,
    payload: &str,
    backtrace: &str,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();
    let path = dir.join(format!("{app_name}-panic-{ts}-{pid}.log"));
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)?;
    writeln!(file, "Symbiote Crash Report (Panic)")?;
    writeln!(file, "app: {app_name}")?;
    writeln!(file, "version: {}", env!("CARGO_PKG_VERSION"))?;
    writeln!(
        file,
        "os: {} ({})",
        std::env::consts::OS,
        std::env::consts::ARCH
    )?;
    writeln!(file, "pid: {pid}")?;
    writeln!(file, "timestamp_unix: {ts}")?;
    writeln!(file, "thread: {thread_name}")?;
    writeln!(file, "location: {location}")?;
    writeln!(file, "message: {payload}")?;
    let crumbs = recent_breadcrumbs();
    if !crumbs.is_empty() {
        writeln!(file, "\nprocedure:\n{crumbs}")?;
    }
    writeln!(file, "\nbacktrace:\n{backtrace}")?;
    file.flush()?;
    Ok(path)
}

/// A crash report waiting for user review and optional GitHub submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCrashReport {
    pub path: PathBuf,
    pub filename: String,
    pub summary: String,
    pub procedure: String,
    pub content: String,
}

/// GitHub CLI authentication state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GhAuthStatus {
    LoggedIn(String),
    NotLoggedIn,
    GhMissing,
}

/// List pending crash reports in [`crashes_dir()`], newest first.
pub fn list_pending_reports() -> Vec<PendingCrashReport> {
    list_pending_reports_in(&crashes_dir())
}

/// Testable seam for [`list_pending_reports`].
pub fn list_pending_reports_in(dir: &Path) -> Vec<PendingCrashReport> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, u64)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("log") {
                return None;
            }
            let mtime = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            Some((path, mtime))
        })
        .collect();
    files.sort_by_key(|item| std::cmp::Reverse(item.1));

    files
        .into_iter()
        .filter_map(|(path, _)| parse_pending_report(&path))
        .collect()
}

fn parse_pending_report(path: &Path) -> Option<PendingCrashReport> {
    let content = fs::read_to_string(path).ok()?;
    if content.trim().is_empty() {
        return None;
    }
    let filename = path.file_name()?.to_str()?.to_string();
    let msg = content
        .lines()
        .find_map(|l| l.strip_prefix("message: "))
        .or_else(|| content.lines().next())
        .unwrap_or("Unexpected crash")
        .trim()
        .to_string();
    let loc = content
        .lines()
        .find_map(|l| l.strip_prefix("location: "))
        .map(|s| s.trim().to_string());
    let summary = match loc {
        Some(l) if !l.is_empty() => format!("{msg} ({l})"),
        _ => msg,
    };
    let procedure = extract_section(&content, "procedure:", "backtrace:");
    Some(PendingCrashReport {
        path: path.to_path_buf(),
        filename,
        summary,
        procedure,
        content,
    })
}

fn extract_section(text: &str, start_marker: &str, end_marker: &str) -> String {
    let Some(start_idx) = text.find(start_marker) else {
        return String::new();
    };
    let after = &text[start_idx + start_marker.len()..];
    let slice = match after.find(end_marker) {
        Some(end_idx) => &after[..end_idx],
        None => after,
    };
    slice.trim().to_string()
}

/// Move a handled (filed or dismissed) crash report into `archive/`.
pub fn archive_report(path: &Path) -> std::io::Result<PathBuf> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let archive_dir = parent.join("archive");
    fs::create_dir_all(&archive_dir)?;
    let name = path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("crash.log"));
    let dest = archive_dir.join(name);
    fs::rename(path, &dest)?;
    Ok(dest)
}

/// Format a GitHub bug issue `(title, body)` from a crash report, procedure, and log tail.
pub fn format_github_issue(
    report: &PendingCrashReport,
    procedure: &str,
    log_tail: &str,
) -> (String, String) {
    let short_summary: String = report.summary.chars().take(72).collect();
    let title = format!("bug: crash — {short_summary}");
    let proc_text = if procedure.trim().is_empty() {
        if report.procedure.trim().is_empty() {
            "1. Launch Symbiote\n2. (Describe what you clicked or ran before the crash)".to_string()
        } else {
            report.procedure.clone()
        }
    } else {
        procedure.trim().to_string()
    };
    let crash_excerpt: String = report.content.chars().take(4000).collect();
    let log_excerpt: String = log_tail.chars().take(2500).collect();
    let mut body = format!(
        "## Summary\nSymbiote crashed (`{}`): {}\n\n## Procedure / Steps to Reproduce\n```\n{}\n```\n\n## Crash Report\n```\n{}\n```\n",
        report.filename, report.summary, proc_text, crash_excerpt
    );
    if !log_excerpt.trim().is_empty() {
        body.push_str(&format!("\n## Recent Logs\n```\n{log_excerpt}\n```\n"));
    }
    (title, body)
}

/// Locate the `gh` CLI binary on `PATH` or standard macOS/Linux prefixes.
pub fn find_gh_binary() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("gh");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/usr/bin/gh"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

/// Check whether `gh` is installed and authenticated.
pub fn gh_auth_status() -> GhAuthStatus {
    let Some(gh) = find_gh_binary() else {
        return GhAuthStatus::GhMissing;
    };
    let Ok(out) = Command::new(gh).args(["auth", "status"]).output() else {
        return GhAuthStatus::NotLoggedIn;
    };
    if out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let combined = format!("{stdout}\n{stderr}");
        let account = combined
            .lines()
            .find(|l| l.contains("Logged in to"))
            .map(|l| l.trim().to_string())
            .unwrap_or_else(|| "Logged in to GitHub".to_string());
        GhAuthStatus::LoggedIn(account)
    } else {
        GhAuthStatus::NotLoggedIn
    }
}

/// File a GitHub bug issue via `gh issue create` (only after explicit user approval).
pub fn gh_create_bug_issue(title: &str, body: &str) -> Result<String, String> {
    let gh = find_gh_binary().ok_or_else(|| "GitHub CLI (`gh`) is not installed".to_string())?;
    let output = Command::new(gh)
        .args([
            "issue",
            "create",
            "--repo",
            GITHUB_REPO,
            "--title",
            title,
            "--body",
            body,
            "--label",
            "bug",
        ])
        .output()
        .map_err(|e| format!("failed to run gh: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if err.is_empty() {
            "gh issue create failed".to_string()
        } else {
            err
        })
    }
}

/// Build a pre-filled `github.com/.../issues/new` URL as a browser fallback.
pub fn github_new_issue_url(title: &str, body: &str) -> String {
    let title_q = percent_encode_query(title);
    let body_trimmed: String = body.chars().take(2500).collect();
    let body_q = percent_encode_query(&body_trimmed);
    format!("https://github.com/{GITHUB_REPO}/issues/new?labels=bug&title={title_q}&body={body_q}")
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(unix)]
fn install_signal_handlers(dir: &Path, app_name: &str) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("{app_name}-signal-{ts}-{}.log", std::process::id()));
    let Ok(c_path) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) else {
        return;
    };
    let _ = SIGNAL_CRASH_PATH.set(c_path);

    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = handle_fatal_signal as *const () as usize;
        sa.sa_flags = libc::SA_RESETHAND;
        libc::sigemptyset(&mut sa.sa_mask);
        for sig in [
            libc::SIGSEGV,
            libc::SIGABRT,
            libc::SIGBUS,
            libc::SIGILL,
            libc::SIGTRAP,
        ] {
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

#[cfg(unix)]
extern "C" fn handle_fatal_signal(sig: libc::c_int) {
    if let Some(c_path) = SIGNAL_CRASH_PATH.get() {
        unsafe {
            let fd = libc::open(
                c_path.as_ptr(),
                libc::O_CREAT | libc::O_WRONLY | libc::O_APPEND,
                0o644,
            );
            if fd >= 0 {
                let header = match sig {
                    libc::SIGSEGV => b"Symbiote Fatal Signal: SIGSEGV\n".as_slice(),
                    libc::SIGABRT => b"Symbiote Fatal Signal: SIGABRT\n".as_slice(),
                    libc::SIGBUS => b"Symbiote Fatal Signal: SIGBUS\n".as_slice(),
                    libc::SIGILL => b"Symbiote Fatal Signal: SIGILL\n".as_slice(),
                    libc::SIGTRAP => b"Symbiote Fatal Signal: SIGTRAP\n".as_slice(),
                    _ => b"Symbiote Fatal Signal\n".as_slice(),
                };
                libc::write(fd, header.as_ptr().cast(), header.len());

                #[cfg(any(target_os = "macos", target_os = "linux"))]
                {
                    unsafe extern "C" {
                        fn backtrace(
                            buffer: *mut *mut libc::c_void,
                            size: libc::c_int,
                        ) -> libc::c_int;
                        fn backtrace_symbols_fd(
                            buffer: *const *mut libc::c_void,
                            size: libc::c_int,
                            fd: libc::c_int,
                        );
                    }
                    let mut frames: [*mut libc::c_void; 64] = [std::ptr::null_mut(); 64];
                    let count = backtrace(frames.as_mut_ptr(), frames.len() as libc::c_int);
                    if count > 0 {
                        backtrace_symbols_fd(frames.as_ptr(), count, fd);
                    }
                }
                libc::close(fd);
            }
        }
    }
    unsafe {
        libc::raise(sig);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_panic_report_creates_readable_crash_file() {
        let dir = std::env::temp_dir().join(format!("sym-crash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = write_panic_report(
            &dir,
            "sym-ui",
            "main",
            "crates/sym-ui/src/lib.rs:42:5",
            "boom",
            "0: frame_a\n1: frame_b",
        )
        .expect("write crash report");
        let text = fs::read_to_string(&path).expect("read crash report");
        let _ = fs::remove_dir_all(&dir);

        assert!(text.contains("Symbiote Crash Report (Panic)"));
        assert!(text.contains("app: sym-ui"));
        assert!(text.contains("location: crates/sym-ui/src/lib.rs:42:5"));
        assert!(text.contains("message: boom"));
        assert!(text.contains("0: frame_a"));
    }
}
