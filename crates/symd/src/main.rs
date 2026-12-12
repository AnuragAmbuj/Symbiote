//! `symd`: the daemon that owns every pane and answers commands.
//!
//! One thread owns the workspace (terminal grids are not `Send`) and reacts to
//! events. Every client — the `sym` CLI, the desktop UI, an agent — does the same
//! three things over the socket: `Hello`, `Invoke`, `Snapshot`. There is no
//! privileged path, which is what makes agent/human parity structural.
//!
//! This binary is only the argument parser; the daemon itself lives in the
//! `symd` library so it can be driven by tests.

use std::path::PathBuf;

use symd::server;

fn main() {
    sym_protocol::crash_report::install("symd");
    let mut socket = sym_protocol::default_socket_path();
    let mut assume_yes = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => match args.next() {
                Some(path) => socket = PathBuf::from(path),
                None => fail("--socket needs a path"),
            },
            "--yes" => assume_yes = true,
            "--version" => {
                println!("symd {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                println!("{}", HELP);
                return;
            }
            other => fail(&format!("unknown flag `{other}`; try `symd --help`")),
        }
    }

    if let Err(err) = server::run(socket, assume_yes) {
        fail(&err);
    }
}

const HELP: &str = "\
symd \u{2014} the Symbiote workspace daemon

Usage: symd [--socket PATH] [--yes] [--version]

  --socket PATH  listen on PATH (default: $SYMBIOTE_SOCKET or the XDG runtime dir)
  --yes          take over a socket that already exists instead of stopping
";

fn fail(message: &str) -> ! {
    eprintln!("symd: {message}");
    std::process::exit(2);
}
