//! Workspace state persistence (`state.json`) for `symd`.
//!
//! Saves and restores spaces, tab groups, tabs, split layouts, pane working
//! directories, active space/tab, and the active theme (including font).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sym_protocol::{Layout, PaneId, SpaceId, TabGroupId, TabGroupSnapshot, TabId, Theme};

const STATE_VERSION: u32 = 1;

/// Returns the path to the persisted workspace state file.
///
/// Uses `$SYMBIOTE_STATE` when set and non-empty, otherwise `~/.symbiote/state.json`.
pub fn state_path() -> PathBuf {
    if let Ok(path) = std::env::var("SYMBIOTE_STATE") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".symbiote").join("state.json")
}

/// Top-level persisted workspace snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedState {
    pub version: u32,
    pub theme: Theme,
    pub active_space: Option<SpaceId>,
    pub spaces: Vec<PersistedSpace>,
    #[serde(default)]
    pub boxes: Vec<PersistedBox>,
}

/// Persisted representation of a configured remote SSH box.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedBox {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub identity_file: Option<String>,
    #[serde(default)]
    pub ssh_config: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub auto_reconnect: bool,
}

/// Persisted representation of a single space.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedSpace {
    pub id: SpaceId,
    pub name: String,
    pub groups: Vec<TabGroupSnapshot>,
    pub active_tab: Option<TabId>,
    pub tabs: Vec<PersistedTab>,
    #[serde(default)]
    pub remote_box: Option<String>,
}

/// Persisted representation of a single tab.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedTab {
    pub id: TabId,
    pub title: String,
    #[serde(default)]
    pub auto_title: bool,
    pub group: Option<TabGroupId>,
    pub zoomed: Option<PaneId>,
    pub layout: Layout,
    pub focused: PaneId,
    pub panes: Vec<PersistedPane>,
}

/// Persisted representation of a single pane.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedPane {
    pub id: PaneId,
    pub title: String,
    pub cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<sym_protocol::PaneAgentSession>,
}

/// Atomically write `state` as JSON to `path` via a temp file + rename.
pub fn save_state(path: &Path, state: &PersistedState) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create state dir {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("serialize workspace state: {e}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    std::fs::write(&tmp, json).map_err(|e| format!("write temp state {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename state {} -> {}: {e}", tmp.display(), path.display())
    })
}

/// Load persisted state from `path`, returning `None` if missing, unreadable,
/// corrupt, or empty.
pub fn load_state(path: &Path) -> Option<PersistedState> {
    let raw = std::fs::read_to_string(path).ok()?;
    let state: PersistedState = serde_json::from_str(&raw).ok()?;
    if state.version != STATE_VERSION || state.spaces.is_empty() {
        return None;
    }
    Some(state)
}

pub(crate) const fn current_version() -> u32 {
    STATE_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};
    use sym_protocol::{SplitDir, Theme};

    use crate::model::{Host, SpawnedPane, Workspace};
    use crate::pty::SpawnSpec;

    struct TestHost;
    impl Host for TestHost {
        fn spawn(&self, _spec: &SpawnSpec) -> Result<SpawnedPane, String> {
            Ok(SpawnedPane {
                reader: None,
                writer: None,
                killer: None,
                resize: None,
                pid: None,
            })
        }
    }

    #[test]
    fn save_and_load_round_trip_and_corrupt_fallback() {
        let dir = std::env::temp_dir().join(format!("symd-persist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("state.json");

        assert!(load_state(&path).is_none());

        let state = PersistedState {
            version: STATE_VERSION,
            theme: Theme::default(),
            active_space: Some(SpaceId("space-1".into())),
            boxes: Vec::new(),
            spaces: vec![PersistedSpace {
                id: SpaceId("space-1".into()),
                name: "work".into(),
                groups: vec![TabGroupSnapshot {
                    id: TabGroupId("group-1".into()),
                    title: "backend".into(),
                    color: "#7aa2f7".into(),
                    collapsed: true,
                }],
                active_tab: Some(TabId("tab-1".into())),
                remote_box: None,
                tabs: vec![PersistedTab {
                    id: TabId("tab-1".into()),
                    title: "api".into(),
                    auto_title: false,
                    group: Some(TabGroupId("group-1".into())),
                    zoomed: None,
                    layout: Layout::Split {
                        dir: SplitDir::Right,
                        ratio: 0.5,
                        first: Box::new(Layout::Leaf {
                            pane: PaneId("pane-1".into()),
                        }),
                        second: Box::new(Layout::Leaf {
                            pane: PaneId("pane-2".into()),
                        }),
                    },
                    focused: PaneId("pane-2".into()),
                    panes: vec![
                        PersistedPane {
                            id: PaneId("pane-1".into()),
                            title: "editor".into(),
                            cwd: Some(PathBuf::from("/tmp/a")),
                            agent_session: None,
                        },
                        PersistedPane {
                            id: PaneId("pane-2".into()),
                            title: "server".into(),
                            cwd: Some(PathBuf::from("/tmp/b")),
                            agent_session: Some(sym_protocol::PaneAgentSession {
                                agent: sym_protocol::AgentKind::ClaudeCode,
                                session_id: "4c287450-bcbd-4030-9353-6d4aeb4359e1".into(),
                                title: Some("Fix SSH".into()),
                            }),
                        },
                    ],
                }],
            }],
        };

        save_state(&path, &state).expect("save_state");
        let loaded = load_state(&path).expect("load_state");
        assert_eq!(loaded, state);

        std::fs::write(&path, "{not valid json").expect("write corrupt");
        assert!(load_state(&path).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_round_trip_preserves_spaces_groups_layouts_cwds_and_theme() {
        let (tx, _rx) = mpsc::channel();
        let mut theme = crate::themes::load_theme("tokyo-night").expect("tokyo-night theme");
        theme.fonts.mono = "JetBrains Mono".into();
        theme.fonts.mono_size = 14.0;

        let persisted = PersistedState {
            version: STATE_VERSION,
            theme: theme.clone(),
            active_space: Some(SpaceId("space-2".into())),
            boxes: Vec::new(),
            spaces: vec![
                PersistedSpace {
                    id: SpaceId("space-1".into()),
                    name: "alpha".into(),
                    groups: vec![],
                    active_tab: Some(TabId("tab-1".into())),
                    remote_box: None,
                    tabs: vec![PersistedTab {
                        id: TabId("tab-1".into()),
                        title: "shell".into(),
                        auto_title: true,
                        group: None,
                        zoomed: None,
                        layout: Layout::Leaf {
                            pane: PaneId("pane-1".into()),
                        },
                        focused: PaneId("pane-1".into()),
                        panes: vec![PersistedPane {
                            id: PaneId("pane-1".into()),
                            title: "shell".into(),
                            cwd: Some(PathBuf::from("/tmp")),
                            agent_session: None,
                        }],
                    }],
                },
                PersistedSpace {
                    id: SpaceId("space-2".into()),
                    name: "beta".into(),
                    groups: vec![TabGroupSnapshot {
                        id: TabGroupId("group-5".into()),
                        title: "agents".into(),
                        color: "#bb9af7".into(),
                        collapsed: false,
                    }],
                    active_tab: Some(TabId("tab-3".into())),
                    remote_box: None,
                    tabs: vec![PersistedTab {
                        id: TabId("tab-3".into()),
                        title: "runner".into(),
                        auto_title: false,
                        group: Some(TabGroupId("group-5".into())),
                        zoomed: None,
                        layout: Layout::Split {
                            dir: SplitDir::Down,
                            ratio: 0.4,
                            first: Box::new(Layout::Leaf {
                                pane: PaneId("pane-4".into()),
                            }),
                            second: Box::new(Layout::Leaf {
                                pane: PaneId("pane-6".into()),
                            }),
                        },
                        focused: PaneId("pane-6".into()),
                        panes: vec![
                            PersistedPane {
                                id: PaneId("pane-4".into()),
                                title: "left".into(),
                                cwd: Some(PathBuf::from("/var/tmp")),
                                agent_session: None,
                            },
                            PersistedPane {
                                id: PaneId("pane-6".into()),
                                title: "right".into(),
                                cwd: Some(PathBuf::from("/tmp")),
                                agent_session: None,
                            },
                        ],
                    }],
                },
            ],
        };

        let ws = Workspace::from_persisted(
            Arc::new(TestHost),
            tx,
            PathBuf::from("/tmp/symd-test.sock"),
            persisted.clone(),
        );
        let round_tripped = ws.to_persisted();
        assert_eq!(round_tripped, persisted);
    }
}
