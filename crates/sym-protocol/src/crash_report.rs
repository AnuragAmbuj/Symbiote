//! Mandatory crash reporting for Symbiote binaries (`sym-ui`, `symd`).
//!
//! Always enabled in both debug and release builds:
//! - Captures every Rust panic (location, thread, payload, full backtrace) to
//!   `~/.symbiote/crashes/<app>-panic-<ts>-<pid>.log`.
//! - Captures fatal Unix signals (`SIGSEGV`, `SIGABRT`, `SIGBUS`, `SIGILL`,
//!   `SIGTRAP`) to `~/.symbiote/crashes/<app>-signal-<sig>-<pid>.log` with
//!   native stack frames before re-raising the default signal action.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static INSTALLED: OnceLock<()> = OnceLock::new();
#[cfg(unix)]
static SIGNAL_CRASH_PATH: OnceLock<std::ffi::CString> = OnceLock::new();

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
    writeln!(file, "\nbacktrace:\n{backtrace}")?;
    file.flush()?;
    Ok(path)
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
