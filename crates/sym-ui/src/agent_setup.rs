//! One-click agent discovery and automatic hook / MCP / skill setup.
//!
//! Detects installed coding agents (Claude Code, Gemini CLI, OpenCode, Codex,
//! Cursor, Antigravity) and idempotently installs:
//! 1. `~/.symbiote/hooks/sym-agent-hook.sh` (embedded, executable)
//! 2. `~/.agents/skills/symbiote-terminal/SKILL.md` (generated from `COMMANDS`)
//! 3. `mcpServers.symbiote` (`sym mcp`) and lifecycle hooks in each agent's config.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sym_protocol::COMMANDS;

const HOOK_SCRIPT: &str = include_str!("../../../hooks/sym-agent-hook.sh");
const OPENCODE_PLUGIN: &str = include_str!("../../../hooks/opencode-plugin.js");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentKind {
    ClaudeCode,
    GeminiCli,
    OpenCode,
    Antigravity,
    Codex,
    Cursor,
}

impl AgentKind {
    pub const ALL: [AgentKind; 6] = [
        AgentKind::ClaudeCode,
        AgentKind::GeminiCli,
        AgentKind::OpenCode,
        AgentKind::Antigravity,
        AgentKind::Codex,
        AgentKind::Cursor,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::GeminiCli => "Gemini CLI",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Antigravity => "Antigravity",
            AgentKind::Codex => "Codex CLI",
            AgentKind::Cursor => "Cursor",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude-code",
            AgentKind::GeminiCli => "gemini-cli",
            AgentKind::OpenCode => "opencode",
            AgentKind::Antigravity => "antigravity",
            AgentKind::Codex => "codex",
            AgentKind::Cursor => "cursor",
        }
    }

    pub const fn capabilities(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Hooks + MCP + Skill",
            AgentKind::GeminiCli => "Hooks + MCP + Skill",
            AgentKind::OpenCode => "Hooks + Skill",
            AgentKind::Antigravity => "MCP + Skill",
            AgentKind::Codex => "Skill",
            AgentKind::Cursor => "MCP + Skill",
        }
    }

    /// Agent-native `SKILL.md` destination so each tool discovers `symbiote-terminal`.
    pub fn skill_path(self, home: &Path) -> PathBuf {
        match self {
            AgentKind::ClaudeCode => home.join(".claude/skills/symbiote-terminal/SKILL.md"),
            AgentKind::GeminiCli => home.join(".gemini/skills/symbiote-terminal/SKILL.md"),
            AgentKind::OpenCode => home.join(".config/opencode/skills/symbiote-terminal/SKILL.md"),
            AgentKind::Antigravity => {
                home.join(".gemini/antigravity/skills/symbiote-terminal/SKILL.md")
            }
            AgentKind::Codex => home.join(".codex/skills/symbiote-terminal/SKILL.md"),
            AgentKind::Cursor => home.join(".cursor/skills/symbiote-terminal/SKILL.md"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedAgent {
    pub kind: AgentKind,
    pub installed: bool,
    pub connected: bool,
    pub config_path: PathBuf,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn setup_marker_path(home: &Path) -> PathBuf {
    home.join(".symbiote").join("agent_setup_done")
}

pub fn should_prompt_setup(home: &Path) -> bool {
    if setup_marker_path(home).exists() {
        return false;
    }
    let agents = detect_agents(home);
    agents.iter().any(|a| a.installed && !a.connected)
}

pub fn mark_setup_dismissed(home: &Path) {
    let marker = setup_marker_path(home);
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(marker, "1\n");
}

fn on_path(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(bin).is_file())
}

pub fn detect_agents(home: &Path) -> Vec<DetectedAgent> {
    AgentKind::ALL
        .iter()
        .copied()
        .map(|kind| {
            let (dir, config_path, bin) = match kind {
                AgentKind::ClaudeCode => (
                    home.join(".claude"),
                    home.join(".claude/settings.json"),
                    "claude",
                ),
                AgentKind::GeminiCli => (
                    home.join(".gemini"),
                    home.join(".gemini/settings.json"),
                    "gemini",
                ),
                AgentKind::OpenCode => (
                    home.join(".config/opencode"),
                    home.join(".config/opencode/opencode.json"),
                    "opencode",
                ),
                AgentKind::Antigravity => (
                    home.join(".gemini/antigravity"),
                    home.join(".gemini/antigravity/mcp_config.json"),
                    "agy",
                ),
                AgentKind::Codex => (
                    home.join(".codex"),
                    home.join(".agents/skills/symbiote-terminal/SKILL.md"),
                    "codex",
                ),
                AgentKind::Cursor => (
                    home.join(".cursor"),
                    home.join(".cursor/mcp.json"),
                    "cursor",
                ),
            };
            let installed = dir.exists() || on_path(bin);
            let connected = is_agent_connected(kind, &config_path, home);
            DetectedAgent {
                kind,
                installed,
                connected,
                config_path,
            }
        })
        .collect()
}

fn is_agent_connected(kind: AgentKind, config_path: &Path, home: &Path) -> bool {
    if !kind.skill_path(home).is_file() {
        return false;
    }
    if kind == AgentKind::OpenCode {
        let Some(plugin_path) = config_path
            .parent()
            .map(|dir| dir.join("plugins/symbiote.js"))
        else {
            return false;
        };
        return std::fs::read_to_string(plugin_path)
            .map(|text| text.contains("sym-agent-hook.sh"))
            .unwrap_or(false);
    }
    let Ok(text) = std::fs::read_to_string(config_path) else {
        return false;
    };
    match kind {
        AgentKind::Codex => text.contains("symbiote-terminal"),
        AgentKind::Cursor | AgentKind::Antigravity => text.contains("\"symbiote\""),
        AgentKind::ClaudeCode | AgentKind::GeminiCli => {
            text.contains("sym-agent-hook.sh") && text.contains("\"symbiote\"")
        }
        AgentKind::OpenCode => false,
    }
}

/// Generate the `SKILL.md` content from `sym_protocol::COMMANDS`.
pub fn generate_skill_markdown() -> String {
    let mut out = String::from(
        "---\nname: symbiote-terminal\ndescription: Control Symbiote workspaces, panes, Chrome-like tab groups, clipboard, themes, and agent status.\n---\n\n# Symbiote Terminal Control\n\nAll actions route identically through `sym` CLI flags or `sym mcp` tools (`sym_<cmd>`).\nUse `$SYMBIOTE_PANE_ID` (or `\"focused\"`) as `--pane` when inside a Symbiote shell.\n\n",
    );
    for cmd in COMMANDS {
        out.push_str(&format!("- **`{}`**: {}\n", cmd.name, cmd.summary));
    }
    out
}

fn resolve_sym_bin() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("sym")))
        .filter(|p| p.is_file())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "sym".to_string())
}

/// Write/refresh `~/.symbiote/hooks/sym-agent-hook.sh` and `sym-bin`.
pub fn install_hook_files(home: &Path) -> Result<(PathBuf, String), String> {
    let hook_path = home.join(".symbiote/hooks/sym-agent-hook.sh");
    if let Some(parent) = hook_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create hooks dir: {e}"))?;
    }
    std::fs::write(&hook_path, HOOK_SCRIPT).map_err(|e| format!("write hook script: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("make hook executable {}: {e}", hook_path.display()))?;
    }

    let sym_bin = resolve_sym_bin();
    let sym_bin_path = Path::new(&sym_bin);
    if sym_bin_path.is_absolute() && sym_bin_path.is_file() {
        let _ = std::fs::write(home.join(".symbiote/hooks/sym-bin"), format!("{sym_bin}\n"));
    }
    Ok((hook_path, sym_bin))
}

fn write_skill_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create skill dir: {e}"))?;
    }
    std::fs::write(path, content).map_err(|e| format!("write skill: {e}"))
}

/// Write `symbiote-terminal/SKILL.md` to the shared `.agents/skills` root and every installed agent's skill directory.
pub fn install_skill_files(home: &Path) -> Result<(), String> {
    let content = generate_skill_markdown();
    write_skill_file(
        &home.join(".agents/skills/symbiote-terminal/SKILL.md"),
        &content,
    )?;
    for agent in detect_agents(home) {
        if agent.installed {
            write_skill_file(&agent.kind.skill_path(home), &content)?;
        }
    }
    Ok(())
}

/// Keep installed hook scripts and agent skills in sync on app startup after setup has completed.
pub fn sync_installed_hooks(home: &Path) {
    if setup_marker_path(home).exists() || home.join(".symbiote/hooks/sym-agent-hook.sh").exists() {
        let _ = install_hook_files(home);
        let _ = install_skill_files(home);
        let opencode_config = home.join(".config/opencode/opencode.json");
        if opencode_config.parent().is_some_and(Path::exists) {
            let _ = install_opencode_plugin(&opencode_config);
        }
    }
}

fn opencode_plugin_path(config_path: &Path) -> Option<PathBuf> {
    config_path
        .parent()
        .map(|dir| dir.join("plugins/symbiote.js"))
}

fn install_opencode_plugin(config_path: &Path) -> Result<PathBuf, String> {
    let plugin_path = opencode_plugin_path(config_path)
        .ok_or_else(|| "resolve OpenCode plugin path".to_string())?;
    if let Some(parent) = plugin_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create OpenCode plugins dir: {e}"))?;
    }
    std::fs::write(&plugin_path, OPENCODE_PLUGIN)
        .map_err(|e| format!("write OpenCode plugin: {e}"))?;
    Ok(plugin_path)
}

/// Install the hook script, `SKILL.md`, and configure all detected agents in one click.
pub fn connect_all_detected(home: &Path) -> Result<Vec<String>, String> {
    let (hook_path, sym_bin) = install_hook_files(home)?;
    install_skill_files(home)?;

    let mut connected = Vec::new();
    for agent in detect_agents(home) {
        if !agent.installed {
            continue;
        }
        match agent.kind {
            AgentKind::ClaudeCode => {
                merge_claude_settings(&agent.config_path, &hook_path, &sym_bin)?;
                connected.push(agent.kind.name().to_string());
            }
            AgentKind::GeminiCli => {
                merge_gemini_settings(&agent.config_path, &hook_path, &sym_bin)?;
                connected.push(agent.kind.name().to_string());
            }
            AgentKind::OpenCode => {
                install_opencode_plugin(&agent.config_path)?;
                connected.push(agent.kind.name().to_string());
            }
            AgentKind::Cursor | AgentKind::Antigravity => {
                merge_mcp_only(&agent.config_path, &sym_bin)?;
                connected.push(agent.kind.name().to_string());
            }
            AgentKind::Codex => {
                connected.push(agent.kind.name().to_string());
            }
        }
    }
    mark_setup_dismissed(home);
    Ok(connected)
}

fn read_json_obj(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
}

fn write_json_pretty(path: &Path, val: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    std::fs::write(path, format!("{text}\n")).map_err(|e| format!("write {}: {e}", path.display()))
}

fn merge_mcp_entry(root: &mut Value, sym_bin: &str) {
    let obj = root.as_object_mut().expect("json object");
    let servers = obj
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut();
    if let Some(map) = servers {
        map.insert(
            "symbiote".to_string(),
            json!({ "command": sym_bin, "args": ["mcp"] }),
        );
    }
}

fn upsert_hook_event(
    hooks_map: &mut serde_json::Map<String, Value>,
    event: &str,
    matcher: Option<&str>,
    hook_cmd: &str,
) {
    let sym_entry = if let Some(m) = matcher {
        json!({ "matcher": m, "hooks": [{ "type": "command", "command": hook_cmd }] })
    } else {
        json!({ "hooks": [{ "type": "command", "command": hook_cmd }] })
    };
    let mut entries = hooks_map
        .get(event)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    entries.retain(|item| !item.to_string().contains("sym-agent-hook.sh"));
    entries.push(sym_entry);
    hooks_map.insert(event.to_string(), Value::Array(entries));
}

fn merge_claude_settings(path: &Path, hook_path: &Path, sym_bin: &str) -> Result<(), String> {
    let mut root = read_json_obj(path)?;
    merge_mcp_entry(&mut root, sym_bin);
    let hook_cmd = hook_path.display().to_string();
    let hooks = root
        .as_object_mut()
        .expect("json object")
        .entry("hooks")
        .or_insert_with(|| json!({}));
    if let Some(map) = hooks.as_object_mut() {
        for (event, matcher) in [
            ("UserPromptSubmit", None),
            ("PreToolUse", Some("*")),
            ("PostToolUse", Some("*")),
            ("PostToolUseFailure", Some("*")),
            ("PermissionRequest", None),
            ("Notification", None),
            ("Stop", None),
            ("SubagentStart", None),
            ("SubagentStop", None),
            ("PreCompact", None),
            ("TaskCompleted", None),
            ("SessionStart", None),
            ("SessionEnd", None),
        ] {
            upsert_hook_event(map, event, matcher, &hook_cmd);
        }
    }
    write_json_pretty(path, &root)
}

fn merge_gemini_settings(path: &Path, hook_path: &Path, sym_bin: &str) -> Result<(), String> {
    let mut root = read_json_obj(path)?;
    merge_mcp_entry(&mut root, sym_bin);
    let hook_cmd = hook_path.display().to_string();
    let hooks = root
        .as_object_mut()
        .expect("json object")
        .entry("hooks")
        .or_insert_with(|| json!({}));
    if let Some(map) = hooks.as_object_mut() {
        for event in [
            "BeforeAgent",
            "AfterAgent",
            "BeforeModel",
            "AfterModel",
            "BeforeTool",
            "AfterTool",
            "Notification",
            "SessionEnd",
        ] {
            upsert_hook_event(map, event, None, &hook_cmd);
        }
    }
    write_json_pretty(path, &root)
}

fn merge_mcp_only(path: &Path, sym_bin: &str) -> Result<(), String> {
    let mut root = read_json_obj(path)?;
    merge_mcp_entry(&mut root, sym_bin);
    write_json_pretty(path, &root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_click_setup_detects_and_merges_preserving_existing_config() {
        let base = std::env::temp_dir().join(format!("sym-agent-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".claude")).unwrap();
        std::fs::create_dir_all(base.join(".gemini")).unwrap();
        std::fs::create_dir_all(base.join(".config/opencode")).unwrap();
        std::fs::write(
            base.join(".claude/settings.json"),
            r#"{"theme":"dark","hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"other-hook"}]}]},"mcpServers":{"other":{"command":"x"}}}"#,
        )
        .unwrap();

        assert!(should_prompt_setup(&base));
        let connected = connect_all_detected(&base).expect("connect");
        assert!(connected.contains(&"Claude Code".to_string()));
        assert!(connected.contains(&"Gemini CLI".to_string()));
        assert!(connected.contains(&"OpenCode".to_string()));
        assert!(!should_prompt_setup(&base));

        let opencode_plugin = base.join(".config/opencode/plugins/symbiote.js");
        assert!(opencode_plugin.is_file());
        assert!(
            detect_agents(&base)
                .into_iter()
                .find(|a| a.kind == AgentKind::OpenCode)
                .unwrap()
                .connected
        );

        let claude: Value = serde_json::from_str(
            &std::fs::read_to_string(base.join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(claude["theme"], "dark");
        assert_eq!(claude["mcpServers"]["other"]["command"], "x");
        assert_eq!(claude["mcpServers"]["symbiote"]["args"][0], "mcp");
        assert!(claude["hooks"]["PreToolUse"].is_array());
        assert!(claude["hooks"]["UserPromptSubmit"].is_array());
        assert_eq!(claude["hooks"]["SessionStart"].as_array().unwrap().len(), 2);
        assert!(
            base.join(".agents/skills/symbiote-terminal/SKILL.md")
                .is_file()
        );
        assert!(
            base.join(".claude/skills/symbiote-terminal/SKILL.md")
                .is_file()
        );
        assert!(
            base.join(".gemini/skills/symbiote-terminal/SKILL.md")
                .is_file()
        );
        assert!(
            base.join(".config/opencode/skills/symbiote-terminal/SKILL.md")
                .is_file()
        );
        assert!(base.join(".symbiote/hooks/sym-agent-hook.sh").is_file());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn startup_sync_refreshes_a_stale_opencode_plugin() {
        let base = std::env::temp_dir().join(format!("sym-agent-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".config/opencode/plugins")).unwrap();
        std::fs::create_dir_all(base.join(".symbiote")).unwrap();
        std::fs::write(setup_marker_path(&base), b"done").unwrap();

        let plugin = base.join(".config/opencode/plugins/symbiote.js");
        std::fs::write(&plugin, "// stale plugin without v2 hooks\n").unwrap();

        sync_installed_hooks(&base);

        let refreshed = std::fs::read_to_string(&plugin).unwrap();
        assert!(refreshed.contains("session.hook"));
        assert!(refreshed.contains("tool.hook"));
        assert_ne!(refreshed, "// stale plugin without v2 hooks\n");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn startup_sync_leaves_untouched_homes_alone() {
        let base = std::env::temp_dir().join(format!("sym-agent-sync-idle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".config/opencode")).unwrap();

        sync_installed_hooks(&base);

        assert!(
            !base.join(".config/opencode/plugins/symbiote.js").exists(),
            "sync must not install integrations before setup has run"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
