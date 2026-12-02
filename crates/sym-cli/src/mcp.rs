//! Built-in stdio MCP server (`sym mcp`) and skill doc generator (`sym skill`)
//! projected directly from `sym_protocol::COMMANDS` so agents have structural parity
//! with every terminal and multiplexer action a human performs.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use sym_protocol::{
    COMMANDS, Client, CommandSpec, Invocation, Request, Response, manifest::ArgKind,
};

/// Convert a dotted manifest command name (`pane.split`) to a valid MCP tool name (`sym_pane_split`).
pub fn tool_name(command: &str) -> String {
    format!("sym_{}", command.replace('.', "_"))
}

/// Resolve an MCP tool name (`sym_pane_split` or `pane_split` or `pane.split`) back to its [`CommandSpec`].
pub fn find_by_tool(name: &str) -> Option<&'static CommandSpec> {
    let normalized = name.strip_prefix("sym_").unwrap_or(name);
    COMMANDS
        .iter()
        .find(|cmd| cmd.name == normalized || cmd.name.replace('.', "_") == normalized)
}

/// Project `COMMANDS` into MCP `tools/list` JSON descriptors.
pub fn tool_definitions() -> Vec<Value> {
    COMMANDS
        .iter()
        .map(|cmd| {
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();
            for arg in cmd.args {
                let mut prop = serde_json::Map::new();
                let (json_type, desc_suffix) = match arg.kind {
                    ArgKind::Number => ("string", " (integer or signed number as string)"),
                    ArgKind::Enum(values) => {
                        prop.insert(
                            "enum".to_string(),
                            Value::Array(values.iter().map(|v| json!(v)).collect()),
                        );
                        ("string", "")
                    }
                    ArgKind::Text | ArgKind::Id => ("string", ""),
                };
                prop.insert("type".to_string(), json!(json_type));
                prop.insert(
                    "description".to_string(),
                    json!(format!("{}{desc_suffix}", arg.summary)),
                );
                if let Some(default) = arg.default {
                    prop.insert("default".to_string(), json!(default));
                }
                properties.insert(arg.name.to_string(), Value::Object(prop));
                if arg.required && arg.name != "pane" {
                    required.push(json!(arg.name));
                }
            }
            json!({
                "name": tool_name(cmd.name),
                "description": format!("[{}] {}", cmd.category, cmd.summary),
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(properties),
                    "required": required,
                    "additionalProperties": false,
                },
            })
        })
        .collect()
}

/// Render a Markdown skill reference directly from `COMMANDS`.
pub fn render_skill_markdown() -> String {
    let mut out = String::from(
        "---\nname: symbiote-terminal\ndescription: Control Symbiote workspaces, panes, Chrome-like tab groups, clipboard, themes, and agent status.\n---\n\n# Symbiote Terminal Control\n\nAll actions route identically through `sym` CLI flags or `sym mcp` tools (`sym_<cmd>`).\nUse `$SYMBIOTE_PANE_ID` (or `\"focused\"`) as `--pane` when inside a Symbiote shell.\n\n",
    );
    let mut current_category = "";
    for cmd in COMMANDS {
        if cmd.category != current_category {
            current_category = cmd.category;
            out.push_str(&format!("## {}\n\n", current_category));
        }
        out.push_str(&format!(
            "- **`{}`** (`{}`): {}\n",
            cmd.name,
            tool_name(cmd.name),
            cmd.summary
        ));
        for arg in cmd.args {
            let req = if arg.required { "required" } else { "optional" };
            let choices = if arg.values().is_empty() {
                String::new()
            } else {
                format!(" [{}]", arg.values().join("|"))
            };
            out.push_str(&format!(
                "  - `--{}` ({req}{choices}): {}\n",
                arg.name, arg.summary
            ));
        }
    }
    out
}

/// Run the stdio JSON-RPC 2.0 MCP server loop until EOF.
pub fn serve_stdio<R: BufRead, W: Write + ?Sized, F>(
    reader: R,
    writer: &mut W,
    mut call_daemon: F,
) -> Result<(), String>
where
    F: FnMut(&Request) -> Result<Response, String>,
{
    for line_res in reader.lines() {
        let line = line_res.map_err(|err| format!("mcp read error: {err}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_reply = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") },
                });
                write_json_line(writer, &err_reply)?;
                continue;
            }
        };

        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notifications (`id` absent) produce no response in JSON-RPC 2.0.
        let Some(req_id) = id else {
            continue;
        };

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "sym-mcp",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                },
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {},
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": tool_definitions() },
            }),
            "tools/call" => {
                let tool = params.get("name").and_then(Value::as_str).unwrap_or("");
                let raw_args = params.get("arguments").and_then(Value::as_object);
                let result = execute_tool_call(tool, raw_args, &mut call_daemon);
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": result,
                })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("method `{method}` not found") },
            }),
        };
        write_json_line(writer, &response)?;
    }
    Ok(())
}

fn execute_tool_call<F>(
    tool: &str,
    raw_args: Option<&serde_json::Map<String, Value>>,
    call_daemon: &mut F,
) -> Value
where
    F: FnMut(&Request) -> Result<Response, String>,
{
    let Some(spec) = find_by_tool(tool) else {
        return tool_error(&format!("unknown tool `{tool}`"));
    };

    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(map) = raw_args {
        for (key, value) in map {
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Null => continue,
                other => other.to_string(),
            };
            pairs.push((key.clone(), text));
        }
    }

    // Default `pane` from `$SYMBIOTE_PANE_ID` or `"focused"` when omitted by an agent.
    if spec.args.iter().any(|a| a.name == "pane" && a.required)
        && !pairs.iter().any(|(k, _)| k == "pane")
    {
        let fallback = std::env::var("SYMBIOTE_PANE_ID")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "focused".to_string());
        pairs.push(("pane".to_string(), fallback));
    }

    let invocation = match Invocation::new(spec.name, pairs) {
        Ok(inv) => inv,
        Err(err) => return tool_error(&err.to_string()),
    };
    let response = match call_daemon(&Request::Invoke { invocation }) {
        Ok(resp) => resp,
        Err(err) => return tool_error(&err),
    };
    match response {
        Response::Error { message } => tool_error(&message),
        Response::Ok { output } => json!({
            "content": [{ "type": "text", "text": output.trim_end() }],
            "isError": false,
        }),
        Response::Json { value } => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()),
            }],
            "structuredContent": value,
            "isError": false,
        }),
        Response::Snapshot { snapshot } => {
            let value = serde_json::to_value(&snapshot).unwrap_or(Value::Null);
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&value).unwrap_or_default(),
                }],
                "isError": false,
            })
        }
        other => json!({
            "content": [{ "type": "text", "text": format!("{other:?}") }],
            "isError": false,
        }),
    }
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

fn write_json_line<W: Write + ?Sized>(writer: &mut W, value: &Value) -> Result<(), String> {
    let encoded = serde_json::to_string(value).map_err(|err| err.to_string())?;
    writeln!(writer, "{encoded}").map_err(|err| err.to_string())?;
    writer.flush().map_err(|err| err.to_string())
}

pub fn connect_for_mcp(socket: Option<PathBuf>) -> Result<Client, String> {
    let path = socket.unwrap_or_else(sym_protocol::default_socket_path);
    Client::connect(&path).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn run_stdio<F>(input_lines: &[&str], call_daemon: F) -> Vec<Value>
    where
        F: FnMut(&Request) -> Result<Response, String>,
    {
        let input = input_lines.join("\n") + "\n";
        let mut output = Vec::new();
        serve_stdio(Cursor::new(input), &mut output, call_daemon).expect("serve_stdio ok");
        let text = String::from_utf8(output).expect("utf8");
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("valid json line"))
            .collect()
    }

    #[test]
    fn tool_definitions_cover_all_commands_with_expected_schema() {
        let defs = tool_definitions();
        assert_eq!(defs.len(), COMMANDS.len());

        let split = defs
            .iter()
            .find(|t| t["name"] == "sym_pane_split")
            .expect("sym_pane_split present");
        assert_eq!(split["inputSchema"]["type"], "object");
        assert_eq!(split["inputSchema"]["additionalProperties"], false);
        assert!(split["inputSchema"]["properties"]["dir"]["enum"].is_array());
        let required = split["inputSchema"]["required"]
            .as_array()
            .expect("required array");
        assert!(required.iter().any(|v| v == "dir"));
        assert!(!required.iter().any(|v| v == "pane"));
    }

    #[test]
    fn serve_stdio_handles_initialize_ping_and_tools_list() {
        let replies = run_stdio(
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            ],
            |_| unreachable!("daemon should not be called"),
        );

        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "sym-mcp");
        assert_eq!(replies[1]["id"], 2);
        assert_eq!(replies[1]["result"], json!({}));
        assert_eq!(replies[2]["id"], 3);
        let tools = replies[2]["result"]["tools"]
            .as_array()
            .expect("tools array");
        assert_eq!(tools.len(), COMMANDS.len());
    }

    #[test]
    fn serve_stdio_tools_call_forwards_and_uses_pane_fallback() {
        let mut seen_panes = Vec::new();
        let replies = run_stdio(
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sym_pane_split","arguments":{"dir":"right"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sym_pane_split","arguments":{"pane":"pane-9","dir":"down"}}}"#,
            ],
            |req| {
                if let Request::Invoke { invocation } = req {
                    seen_panes.push(invocation.text("pane").to_string());
                    Ok(Response::Ok {
                        output: format!("split {}", invocation.text("pane")),
                    })
                } else {
                    Err("unexpected".to_string())
                }
            },
        );

        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["result"]["isError"], false);
        assert_eq!(replies[1]["result"]["isError"], false);
        assert_eq!(replies[1]["result"]["content"][0]["text"], "split pane-9");

        let expected_fallback = std::env::var("SYMBIOTE_PANE_ID")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "focused".to_string());
        assert_eq!(seen_panes, vec![expected_fallback, "pane-9".to_string()]);
    }

    #[test]
    fn serve_stdio_propagates_errors_and_handles_invalid_requests() {
        let replies = run_stdio(
            &[
                "not-json",
                r#"{"jsonrpc":"2.0","id":1,"method":"unknown/method"}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sym_nope","arguments":{}}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sym_list","arguments":{}}}"#,
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sym_list","arguments":{}}}"#,
            ],
            |_| {
                static CALL: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                if CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                    Ok(Response::Error {
                        message: "daemon boom".to_string(),
                    })
                } else {
                    Err("socket closed".to_string())
                }
            },
        );

        assert_eq!(replies.len(), 5);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["error"]["code"], -32601);
        assert_eq!(replies[2]["result"]["isError"], true);
        assert!(
            replies[2]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("unknown tool")
        );
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[3]["result"]["content"][0]["text"], "daemon boom");
        assert_eq!(replies[4]["result"]["isError"], true);
        assert_eq!(replies[4]["result"]["content"][0]["text"], "socket closed");
    }

    #[test]
    fn render_skill_markdown_includes_frontmatter_and_commands() {
        let md = render_skill_markdown();
        assert!(md.starts_with("---\nname: symbiote-terminal\n"));
        assert!(md.contains("# Symbiote Terminal Control"));
        assert!(md.contains("**`pane.split`** (`sym_pane_split`)"));
        assert!(md.contains("`--dir` (required ["));
    }
}
