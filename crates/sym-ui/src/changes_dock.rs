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
    pub total_added: usize,
    pub total_deleted: usize,
    pub error: Option<String>,
}

impl ChangesDockState {
    /// Switch active tab (`Changes` vs `Files`).
    pub fn set_tab(&mut self, tab: DockTab, cwd: Option<&str>) {
        self.tab = tab;
        if tab == DockTab::Files && self.tree_files.is_empty() {
            self.load_tree(cwd);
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

    let (list_el, body_el) = if active_tab == DockTab::Files {
        let mut tree_list = div()
            .id("dock-tree-list")
            .flex()
            .flex_col()
            .gap(px(1.0))
            .p(px(6.0))
            .max_h(px(210.0))
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_b_1()
            .border_color(rgb(p.border));

        if state.tree_files.is_empty() {
            tree_list = tree_list.child(
                div()
                    .p(px(8.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.dim))
                    .child(shared("No files found.")),
            );
        } else {
            for rel in &state.tree_files {
                let is_sel = selected_tree.as_deref() == Some(rel.as_str());
                let rel_click = rel.clone();
                let on_open = on_open_tree_file.clone();
                tree_list = tree_list.child(
                    div()
                        .id(SharedString::from(format!("tree-file-{rel}")))
                        .flex()
                        .flex_row()
                        .items_center()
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
                        ),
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

        (tree_list, preview)
    } else {
        (file_list, diff_view)
    };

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
        .child(body_el)
        .into_any_element()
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
}
