//! `sym`: the thin client.
//!
//! The CLI owns no terminal state and no rules. It parses the manifest, turns
//! flags into a validated [`Invocation`], sends it to `symd` and prints what comes
//! back. Everything it can do, an agent or a script can do the same way — which is
//! the point: the command surface *is* the feature surface.

mod mcp;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use sym_protocol::{
    COMMANDS, Client, CommandSpec, Invocation, Request, Response, default_socket_path, into_output,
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
            ParsedCli::Mcp { socket } => {
                let stdin = io::stdin();
                let mut reader = stdin.lock();
                mcp::serve_stdio(&mut reader, out, |req| {
                    let mut client = mcp::connect_for_mcp(socket.clone())?;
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
    let (command, consumed) = resolve(&head, &rest[1..])
        .ok_or_else(|| format!("`{head}` is not a command; `sym commands` lists them"))?;
    let trailing = &rest[1 + consumed..];

    let mut args = parse_args(command, trailing)?;
    if *json && command.name == "pane.dump" && !args.iter().any(|(key, _)| key == "format") {
        args.push(("format".to_string(), "json".to_string()));
    }

    let invocation = Invocation::new(command.name, args).map_err(|err| err.to_string())?;
    Ok(ParsedCli::Invoke { socket, invocation })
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
    let path = socket.unwrap_or_else(default_socket_path);
    Client::connect(&path).map_err(|err| err.to_string())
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
    let _ = writeln!(out, "sym — talk to the Symbiote workspace daemon");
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
}
