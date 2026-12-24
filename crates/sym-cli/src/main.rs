//! `sym`: the thin client.
//!
//! The CLI owns no terminal state and no rules. It parses the manifest, turns
//! flags into a validated [`Invocation`], sends it to `symd` and prints what comes
//! back. Everything it can do, an agent or a script can do the same way — which is
//! the point: the command surface *is* the feature surface.

mod mcp;
mod remote;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use sym_protocol::{
    COMMANDS, Client, CommandSpec, Invocation, Request, Response, SshTarget, default_socket_path,
    into_output,
};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    run_with(argv, &mut stdout, &mut stderr, |socket, request| {
        let mut client = connect(socket)?;
        client.call(request).map_err(|err| err.to_string())
    })
}

enum ParsedCli {
    Help,
    Version,
    Skill,
    RemoteUsage,
    RemoteSetup(remote::Options),
    RemoteList,
    RemoteUse(String),
    RemoteRemove(String),
    RemoteLocal,
    RemoteStatus,
    RemoteStart,
    RemoteStop,
    RemoteRestart,
    RemoteLogs {
        lines: u32,
    },
    Mcp {
        socket: Option<PathBuf>,
    },
    Invoke {
        socket: Option<PathBuf>,
        invocation: Invocation,
    },
}

fn run_with<F>(argv: Vec<String>, out: &mut dyn Write, err_out: &mut dyn Write, send: F) -> ExitCode
where
    F: FnOnce(Option<PathBuf>, &Request) -> Result<Response, String>,
{
    let mut json = false;
    let outcome = (|| -> Result<(), String> {
        let parsed = parse_cli(&argv, &mut json)?;
        match parsed {
            ParsedCli::Version => {
                let _ = writeln!(out, "sym {}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            ParsedCli::Help => {
                write_help(out);
                Ok(())
            }
            ParsedCli::Skill => {
                let _ = write!(out, "{}", mcp::render_skill_markdown());
                Ok(())
            }
            ParsedCli::RemoteUsage => {
                writeln!(out, "{}", remote::USAGE).map_err(|err| err.to_string())
            }
            ParsedCli::RemoteSetup(options) => {
                let options = resolve_remote_setup_box(options)?;
                remote::run(options, out)
            }
            ParsedCli::RemoteList => remote_list(out),
            ParsedCli::RemoteUse(name) => remote_use(&name, out),
            ParsedCli::RemoteRemove(name) => remote_remove(&name, out),
            ParsedCli::RemoteLocal => {
                sym_protocol::clear_default_remote()
                    .map_err(|err| format!("cannot clear remote endpoint: {err}"))?;
                writeln!(out, "Using the local Symbiote daemon by default.")
                    .map_err(|err| err.to_string())
            }
            ParsedCli::RemoteStatus => {
                if let Some(target) = sym_protocol::default_remote_target()
                    .map_err(|err| format!("cannot read remote endpoint: {err}"))?
                {
                    let mut client = Client::connect_ssh(&target).map_err(|err| err.to_string())?;
                    let response = client
                        .hello("sym-remote-status")
                        .map_err(|err| err.to_string())?;
                    let Response::Welcome { pid, version, .. } = response else {
                        return Err(format!(
                            "unexpected response from remote daemon: {response:?}"
                        ));
                    };
                    writeln!(
                        out,
                        "Remote daemon ready: {}:{} · {version} · pid {pid}",
                        target.host,
                        target.remote_socket.display()
                    )
                    .map_err(|err| err.to_string())?;
                } else {
                    writeln!(out, "Local daemon is the default target.")
                        .map_err(|err| err.to_string())?;
                }
                Ok(())
            }
            ParsedCli::RemoteStart => remote::start(&selected_remote_target()?, out),
            ParsedCli::RemoteStop => remote::stop(&selected_remote_target()?, out),
            ParsedCli::RemoteRestart => remote::restart(&selected_remote_target()?, out),
            ParsedCli::RemoteLogs { lines } => remote::logs(&selected_remote_target()?, lines, out),
            ParsedCli::Mcp { socket } => {
                let stdin = io::stdin();
                let mut reader = stdin.lock();
                let mut client = connect(socket)?;
                mcp::serve_stdio(&mut reader, out, |req| {
                    client.call(req).map_err(|err| err.to_string())
                })
            }
            ParsedCli::Invoke { socket, invocation } => {
                let response = send(socket, &Request::Invoke { invocation })?;
                render_response(response, json, out)
            }
        }
    })();

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json {
                let payload = serde_json::to_string_pretty(&serde_json::json!({
                    "ok": false,
                    "error": err,
                }))
                .unwrap_or_else(|_| format!(r#"{{"ok":false,"error":{err:?}}}"#));
                let _ = writeln!(out, "{payload}");
            } else {
                let _ = writeln!(err_out, "sym: {err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn parse_cli(argv: &[String], json: &mut bool) -> Result<ParsedCli, String> {
    // `remote setup` owns its own flags; the global `--help`/`--socket` handling
    // below must not consume them first.
    if argv.first().map(String::as_str) == Some("remote")
        && argv.get(1).map(String::as_str) == Some("setup")
        && argv[2..]
            .iter()
            .any(|word| word == "--help" || word == "-h" || word == "help")
    {
        return Ok(ParsedCli::RemoteUsage);
    }

    let mut socket: Option<PathBuf> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut index = 0;

    while index < argv.len() {
        let arg = argv[index].as_str();
        let expecting_flag_value = rest
            .last()
            .is_some_and(|prev| prev.starts_with("--") && !prev.contains('='));

        if expecting_flag_value {
            rest.push(arg.to_string());
            index += 1;
            continue;
        }

        index += 1;
        match arg {
            "--socket" => {
                let path = next(argv, &mut index, "--socket")?;
                if path.is_empty() {
                    return Err("--socket needs a value".to_string());
                }
                socket = Some(PathBuf::from(path));
            }
            other if other.starts_with("--socket=") => {
                let path = other.strip_prefix("--socket=").unwrap_or("");
                if path.is_empty() {
                    return Err("--socket needs a value".to_string());
                }
                socket = Some(PathBuf::from(path));
            }
            "--json" => *json = true,
            "--version" | "-V" => return Ok(ParsedCli::Version),
            "--help" | "-h" => return Ok(ParsedCli::Help),
            "help" if rest.is_empty() => return Ok(ParsedCli::Help),
            other => rest.push(other.to_string()),
        }
    }

    let Some(head) = rest.first().cloned() else {
        return Ok(ParsedCli::Help);
    };
    if head == "mcp" {
        return Ok(ParsedCli::Mcp { socket });
    }
    if head == "skill" {
        return Ok(ParsedCli::Skill);
    }
    if head == "img" || head == "imgcat" {
        let mut path: Option<String> = None;
        let mut dir = "right".to_string();
        let mut pane: Option<String> = None;
        let mut i = 1;
        while i < rest.len() {
            match rest[i].as_str() {
                "--dir" | "-d" => {
                    dir = rest
                        .get(i + 1)
                        .cloned()
                        .ok_or_else(|| format!("`{head}` --dir requires `right` or `down`"))?;
                    i += 2;
                }
                "--pane" | "-p" => {
                    pane = Some(
                        rest.get(i + 1)
                            .cloned()
                            .ok_or_else(|| format!("`{head}` --pane requires a pane id"))?,
                    );
                    i += 2;
                }
                other if path.is_none() => {
                    path = Some(other.to_string());
                    i += 1;
                }
                other => return Err(format!("unexpected argument `{other}` for `{head}`")),
            }
        }
        let raw = path.ok_or_else(|| format!("usage: sym {head} <path> [--dir right|down]"))?;
        let resolved = {
            let p = PathBuf::from(&raw);
            if p.is_absolute() {
                p
            } else if let Ok(cwd) = std::env::current_dir() {
                cwd.join(p)
            } else {
                p
            }
        };
        let mut args = vec![
            ("path".to_string(), resolved.display().to_string()),
            ("dir".to_string(), dir),
        ];
        if let Some(pid) = pane {
            args.push(("pane".to_string(), pid));
        }
        let invocation = Invocation::new("image.open", args).map_err(|err| err.to_string())?;
        return Ok(ParsedCli::Invoke { socket, invocation });
    }
    if head == "remote" && rest.get(1).is_some_and(|word| word == "setup") {
        if rest[2..]
            .iter()
            .any(|word| word == "--help" || word == "-h" || word == "help")
        {
            return Ok(ParsedCli::RemoteUsage);
        }
        return parse_remote_setup(&rest[2..]).map(ParsedCli::RemoteSetup);
    }
    if head == "remote" && rest.get(1).map(String::as_str) == Some("logs") {
        return parse_remote_logs(&rest[2..]).map(|lines| ParsedCli::RemoteLogs { lines });
    }
    if head == "remote" && rest.get(1).map(String::as_str) == Some("use") {
        let name = rest
            .get(2)
            .ok_or_else(|| "remote use needs a profile name (or `local`)".to_string())?;
        if rest.len() > 3 {
            return Err("remote use takes one profile name".to_string());
        }
        return Ok(ParsedCli::RemoteUse(name.clone()));
    }
    if head == "remote" && rest.get(1).map(String::as_str) == Some("remove") {
        let name = rest
            .get(2)
            .ok_or_else(|| "remote remove needs a profile name".to_string())?;
        if rest.len() > 3 {
            return Err("remote remove takes one profile name".to_string());
        }
        return Ok(ParsedCli::RemoteRemove(name.clone()));
    }
    if head == "remote" {
        match rest.get(1).map(String::as_str) {
            Some("local") => return Ok(ParsedCli::RemoteLocal),
            Some("list") => return Ok(ParsedCli::RemoteList),
            Some("help") => return Ok(ParsedCli::RemoteUsage),
            Some("status") | None => return Ok(ParsedCli::RemoteStatus),
            Some("start") => return Ok(ParsedCli::RemoteStart),
            Some("stop") => return Ok(ParsedCli::RemoteStop),
            Some("restart") => return Ok(ParsedCli::RemoteRestart),
            Some(other) => {
                return Err(format!(
                    "unknown remote command `{other}`; use `sym remote --help`"
                ));
            }
        }
    }
    let (command, consumed) = resolve(&head, &rest[1..])
        .ok_or_else(|| format!("`{head}` is not a command; `sym commands` lists them"))?;
    let trailing = &rest[1 + consumed..];

    let mut args = parse_args(command, trailing)?;
    if *json && command.name == "pane.dump" && !args.iter().any(|(key, _)| key == "format") {
        args.push(("format".to_string(), "json".to_string()));
    }
    if matches!(command.name, "msg.send" | "msg.publish" | "msg.recv") {
        if let Ok(pid) = std::env::var("SYMBIOTE_PANE_ID")
            && !pid.is_empty()
        {
            if command.name == "msg.recv" && !args.iter().any(|(k, _)| k == "pane") {
                args.push(("pane".to_string(), pid.clone()));
            }
            if matches!(command.name, "msg.send" | "msg.publish")
                && !args.iter().any(|(k, _)| k == "from_pane")
            {
                args.push(("from_pane".to_string(), pid));
            }
        }
        if let Ok(tok) = std::env::var("SYMBIOTE_BUS_TOKEN")
            && !tok.is_empty()
            && !args.iter().any(|(k, _)| k == "token")
        {
            args.push(("token".to_string(), tok));
        }
    }

    let invocation = Invocation::new(command.name, args).map_err(|err| err.to_string())?;
    Ok(ParsedCli::Invoke { socket, invocation })
}

fn parse_remote_setup(words: &[String]) -> Result<remote::Options, String> {
    let mut host = None;
    let mut profile_name = None;
    let mut from_box = None;
    let mut socket = None;
    let mut binary = None;
    let mut sym_binary = None;
    let mut port = None;
    let mut identity_file = None;
    let mut ssh_config = None;
    let mut install_dir = None;
    let mut service_dir = None;
    let mut select = true;
    let mut no_start = false;
    let mut no_cli = false;
    let mut with_agent = false;
    let mut index = 0;
    while index < words.len() {
        let flag = &words[index];
        index += 1;
        let (name, inline) = match flag.strip_prefix("--") {
            Some(rest) => match rest.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (rest, None),
            },
            None => {
                return Err(format!(
                    "unexpected `{flag}`; use `sym remote setup --help`"
                ));
            }
        };
        if name == "select" {
            select = true;
            continue;
        }
        if name == "no-select" {
            select = false;
            continue;
        }
        if name == "no-start" {
            no_start = true;
            continue;
        }
        if name == "no-cli" {
            no_cli = true;
            continue;
        }
        if name == "with-agent" {
            with_agent = true;
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => next(words, &mut index, &format!("--{name}"))?,
        };
        match name {
            "host" => host = Some(value),
            "name" => profile_name = Some(value),
            "box" => from_box = Some(value),
            "remote-socket" => socket = Some(PathBuf::from(value)),
            "binary" => binary = Some(PathBuf::from(value)),
            "sym-binary" => sym_binary = Some(PathBuf::from(value)),
            "port" => {
                port = Some(
                    value
                        .parse::<u16>()
                        .map_err(|err| format!("invalid SSH port `{value}`: {err}"))?,
                )
            }
            "identity-file" => identity_file = Some(PathBuf::from(value)),
            "ssh-config" => ssh_config = Some(PathBuf::from(value)),
            "install-dir" => install_dir = Some(PathBuf::from(value)),
            "service-dir" => service_dir = Some(PathBuf::from(value)),
            other => return Err(format!("unknown remote setup option `--{other}`")),
        }
    }
    let host = match (host, from_box.is_some()) {
        (Some(host), _) => host,
        (None, true) => String::new(),
        (None, false) => return Err("remote setup needs --host HOST or --box ID".to_string()),
    };
    if host.is_empty() && from_box.is_none() {
        return Err("remote setup needs --host HOST or --box ID".to_string());
    }
    if !host.is_empty() && from_box.is_some() {
        return Err("pass either --host HOST or --box ID, not both".to_string());
    }
    Ok(remote::Options {
        host,
        name: profile_name,
        from_box,
        socket,
        binary,
        sym_binary,
        port,
        identity_file,
        ssh_config,
        install_dir,
        service_dir,
        select,
        no_start,
        no_cli,
        with_agent,
    })
}

fn parse_remote_logs(words: &[String]) -> Result<u32, String> {
    let mut lines = 50u32;
    let mut index = 0;
    while index < words.len() {
        match words[index].as_str() {
            "--lines" | "-n" => {
                index += 1;
                let value = next(words, &mut index, "--lines")?;
                lines = value
                    .parse::<u32>()
                    .map_err(|err| format!("invalid --lines `{value}`: {err}"))?;
                if !(1..=2000).contains(&lines) {
                    return Err("--lines must be between 1 and 2000".to_string());
                }
            }
            other => {
                return Err(format!(
                    "unexpected `{other}`; use `sym remote logs [--lines N]`"
                ));
            }
        }
    }
    Ok(lines)
}

/// Fill in SSH details from a saved Remote Box when `--box ID` was used.
///
/// Boxes live in the local daemon's workspace, so this reads the local socket
/// regardless of which target is currently selected.
fn resolve_remote_setup_box(mut options: remote::Options) -> Result<remote::Options, String> {
    let Some(box_id) = options.from_box.clone() else {
        return Ok(options);
    };
    let boxes = local_box_list()?;
    let found = boxes
        .into_iter()
        .find(|b| b.id == box_id || b.name == box_id)
        .ok_or_else(|| {
            format!("no Remote Box matching `{box_id}`; add one with `sym box.add` first")
        })?;
    options.host = found.host;
    options.port = found.port;
    options.identity_file = found.identity_file.map(PathBuf::from);
    options.ssh_config = found.ssh_config.map(PathBuf::from);
    if options.name.is_none() {
        options.name = Some(found.name);
    }
    Ok(options)
}

/// Read the Remote Box list from the local daemon without going through SSH.
fn local_box_list() -> Result<Vec<sym_protocol::RemoteBoxSnapshot>, String> {
    let path = default_socket_path();
    let mut client = connect_with(
        &path,
        |path| Client::connect(path).map_err(|err| err.to_string()),
        launch_symd,
        || thread::sleep(Duration::from_millis(40)),
    )?;
    let invocation = Invocation::new("box.list", Vec::new()).map_err(|err| err.to_string())?;
    let response = client
        .call(&Request::Invoke { invocation })
        .map_err(|err| err.to_string())?;
    let json = match response {
        Response::Json { value } => value,
        other => return Err(format!("box.list returned unexpected response: {other:?}")),
    };
    serde_json::from_value(json).map_err(|err| format!("cannot read box.list: {err}"))
}

fn remote_list(out: &mut dyn Write) -> Result<(), String> {
    let endpoints = sym_protocol::list_remote_endpoints()
        .map_err(|err| format!("cannot read remote servers: {err}"))?;
    if endpoints.is_empty() {
        let _ = writeln!(
            out,
            "No saved remote servers. Install one with `sym remote setup --host HOST`."
        );
        return Ok(());
    }
    let active = sym_protocol::active_remote_endpoint()
        .map_err(|err| format!("cannot read the active server: {err}"))?
        .map(|endpoint| endpoint.name);
    for endpoint in endpoints {
        let marker = if active.as_deref() == Some(endpoint.name.as_str()) {
            "*"
        } else {
            " "
        };
        let _ = writeln!(
            out,
            "{marker} {}  {}:{} (daemon {})",
            endpoint.name,
            endpoint.target.host,
            endpoint.target.port.unwrap_or(22),
            endpoint.target.remote_socket.display(),
        );
    }
    if active.is_none() {
        let _ = writeln!(
            out,
            "  (local daemon is active; `sym remote use NAME` selects a server)"
        );
    }
    Ok(())
}

fn remote_use(name: &str, out: &mut dyn Write) -> Result<(), String> {
    if name == "local" {
        sym_protocol::select_remote_endpoint(None)
            .map_err(|err| format!("cannot select the local daemon: {err}"))?;
        let _ = writeln!(out, "Using the local Symbiote daemon by default.");
        return Ok(());
    }
    sym_protocol::select_remote_endpoint(Some(name))
        .map_err(|err| format!("cannot select `{name}`: {err}"))?;
    let _ = writeln!(out, "Now using remote server `{name}`.");
    Ok(())
}

fn remote_remove(name: &str, out: &mut dyn Write) -> Result<(), String> {
    match sym_protocol::remove_remote_endpoint(name)
        .map_err(|err| format!("cannot remove `{name}`: {err}"))?
    {
        true => {
            let _ = writeln!(out, "Removed remote server `{name}`.");
            Ok(())
        }
        false => Err(format!("no saved remote server named `{name}`")),
    }
}

fn selected_remote_target() -> Result<SshTarget, String> {
    sym_protocol::default_remote_target()
        .map_err(|err| format!("cannot read remote endpoint: {err}"))?
        .ok_or_else(|| {
            "no remote endpoint selected; run `sym remote setup --host HOST` first".to_string()
        })
}

fn render_response(response: Response, json: bool, out: &mut dyn Write) -> Result<(), String> {
    match response {
        Response::Error { message } => Err(message),
        Response::Ok { output } if json => {
            let formatted = serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "output": output.trim_end(),
            }))
            .map_err(|err| err.to_string())?;
            writeln!(out, "{formatted}").map_err(|err| err.to_string())
        }
        Response::Unchanged { revision } if json => {
            let formatted = serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "unchanged": true,
                "revision": revision,
            }))
            .map_err(|err| err.to_string())?;
            writeln!(out, "{formatted}").map_err(|err| err.to_string())
        }
        Response::Welcome {
            version,
            socket,
            pid,
        } if json => {
            let formatted = serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "version": version,
                "socket": socket,
                "pid": pid,
            }))
            .map_err(|err| err.to_string())?;
            writeln!(out, "{formatted}").map_err(|err| err.to_string())
        }
        other => {
            let text = into_output(other).map_err(|err| err.to_string())?;
            writeln!(out, "{}", text.trim_end()).map_err(|err| err.to_string())
        }
    }
}

fn connect(socket: Option<PathBuf>) -> Result<Client, String> {
    if socket.is_none() && Client::default_uses_ssh() {
        return Client::connect_default().map_err(|err| err.to_string());
    }
    let path = socket.unwrap_or_else(default_socket_path);
    connect_with(
        &path,
        |path| Client::connect(path).map_err(|err| err.to_string()),
        launch_symd,
        || thread::sleep(Duration::from_millis(40)),
    )
}

fn connect_with<T>(
    path: &Path,
    mut try_connect: impl FnMut(&Path) -> Result<T, String>,
    launch: impl FnOnce(&Path) -> Result<(), String>,
    mut wait: impl FnMut(),
) -> Result<T, String> {
    match try_connect(path) {
        Ok(client) => Ok(client),
        Err(initial_error) => {
            let launch_result = launch(path);
            for _ in 0..15 {
                wait();
                if let Ok(client) = try_connect(path) {
                    return Ok(client);
                }
            }

            match launch_result {
                Ok(()) => Err(format!(
                    "symd did not become available at {} after startup (initial connection: {initial_error})",
                    path.display()
                )),
                Err(launch_error) => Err(format!(
                    "{launch_error} (initial connection to {}: {initial_error})",
                    path.display()
                )),
            }
        }
    }
}

fn launch_symd(socket: &Path) -> Result<(), String> {
    let daemon = find_symd_binary();
    Command::new(&daemon)
        .arg("--socket")
        .arg(socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|err| format!("could not start {}: {err}", daemon.display()))
}

fn find_symd_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("symd")))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| Path::new("symd").to_path_buf())
}

fn next(argv: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let value = argv.get(*index).cloned();
    *index += 1;
    value.ok_or_else(|| format!("{flag} needs a value"))
}

/// Pick the manifest command named by the first word, and whether the word after
/// it was part of the name.
///
/// `sym pane split` and `sym pane.split` mean the same thing: the dot form is what
/// the manifest uses, and the space form is what a person types.
fn resolve(head: &str, tail: &[String]) -> Option<(&'static CommandSpec, usize)> {
    let dotted = tail
        .first()
        .filter(|word| !word.starts_with('-'))
        .map(|word| format!("{head}.{word}"));
    if let Some(spec) = dotted.as_deref().and_then(find) {
        return Some((spec, 1));
    }
    let exact = head.replace(' ', ".");
    find(&exact).map(|spec| (spec, 0))
}

fn find(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// Turn `--flag value` pairs into the args the manifest declares.
///
/// A flag the command does not take fails here, before anything is sent, which
/// keeps a typo from silently doing the wrong thing to a live workspace.
fn parse_args(command: &CommandSpec, words: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut args: BTreeMap<String, String> = BTreeMap::new();
    let mut index = 0;
    while index < words.len() {
        let word = &words[index];
        index += 1;
        let (key, inline) = match word.strip_prefix("--") {
            Some(rest) => match rest.split_once('=') {
                Some((key, value)) => (key.to_string(), Some(value.to_string())),
                None => (rest.to_string(), None),
            },
            None => {
                return Err(format!(
                    "unexpected `{word}`: every argument is a flag, like `--{}`",
                    command.args.first().map(|arg| arg.name).unwrap_or("name")
                ));
            }
        };
        if key.is_empty() {
            return Err("flag name cannot be empty".to_string());
        }
        let value = match inline {
            Some(value) => value,
            None => next(words, &mut index, &format!("--{key}"))?,
        };
        args.insert(key, value);
    }
    Ok(args.into_iter().collect())
}

fn write_help(out: &mut dyn Write) {
    let _ = writeln!(
        out,
        "sym — talk to the Symbiote workspace daemon (starts it when needed)"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Usage: sym [--socket PATH] [--json] <command> [--arg value]..."
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Commands:");
    let mut width = 0;
    for command in COMMANDS {
        width = width.max(command.name.len());
    }
    for command in COMMANDS {
        let _ = writeln!(out, "  {:width$}  {}", command.name, command.summary);
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "A dot can be a space: `sym pane split --pane pane-2` == `sym pane.split`."
    );
    let _ = writeln!(
        out,
        "`sym commands --json` prints the manifest; `sym mcp` starts a stdio MCP server; `sym skill` prints the agent skill."
    );
    let _ = writeln!(
        out,
        "Remote daemon: set SYMBIOTE_SSH_HOST and SYMBIOTE_REMOTE_SOCKET (plus optional SYMBIOTE_SSH_PORT / SYMBIOTE_SSH_IDENTITY_FILE)."
    );
    let _ = writeln!(
        out,
        "Install remote daemon: `sym remote setup --host HOST [--name NAME] [--remote-socket PATH] [--binary PATH] [--sym-binary PATH] [--install-dir PATH] [--service-dir PATH] [--no-cli] [--with-agent]` or `sym remote setup --box ID`."
    );
    let _ = writeln!(
        out,
        "Lifecycle: `sym remote start`, `sym remote stop`, `sym remote restart`, `sym remote logs [--lines N]`."
    );
    let _ = writeln!(
        out,
        "Manage targets: `sym remote list`, `sym remote use NAME`, `sym remote remove NAME`, `sym remote local`, `sym remote status`."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn run_capture(
        argv: &[&str],
        response: Result<Response, &str>,
    ) -> (ExitCode, String, String, Option<(Option<PathBuf>, Request)>) {
        let mut out = Vec::new();
        let mut err_out = Vec::new();
        let mut captured = None;
        let code = run_with(args(argv), &mut out, &mut err_out, |socket, request| {
            captured = Some((socket, request.clone()));
            response.map_err(|s| s.to_string())
        });
        (
            code,
            String::from_utf8(out).expect("utf8 stdout"),
            String::from_utf8(err_out).expect("utf8 stderr"),
            captured,
        )
    }

    #[test]
    fn resolves_dotted_and_spaced_commands_equally() {
        let tail_split = args(&["split", "--pane", "pane-1"]);
        let (spec_spaced, consumed_spaced) = resolve("pane", &tail_split).expect("spaced");
        assert_eq!(spec_spaced.name, "pane.split");
        assert_eq!(consumed_spaced, 1);

        let tail_dotted = args(&["--pane", "pane-1"]);
        let (spec_dotted, consumed_dotted) = resolve("pane.split", &tail_dotted).expect("dotted");
        assert_eq!(spec_dotted.name, "pane.split");
        assert_eq!(consumed_dotted, 0);

        let (bare_list, consumed_list) = resolve("list", &[]).expect("list");
        assert_eq!(bare_list.name, "list");
        assert_eq!(consumed_list, 0);
    }

    #[test]
    fn parses_space_and_equals_flags_and_preserves_equals_in_values() {
        let spec = find("pane.send").expect("pane.send");
        let parsed = parse_args(
            spec,
            &args(&[
                "--pane=pane-1",
                "--text",
                "FOO=bar=baz",
                "--text=override=1",
            ]),
        )
        .expect("parse");
        let map: BTreeMap<_, _> = parsed.into_iter().collect();
        assert_eq!(map.get("pane").map(String::as_str), Some("pane-1"));
        assert_eq!(map.get("text").map(String::as_str), Some("override=1"));
    }

    #[test]
    fn parses_empty_inline_flag_value() {
        let spec = find("agent.status").expect("agent.status");
        let parsed = parse_args(spec, &args(&["--pane=", "--state=working"])).expect("parse");
        let map: BTreeMap<_, _> = parsed.into_iter().collect();
        assert_eq!(map.get("pane").map(String::as_str), Some(""));
        assert_eq!(map.get("state").map(String::as_str), Some("working"));
    }

    #[test]
    fn rejects_positional_arguments_missing_values_and_unknown_flags() {
        let spec = find("pane.split").expect("pane.split");

        let positional = parse_args(spec, &args(&["right"])).expect_err("positional fails");
        assert!(
            positional.contains("every argument is a flag"),
            "{positional}"
        );

        let dangling = parse_args(spec, &args(&["--pane"])).expect_err("missing value fails");
        assert!(dangling.contains("--pane needs a value"), "{dangling}");

        let empty_flag = parse_args(spec, &args(&["--", "x"])).expect_err("empty flag fails");
        assert!(empty_flag.contains("cannot be empty"), "{empty_flag}");

        let mut json = false;
        let unknown_flag = parse_cli(
            &args(&[
                "pane.split",
                "--pane",
                "p1",
                "--dir",
                "right",
                "--bogus",
                "1",
            ]),
            &mut json,
        )
        .err()
        .expect("unknown flag rejected by manifest");
        assert!(
            unknown_flag.contains("takes no argument named `bogus`"),
            "{unknown_flag}"
        );
    }

    #[test]
    fn parses_socket_flag_in_both_forms_and_anywhere_outside_values() {
        let mut json = false;
        let parsed = parse_cli(&args(&["--socket=/tmp/a.sock", "list"]), &mut json).expect("ok");
        match parsed {
            ParsedCli::Invoke { socket, invocation } => {
                assert_eq!(socket, Some(PathBuf::from("/tmp/a.sock")));
                assert_eq!(invocation.command(), "list");
            }
            _ => panic!("expected Invoke"),
        }

        let parsed2 = parse_cli(
            &args(&["list", "--socket", "/tmp/b.sock", "--json"]),
            &mut json,
        )
        .expect("ok");
        assert!(json);
        match parsed2 {
            ParsedCli::Invoke { socket, .. } => {
                assert_eq!(socket, Some(PathBuf::from("/tmp/b.sock")));
            }
            _ => panic!("expected Invoke"),
        }
    }

    #[test]
    fn flag_values_like_help_or_json_are_not_hijacked_as_global_flags() {
        let mut json = false;
        let parsed = parse_cli(
            &args(&["pane.send", "--pane", "p1", "--text", "help"]),
            &mut json,
        )
        .expect("ok");
        assert!(!json);
        match parsed {
            ParsedCli::Invoke { invocation, .. } => {
                assert_eq!(invocation.text("text"), "help");
            }
            _ => panic!("expected Invoke"),
        }

        let mut json2 = false;
        let parsed2 = parse_cli(
            &args(&["pane.send", "--pane", "p1", "--text", "--json"]),
            &mut json2,
        )
        .expect("ok");
        assert!(!json2, "--json after --text is a value, not global --json");
        match parsed2 {
            ParsedCli::Invoke { invocation, .. } => {
                assert_eq!(invocation.text("text"), "--json");
            }
            _ => panic!("expected Invoke"),
        }
    }

    #[test]
    fn parses_remote_lifecycle_commands_and_log_lines() {
        let mut json = false;
        for (argv, expect) in [
            (args(&["remote", "start"]), 0u8),
            (args(&["remote", "stop"]), 1),
            (args(&["remote", "restart"]), 2),
        ] {
            let parsed = parse_cli(&argv, &mut json).expect("parse");
            let actual = match parsed {
                ParsedCli::RemoteStart => 0,
                ParsedCli::RemoteStop => 1,
                ParsedCli::RemoteRestart => 2,
                _ => panic!("unexpected lifecycle command for {argv:?}"),
            };
            assert_eq!(actual, expect);
        }

        match parse_cli(&args(&["remote", "logs"]), &mut json).expect("parse") {
            ParsedCli::RemoteLogs { lines } => assert_eq!(lines, 50),
            _ => panic!("expected logs"),
        }
        match parse_cli(&args(&["remote", "logs", "--lines", "20"]), &mut json).expect("parse") {
            ParsedCli::RemoteLogs { lines } => assert_eq!(lines, 20),
            _ => panic!("expected logs"),
        }
        assert!(parse_cli(&args(&["remote", "logs", "--lines", "0"]), &mut json).is_err());
        assert!(parse_cli(&args(&["remote", "logs", "--lines", "x"]), &mut json).is_err());
        assert!(parse_cli(&args(&["remote", "logs", "extra"]), &mut json).is_err());
    }

    #[test]
    fn help_and_version_flags_work() {
        for flag in ["--help", "-h", "help"] {
            let (code, stdout, stderr, captured) = run_capture(
                &[flag],
                Ok(Response::Ok {
                    output: String::new(),
                }),
            );
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(stderr.is_empty());
            assert!(captured.is_none(), "must not connect on {flag}");
            assert!(stdout.contains("Usage: sym"), "{stdout}");
            assert!(stdout.contains("pane.split"), "{stdout}");
        }

        // Empty args also shows help.
        let (code, stdout, _, captured) = run_capture(
            &[],
            Ok(Response::Ok {
                output: String::new(),
            }),
        );
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(captured.is_none());
        assert!(stdout.contains("Commands:"), "{stdout}");

        for flag in ["--version", "-V"] {
            let (code, stdout, stderr, captured) = run_capture(
                &[flag],
                Ok(Response::Ok {
                    output: String::new(),
                }),
            );
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(stderr.is_empty());
            assert!(captured.is_none());
            assert_eq!(stdout.trim(), format!("sym {}", env!("CARGO_PKG_VERSION")));
        }
    }

    #[test]
    fn pane_dump_with_json_defaults_format_to_json() {
        let (code, stdout, stderr, captured) = run_capture(
            &["--json", "pane.dump", "--pane", "pane-1"],
            Ok(Response::Json {
                value: serde_json::json!({"id": "pane-1", "rows": 24}),
            }),
        );
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stderr.is_empty());
        let (_, req) = captured.expect("request sent");
        match req {
            Request::Invoke { invocation } => {
                assert_eq!(invocation.command(), "pane.dump");
                assert_eq!(invocation.text("format"), "json");
            }
            other => panic!("unexpected {other:?}"),
        }
        let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
        assert_eq!(parsed["id"], "pane-1");
    }

    #[test]
    fn json_formats_ok_json_and_error_responses() {
        // Response::Ok with --json
        let (code, stdout, stderr, _) = run_capture(
            &["--json", "list"],
            Ok(Response::Ok {
                output: "space-1 main\n".to_string(),
            }),
        );
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stderr.is_empty());
        let ok_val: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
        assert_eq!(ok_val["ok"], true);
        assert_eq!(ok_val["output"], "space-1 main");

        // Response::Json with --json
        let (code, stdout, stderr, _) = run_capture(
            &["commands", "--json"],
            Ok(Response::Json {
                value: serde_json::json!({"version": "manifest/v1", "commands": []}),
            }),
        );
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stderr.is_empty());
        let json_val: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
        assert_eq!(json_val["version"], "manifest/v1");

        // Response::Error with --json -> JSON on stdout, clean stderr, non-zero exit
        let (code, stdout, stderr, _) = run_capture(
            &["--json", "pane.focus", "--pane", "pane-404"],
            Ok(Response::Error {
                message: "no pane `pane-404`".to_string(),
            }),
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stderr.is_empty());
        let err_val: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
        assert_eq!(err_val["ok"], false);
        assert_eq!(err_val["error"], "no pane `pane-404`");

        // Response::Error without --json -> stderr message, non-zero exit
        let (code, stdout, stderr, _) = run_capture(
            &["pane.focus", "--pane", "pane-404"],
            Ok(Response::Error {
                message: "no pane `pane-404`".to_string(),
            }),
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stdout.is_empty());
        assert!(stderr.contains("sym: no pane `pane-404`"), "{stderr}");
    }

    #[test]
    fn connection_launches_daemon_and_retries_until_ready() {
        let mut attempts = 0;
        let mut launched = false;
        let result = connect_with(
            Path::new("/tmp/symd-test.sock"),
            |_| {
                attempts += 1;
                if attempts == 3 {
                    Ok("connected")
                } else {
                    Err("not ready".into())
                }
            },
            |_| {
                launched = true;
                Ok(())
            },
            || {},
        );

        assert_eq!(result, Ok("connected"));
        assert!(launched);
        assert_eq!(attempts, 3);
    }

    #[test]
    fn json_formats_local_cli_parse_errors() {
        let (code, stdout, stderr, captured) = run_capture(
            &["--json", "pane.teleport"],
            Ok(Response::Ok {
                output: String::new(),
            }),
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(captured.is_none());
        assert!(stderr.is_empty());
        let err_val: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
        assert_eq!(err_val["ok"], false);
        assert!(
            err_val["error"]
                .as_str()
                .unwrap_or("")
                .contains("is not a command")
        );
    }

    #[test]
    fn parses_remote_setup_agent_flags() {
        let options = parse_remote_setup(&args(&[
            "--host",
            "build-alias",
            "--sym-binary",
            "/tmp/sym",
            "--with-agent",
            "--no-cli",
            "--no-start",
            "--no-select",
            "--remote-socket=/home/me/.symbiote/symd.sock",
        ]))
        .expect("parse");
        assert_eq!(options.host, "build-alias");
        assert_eq!(options.sym_binary, Some(PathBuf::from("/tmp/sym")));
        assert!(options.with_agent);
        assert!(options.no_cli);
        assert!(options.no_start);
        assert!(!options.select);
        assert_eq!(
            options.socket,
            Some(PathBuf::from("/home/me/.symbiote/symd.sock"))
        );

        let defaults = parse_remote_setup(&args(&["--host", "build-alias"])).expect("parse");
        assert_eq!(defaults.sym_binary, None);
        assert!(!defaults.with_agent);
        assert!(!defaults.no_cli);
        assert!(defaults.select);
        assert!(!defaults.no_start);
    }

    #[test]
    fn remote_setup_accepts_a_profile_name_and_a_box() {
        let named = parse_remote_setup(&args(&["--host", "build-alias", "--name", "build"]))
            .expect("named parse");
        assert_eq!(named.name.as_deref(), Some("build"));
        assert_eq!(named.from_box, None);

        let from_box = parse_remote_setup(&args(&["--box", "prod"])).expect("box parse");
        assert_eq!(from_box.from_box.as_deref(), Some("prod"));
        assert!(from_box.host.is_empty());

        let both = parse_remote_setup(&args(&["--host", "h", "--box", "b"]))
            .expect_err("host and box conflict");
        assert!(both.contains("not both"), "{both}");

        let neither = parse_remote_setup(&args(&["--name", "x"])).expect_err("host or box");
        assert!(neither.contains("--host HOST or --box ID"), "{neither}");
    }

    #[test]
    fn remote_use_and_remove_parse_one_profile_name() {
        assert!(matches!(
            parse_cli(&args(&["remote", "use", "build"]), &mut false).expect("use"),
            ParsedCli::RemoteUse(name) if name == "build"
        ));
        assert!(matches!(
            parse_cli(&args(&["remote", "remove", "build"]), &mut false).expect("remove"),
            ParsedCli::RemoteRemove(name) if name == "build"
        ));
        assert!(matches!(
            parse_cli(&args(&["remote", "list"]), &mut false).expect("list"),
            ParsedCli::RemoteList
        ));
        assert!(parse_cli(&args(&["remote", "use"]), &mut false).is_err());
        assert!(parse_cli(&args(&["remote", "use", "a", "b"]), &mut false).is_err());
    }

    #[test]
    fn remote_setup_with_agent_still_requires_a_host() {
        let err = parse_remote_setup(&args(&["--with-agent"])).expect_err("host required");
        assert!(err.contains("needs --host"), "{err}");
    }

    #[test]
    fn remote_setup_rejects_unknown_and_valueless_flags() {
        let unknown =
            parse_remote_setup(&args(&["--host", "h", "--bogus", "x"])).expect_err("unknown");
        assert!(
            unknown.contains("unknown remote setup option `--bogus`"),
            "{unknown}"
        );

        let missing =
            parse_remote_setup(&args(&["--host", "h", "--sym-binary"])).expect_err("value");
        assert!(missing.contains("--sym-binary needs a value"), "{missing}");
    }
}
