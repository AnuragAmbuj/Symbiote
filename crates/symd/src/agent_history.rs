//! Discovery and parsing of historical coding-agent sessions across local tools.
//!
//! Currently supports Claude Code (`~/.claude/projects`), OpenCode
//! (`~/.local/share/opencode/opencode.db`), and Antigravity (`agy conversations list`),
//! sorted newest-first into [`sym_protocol::AgentSessionSummary`].

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use sym_protocol::{AgentKind, AgentSessionSummary};

/// Filesystem and binary locations used for session discovery.
#[derive(Debug, Clone)]
pub struct DiscoverySources {
    pub claude_projects_dir: Option<PathBuf>,
    pub opencode_db_path: Option<PathBuf>,
    pub agy_binary: Option<PathBuf>,
}

impl DiscoverySources {
    /// Resolve default user-home locations on the current machine.
    pub fn system_default() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let claude_projects_dir = home.as_ref().map(|h| h.join(".claude").join("projects"));
        let opencode_db_path = home.as_ref().map(|h| {
            h.join(".local")
                .join("share")
                .join("opencode")
                .join("opencode.db")
        });
        let agy_binary = find_binary("agy", home.as_deref());
        Self {
            claude_projects_dir,
            opencode_db_path,
            agy_binary,
        }
    }
}

/// Discover recent sessions for `filter` (or all supported agents when `None`).
pub fn discover_sessions(filter: Option<AgentKind>, limit: usize) -> Vec<AgentSessionSummary> {
    discover_sessions_from(&DiscoverySources::system_default(), filter, limit)
}

/// Discover recent sessions from explicit [`DiscoverySources`] (testable seam).
pub fn discover_sessions_from(
    sources: &DiscoverySources,
    filter: Option<AgentKind>,
    limit: usize,
) -> Vec<AgentSessionSummary> {
    let cap = limit.clamp(1, 200);
    let mut out = Vec::new();
    let wants = |kind: AgentKind| filter.is_none() || filter == Some(kind);

    if wants(AgentKind::ClaudeCode)
        && let Some(dir) = sources.claude_projects_dir.as_deref()
    {
        out.extend(discover_claude_sessions(dir, cap));
    }
    if wants(AgentKind::OpenCode)
        && let Some(db) = sources.opencode_db_path.as_deref()
    {
        out.extend(discover_opencode_sessions(db, cap));
    }
    if wants(AgentKind::Antigravity)
        && let Some(bin) = sources.agy_binary.as_deref()
    {
        out.extend(discover_antigravity_sessions(bin));
    }

    out.sort_by(|a, b| {
        b.updated_at_ms
            .cmp(&a.updated_at_ms)
            .then_with(|| a.title.cmp(&b.title))
    });
    out.truncate(cap);
    out
}

fn find_binary(name: &str, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut fallbacks = vec![
        PathBuf::from("/opt/homebrew/bin").join(name),
        PathBuf::from("/usr/local/bin").join(name),
    ];
    if let Some(h) = home {
        fallbacks.push(h.join(".local").join("bin").join(name));
        fallbacks.push(h.join(".opencode").join("bin").join(name));
    }
    fallbacks.into_iter().find(|p| p.is_file())
}

fn discover_claude_sessions(projects_dir: &Path, limit: usize) -> Vec<AgentSessionSummary> {
    let Ok(project_entries) = std::fs::read_dir(projects_dir) else {
        return Vec::new();
    };

    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    for entry in project_entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(session_entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for file_entry in session_entries.flatten() {
            let fpath = file_entry.path();
            if fpath.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(stem) = fpath.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.starts_with("agent-") {
                continue;
            }
            let mtime_ms = file_entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            files.push((fpath, mtime_ms));
        }
    }

    files.sort_by_key(|a| std::cmp::Reverse(a.1));
    files.truncate(limit);

    files
        .into_iter()
        .filter_map(|(path, mtime_ms)| parse_claude_session_file(&path, mtime_ms))
        .collect()
}

fn parse_claude_session_file(path: &Path, mtime_ms: u64) -> Option<AgentSessionSummary> {
    let id = path.file_stem()?.to_str()?.to_string();
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut cwd: Option<String> = None;
    let mut title: Option<String> = None;
    let mut slug: Option<String> = None;

    for line in reader.lines().take(80).flatten() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if cwd.is_none()
            && let Some(c) = val.get("cwd").and_then(|v| v.as_str())
            && !c.trim().is_empty()
        {
            cwd = Some(c.to_string());
        }
        if let Some(custom) = val.get("customTitle").and_then(|v| v.as_str())
            && !custom.trim().is_empty()
        {
            title = Some(custom.trim().to_string());
        }
        if slug.is_none()
            && let Some(s) = val.get("slug").and_then(|v| v.as_str())
            && !s.trim().is_empty()
        {
            slug = Some(s.trim().to_string());
        }
        if title.is_none()
            && val.get("type").and_then(|v| v.as_str()) == Some("user")
            && let Some(content) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(extract_text_content)
        {
            let cleaned = clean_prompt_snippet(&content);
            if !cleaned.is_empty() {
                title = Some(cleaned);
            }
        }
        if cwd.is_some() && title.is_some() {
            break;
        }
    }

    let final_title = title
        .or(slug)
        .or_else(|| {
            cwd.as_deref()
                .and_then(|c| Path::new(c).file_name())
                .and_then(|n| n.to_str())
                .map(|s| format!("Claude in {s}"))
        })
        .unwrap_or_else(|| format!("Claude {}", &id[..id.len().min(8)]));

    Some(AgentSessionSummary {
        id,
        agent: AgentKind::ClaudeCode,
        title: final_title,
        cwd,
        updated_at_ms: mtime_ms,
        status: None,
    })
}

fn extract_text_content(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return Some(s.to_string());
    }
    if let Some(arr) = val.as_array() {
        for item in arr {
            if item.get("type").and_then(|v| v.as_str()) == Some("text")
                && let Some(text) = item.get("text").and_then(|v| v.as_str())
            {
                return Some(text.to_string());
            }
        }
    }
    None
}

fn clean_prompt_snippet(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("<local-command-")
        || trimmed.starts_with("<command-name>")
    {
        return String::new();
    }
    let single_line = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&single_line, 80)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn discover_opencode_sessions(db_path: &Path, limit: usize) -> Vec<AgentSessionSummary> {
    if !db_path.is_file() {
        return Vec::new();
    }
    let query = format!(
        "SELECT id, replace(replace(coalesce(title,''), char(10), ' '), char(9), ' '), coalesce(directory,''), coalesce(time_updated,0) FROM session_v2 ORDER BY time_updated DESC LIMIT {limit};"
    );
    let Ok(output) = Command::new("sqlite3")
        .arg("-separator")
        .arg("\t")
        .arg("-noheader")
        .arg(db_path)
        .arg(query)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_opencode_tsv(&stdout)
}

/// Parse tab-separated `id, title, directory, time_updated_ms` rows from OpenCode.
pub fn parse_opencode_tsv(tsv: &str) -> Vec<AgentSessionSummary> {
    tsv.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let id = parts.next()?.trim();
            if id.is_empty() {
                return None;
            }
            let raw_title = parts.next().unwrap_or("").trim();
            let raw_dir = parts.next().unwrap_or("").trim();
            let updated_at_ms = parts
                .next()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let title = if raw_title.is_empty() {
                format!("OpenCode {}", &id[..id.len().min(10)])
            } else {
                truncate_chars(raw_title, 80)
            };
            Some(AgentSessionSummary {
                id: id.to_string(),
                agent: AgentKind::OpenCode,
                title,
                cwd: (!raw_dir.is_empty()).then(|| raw_dir.to_string()),
                updated_at_ms,
                status: None,
            })
        })
        .collect()
}

fn discover_antigravity_sessions(agy_bin: &Path) -> Vec<AgentSessionSummary> {
    let Ok(output) = Command::new(agy_bin)
        .args(["conversations", "list", "--limit", "0"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_agy_conversations_output(&stdout)
}

/// Parse the table printed by `agy conversations list`.
pub fn parse_agy_conversations_output(output: &str) -> Vec<AgentSessionSummary> {
    let mut sessions = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Saved conversations:")
            || trimmed.starts_with("ID ")
            || trimmed.starts_with("Showing ")
        {
            continue;
        }
        // Expected columns: <id>  <size> <unit>  <YYYY-MM-DD HH:MM>  <status>  <title...>
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 7 {
            continue;
        }
        let id = tokens[0];
        if !looks_like_uuid(id) {
            continue;
        }
        let date = tokens[3];
        let time = tokens[4];
        let status = tokens[5];
        let title_raw = tokens[6..].join(" ");
        let title = if title_raw.is_empty() || title_raw == "(untitled)" {
            format!("Antigravity {}", &id[..id.len().min(8)])
        } else {
            truncate_chars(&title_raw, 80)
        };
        let updated_at_ms = parse_ymdhms_to_ms(date, time).unwrap_or(0);
        sessions.push(AgentSessionSummary {
            id: id.to_string(),
            agent: AgentKind::Antigravity,
            title,
            cwd: None,
            updated_at_ms,
            status: Some(status.to_string()),
        });
    }
    sessions
}

fn looks_like_uuid(s: &str) -> bool {
    s.len() >= 32 && s.contains('-') && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Convert `YYYY-MM-DD` and `HH:MM` (UTC-approximated for sorting) into epoch milliseconds.
fn parse_ymdhms_to_ms(date: &str, time: &str) -> Option<u64> {
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse algorithm.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hour * 3600 + minute * 60;
    u64::try_from(secs).ok().map(|s| s * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_conversations_table_and_skips_headers() {
        let sample = "\
Saved conversations: 2 (total 12.0 MB)

ID                                    SIZE      MODIFIED          STATUS  TITLE
891f76e7-1930-4ede-bef2-2f7d376a8419  8.8 MB    2026-12-12 10:22  active  UI/UX Improvement and Implementation Review
3ab9e56f-c0fa-4abf-ae66-b1e989683f1c  3.5 MB    2026-11-24 20:44  idle    (untitled)

Showing 2 of 2 conversations.
";
        let sessions = parse_agy_conversations_output(sample);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].agent, AgentKind::Antigravity);
        assert_eq!(sessions[0].id, "891f76e7-1930-4ede-bef2-2f7d376a8419");
        assert_eq!(
            sessions[0].title,
            "UI/UX Improvement and Implementation Review"
        );
        assert_eq!(sessions[0].status.as_deref(), Some("active"));
        assert!(sessions[0].updated_at_ms > sessions[1].updated_at_ms);
        assert_eq!(sessions[1].title, "Antigravity 3ab9e56f");
    }

    #[test]
    fn parses_opencode_tsv_rows() {
        let tsv = "ses_abc123\tsymd client/server\t/Users/test/Symbiote\t1797050942872\nses_def456\t\t\t1796455447758\n";
        let sessions = parse_opencode_tsv(tsv);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].agent, AgentKind::OpenCode);
        assert_eq!(sessions[0].title, "symd client/server");
        assert_eq!(sessions[0].cwd.as_deref(), Some("/Users/test/Symbiote"));
        assert_eq!(sessions[0].updated_at_ms, 1_797_050_942_872);
        assert_eq!(sessions[1].cwd, None);
        assert_eq!(sessions[1].title, "OpenCode ses_def456");
    }

    #[test]
    fn discovers_claude_jsonl_from_temp_dir() {
        let dir =
            std::env::temp_dir().join(format!("symd-agent-history-test-{}", std::process::id()));
        let proj = dir.join("-Users-test-Symbiote");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&proj).unwrap();
        let file = proj.join("4c287450-bcbd-4030-9353-6d4aeb4359e1.jsonl");
        std::fs::write(
            &file,
            concat!(
                r#"{"type":"user","cwd":"/Users/test/Symbiote","message":{"role":"user","content":"<local-command-caveat>ignore</local-command-caveat>"}}"#,
                "\n",
                r#"{"type":"user","cwd":"/Users/test/Symbiote","message":{"role":"user","content":"Fix SSH reconnect timeout"}}"#,
                "\n"
            ),
        )
        .unwrap();

        let sources = DiscoverySources {
            claude_projects_dir: Some(dir.clone()),
            opencode_db_path: None,
            agy_binary: None,
        };
        let sessions = discover_sessions_from(&sources, Some(AgentKind::ClaudeCode), 10);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "4c287450-bcbd-4030-9353-6d4aeb4359e1");
        assert_eq!(sessions[0].title, "Fix SSH reconnect timeout");
        assert_eq!(sessions[0].cwd.as_deref(), Some("/Users/test/Symbiote"));
    }
}
