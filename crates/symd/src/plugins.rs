//! Tier 1 out-of-process JSON-RPC plugin host for `symd`.
//!
//! Architecture decision: JSON-RPC subprocess (v1) -> WASM `wasmtime` (v2) only (no Lua).
//!
//! Safety guarantees:
//! - Plugins live under `~/.config/symbiote/plugins/<id>/` (or an explicit custom root).
//! - Manifests are validated before registration: `id` must be safe, `runtime` must be
//!   `"process"` or `"wasm"`, and `entrypoint` must be a relative path that cannot escape
//!   the plugin directory.
//! - Each `command.run` call spawns the plugin subprocess with JSON-RPC 2.0 over stdin/stdout,
//!   bounded output reading, and clean error reporting.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use serde_json::{Value, json};

const MAX_RESPONSE_BYTES: u64 = 1024 * 1024; // 1 MiB

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginRuntime {
    Process,
    Wasm,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginCommandSpec {
    pub name: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginHookSpec {
    pub event: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginPaneSpec {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub default_mount: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub runtime: PluginRuntime,
    pub entrypoint: String,
    pub permissions: Vec<String>,
    pub commands: Vec<PluginCommandSpec>,
    pub hooks: Vec<PluginHookSpec>,
    pub panes: Vec<PluginPaneSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginRecord {
    pub manifest: PluginManifest,
    pub dir: String,
    pub enabled: bool,
}

#[derive(Debug)]
pub struct PluginRegistry {
    root: PathBuf,
    plugins: BTreeMap<String, PluginRecord>,
    seq: u64,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new(default_plugins_dir())
    }
}

impl PluginRegistry {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            plugins: BTreeMap::new(),
            seq: 0,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Scan `root` for subdirectories containing `plugin.toml`, preserving
    /// enabled/disabled state for already-known plugin IDs.
    pub fn discover(&mut self) -> Result<usize, String> {
        if !self.root.exists() {
            return Ok(0);
        }
        let entries = std::fs::read_dir(&self.root)
            .map_err(|e| format!("failed to read plugins dir `{}`: {e}", self.root.display()))?;
        let mut found = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest_path = path.join("plugin.toml");
            if !manifest_path.is_file() {
                continue;
            }
            let text = match std::fs::read_to_string(&manifest_path) {
                Ok(t) => t,
                Err(_) => continue,
            };
            let manifest = match parse_plugin_toml(&text) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let enabled = self
                .plugins
                .get(&manifest.id)
                .map(|r| r.enabled)
                .unwrap_or(true);
            self.plugins.insert(
                manifest.id.clone(),
                PluginRecord {
                    manifest,
                    dir: path.display().to_string(),
                    enabled,
                },
            );
            found += 1;
        }
        Ok(found)
    }

    pub fn list(&self) -> Vec<&PluginRecord> {
        self.plugins.values().collect()
    }

    pub fn info(&self, id: &str) -> Option<&PluginRecord> {
        self.plugins.get(id)
    }

    pub fn has_permission(&self, id: &str, permission: &str) -> bool {
        self.plugins
            .get(id)
            .map(|r| r.enabled && r.manifest.permissions.iter().any(|p| p == permission))
            .unwrap_or(false)
    }

    /// Install a plugin by copying a local directory containing `plugin.toml`
    /// into the registry root (or registering it in place if already under root).
    pub fn install_from_path(&mut self, src: &Path) -> Result<PluginRecord, String> {
        let manifest_path = src.join("plugin.toml");
        if !manifest_path.is_file() {
            return Err(format!("no plugin.toml found in `{}`", src.display()));
        }
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read `{}`: {e}", manifest_path.display()))?;
        let manifest = parse_plugin_toml(&text)?;

        std::fs::create_dir_all(&self.root)
            .map_err(|e| format!("failed to create plugins dir `{}`: {e}", self.root.display()))?;

        let dest = self.root.join(&manifest.id);
        let src_canon = src.canonicalize().ok();
        let dest_canon = dest.canonicalize().ok();
        if src_canon != dest_canon || src_canon.is_none() {
            if dest.exists() {
                std::fs::remove_dir_all(&dest)
                    .map_err(|e| format!("failed to replace `{}`: {e}", dest.display()))?;
            }
            copy_dir_recursive(src, &dest)?;
        }

        let record = PluginRecord {
            manifest: manifest.clone(),
            dir: dest.display().to_string(),
            enabled: true,
        };
        self.plugins.insert(manifest.id, record.clone());
        Ok(record)
    }

    pub fn remove(&mut self, id: &str) -> Result<PluginRecord, String> {
        let record = self
            .plugins
            .remove(id)
            .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
        let dir = PathBuf::from(&record.dir);
        if dir.starts_with(&self.root) && dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        Ok(record)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<PluginRecord, String> {
        let record = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
        record.enabled = enabled;
        Ok(record.clone())
    }

    /// Invoke a declared command on an enabled Tier 1 (`process`) plugin using
    /// JSON-RPC 2.0 over stdin/stdout.
    pub fn invoke_command(
        &mut self,
        id: &str,
        command: &str,
        args: Value,
    ) -> Result<Value, String> {
        let record = self
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
        if !record.enabled {
            return Err(format!("plugin `{id}` is disabled"));
        }
        if !record.manifest.commands.iter().any(|c| c.name == command) {
            return Err(format!(
                "plugin `{id}` does not declare command `{command}` in plugin.toml"
            ));
        }
        match record.manifest.runtime {
            PluginRuntime::Wasm => Err(format!(
                "plugin `{id}` uses runtime `wasm`, which is planned for Tier 2 (see issue #32)"
            )),
            PluginRuntime::Process => {
                self.seq = self.seq.wrapping_add(1);
                let req_id = self.seq;
                let entry = PathBuf::from(&record.dir).join(&record.manifest.entrypoint);
                if !entry.is_file() {
                    return Err(format!(
                        "plugin `{id}` entrypoint `{}` does not exist",
                        entry.display()
                    ));
                }
                let payload = json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "method": "command.run",
                    "params": {
                        "plugin": id,
                        "command": command,
                        "args": args,
                        "permissions": record.manifest.permissions,
                    }
                });
                let mut child = Command::new(&entry)
                    .current_dir(&record.dir)
                    .env("SYMBIOTE_PLUGIN_ID", &record.manifest.id)
                    .env("SYMBIOTE_PLUGIN_DIR", &record.dir)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("failed to spawn plugin `{id}`: {e}"))?;

                if let Some(mut stdin) = child.stdin.take() {
                    let line = serde_json::to_string(&payload)
                        .map_err(|e| format!("failed to encode request: {e}"))?;
                    writeln!(stdin, "{line}")
                        .map_err(|e| format!("failed to write to plugin `{id}` stdin: {e}"))?;
                }

                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| format!("plugin `{id}` stdout unavailable"))?;
                let mut reader = BufReader::new(stdout.take(MAX_RESPONSE_BYTES));
                let mut line = String::new();
                reader
                    .read_line(&mut line)
                    .map_err(|e| format!("failed to read plugin `{id}` stdout: {e}"))?;

                let status = child
                    .wait()
                    .map_err(|e| format!("failed to wait on plugin `{id}`: {e}"))?;

                if line.trim().is_empty() {
                    let mut err_buf = String::new();
                    if let Some(stderr) = child.stderr.take() {
                        let _ = stderr.take(4096).read_to_string(&mut err_buf);
                    }
                    return Err(format!(
                        "plugin `{id}` exited ({status}) with empty stdout{}",
                        if err_buf.trim().is_empty() {
                            String::new()
                        } else {
                            format!(": {}", err_buf.trim())
                        }
                    ));
                }

                let resp: Value = serde_json::from_str(line.trim())
                    .map_err(|e| format!("plugin `{id}` returned invalid JSON-RPC: {e}"))?;
                if let Some(err) = resp.get("error") {
                    return Err(format!("plugin `{id}` error: {err}"));
                }
                Ok(resp.get("result").cloned().unwrap_or(Value::Null))
            }
        }
    }
}

pub fn default_plugins_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("symbiote").join("plugins");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("symbiote")
            .join("plugins");
    }
    PathBuf::from(".config/symbiote/plugins")
}

/// Parse and validate a `plugin.toml` manifest using zero external dependencies.
pub fn parse_plugin_toml(text: &str) -> Result<PluginManifest, String> {
    let mut id = String::new();
    let mut name = String::new();
    let mut version = String::new();
    let mut description = String::new();
    let mut runtime = String::new();
    let mut entrypoint = String::new();
    let mut permissions: Vec<String> = Vec::new();
    let mut commands: Vec<PluginCommandSpec> = Vec::new();
    let mut hooks: Vec<PluginHookSpec> = Vec::new();
    let mut panes: Vec<PluginPaneSpec> = Vec::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        Root,
        Command,
        Hook,
        Pane,
    }

    let mut section = Section::Root;
    let mut in_permissions = false;

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if in_permissions {
            if let Some(end_idx) = line.find(']') {
                parse_string_items(&line[..end_idx], &mut permissions);
                in_permissions = false;
                continue;
            }
            parse_string_items(line, &mut permissions);
            continue;
        }
        if line == "[[commands]]" {
            section = Section::Command;
            commands.push(PluginCommandSpec {
                name: String::new(),
                summary: String::new(),
            });
            continue;
        }
        if line == "[[hooks]]" {
            section = Section::Hook;
            hooks.push(PluginHookSpec {
                event: String::new(),
            });
            continue;
        }
        if line == "[[panes]]" {
            section = Section::Pane;
            panes.push(PluginPaneSpec {
                id: String::new(),
                title: String::new(),
                kind: String::new(),
                default_mount: "split".to_string(),
            });
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match section {
            Section::Root => match key {
                "id" => id = unquote(val),
                "name" => name = unquote(val),
                "version" => version = unquote(val),
                "description" => description = unquote(val),
                "runtime" => runtime = unquote(val),
                "entrypoint" => entrypoint = unquote(val),
                "permissions" => {
                    if let Some(rest) = val.strip_prefix('[') {
                        if let Some(end_idx) = rest.find(']') {
                            parse_string_items(&rest[..end_idx], &mut permissions);
                        } else {
                            parse_string_items(rest, &mut permissions);
                            in_permissions = true;
                        }
                    }
                }
                _ => {}
            },
            Section::Command => {
                if let Some(cmd) = commands.last_mut() {
                    match key {
                        "name" => cmd.name = unquote(val),
                        "summary" => cmd.summary = unquote(val),
                        _ => {}
                    }
                }
            }
            Section::Hook => {
                if let Some(hook) = hooks.last_mut()
                    && key == "event"
                {
                    hook.event = unquote(val);
                }
            }
            Section::Pane => {
                if let Some(pane) = panes.last_mut() {
                    match key {
                        "id" => pane.id = unquote(val),
                        "title" => pane.title = unquote(val),
                        "kind" => pane.kind = unquote(val),
                        "default_mount" => pane.default_mount = unquote(val),
                        _ => {}
                    }
                }
            }
        }
    }

    validate_plugin_id(&id)?;
    if name.trim().is_empty() {
        return Err("plugin.toml missing required field `name`".to_string());
    }
    if version.trim().is_empty() {
        return Err("plugin.toml missing required field `version`".to_string());
    }
    let runtime = match runtime.as_str() {
        "process" => PluginRuntime::Process,
        "wasm" => PluginRuntime::Wasm,
        other => {
            return Err(format!(
                "unsupported plugin runtime `{other}` (expected \"process\" or \"wasm\"; Lua is not supported)"
            ));
        }
    };
    validate_entrypoint(&entrypoint)?;

    Ok(PluginManifest {
        id,
        name,
        version,
        description,
        runtime,
        entrypoint,
        permissions,
        commands,
        hooks,
        panes,
    })
}

fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("plugin.toml missing required field `id`".to_string());
    }
    if id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(format!("invalid plugin id `{id}`"));
    }
    let ok = id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_');
    if !ok {
        return Err(format!(
            "invalid plugin id `{id}` (allowed: ASCII letters, digits, '.', '-', '_')"
        ));
    }
    Ok(())
}

fn validate_entrypoint(entrypoint: &str) -> Result<(), String> {
    if entrypoint.trim().is_empty() {
        return Err("plugin.toml missing required field `entrypoint`".to_string());
    }
    let path = Path::new(entrypoint);
    if path.is_absolute() {
        return Err(format!(
            "plugin entrypoint `{entrypoint}` must be a relative path"
        ));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(format!(
                "plugin entrypoint `{entrypoint}` must stay inside the plugin directory"
            ));
        }
    }
    Ok(())
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut quote_char = '"';
    for (i, ch) in line.char_indices() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch == '#' {
            return &line[..i];
        }
    }
    line
}

fn parse_string_items(fragment: &str, out: &mut Vec<String>) {
    for part in fragment.split(',') {
        let item = unquote(part.trim());
        if !item.is_empty() {
            out.push(item);
        }
    }
}

fn unquote(val: &str) -> String {
    let v = val.trim();
    if (v.starts_with('"') && v.ends_with('"') && v.len() >= 2)
        || (v.starts_with('\'') && v.ends_with('\'') && v.len() >= 2)
    {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("failed to create dir `{}`: {e}", dst.display()))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| format!("failed to read dir `{}`: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("failed to read dir entry: {e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("failed to copy `{}`: {e}", from.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("symbiote-plugin-test-{label}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_valid_plugin_manifest() {
        let toml = r#"
id = "acme.pr-review"
name = "PR Review Dock"
version = "0.1.0"
description = "Review diffs beside agent panes"
runtime = "process"
entrypoint = "bin/pr-review"

permissions = [
  "pty:read",
  "bus:same-space", # inline comment
  "ui:dock",
]

[[commands]]
name = "open"
summary = "Open the PR review dock"

[[hooks]]
event = "on-agent-needs-input"

[[panes]]
id = "review"
title = "PR Review"
kind = "diff"
default_mount = "dock"
"#;
        let m = parse_plugin_toml(toml).unwrap();
        assert_eq!(m.id, "acme.pr-review");
        assert_eq!(m.runtime, PluginRuntime::Process);
        assert_eq!(m.permissions, vec!["pty:read", "bus:same-space", "ui:dock"]);
        assert_eq!(m.commands.len(), 1);
        assert_eq!(m.commands[0].name, "open");
        assert_eq!(m.hooks[0].event, "on-agent-needs-input");
        assert_eq!(m.panes[0].default_mount, "dock");
    }

    #[test]
    fn rejects_lua_runtime_and_path_traversal() {
        let lua = r#"
id = "bad.lua"
name = "Bad"
version = "0.1.0"
runtime = "lua"
entrypoint = "main.lua"
"#;
        assert!(parse_plugin_toml(lua).unwrap_err().contains("Lua is not supported"));

        let traversal = r#"
id = "bad.path"
name = "Bad"
version = "0.1.0"
runtime = "process"
entrypoint = "../../bin/sh"
"#;
        assert!(parse_plugin_toml(traversal).unwrap_err().contains("stay inside"));
    }

    #[cfg(unix)]
    #[test]
    fn lifecycle_and_jsonrpc_subprocess_roundtrip() {
        use std::os::unix::fs::PermissionsExt;

        let root = temp_dir("registry");
        let src = temp_dir("src-plugin");
        let bin_dir = src.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();

        let script_path = bin_dir.join("echo-plugin.sh");
        std::fs::write(
            &script_path,
            "#!/bin/sh\nread line\nprintf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true,\"received\":%s}}\\n' \"$line\"\n",
        )
        .unwrap();
        let mut perms = std::fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script_path, perms).unwrap();

        std::fs::write(
            src.join("plugin.toml"),
            r#"
id = "test.echo"
name = "Echo Plugin"
version = "0.1.0"
description = "Test JSON-RPC plugin"
runtime = "process"
entrypoint = "bin/echo-plugin.sh"
permissions = ["pty:read"]

[[commands]]
name = "ping"
summary = "Echo JSON-RPC payload"
"#,
        )
        .unwrap();

        let mut reg = PluginRegistry::new(root.clone());
        let rec = reg.install_from_path(&src).unwrap();
        assert_eq!(rec.manifest.id, "test.echo");
        assert!(reg.has_permission("test.echo", "pty:read"));
        assert!(!reg.has_permission("test.echo", "pty:write"));

        let res = reg
            .invoke_command("test.echo", "ping", json!({"hello": "world"}))
            .unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["received"]["method"], "command.run");
        assert_eq!(res["received"]["params"]["args"]["hello"], "world");

        reg.set_enabled("test.echo", false).unwrap();
        assert!(reg.invoke_command("test.echo", "ping", json!({})).is_err());

        reg.set_enabled("test.echo", true).unwrap();
        reg.remove("test.echo").unwrap();
        assert!(reg.info("test.echo").is_none());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&src);
    }
}
