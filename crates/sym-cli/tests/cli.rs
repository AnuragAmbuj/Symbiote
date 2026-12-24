//! End-to-end CLI tests against a mock Unix-socket daemon speaking `sym-protocol`.

use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use sym_protocol::{Request, Response, read_frame, write_frame};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct MockDaemon {
    dir: PathBuf,
    socket: PathBuf,
    received: Arc<Mutex<Vec<Request>>>,
}

impl MockDaemon {
    fn start<F>(name: &str, handler: F) -> Self
    where
        F: Fn(&Request) -> Response + Send + Sync + 'static,
    {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sym-cli-test-{}-{name}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let socket = dir.join("symd.sock");
        let listener = UnixListener::bind(&socket).expect("bind unix socket");
        let received = Arc::new(Mutex::new(Vec::new()));
        let received_clone = Arc::clone(&received);
        let handler = Arc::new(handler);

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let received = Arc::clone(&received_clone);
                let handler = Arc::clone(&handler);
                thread::spawn(move || {
                    while let Ok(Some(bytes)) = read_frame(&mut stream) {
                        let req: Request = serde_json::from_slice(&bytes).expect("valid request");
                        received.lock().expect("lock").push(req.clone());
                        let resp = handler(&req);
                        let out = serde_json::to_vec(&resp).expect("serialize response");
                        if write_frame(&mut stream, &out).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        Self {
            dir,
            socket,
            received,
        }
    }

    fn take_requests(&self) -> Vec<Request> {
        self.received.lock().expect("lock").clone()
    }
}

impl Drop for MockDaemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sym(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(args)
        .output()
        .expect("run sym binary")
}

fn sym_with_env(args: &[&str], socket_env: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(args)
        .env("SYMBIOTE_SOCKET", socket_env)
        .output()
        .expect("run sym binary")
}

fn sym_with_remote_env(args: &[&str], socket_env: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(args)
        .env("SYMBIOTE_SSH_HOST", "")
        .env("SYMBIOTE_REMOTE_SOCKET", "/run/user/1000/symd.sock")
        .env("SYMBIOTE_SOCKET", socket_env)
        .output()
        .expect("run sym binary")
}

#[test]
fn commands_json_prints_manifest_and_exits_zero() {
    let daemon = MockDaemon::start("commands", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "commands" => Response::Json {
            value: sym_protocol::manifest::as_json(),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");
    let out = sym(&["--socket", sock, "commands", "--json"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());

    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("stdout must be valid JSON");
    assert_eq!(parsed["manifest"], sym_protocol::MANIFEST_VERSION);
    let commands = parsed["commands"].as_array().expect("commands array");
    assert!(commands.iter().any(|c| c["name"] == "pane.split"));
    assert!(commands.iter().any(|c| c["name"] == "agent.status"));
}

#[test]
fn list_prints_plain_text_output() {
    let daemon = MockDaemon::start("list", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "list" => Response::Ok {
            output: "space-1 main\n  tab-1\n    pane-1 [idle]\n".to_string(),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");
    let out = sym(&["--socket", sock, "list"]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert!(stdout.contains("space-1 main"), "{stdout}");
    assert!(stdout.contains("pane-1 [idle]"), "{stdout}");
}

#[test]
fn pane_split_with_json_returns_structured_ok_in_dotted_and_spaced_forms() {
    let daemon = MockDaemon::start("split", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "pane.split" => Response::Ok {
            output: format!(
                "split {} {} -> pane-2",
                invocation.text("pane"),
                invocation.text("dir")
            ),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");

    // Dotted form: --socket ... --json pane.split
    let out1 = sym(&[
        "--socket",
        sock,
        "--json",
        "pane.split",
        "--pane",
        "pane-1",
        "--dir",
        "right",
    ]);
    assert!(out1.status.success());
    let v1: serde_json::Value = serde_json::from_slice(&out1.stdout).expect("json");
    assert_eq!(v1["ok"], true);
    assert_eq!(v1["output"], "split pane-1 right -> pane-2");

    // Spaced form with inline = flags: --socket=... pane split --pane=pane-1 --dir=down --json
    let eq_sock = format!("--socket={sock}");
    let out2 = sym(&[
        &eq_sock,
        "pane",
        "split",
        "--pane=pane-1",
        "--dir=down",
        "--json",
    ]);
    assert!(out2.status.success());
    let v2: serde_json::Value = serde_json::from_slice(&out2.stdout).expect("json");
    assert_eq!(v2["ok"], true);
    assert_eq!(v2["output"], "split pane-1 down -> pane-2");

    assert_eq!(daemon.take_requests().len(), 2);
}

#[test]
fn pane_dump_json_sets_format_json_and_outputs_payload() {
    let daemon = MockDaemon::start("dump", |req| match req {
        Request::Invoke { invocation }
            if invocation.command() == "pane.dump" && invocation.text("format") == "json" =>
        {
            Response::Json {
                value: serde_json::json!({
                    "id": invocation.text("pane"),
                    "cols": 80,
                    "rows": 24
                }),
            }
        }
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");
    let out = sym(&["--socket", sock, "--json", "pane.dump", "--pane", "pane-9"]);
    assert!(out.status.success());
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(val["id"], "pane-9");
    assert_eq!(val["cols"], 80);
}

#[test]
fn daemon_error_exits_nonzero_for_plain_and_json_modes() {
    let daemon = MockDaemon::start("errors", |_req| Response::Error {
        message: "no pane `pane-404`".to_string(),
    });

    let sock = daemon.socket.to_str().expect("utf8 path");

    // Plain mode: stderr error, empty stdout, exit code != 0
    let plain = sym(&["--socket", sock, "pane.focus", "--pane", "pane-404"]);
    assert!(!plain.status.success());
    assert!(plain.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(stderr.contains("sym: no pane `pane-404`"), "{stderr}");

    // JSON mode: JSON error on stdout, empty stderr, exit code != 0
    let json_out = sym(&[
        "--socket",
        sock,
        "--json",
        "pane.focus",
        "--pane",
        "pane-404",
    ]);
    assert!(!json_out.status.success());
    assert!(json_out.stderr.is_empty());
    let val: serde_json::Value = serde_json::from_slice(&json_out.stdout).expect("json");
    assert_eq!(val["ok"], false);
    assert_eq!(val["error"], "no pane `pane-404`");
}

#[test]
fn uses_symbiote_socket_env_var_and_reports_unreachable_daemon() {
    let daemon = MockDaemon::start("env", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "list" => Response::Ok {
            output: "from-env-socket".to_string(),
        },
        _ => Response::Error {
            message: "bad".to_string(),
        },
    });

    let out = sym_with_env(&["list"], &daemon.socket);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "from-env-socket"
    );

    let unreachable = daemon.dir.join(format!("{}.sock", "x".repeat(160)));
    let fail = sym(&["--socket", unreachable.to_str().unwrap(), "list"]);
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("symd"), "{stderr}");
}

#[test]
fn explicit_local_socket_overrides_remote_ssh_target() {
    let daemon = MockDaemon::start("local-overrides-remote", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "list" => Response::Ok {
            output: "local target selected".to_string(),
        },
        _ => Response::Error {
            message: "unexpected request".to_string(),
        },
    });

    let output = sym_with_remote_env(&["list"], &daemon.socket);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "local target selected"
    );
}

#[test]
fn remote_status_reports_saved_endpoint_and_remote_local_clears_it() {
    let dir = std::env::temp_dir().join(format!(
        "sym-cli-remote-config-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let config = dir.join("remote.json");
    std::fs::write(
        &config,
        r#"{"host":"build.example.com","remote_socket":"/home/me/.symbiote/symd.sock","port":2222,"identity_file":null,"ssh_config":null}"#,
    )
    .expect("write remote config");

    // The saved host is not reachable from tests, so status must fail while
    // naming the endpoint and the dropped tunnel instead of silently showing a
    // local daemon.
    let status = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["remote", "status"])
        .env("SYMBIOTE_REMOTE_CONFIG", &config)
        .output()
        .expect("run sym binary");
    assert!(!status.status.success());
    let stderr = String::from_utf8_lossy(&status.stderr);
    assert!(stderr.contains("build.example.com"), "{stderr}");
    assert!(stderr.contains("SSH tunnel"), "{stderr}");

    let local = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["remote", "local"])
        .env("SYMBIOTE_REMOTE_CONFIG", &config)
        .output()
        .expect("run sym binary");
    assert!(
        local.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&local.stderr)
    );
    assert!(!config.exists(), "remote config was not removed");

    let status = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["remote", "status"])
        .env("SYMBIOTE_REMOTE_CONFIG", &config)
        .output()
        .expect("run sym binary");
    assert!(String::from_utf8_lossy(&status.stdout).contains("Local daemon is the default target"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_setup_help_prints_its_own_usage() {
    let out = sym(&["remote", "setup", "--help"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("sym remote setup --host"), "{stdout}");
    assert!(!stdout.contains("Commands:"), "{stdout}");
}

#[test]
fn help_and_version_binaries_succeed_without_daemon() {
    let help = sym(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: sym"));

    let version = sym(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8_lossy(&version.stdout)
            .trim()
            .starts_with("sym ")
    );
}

#[test]
fn skill_prints_markdown_without_daemon() {
    let out = sym(&["skill"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert!(stdout.starts_with("---\nname: symbiote-terminal\n"));
    assert!(stdout.contains("# Symbiote Terminal Control"));
    assert!(stdout.contains("**`pane.wait`** (`sym_pane_wait`)"));
}

#[test]
fn mcp_stdio_roundtrips_with_mock_daemon() {
    use std::io::Write;
    use std::process::Stdio;

    let daemon = MockDaemon::start("mcp", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "pane.split" => Response::Ok {
            output: format!(
                "split {} {} -> pane-2",
                invocation.text("pane"),
                invocation.text("dir")
            ),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");
    let mut child = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["--socket", sock, "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sym mcp");

    {
        let stdin = child.stdin.as_mut().expect("piped stdin");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"sym_pane_split","arguments":{{"pane":"pane-1","dir":"right"}}}}}}"#
        )
        .unwrap();
    }

    let out = child.wait_with_output().expect("wait sym mcp");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());

    let stdout = String::from_utf8(out.stdout).expect("utf8");
    let replies: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "sym-mcp");
    assert!(
        replies[1]["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .any(|t| t["name"] == "sym_pane_split")
    );
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(
        replies[2]["result"]["content"][0]["text"],
        "split pane-1 right -> pane-2"
    );
    assert_eq!(daemon.take_requests().len(), 1);
}

#[test]
fn mcp_and_cli_support_remote_box_commands() {
    use std::io::Write;
    use std::process::Stdio;

    let daemon = MockDaemon::start("box", |req| match req {
        Request::Invoke { invocation } if invocation.command() == "box.list" => Response::Ok {
            output: "[]".to_string(),
        },
        Request::Invoke { invocation } if invocation.command() == "box.add" => Response::Ok {
            output: format!(
                "added {} ({}:{})",
                invocation.text("name"),
                invocation.text("host"),
                invocation.text("port")
            ),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });

    let sock = daemon.socket.to_str().expect("utf8 path");

    let list_out = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["--socket", sock, "box", "list", "--json"])
        .output()
        .expect("run sym box list --json");
    assert!(list_out.status.success());
    let list_json: serde_json::Value =
        serde_json::from_slice(&list_out.stdout).expect("valid json");
    assert_eq!(list_json["ok"], true);
    assert_eq!(list_json["output"], "[]");

    let add_out = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args([
            "--socket",
            sock,
            "box",
            "add",
            "--name",
            "dev",
            "--host",
            "dev.example.com",
            "--port",
            "2222",
            "--json",
        ])
        .output()
        .expect("run sym box add --json");
    assert!(add_out.status.success());
    let add_json: serde_json::Value = serde_json::from_slice(&add_out.stdout).expect("valid json");
    assert_eq!(add_json["ok"], true);
    assert_eq!(add_json["output"], "added dev (dev.example.com:2222)");

    let mut child = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["--socket", sock, "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sym mcp");

    {
        let stdin = child.stdin.as_mut().expect("piped stdin");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    }

    let out = child.wait_with_output().expect("wait sym mcp");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    let replies: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(replies.len(), 2);

    let tools = replies[1]["result"]["tools"].as_array().expect("tools");
    for expected in [
        "sym_box_add",
        "sym_box_connect",
        "sym_box_disconnect",
        "sym_box_list",
        "sym_box_remove",
    ] {
        assert!(
            tools.iter().any(|t| t["name"] == expected),
            "missing MCP tool {expected}"
        );
    }
}

#[test]
fn remote_setup_help_lists_the_agent_toolchain_flags() {
    let out = sym(&["remote", "setup", "--help"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    for flag in ["--sym-binary", "--no-cli", "--with-agent"] {
        assert!(stdout.contains(flag), "missing {flag} in:\n{stdout}");
    }
    assert!(stdout.contains("--host HOST"), "{stdout}");
}

#[test]
fn remote_setup_rejects_with_agent_without_a_host() {
    let out = sym(&["remote", "setup", "--with-agent"]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("needs --host"), "{stderr}");
}

#[test]
fn remote_setup_accepts_no_cli_and_sym_binary_flags() {
    // `--no-cli` and `--with-agent` are both parsed, and the combination is
    // rejected because agents need the server-side `sym` CLI.
    let no_cli = sym(&[
        "remote",
        "setup",
        "--host",
        "127.0.0.1",
        "--binary",
        env!("CARGO_BIN_EXE_sym"),
        "--no-cli",
        "--with-agent",
    ]);
    assert!(!no_cli.status.success());
    let stderr = String::from_utf8_lossy(&no_cli.stderr);
    assert!(
        stderr.contains("--with-agent needs the sym CLI"),
        "unexpected error: {stderr}"
    );

    // Port 1 on loopback refuses immediately, so this reaches setup's SSH phase
    // and proves `--sym-binary` was accepted instead of being an unknown flag.
    let out = sym(&[
        "remote",
        "setup",
        "--host",
        "127.0.0.1",
        "--port",
        "1",
        "--binary",
        env!("CARGO_BIN_EXE_sym"),
        "--sym-binary",
        env!("CARGO_BIN_EXE_sym"),
        "--no-start",
        "--no-select",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "setup unexpectedly succeeded: {stderr}"
    );
    assert!(
        !stderr.contains("unknown remote setup option") && !stderr.contains("needs a value"),
        "parser rejected a supported flag: {stderr}"
    );
    assert!(
        stderr.contains("ssh"),
        "expected the setup to reach SSH and fail there: {stderr}"
    );
}

#[test]
fn remote_profiles_list_use_remove_and_local() {
    let dir = std::env::temp_dir().join(format!(
        "sym-cli-remote-profiles-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let config = dir.join("remote.json");
    std::fs::write(
        &config,
        r#"{"version":1,"active":"build","endpoints":[
            {"name":"build","host":"build.example.com","remote_socket":"/home/me/.symbiote/symd.sock","port":2222},
            {"name":"staging","host":"staging.example.com","remote_socket":"/home/me/.symbiote/symd.sock"}
        ]}"#,
    )
    .expect("write remote store");

    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sym"))
            .args(args)
            .env("SYMBIOTE_REMOTE_CONFIG", &config)
            .output()
            .expect("run sym binary")
    };

    let list = run(&["remote", "list"]);
    assert!(
        list.status.success(),
        "{}",
        String::from_utf8_lossy(&list.stderr)
    );
    let listing = String::from_utf8_lossy(&list.stdout);
    assert!(listing.contains("* build"), "{listing}");
    assert!(listing.contains("staging"), "{listing}");

    let use_staging = run(&["remote", "use", "staging"]);
    assert!(
        use_staging.status.success(),
        "{}",
        String::from_utf8_lossy(&use_staging.stderr)
    );
    let after_use = run(&["remote", "list"]);
    let listing = String::from_utf8_lossy(&after_use.stdout);
    assert!(listing.contains("* staging"), "{listing}");

    let unknown = run(&["remote", "use", "missing"]);
    assert!(!unknown.status.success());
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("no saved remote endpoint"),
        "{}",
        String::from_utf8_lossy(&unknown.stderr)
    );

    let remove = run(&["remote", "remove", "build"]);
    assert!(
        remove.status.success(),
        "{}",
        String::from_utf8_lossy(&remove.stderr)
    );
    let after_remove = run(&["remote", "list"]);
    let listing = String::from_utf8_lossy(&after_remove.stdout);
    assert!(!listing.contains("build"), "{listing}");
    assert!(listing.contains("staging"), "{listing}");

    let local = run(&["remote", "local"]);
    assert!(local.status.success());
    let after_local = run(&["remote", "list"]);
    let listing = String::from_utf8_lossy(&after_local.stdout);
    assert!(
        listing.contains("staging"),
        "profiles must survive local: {listing}"
    );
    assert!(config.exists(), "profile store should remain on disk");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn msg_commands_auto_attach_pane_id_and_bus_token_from_env() {
    let daemon = MockDaemon::start("msg-env", |req| match req {
        Request::Invoke { .. } => Response::Json {
            value: serde_json::json!({ "ok": true }),
        },
        other => Response::Error {
            message: format!("unexpected {other:?}"),
        },
    });
    let sock = daemon.socket.to_str().expect("utf8 path");

    let send_out = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args([
            "--socket",
            sock,
            "msg.send",
            "--to",
            "pane-2",
            "--topic",
            "build.ready",
            "--payload",
            "ok",
        ])
        .env("SYMBIOTE_PANE_ID", "pane-1")
        .env("SYMBIOTE_BUS_TOKEN", "tok-secret")
        .output()
        .expect("run sym msg.send");
    assert!(
        send_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&send_out.stderr)
    );

    let recv_out = Command::new(env!("CARGO_BIN_EXE_sym"))
        .args(["--socket", sock, "msg.recv", "--topic", "build.ready"])
        .env("SYMBIOTE_PANE_ID", "pane-2")
        .env("SYMBIOTE_BUS_TOKEN", "tok-two")
        .output()
        .expect("run sym msg.recv");
    assert!(
        recv_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&recv_out.stderr)
    );

    let reqs = daemon.take_requests();
    assert_eq!(reqs.len(), 2);
    match &reqs[0] {
        Request::Invoke { invocation } => {
            assert_eq!(invocation.command(), "msg.send");
            assert_eq!(invocation.get("from_pane"), Some("pane-1"));
            assert_eq!(invocation.get("token"), Some("tok-secret"));
            assert_eq!(invocation.get("to"), Some("pane-2"));
        }
        other => panic!("unexpected {other:?}"),
    }
    match &reqs[1] {
        Request::Invoke { invocation } => {
            assert_eq!(invocation.command(), "msg.recv");
            assert_eq!(invocation.get("pane"), Some("pane-2"));
            assert_eq!(invocation.get("token"), Some("tok-two"));
        }
        other => panic!("unexpected {other:?}"),
    }
}
