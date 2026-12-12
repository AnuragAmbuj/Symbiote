//! File-backed debug logging and panic capture for `sym-ui`.
//!
//! Active in debug builds (`cfg!(debug_assertions)`) or when
//! `SYMBIOTE_DEBUG_LOG=1` is set in the environment. Writes to
//! `~/.symbiote/logs/sym-ui.log` so both the user and agents can inspect
//! crashes, panics, and UI interaction traces after a bundle launch.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

static LOG_FILE: OnceLock<Mutex<Option<File>>> = OnceLock::new();

pub fn enabled() -> bool {
    cfg!(debug_assertions)
        || std::env::var_os("SYMBIOTE_DEBUG_LOG").is_some_and(|v| v == "1" || v == "true")
}

pub fn log_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".symbiote").join("logs").join("sym-ui.log")
}

fn open_log_file() -> Option<File> {
    if !enabled() {
        return None;
    }
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let truncate = std::fs::metadata(&path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false);
    OpenOptions::new()
        .create(true)
        .write(true)
        .append(!truncate)
        .truncate(truncate)
        .open(path)
        .ok()
}

fn write_line(level: &str, message: &str) {
    if !enabled() {
        return;
    }
    let Some(lock) = LOG_FILE.get() else {
        return;
    };
    let Ok(mut guard) = lock.lock() else {
        return;
    };
    let Some(file) = guard.as_mut() else {
        return;
    };
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("unnamed");
    let _ = writeln!(file, "[{secs}] [{level}] [{thread_name}] {message}");
    let _ = file.flush();
}

/// Initialize mandatory crash reporting (`~/.symbiote/crashes/`) and
/// debug file logging (`~/.symbiote/logs/sym-ui.log` in debug builds).
pub fn init() {
    sym_protocol::crash_report::install("sym-ui");
    if !enabled() {
        return;
    }
    let _ = LOG_FILE.get_or_init(|| Mutex::new(open_log_file()));
    write_line(
        "INFO",
        &format!(
            "sym-ui started (version={}, pid={}, log={}, crashes={})",
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            log_path().display(),
            sym_protocol::crash_report::crashes_dir().display()
        ),
    );
}

/// Append a debug log line when debug logging is enabled, and always record
/// the action breadcrumb for mandatory crash reports.
pub fn info(message: impl AsRef<str>) {
    let text = message.as_ref();
    sym_protocol::crash_report::record_breadcrumb(text);
    write_line("INFO", text);
}

/// Append an error log line when debug logging is enabled.
pub fn error(message: impl AsRef<str>) {
    let text = message.as_ref();
    sym_protocol::crash_report::record_breadcrumb(text);
    write_line("ERROR", text);
}

/// Read the last `max_lines` from `~/.symbiote/logs/sym-ui.log` if present.
pub fn read_recent_log_tail(max_lines: usize) -> String {
    let Ok(content) = std::fs::read_to_string(log_path()) else {
        return String::new();
    };
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}
