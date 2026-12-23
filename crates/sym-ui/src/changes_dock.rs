//! Collapsible right-hand Git Changes & Diff dock for `sym-ui`.
//!
//! Displays modified files from `git status --porcelain` with `M`/`A`/`D`/`?`
//! markers, `+add -del` line stats from `git diff --numstat HEAD`, and a
//! colored unified diff viewer for the selected file.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use gpui_kit::prelude::*;
use gpui_kit::{SharedString, div, px, rgb};

use crate::icons::{CLOSE, UiPalette, hsla_u32, shared};

const MAX_DIFF_LINES: usize = 500;
const MAX_TREE_FILES: usize = 250;

/// Active tab inside the right-hand dock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockTab {
    #[default]
    Changes,
    Files,
}

/// One changed file entry reported by `git status --porcelain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub status: char, // 'M', 'A', 'D', 'R', '?'
    pub added: usize,
    pub deleted: usize,
}

/// Classification of one line inside a unified diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Meta,
    Hunk,
    Add,
    Del,
    Context,
}

/// One parsed line of unified diff output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

/// State owned by `Shell` for the collapsible right-hand Changes dock.
#[derive(Clone, Debug, Default)]
pub struct ChangesDockState {
    pub open: bool,
    pub tab: DockTab,
    pub cwd: Option<String>,
    pub files: Vec<ChangedFile>,
    pub selected_file: Option<String>,
    pub diff_lines: Vec<DiffLine>,
    pub tree_files: Vec<String>,
    pub selected_tree_file: Option<String>,
    pub preview_lines: Vec<String>,
    pub open_files: Vec<String>,
    pub tree_filter: String,
    pub filter_focused: bool,
    pub total_added: usize,
    pub total_deleted: usize,
    pub error: Option<String>,
}

impl ChangesDockState {
    /// Switch active tab (`Changes` vs `Files`).
    pub fn set_tab(&mut self, tab: DockTab, cwd: Option<&str>) {
        self.tab = tab;
        self.filter_focused = false;
        if tab == DockTab::Files && self.tree_files.is_empty() {
            self.load_tree(cwd);
        }
    }

    /// Return the currently displayed relative path for the active tab.
    pub fn active_path(&self) -> Option<&str> {
        match self.tab {
            DockTab::Changes => self.selected_file.as_deref(),
            DockTab::Files => self.selected_tree_file.as_deref(),
        }
    }

    /// Return tree files matching `tree_filter` (case-insensitive substring).
    pub fn filtered_tree_files(&self) -> Vec<&String> {
        let q = self.tree_filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.tree_files.iter().collect();
        }
        self.tree_files
            .iter()
            .filter(|rel| rel.to_ascii_lowercase().contains(&q))
            .collect()
    }

    /// Look up the Git status marker (`M`/`A`/`D`/`R`/`?`) for a tree path.
    pub fn git_status_for(&self, rel: &str) -> Option<char> {
        self.files
            .iter()
            .find(|f| f.path == rel)
            .map(|f| f.status)
    }

    /// Handle a keystroke when the `Files` tree filter input is focused.
    pub fn handle_filter_key(&mut self, key: &str, key_char: Option<&str>, cmd: bool) -> bool {
        if !self.open || !self.filter_focused || self.tab != DockTab::Files {
            return false;
        }
        if cmd {
            return false;
        }
        match key {
            "escape" => {
                if self.tree_filter.is_empty() {
                    self.filter_focused = false;
                } else {
                    self.tree_filter.clear();
                }
                true
            }
            "enter" => {
                if let Some(first) = self.filtered_tree_files().first().map(|s| (*s).clone()) {
                    self.open_tree_file(first);
                }
                self.filter_focused = false;
                true
            }
            "backspace" => {
                self.tree_filter.pop();
                true
            }
            _ => {
                if let Some(ch) = key_char.filter(|s| !s.is_empty() && !s.chars().any(char::is_control)) {
                    self.tree_filter.push_str(ch);
                    true
                } else if key.len() == 1 {
                    self.tree_filter.push_str(key);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Push a path into the multi-file tabs strip if not already open.
    fn record_open_file(&mut self, rel: &str) {
        if !self.open_files.iter().any(|p| p == rel) {
            self.open_files.push(rel.to_string());
        }
    }

    /// Close a file tab from the multi-file tab strip.
    pub fn close_open_file(&mut self, rel: &str) {
        let Some(idx) = self.open_files.iter().position(|p| p == rel) else {
            return;
        };
        self.open_files.remove(idx);
        let next = self
            .open_files
            .get(idx.saturating_sub(1))
            .cloned();
        if self.selected_tree_file.as_deref() == Some(rel) {
            if let Some(path) = next.clone() {
                self.open_tree_file(path);
            } else {
                self.selected_tree_file = None;
                self.preview_lines.clear();
            }
        }
        if self.selected_file.as_deref() == Some(rel) {
            if let Some(path) = next.filter(|p| self.files.iter().any(|f| &f.path == p)) {
                self.selected_file = Some(path);
                self.load_selected_diff();
            } else {
                self.selected_file = self.files.first().map(|f| f.path.clone());
                self.load_selected_diff();
            }
        }
    }

    /// Scan workspace files for the `Files` tab (skipping build/VCS noise).
    pub fn load_tree(&mut self, cwd: Option<&str>) {
        self.tree_files.clear();
        let Some(dir) = cwd
            .or(self.cwd.as_deref())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            return;
        };
        let root = Path::new(&dir);
        if !root.is_dir() {
            return;
        }
        let mut collected = Vec::new();
        walk_dir_files(root, root, &mut collected, MAX_TREE_FILES);
        collected.sort();
        self.cwd = Some(dir);
        self.tree_files = collected;
    }

    /// Preview a read-only file from the `Files` tab.
    pub fn open_tree_file(&mut self, rel: String) {
        self.preview_lines.clear();
        self.filter_focused = false;
        let Some(dir) = self.cwd.as_deref() else {
            return;
        };
        let full = Path::new(dir).join(&rel);
        if let Ok(text) = std::fs::read_to_string(&full) {
            self.preview_lines = text
                .lines()
                .take(MAX_DIFF_LINES)
                .map(str::to_string)
                .collect();
        } else {
            self.preview_lines.push("(binary or unreadable file)".into());
        }
        self.record_open_file(&rel);
        self.selected_tree_file = Some(rel);
    }
    /// Toggle visibility and refresh when opening against `cwd`.
    pub fn toggle(&mut self, cwd: Option<&str>) {
        self.open = !self.open;
        if self.open {
            self.refresh(cwd);
        }
    }

    /// Refresh changed files and active file diff from Git in `cwd`.
    pub fn refresh(&mut self, cwd: Option<&str>) {
        let Some(dir) = cwd.filter(|s| !s.trim().is_empty()) else {
            self.cwd = None;
            self.files.clear();
            self.diff_lines.clear();
            self.selected_file = None;
            self.total_added = 0;
            self.total_deleted = 0;
            self.error = Some("No working directory detected for the active pane.".into());
            return;
        };
        if !Path::new(dir).is_dir() {
            self.error = Some("Working directory does not exist on this host.".into());
            return;
        }
        self.cwd = Some(dir.to_string());
        self.error = None;

        let status_out = Command::new("git")
            .args(["-C", dir, "status", "--porcelain"])
            .output();
        let Ok(status_out) = status_out else {
            self.error = Some("git is not available.".into());
            self.files.clear();
            self.diff_lines.clear();
            return;
        };
        if !status_out.status.success() {
            self.error = Some("Active pane is not inside a Git repository.".into());
            self.files.clear();
            self.diff_lines.clear();
            self.total_added = 0;
            self.total_deleted = 0;
            return;
        }

        let numstat_map = read_numstat(dir);
        let status_text = String::from_utf8_lossy(&status_out.stdout);
        let files = parse_porcelain_status(&status_text, &numstat_map);
        self.total_added = files.iter().map(|f| f.added).sum();
        self.total_deleted = files.iter().map(|f| f.deleted).sum();
        self.files = files;

        let keep_selected = self
            .selected_file
            .as_deref()
            .filter(|sel| self.files.iter().any(|f| f.path == *sel))
            .map(str::to_string);
        self.selected_file =
            keep_selected.or_else(|| self.files.first().map(|f| f.path.clone()));
        self.load_selected_diff();
    }

    /// Select a changed file and load its unified diff.
    pub fn select_file(&mut self, path: String) {
        self.filter_focused = false;
        self.record_open_file(&path);
        if self.selected_file.as_deref() == Some(path.as_str()) {
            return;
        }
        self.selected_file = Some(path);
        self.load_selected_diff();
    }

    fn load_selected_diff(&mut self) {
        self.diff_lines.clear();
        let (Some(dir), Some(rel)) = (self.cwd.as_deref(), self.selected_file.as_deref()) else {
            return;
        };
        let is_untracked = self
            .files
            .iter()
            .find(|f| f.path == rel)
            .is_some_and(|f| f.status == '?');
        if is_untracked {
            let full = Path::new(dir).join(rel);
            if let Ok(content) = std::fs::read_to_string(&full) {
                self.diff_lines.push(DiffLine {
                    kind: DiffLineKind::Meta,
                    text: format!("new file: {rel}"),
                });
                for line in content.lines().take(MAX_DIFF_LINES) {
                    self.diff_lines.push(DiffLine {
                        kind: DiffLineKind::Add,
                        text: format!("+ {line}"),
                    });
                }
            } else {
                self.diff_lines.push(DiffLine {
                    kind: DiffLineKind::Meta,
                    text: format!("untracked file (binary or unreadable): {rel}"),
                });
            }
            return;
        }
        let out = Command::new("git")
            .args(["-C", dir, "diff", "--no-color", "-U3", "HEAD", "--", rel])
            .output();
        if let Ok(out) = out
            && out.status.success()
        {
            let raw = String::from_utf8_lossy(&out.stdout);
            self.diff_lines = parse_diff_lines(&raw, MAX_DIFF_LINES);
        }
    }
}

fn walk_dir_files(root: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= limit {
            break;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(
            name,
            ".git" | "target" | "node_modules" | "dist" | ".venv" | "__pycache__"
        ) {
            continue;
        }
        if path.is_dir() {
            walk_dir_files(root, &path, out, limit);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().to_string());
        }
    }
}

fn read_numstat(dir: &str) -> HashMap<String, (usize, usize)> {
    let mut map = HashMap::new();
    let Ok(out) = Command::new("git")
        .args(["-C", dir, "diff", "--numstat", "HEAD"])
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.splitn(3, '\t');
        if let (Some(a), Some(d), Some(path)) = (parts.next(), parts.next(), parts.next()) {
            let added = a.parse::<usize>().unwrap_or(0);
            let deleted = d.parse::<usize>().unwrap_or(0);
            map.insert(path.trim().to_string(), (added, deleted));
        }
    }
    map
}

/// Parse `git status --porcelain` lines into structured [`ChangedFile`] rows.
pub fn parse_porcelain_status(
    raw: &str,
    numstat: &HashMap<String, (usize, usize)>,
) -> Vec<ChangedFile> {
    let mut out = Vec::new();
    for line in raw.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let mut path = line[3..].trim();
        if let Some((_, renamed_to)) = path.split_once(" -> ") {
            path = renamed_to.trim();
        }
        let status = if code == "??" {
            '?'
        } else if code.contains('A') {
            'A'
        } else if code.contains('D') {
            'D'
        } else if code.contains('R') {
            'R'
        } else {
            'M'
        };
        let (added, deleted) = numstat.get(path).copied().unwrap_or((0, 0));
        out.push(ChangedFile {
            path: path.to_string(),
            status,
            added,
            deleted,
        });
    }
    out
}

/// Parse unified diff text into typed [`DiffLine`] rows (capped at `limit`).
pub fn parse_diff_lines(raw: &str, limit: usize) -> Vec<DiffLine> {
    let mut out = Vec::new();
    for line in raw.lines().take(limit) {
        let kind = if line.starts_with("@@") {
            DiffLineKind::Hunk
        } else if line.starts_with("+++")
            || line.starts_with("---")
            || line.starts_with("diff --git")
            || line.starts_with("index ")
        {
            DiffLineKind::Meta
        } else if line.starts_with('+') {
            DiffLineKind::Add
        } else if line.starts_with('-') {
            DiffLineKind::Del
        } else {
            DiffLineKind::Context
        };
        out.push(DiffLine {
            kind,
            text: line.to_string(),
        });
    }
    out
}

/// Render the Paneflow-inspired right-hand floating Changes / Files dock card.
#[allow(clippy::too_many_arguments)]
pub fn render_changes_dock<V: 'static>(
    state: &ChangesDockState,
    p: &UiPalette,
    cx: &mut gpui_kit::Context<V>,
    on_select: impl Fn(&mut V, String) + 'static + Clone,
    on_tab: impl Fn(&mut V, DockTab) + 'static + Clone,
    on_open_tree_file: impl Fn(&mut V, String) + 'static + Clone,
    on_close_open_file: impl Fn(&mut V, String) + 'static + Clone,
    on_focus_filter: impl Fn(&mut V) + 'static + Clone,
    on_clear_filter: impl Fn(&mut V) + 'static + Clone,
    on_refresh: impl Fn(&mut V) + 'static,
    on_close: impl Fn(&mut V) + 'static,
) -> gpui_kit::AnyElement {
    let selected = state.selected_file.clone();
    let selected_tree = state.selected_tree_file.clone();
    let active_tab = state.tab;
    let total_added = state.total_added;
    let total_deleted = state.total_deleted;
    let file_count = state.files.len();
    let tree_count = state.tree_files.len();

    let on_tab_chg = on_tab.clone();
    let on_tab_files = on_tab;

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(36.0))
        .px(px(10.0))
        .border_b_1()
        .border_color(rgb(p.border))
        .flex_shrink_0()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .id("dock-tab-changes")
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(if active_tab == DockTab::Changes {
                            hsla_u32(p.raised, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .text_size(px(11.5))
                        .font_weight(if active_tab == DockTab::Changes {
                            gpui_kit::FontWeight::SEMIBOLD
                        } else {
                            gpui_kit::FontWeight::NORMAL
                        })
                        .text_color(rgb(if active_tab == DockTab::Changes {
                            p.foreground
                        } else {
                            p.muted
                        }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_tab_chg(this, DockTab::Changes);
                            cx.notify();
                        }))
                        .child(shared("Changes")),
                )
                .child(
                    div()
                        .id("dock-tab-files")
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(if active_tab == DockTab::Files {
                            hsla_u32(p.raised, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .text_size(px(11.5))
                        .font_weight(if active_tab == DockTab::Files {
                            gpui_kit::FontWeight::SEMIBOLD
                        } else {
                            gpui_kit::FontWeight::NORMAL
                        })
                        .text_color(rgb(if active_tab == DockTab::Files {
                            p.foreground
                        } else {
                            p.muted
                        }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_tab_files(this, DockTab::Files);
                            cx.notify();
                        }))
                        .child(shared("Files")),
                )
                .when(active_tab == DockTab::Changes && file_count > 0, |el| {
                    el.child(
                        div()
                            .pl(px(4.0))
                            .text_size(px(10.5))
                            .text_color(rgb(p.dim))
                            .child(shared(format!("{file_count}"))),
                    )
                })
                .when(active_tab == DockTab::Changes && total_added > 0, |el| {
                    el.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(0x4ade80))
                            .child(shared(format!("+{total_added}"))),
                    )
                })
                .when(active_tab == DockTab::Changes && total_deleted > 0, |el| {
                    el.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(0xf87171))
                            .child(shared(format!("-{total_deleted}"))),
                    )
                })
                .when(active_tab == DockTab::Files && tree_count > 0, |el| {
                    el.child(
                        div()
                            .pl(px(4.0))
                            .text_size(px(10.5))
                            .text_color(rgb(p.dim))
                            .child(shared(format!("{tree_count}"))),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .id("changes-dock-refresh")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .text_size(px(11.0))
                        .text_color(rgb(p.muted))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_refresh(this);
                            cx.notify();
                        }))
                        .child(shared("↻")),
                )
                .child(
                    div()
                        .id("changes-dock-close")
                        .p(px(4.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_close(this);
                            cx.notify();
                        }))
                        .child(crate::icons::icon(CLOSE, 12.0, p.muted)),
                ),
        );

    let mut file_list = div()
        .id("changes-file-list")
        .flex()
        .flex_col()
        .gap(px(1.0))
        .p(px(6.0))
        .max_h(px(190.0))
        .flex_shrink_0()
        .overflow_y_scroll()
        .border_b_1()
        .border_color(rgb(p.border));

    if let Some(err) = state.error.as_deref() {
        file_list = file_list.child(
            div()
                .p(px(8.0))
                .text_size(px(11.5))
                .text_color(rgb(p.dim))
                .child(shared(err.to_string())),
        );
    } else if state.files.is_empty() {
        file_list = file_list.child(
            div()
                .p(px(8.0))
                .text_size(px(11.5))
                .text_color(rgb(p.dim))
                .child(shared("Working tree clean.")),
        );
    } else {
        for file in &state.files {
            let is_sel = selected.as_deref() == Some(file.path.as_str());
            let marker_color = match file.status {
                'A' => 0x4ade80,
                'D' => 0xf87171,
                '?' => p.muted,
                _ => 0xfbbf24,
            };
            let path_click = file.path.clone();
            let on_sel = on_select.clone();
            let basename = Path::new(&file.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&file.path)
                .to_string();
            file_list = file_list.child(
                div()
                    .id(SharedString::from(format!("chg-file-{}", file.path)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(if is_sel {
                        hsla_u32(p.raised, 1.0)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_sel(this, path_click.clone());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(if is_sel { p.foreground } else { p.muted }))
                            .child(shared(basename)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .flex_shrink_0()
                            .when(file.added > 0, |r| {
                                r.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(rgb(0x4ade80))
                                        .child(shared(format!("+{}", file.added))),
                                )
                            })
                            .when(file.deleted > 0, |r| {
                                r.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(rgb(0xf87171))
                                        .child(shared(format!("-{}", file.deleted))),
                                )
                            })
                            .child(
                                div()
                                    .w(px(12.0))
                                    .text_size(px(10.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(marker_color))
                                    .child(shared(file.status.to_string())),
                            ),
                    ),
            );
        }
    }

    let mut diff_view = div()
        .id("changes-diff-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .py(px(6.0))
        .bg(rgb(p.term_bg));

    if state.diff_lines.is_empty() && state.error.is_none() && !state.files.is_empty() {
        diff_view = diff_view.child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .text_size(px(11.5))
                .text_color(rgb(p.dim))
                .child(shared("No textual diff available for this file.")),
        );
    } else {
        for line in &state.diff_lines {
            let (bg, fg) = match line.kind {
                DiffLineKind::Add => (hsla_u32(0x16a34a, 0.16), 0x86efac),
                DiffLineKind::Del => (hsla_u32(0xdc2626, 0.16), 0xfca5a5),
                DiffLineKind::Hunk => (hsla_u32(p.accent, 0.10), p.accent),
                DiffLineKind::Meta => (hsla_u32(p.term_bg, 0.0), p.dim),
                DiffLineKind::Context => (hsla_u32(p.term_bg, 0.0), p.foreground),
            };
            diff_view = diff_view.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(1.0))
                    .bg(bg)
                    .text_size(px(11.0))
                    .text_color(rgb(fg))
                    .whitespace_nowrap()
                    .child(shared(line.text.clone())),
            );
        }
    }

    let (list_el, body_el, line_count, minimap_bars) = if active_tab == DockTab::Files {
        let filtered = state.filtered_tree_files();
        let filter_active = state.filter_focused;
        let filter_text = state.tree_filter.clone();
        let on_focus = on_focus_filter.clone();
        let on_clear = on_clear_filter.clone();
        let filter_bar = div()
            .id("dock-tree-filter")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .mx(px(6.0))
            .mt(px(6.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(rgb(p.term_bg))
            .border_1()
            .border_color(if filter_active {
                hsla_u32(p.accent, 0.55)
            } else {
                hsla_u32(p.border, 0.7)
            })
            .cursor_text()
            .on_click(cx.listener(move |this, _, _, cx| {
                on_focus(this);
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(rgb(if filter_text.is_empty() {
                        p.dim
                    } else {
                        p.foreground
                    }))
                    .child(shared(if filter_text.is_empty() {
                        "Filter files…".to_string()
                    } else {
                        filter_text.clone()
                    })),
            )
            .when(!filter_text.is_empty(), |el| {
                el.child(
                    div()
                        .id("dock-tree-filter-clear")
                        .px(px(3.0))
                        .rounded(px(4.0))
                        .text_size(px(10.5))
                        .text_color(rgb(p.dim))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(p.foreground)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            on_clear(this);
                            cx.notify();
                        }))
                        .child(shared("×")),
                )
            });

        let mut tree_list = div()
            .id("dock-tree-list")
            .flex()
            .flex_col()
            .gap(px(1.0))
            .p(px(6.0))
            .max_h(px(195.0))
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(filter_bar);

        if filtered.is_empty() {
            tree_list = tree_list.child(
                div()
                    .p(px(8.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.dim))
                    .child(shared(if state.tree_files.is_empty() {
                        "No files found."
                    } else {
                        "No files match filter."
                    })),
            );
        } else {
            for rel in filtered {
                let is_sel = selected_tree.as_deref() == Some(rel.as_str());
                let rel_click = rel.clone();
                let on_open = on_open_tree_file.clone();
                let git_badge = state.git_status_for(rel);
                let badge_color = match git_badge {
                    Some('A') => 0x6bbf8a,
                    Some('D') => 0xc97b7b,
                    Some('?') => p.muted,
                    Some(_) => p.accent,
                    None => p.dim,
                };
                tree_list = tree_list.child(
                    div()
                        .id(SharedString::from(format!("tree-file-{rel}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(8.0))
                        .py(px(3.5))
                        .rounded(px(6.0))
                        .bg(if is_sel {
                            hsla_u32(p.raised, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_open(this, rel_click.clone());
                            cx.notify();
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(rgb(if is_sel { p.foreground } else { p.muted }))
                                .child(shared(rel.clone())),
                        )
                        .when_some(git_badge, |r, ch| {
                            r.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.0))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(badge_color))
                                    .child(shared(ch.to_string())),
                            )
                        }),
                );
            }
        }

        let mut preview = div()
            .id("dock-file-preview")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(6.0))
            .bg(rgb(p.term_bg));

        if state.preview_lines.is_empty() {
            preview = preview.child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.dim))
                    .child(shared("Select a file to preview.")),
            );
        } else {
            for (idx, line) in state.preview_lines.iter().enumerate() {
                preview = preview.child(
                    div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .px(px(8.0))
                        .py(px(1.0))
                        .gap(px(10.0))
                        .text_size(px(11.0))
                        .child(
                            div()
                                .w(px(30.0))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(rgb(p.dim))
                                .child(shared(format!("{}", idx + 1))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(p.foreground))
                                .whitespace_nowrap()
                                .child(shared(line.clone())),
                        ),
                );
            }
        }

        let bars: Vec<(u32, f32)> = state
            .preview_lines
            .iter()
            .take(80)
            .map(|l| {
                let density = (l.trim().len() as f32 / 60.0).clamp(0.12, 1.0);
                (hsla_u32_rgb_fallback(p.dim, l.trim().is_empty()), density)
            })
            .collect();
        (tree_list, preview, state.preview_lines.len(), bars)
    } else {
        let bars: Vec<(u32, f32)> = state
            .diff_lines
            .iter()
            .take(80)
            .map(|l| match l.kind {
                DiffLineKind::Add => (0x4ade80, 0.9),
                DiffLineKind::Del => (0xf87171, 0.9),
                DiffLineKind::Hunk => (p.accent, 0.7),
                DiffLineKind::Meta => (p.dim, 0.4),
                DiffLineKind::Context => (p.dim, 0.25),
            })
            .collect();
        (file_list, diff_view, state.diff_lines.len(), bars)
    };

    // Multi-file tabs strip (shown when at least one file has been opened).
    let active_rel = state.active_path().map(str::to_string);
    let open_tabs_strip = if !state.open_files.is_empty() {
        let mut strip = div()
            .id("dock-open-tabs")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .px(px(6.0))
            .h(px(28.0))
            .flex_shrink_0()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.chrome));
        for rel in &state.open_files {
            let is_active = active_rel.as_deref() == Some(rel.as_str());
            let name = Path::new(rel)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(rel)
                .to_string();
            let rel_sel = rel.clone();
            let rel_close = rel.clone();
            let on_pick = on_open_tree_file.clone();
            let on_sel_chg = on_select.clone();
            let on_x = on_close_open_file.clone();
            let is_in_changes = state.files.iter().any(|f| &f.path == rel);
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("dock-open-tab-{rel}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded(px(5.0))
                    .bg(if is_active {
                        hsla_u32(p.raised, 1.0)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .text_size(px(10.5))
                    .text_color(rgb(if is_active { p.foreground } else { p.muted }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_in_changes {
                            on_sel_chg(this, rel_sel.clone());
                        } else {
                            on_pick(this, rel_sel.clone());
                        }
                        cx.notify();
                    }))
                    .child(shared(name))
                    .child(
                        div()
                            .id(SharedString::from(format!("dock-open-tab-close-{rel}")))
                            .px(px(2.0))
                            .text_color(rgb(p.dim))
                            .hover(|s| s.text_color(rgb(p.foreground)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                on_x(this, rel_close.clone());
                                cx.notify();
                            }))
                            .child(shared("×")),
                    ),
            );
        }
        Some(strip)
    } else {
        None
    };

    // Breadcrumb strip for active file.
    let breadcrumb = active_rel.as_deref().map(|rel| {
        let repo_name = state
            .cwd
            .as_deref()
            .and_then(|d| Path::new(d).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("workspace");
        let mut crumb = format!("{repo_name} › {}", rel.replace('/', " › "));
        if crumb.len() > 48 {
            crumb = rel.replace('/', " › ");
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(24.0))
            .px(px(10.0))
            .flex_shrink_0()
            .border_b_1()
            .border_color(hsla_u32(p.border, 0.7))
            .bg(rgb(p.term_bg))
            .text_size(px(10.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(p.dim))
                    .child(shared(crumb)),
            )
            .when(line_count > 0, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(p.dim))
                        .child(shared(format!("{line_count} ln"))),
                )
            })
    });

    // Thin right-hand code minimap strip.
    let minimap = (!minimap_bars.is_empty()).then(|| {
        let mut strip = div()
            .w(px(28.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(4.0))
            .py(px(6.0))
            .bg(rgb(p.term_bg))
            .border_l_1()
            .border_color(hsla_u32(p.border, 0.5));
        for (color, density) in minimap_bars {
            let bar_w = (density * 20.0).max(2.0);
            strip = strip.child(
                div()
                    .w(px(bar_w))
                    .h(px(2.0))
                    .rounded(px(1.0))
                    .bg(hsla_u32(color, 0.55)),
            );
        }
        strip
    });

    let body_with_map = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(body_el)
        .children(minimap);

    div()
        .id("changes-dock")
        .w(px(390.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .bg(rgb(p.chrome))
        .border_1()
        .border_color(rgb(p.border))
        .overflow_hidden()
        .child(header)
        .child(list_el)
        .children(open_tabs_strip)
        .children(breadcrumb)
        .child(body_with_map)
        .into_any_element()
}

fn hsla_u32_rgb_fallback(color: u32, empty: bool) -> u32 {
    if empty { 0x000000 } else { color }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_status_and_merges_numstat() {
        let mut stats = HashMap::new();
        stats.insert("src/main.rs".into(), (12, 3));
        stats.insert("src/new.rs".into(), (40, 0));
        let raw = " M src/main.rs\nA  src/new.rs\n D old.rs\n?? scratch.txt\n";
        let files = parse_porcelain_status(raw, &stats);
        assert_eq!(files.len(), 4);
        assert_eq!(files[0].status, 'M');
        assert_eq!((files[0].added, files[0].deleted), (12, 3));
        assert_eq!(files[1].status, 'A');
        assert_eq!(files[2].status, 'D');
        assert_eq!(files[3].status, '?');
    }

    #[test]
    fn parses_unified_diff_line_kinds() {
        let raw = "diff --git a/x b/x\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx\n";
        let lines = parse_diff_lines(raw, 50);
        assert_eq!(lines[0].kind, DiffLineKind::Meta);
        assert_eq!(lines[1].kind, DiffLineKind::Hunk);
        assert_eq!(lines[2].kind, DiffLineKind::Del);
        assert_eq!(lines[3].kind, DiffLineKind::Add);
        assert_eq!(lines[4].kind, DiffLineKind::Context);
    }

    #[test]
    fn filter_tree_and_git_status_badge_work() {
        let mut dock = ChangesDockState::default();
        dock.open = true;
        dock.tab = DockTab::Files;
        dock.tree_files = vec![
            "crates/sym-ui/src/lib.rs".into(),
            "crates/sym-ui/src/changes_dock.rs".into(),
            "README.md".into(),
        ];
        dock.files.push(ChangedFile {
            path: "crates/sym-ui/src/lib.rs".into(),
            status: 'M',
            added: 5,
            deleted: 2,
        });
        assert_eq!(dock.git_status_for("crates/sym-ui/src/lib.rs"), Some('M'));
        assert_eq!(dock.git_status_for("README.md"), None);
        dock.filter_focused = true;
        assert!(dock.handle_filter_key("d", Some("d"), false));
        assert!(dock.handle_filter_key("o", Some("o"), false));
        assert!(dock.handle_filter_key("c", Some("c"), false));
        assert_eq!(dock.filtered_tree_files().len(), 1);
        assert_eq!(
            dock.filtered_tree_files()[0],
            "crates/sym-ui/src/changes_dock.rs"
        );
    }

    #[test]
    fn open_files_tracks_and_closes_tabs() {
        let mut dock = ChangesDockState::default();
        dock.record_open_file("src/a.rs");
        dock.record_open_file("src/b.rs");
        dock.record_open_file("src/a.rs");
        assert_eq!(dock.open_files, vec!["src/a.rs", "src/b.rs"]);
        dock.selected_tree_file = Some("src/b.rs".into());
        dock.close_open_file("src/b.rs");
        assert_eq!(dock.open_files, vec!["src/a.rs"]);
    }
}
