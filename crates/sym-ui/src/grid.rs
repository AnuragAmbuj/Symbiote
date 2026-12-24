//! GPU-accelerated terminal grid painting, cell metrics, and selection helpers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui_kit::{
    Bounds, Font, FontFeatures, Pixels, SharedString, StrikethroughStyle, Styled as _, TextAlign,
    TextRun, UnderlineStyle, canvas, fill, font, point, px, size,
};
use sym_protocol::{Attrs, ColorSpec, CursorShape, PaneId, PaneSnapshot, Theme};

use crate::icons::{hex_u32, hsla_u32, mono_fallbacks, resolve_color, resolve_mono_font, rgb_u32};

/// Measured pixel bounds and computed cell grid for a visible pane.
#[derive(Clone, Copy, Debug)]
pub struct PaneMetrics {
    pub bounds: Bounds<Pixels>,
    pub padding: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: usize,
    pub rows: usize,
}

impl PaneMetrics {
    /// Convert a window-space pointer position to `(col, row)` inside the pane grid.
    pub fn cell_at(&self, pos: gpui_kit::Point<Pixels>) -> (usize, usize) {
        let ox: f32 = self.bounds.origin.x.into();
        let oy: f32 = self.bounds.origin.y.into();
        let px_x: f32 = pos.x.into();
        let px_y: f32 = pos.y.into();
        let rel_x = (px_x - ox - self.padding).max(0.0);
        let rel_y = (px_y - oy - self.padding).max(0.0);
        let col = (rel_x / self.cell_w.max(1.0)).floor() as usize;
        let row = (rel_y / self.cell_h.max(1.0)).floor() as usize;
        (col, row)
    }
}

pub type SharedMetrics = Arc<Mutex<HashMap<PaneId, PaneMetrics>>>;

/// Inclusive/exclusive cell selection inside one pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub pane_id_hash: u64,
    pub anchor: (usize, usize),
    pub focus: (usize, usize),
}

/// Viewport search-match highlight state for one pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHighlight {
    pub pane_id_hash: u64,
    /// `(row, start_col, end_col_inclusive, is_active)`
    pub spans: Vec<(usize, usize, usize, bool)>,
}

impl SearchHighlight {
    fn match_at(&self, col: usize, row: usize) -> Option<bool> {
        let mut found = None;
        for &(r, c0, c1, active) in &self.spans {
            if r == row && col >= c0 && col <= c1 {
                if active {
                    return Some(true);
                }
                found = Some(false);
            }
        }
        found
    }
}

/// Character classification for double-click word selection.
fn char_class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '~') {
        1
    } else {
        2
    }
}

/// Compute inclusive `(start, end)` cell bounds for a double-click word selection.
pub fn word_bounds_at(
    pane: &PaneSnapshot,
    col: usize,
    row: usize,
) -> ((usize, usize), (usize, usize)) {
    if pane.rows == 0 || pane.cols == 0 {
        return ((0, 0), (0, 0));
    }
    let row = row.min(pane.rows - 1);
    let col = col.min(pane.cols - 1);
    let row_start = row * pane.cols;
    let Some(cell) = pane.cells.get(row_start + col) else {
        return ((col, row), (col, row));
    };
    let target_class = char_class(cell.ch);
    let mut start = col;
    while start > 0 {
        if let Some(c) = pane.cells.get(row_start + start - 1)
            && char_class(c.ch) == target_class
        {
            start -= 1;
        } else {
            break;
        }
    }
    let mut end = col;
    while end + 1 < pane.cols {
        if let Some(c) = pane.cells.get(row_start + end + 1)
            && char_class(c.ch) == target_class
        {
            end += 1;
        } else {
            break;
        }
    }
    ((start, row), (end, row))
}

/// Compute inclusive `(start, end)` cell bounds for a triple-click line selection.
pub fn line_bounds_at(pane: &PaneSnapshot, row: usize) -> ((usize, usize), (usize, usize)) {
    if pane.rows == 0 || pane.cols == 0 {
        return ((0, 0), (0, 0));
    }
    let row = row.min(pane.rows - 1);
    ((0, row), (pane.cols - 1, row))
}

/// Detect an OSC 8 hyperlink, URL, or file path at `(col, row)`.
pub fn link_at(pane: &PaneSnapshot, col: usize, row: usize) -> Option<String> {
    if row >= pane.rows || col >= pane.cols {
        return None;
    }
    // 1. Explicit OSC 8 hyperlinks win.
    for span in &pane.hyperlinks {
        if span.row == row && col >= span.start_col && col <= span.end_col && !span.uri.is_empty() {
            return Some(span.uri.clone());
        }
    }
    // 2. Scan whitespace-delimited token around `col` in the visible row.
    let row_start = row * pane.cols;
    let row_end = (row_start + pane.cols).min(pane.cells.len());
    let chars: Vec<char> = pane.cells[row_start..row_end]
        .iter()
        .map(|c| c.ch)
        .collect();
    if col >= chars.len() || chars[col].is_whitespace() {
        return None;
    }
    let mut start = col;
    while start > 0 && !chars[start - 1].is_whitespace() {
        start -= 1;
    }
    let mut end = col + 1;
    while end < chars.len() && !chars[end].is_whitespace() {
        end += 1;
    }
    let raw: String = chars[start..end].iter().collect();
    let trimmed = raw
        .trim_start_matches(|c: char| matches!(c, '(' | '[' | '{' | '<' | '\'' | '"'))
        .trim_end_matches(|c: char| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '>' | '\'' | '"'
            )
        });
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://")
    {
        return Some(trimmed.to_string());
    }
    // 3. Heuristic file path (strip trailing :line or :line:col when opening).
    let path_part = strip_line_col_suffix(trimmed);
    let looks_like_path = path_part.starts_with('/')
        || path_part.starts_with("~/")
        || path_part.starts_with("./")
        || path_part.starts_with("../")
        || (path_part.contains('/') && path_part.contains('.'));
    if looks_like_path {
        let resolved = if let Some(rest) = path_part.strip_prefix("~/") {
            std::env::var("HOME")
                .map(|home| std::path::PathBuf::from(home).join(rest))
                .unwrap_or_else(|_| std::path::PathBuf::from(path_part))
        } else {
            let p = std::path::PathBuf::from(path_part);
            if p.is_absolute() {
                p
            } else if let Some(cwd) = pane.cwd.as_deref() {
                std::path::PathBuf::from(cwd).join(p)
            } else {
                p
            }
        };
        if resolved.exists() || path_part.starts_with('/') {
            return Some(resolved.to_string_lossy().to_string());
        }
    }
    None
}

fn strip_line_col_suffix(token: &str) -> &str {
    // Handles `path/to/file.rs:42` and `path/to/file.rs:42:10`
    let mut parts = token.rsplitn(3, ':');
    let last = parts.next().unwrap_or("");
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        if let Some(prev) = parts.next() {
            if !prev.is_empty() && prev.bytes().all(|b| b.is_ascii_digit()) {
                if let Some(head) = parts.next() {
                    return head;
                }
            } else {
                return &token[..token.len() - last.len() - 1];
            }
        }
    }
    token
}

/// Find visible match spans `(row, start_col, end_col_inclusive)` for a query in `pane`.
pub fn find_visible_matches(
    pane: &PaneSnapshot,
    query: &str,
    case_sensitive: bool,
) -> Vec<(usize, usize, usize)> {
    if query.is_empty() || pane.rows == 0 || pane.cols == 0 {
        return Vec::new();
    }
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let mut out = Vec::new();
    for row in 0..pane.rows {
        let start = row * pane.cols;
        let end = (start + pane.cols).min(pane.cells.len());
        let line: String = pane.cells[start..end].iter().map(|c| c.ch).collect();
        let hay = if case_sensitive {
            line
        } else {
            line.to_lowercase()
        };
        let mut from = 0;
        while let Some(rel) = hay[from..].find(&needle) {
            let b0 = from + rel;
            let b1 = b0 + needle.len();
            let c0 = hay[..b0].chars().count();
            let len_c = hay[b0..b1].chars().count().max(1);
            out.push((row, c0, c0 + len_c - 1));
            from = b0 + needle.len();
            if from >= hay.len() {
                break;
            }
        }
    }
    out
}

impl Selection {
    pub fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        let a = (self.anchor.1, self.anchor.0);
        let b = (self.focus.1, self.focus.0);
        if a <= b {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn contains(&self, col: usize, row: usize) -> bool {
        let ((c0, r0), (c1, r1)) = self.ordered();
        if row < r0 || row > r1 {
            return false;
        }
        if r0 == r1 {
            col >= c0 && col <= c1
        } else if row == r0 {
            col >= c0
        } else if row == r1 {
            col <= c1
        } else {
            true
        }
    }
}

pub fn hash_pane_id(id: &PaneId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.0.hash(&mut h);
    h.finish()
}

/// Extract selected text from a `PaneSnapshot`.
pub fn extract_selected_text(pane: &PaneSnapshot, sel: Selection) -> String {
    let ((c0, r0), (c1, r1)) = sel.ordered();
    let mut lines = Vec::new();
    for row in r0..=r1.min(pane.rows.saturating_sub(1)) {
        let start_col = if row == r0 { c0 } else { 0 };
        let end_col = if row == r1 {
            c1.min(pane.cols.saturating_sub(1))
        } else {
            pane.cols.saturating_sub(1)
        };
        if start_col > end_col || start_col >= pane.cols {
            lines.push(String::new());
            continue;
        }
        let row_start = row * pane.cols;
        let mut s: String = (start_col..=end_col)
            .filter_map(|c| pane.cells.get(row_start + c))
            .map(|cell| cell.ch)
            .collect();
        while s.ends_with(' ') {
            s.pop();
        }
        lines.push(s);
    }
    lines.join("\n")
}

/// Render a pane's terminal cell grid directly onto a GPUI `canvas`.
pub fn terminal_canvas(
    pane: PaneSnapshot,
    theme: Theme,
    focused: bool,
    selection: Option<Selection>,
    search_highlight: Option<SearchHighlight>,
    metrics_map: SharedMetrics,
) -> impl gpui_kit::IntoElement {
    let prepaint_pane_id = pane.id.clone();
    let prepaint_mono = theme.fonts.mono.clone();
    let prepaint_font_size = theme.fonts.mono_size;
    let prepaint_line_height = theme.fonts.line_height;
    let prepaint_padding = theme.terminal.padding;

    canvas(
        move |bounds, window, _cx| {
            let font_size = prepaint_font_size.clamp(9.0, 32.0);
            let line_h = (font_size * prepaint_line_height.clamp(1.0, 2.0)).ceil();
            let text_sys = window.text_system();
            let family = resolve_mono_font(&prepaint_mono, text_sys);
            let mut base_font = font(family);
            base_font.features = FontFeatures::disable_ligatures();
            base_font.fallbacks = mono_fallbacks(text_sys);
            let font_id = text_sys.resolve_font(&base_font);
            let cell_w = text_sys
                .em_advance(font_id, px(font_size))
                .ok()
                .map(|w| -> f32 { w.into() })
                .filter(|w| *w > 1.0)
                .unwrap_or_else(|| {
                    let probe = text_sys.shape_line(
                        SharedString::from("M"),
                        px(font_size),
                        &[TextRun {
                            len: 1,
                            font: base_font.clone(),
                            color: hsla_u32(0xffffff, 1.0),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    let w: f32 = probe.width.into();
                    w.max(font_size * 0.6)
                });
            let padding = prepaint_padding.clamp(0.0, 64.0);
            let bw: f32 = bounds.size.width.into();
            let bh: f32 = bounds.size.height.into();
            let usable_w = (bw - padding * 2.0).max(cell_w * 2.0);
            let usable_h = (bh - padding * 2.0).max(line_h);
            let cols = ((usable_w / cell_w).floor() as usize).max(2);
            let rows = ((usable_h / line_h).floor() as usize).max(1);

            let metrics = PaneMetrics {
                bounds,
                padding,
                cell_w,
                cell_h: line_h,
                cols,
                rows,
            };
            if let Ok(mut guard) = metrics_map.lock() {
                guard.insert(prepaint_pane_id, metrics);
            }
            (metrics, base_font, font_size)
        },
        move |bounds, (metrics, base_font, font_size), window, cx| {
            let default_fg = rgb_u32(theme.palette.foreground);
            let default_bg = rgb_u32(theme.palette.background);
            let cursor_bg = rgb_u32(theme.palette.cursor);
            let cursor_fg = rgb_u32(theme.palette.cursor_text);
            let sel_bg = rgb_u32(theme.palette.selection_background);
            let sel_fg = rgb_u32(theme.palette.selection_foreground);
            let accent = hex_u32(&theme.chrome.accent, 0x7aa2f7);
            let dim_opacity = theme.terminal_dim_opacity();

            // Paint terminal background (respects configured opacity over glass window backing).
            let bg_alpha = theme.terminal.background_opacity.clamp(0.4, 1.0);
            window.paint_quad(fill(bounds, hsla_u32(default_bg, bg_alpha)));

            let origin_x: f32 = bounds.origin.x.into();
            let origin_y: f32 = bounds.origin.y.into();
            let start_x = origin_x + metrics.padding;
            let start_y = origin_y + metrics.padding;

            let pane_hash = hash_pane_id(&pane.id);
            let active_sel = selection.filter(|s| s.pane_id_hash == pane_hash);
            let active_search = search_highlight
                .as_ref()
                .filter(|s| s.pane_id_hash == pane_hash);

            let render_rows = pane.rows.min(metrics.rows);
            let render_cols = pane.cols.min(metrics.cols);

            for row in 0..render_rows {
                let row_offset = row * pane.cols;
                let row_y = start_y + row as f32 * metrics.cell_h;
                if row_offset + pane.cols > pane.cells.len() {
                    break;
                }

                // Pass 1: paint non-default backgrounds, inverse cells, selections, and search matches.
                let mut bg_run: Option<(usize, usize, u32)> = None;
                for col in 0..render_cols {
                    let cell = &pane.cells[row_offset + col];
                    let selected = active_sel.is_some_and(|s| s.contains(col, row));
                    let search_hit = active_search.and_then(|sh| sh.match_at(col, row));
                    let inverse = cell.attrs.contains(Attrs::INVERSE);
                    let cell_bg = if selected {
                        Some(sel_bg)
                    } else if let Some(is_active) = search_hit {
                        Some(if is_active { 0xe5a93c } else { 0x6b5324 })
                    } else if inverse {
                        Some(resolve_color(&theme, cell.fg, default_fg))
                    } else {
                        cell.bg
                            .map(|spec| resolve_color(&theme, Some(spec), default_bg))
                    };
                    match (bg_run, cell_bg) {
                        (Some((s_col, e_col, prev_c)), Some(c)) if e_col == col && prev_c == c => {
                            bg_run = Some((s_col, col + 1, prev_c));
                        }
                        (Some((s_col, e_col, prev_c)), _) => {
                            window.paint_quad(fill(
                                Bounds {
                                    origin: point(
                                        px(start_x + s_col as f32 * metrics.cell_w),
                                        px(row_y),
                                    ),
                                    size: size(
                                        px((e_col - s_col) as f32 * metrics.cell_w),
                                        px(metrics.cell_h),
                                    ),
                                },
                                hsla_u32(prev_c, 1.0),
                            ));
                            bg_run = cell_bg.map(|c| (col, col + 1, c));
                        }
                        (None, Some(c)) => bg_run = Some((col, col + 1, c)),
                        (None, None) => {}
                    }
                }
                if let Some((s_col, e_col, prev_c)) = bg_run {
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(px(start_x + s_col as f32 * metrics.cell_w), px(row_y)),
                            size: size(
                                px((e_col - s_col) as f32 * metrics.cell_w),
                                px(metrics.cell_h),
                            ),
                        },
                        hsla_u32(prev_c, 1.0),
                    ));
                }

                // Pass 2: paint cursor before text for Block, or bar/underline.
                // `pane.cursor_visible` already accounts for `display_offset` (`term.rs`).
                if pane.cursor_visible && row == pane.cursor_row && pane.cursor_col < render_cols {
                    let cx_pos = start_x + pane.cursor_col as f32 * metrics.cell_w;
                    let c_color = if focused { cursor_bg } else { accent };
                    let cursor_cols = if pane
                        .cells
                        .get(row_offset + pane.cursor_col)
                        .is_some_and(|c| c.attrs.contains(Attrs::WIDE))
                    {
                        2.0
                    } else {
                        1.0
                    };
                    let effective_cursor_shape = match theme.terminal.cursor_style.as_str() {
                        "bar" => CursorShape::Bar,
                        "underline" => CursorShape::Underline,
                        _ => pane.cursor_shape,
                    };
                    match effective_cursor_shape {
                        CursorShape::Block => {
                            let bounds = Bounds {
                                origin: point(px(cx_pos), px(row_y)),
                                size: size(px(metrics.cell_w * cursor_cols), px(metrics.cell_h)),
                            };
                            if focused {
                                window.paint_quad(fill(bounds, hsla_u32(c_color, 0.92)));
                            } else {
                                window.paint_quad(gpui_kit::outline(
                                    bounds,
                                    hsla_u32(c_color, 0.75),
                                    gpui_kit::BorderStyle::Solid,
                                ));
                            }
                        }
                        CursorShape::Bar => {
                            window.paint_quad(fill(
                                Bounds {
                                    origin: point(px(cx_pos), px(row_y)),
                                    size: size(px(2.0), px(metrics.cell_h)),
                                },
                                hsla_u32(c_color, 0.95),
                            ));
                        }
                        CursorShape::Underline => {
                            window.paint_quad(fill(
                                Bounds {
                                    origin: point(px(cx_pos), px(row_y + metrics.cell_h - 2.0)),
                                    size: size(px(metrics.cell_w * cursor_cols), px(2.0)),
                                },
                                hsla_u32(c_color, 0.95),
                            ));
                        }
                    }
                }

                // Pass 3: shape ASCII runs per fixed cell width and anchor wide/non-ASCII glyphs cleanly at their exact cell origin.
                let mut ascii_start_col: Option<usize> = None;
                let mut ascii_text = String::with_capacity(render_cols);
                let mut ascii_runs: Vec<TextRun> = Vec::new();
                let flush_ascii = |start_col: &mut Option<usize>,
                                   buf: &mut String,
                                   runs: &mut Vec<TextRun>,
                                   window: &mut gpui_kit::Window,
                                   cx: &mut gpui_kit::App| {
                    let Some(col0) = start_col.take() else {
                        return;
                    };
                    if !buf.trim().is_empty() {
                        let shaped = window.text_system().shape_line(
                            SharedString::from(std::mem::take(buf)),
                            px(font_size),
                            runs,
                            Some(px(metrics.cell_w)),
                        );
                        let _ = shaped.paint(
                            point(px(start_x + col0 as f32 * metrics.cell_w), px(row_y)),
                            px(metrics.cell_h),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    } else {
                        buf.clear();
                    }
                    runs.clear();
                };

                for col in 0..render_cols {
                    let cell = &pane.cells[row_offset + col];
                    if cell.attrs.contains(Attrs::WIDE_SPACER) {
                        flush_ascii(
                            &mut ascii_start_col,
                            &mut ascii_text,
                            &mut ascii_runs,
                            window,
                            cx,
                        );
                        continue;
                    }
                    let ch = if cell.attrs.contains(Attrs::HIDDEN)
                        || cell.ch == '\n'
                        || cell.ch == '\r'
                        || cell.ch == '\0'
                    {
                        ' '
                    } else {
                        cell.ch
                    };

                    let selected = active_sel.is_some_and(|s| s.contains(col, row));
                    let inverse = cell.attrs.contains(Attrs::INVERSE);
                    let fg_spec = if !inverse
                        && theme.terminal.bold_is_bright
                        && cell.attrs.contains(Attrs::BOLD)
                    {
                        match cell.fg {
                            Some(ColorSpec::Index { index }) if index < 8 => {
                                Some(ColorSpec::Index { index: index + 8 })
                            }
                            other => other,
                        }
                    } else {
                        cell.fg
                    };
                    let mut fg = if selected {
                        sel_fg
                    } else if inverse {
                        resolve_color(&theme, cell.bg, default_bg)
                    } else {
                        resolve_color(&theme, fg_spec, default_fg)
                    };
                    if focused
                        && pane.cursor_visible
                        && row == pane.cursor_row
                        && col == pane.cursor_col
                        && theme.terminal.cursor_style != "bar"
                        && theme.terminal.cursor_style != "underline"
                        && pane.cursor_shape == CursorShape::Block
                    {
                        fg = cursor_fg;
                    }
                    let alpha = if cell.attrs.contains(Attrs::DIM) {
                        dim_opacity
                    } else {
                        1.0
                    };
                    let mut run_font: Font = base_font.clone();
                    if cell.attrs.contains(Attrs::BOLD) {
                        run_font = run_font.bold();
                    }
                    if cell.attrs.contains(Attrs::ITALIC) {
                        run_font = run_font.italic();
                    }
                    let color = hsla_u32(fg, alpha);
                    let underline =
                        cell.attrs
                            .contains(Attrs::UNDERLINE)
                            .then_some(UnderlineStyle {
                                thickness: px(1.0),
                                color: Some(color),
                                wavy: false,
                            });
                    let strikethrough =
                        cell.attrs
                            .contains(Attrs::STRIKETHROUGH)
                            .then_some(StrikethroughStyle {
                                thickness: px(1.0),
                                color: Some(color),
                            });

                    if ch.is_ascii() && !cell.attrs.contains(Attrs::WIDE) {
                        if ascii_start_col.is_none() {
                            ascii_start_col = Some(col);
                        }
                        let byte_len = ch.len_utf8();
                        ascii_text.push(ch);
                        if let Some(last) = ascii_runs.last_mut()
                            && last.font == run_font
                            && last.color == color
                            && last.underline == underline
                            && last.strikethrough == strikethrough
                        {
                            last.len += byte_len;
                        } else {
                            ascii_runs.push(TextRun {
                                len: byte_len,
                                font: run_font,
                                color,
                                background_color: None,
                                underline,
                                strikethrough,
                            });
                        }
                    } else {
                        flush_ascii(
                            &mut ascii_start_col,
                            &mut ascii_text,
                            &mut ascii_runs,
                            window,
                            cx,
                        );
                        let glyph_str: String = ch.into();
                        let byte_len = glyph_str.len();
                        let run = TextRun {
                            len: byte_len,
                            font: run_font,
                            color,
                            background_color: None,
                            underline,
                            strikethrough,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(glyph_str),
                            px(font_size),
                            &[run],
                            None,
                        );
                        let _ = shaped.paint(
                            point(px(start_x + col as f32 * metrics.cell_w), px(row_y)),
                            px(metrics.cell_h),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
                flush_ascii(
                    &mut ascii_start_col,
                    &mut ascii_text,
                    &mut ascii_runs,
                    window,
                    cx,
                );
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sym_protocol::{AgentState, Cell, MouseMode};

    fn pane_of(lines: &[&str]) -> PaneSnapshot {
        let cols = 10;
        let rows = lines.len();
        let mut cells = vec![Cell::default(); cols * rows];
        for (r, line) in lines.iter().enumerate() {
            for (c, ch) in line.chars().take(cols).enumerate() {
                cells[r * cols + c].ch = ch;
            }
        }
        PaneSnapshot {
            id: PaneId("pane-1".into()),
            title: "shell".into(),
            cwd: None,
            git_branch: None,
            cols,
            rows,
            cells,
            cursor_col: 0,
            cursor_row: 0,
            cursor_visible: true,
            cursor_shape: CursorShape::Block,
            scrollback: 0,
            scrolled_up: 0,
            mouse_mode: MouseMode::None,
            mouse_sgr: false,
            agent: AgentState::Idle,
            agent_detail: String::new(),
            agent_session: None,
            running: true,
            bell_count: 0,
            hyperlinks: Vec::new(),
            exit_code: None,
            remain_on_exit: false,
            monitor_activity: false,
            monitor_silence_ms: None,
            has_activity: false,
            commands: Vec::new(),
            git_dirty_count: 0,
            git_added: 0,
            git_deleted: 0,
            image_path: None,
        }
    }

    #[test]
    fn word_and_line_bounds_select_expected_spans() {
        let pane = pane_of(&["foo_bar ok", "two  words"]);
        assert_eq!(word_bounds_at(&pane, 2, 0), ((0, 0), (6, 0)));
        assert_eq!(word_bounds_at(&pane, 8, 0), ((8, 0), (9, 0)));
        assert_eq!(word_bounds_at(&pane, 3, 1), ((3, 1), (4, 1)));
        assert_eq!(line_bounds_at(&pane, 1), ((0, 1), (9, 1)));
    }

    #[test]
    fn link_at_detects_osc8_urls_and_paths() {
        let mut pane = pane_of(&["https://a ", "click here"]);
        assert_eq!(link_at(&pane, 0, 0), Some("https://a".into()));
        pane.hyperlinks.push(sym_protocol::HyperlinkSpan {
            row: 1,
            start_col: 0,
            end_col: 4,
            uri: "https://example.com".into(),
        });
        assert_eq!(link_at(&pane, 2, 1), Some("https://example.com".into()));
        assert_eq!(link_at(&pane, 7, 1), None);
    }

    #[test]
    fn find_visible_matches_respects_case_flag() {
        let pane = pane_of(&["Error err ", "ok Err    "]);
        assert_eq!(
            find_visible_matches(&pane, "err", false),
            vec![(0, 0, 2), (0, 6, 8), (1, 3, 5)]
        );
        assert_eq!(
            find_visible_matches(&pane, "Err", true),
            vec![(0, 0, 2), (1, 3, 5)]
        );
    }

    #[test]
    fn selection_orders_and_extracts_text() {
        let pane = pane_of(&["hello     ", "world     "]);
        let sel = Selection {
            pane_id_hash: hash_pane_id(&pane.id),
            anchor: (4, 1),
            focus: (1, 0),
        };
        assert_eq!(sel.ordered(), ((1, 0), (4, 1)));
        assert!(sel.contains(2, 0));
        assert!(!sel.contains(0, 0));
        assert!(sel.contains(3, 1));
        assert!(!sel.contains(5, 1));
        assert_eq!(extract_selected_text(&pane, sel), "ello\nworld");
    }

    #[test]
    fn pane_metrics_maps_coordinates_to_cells() {
        let m = PaneMetrics {
            bounds: Bounds {
                origin: point(px(100.0), px(50.0)),
                size: size(px(400.0), px(200.0)),
            },
            padding: 10.0,
            cell_w: 8.0,
            cell_h: 16.0,
            cols: 47,
            rows: 11,
        };
        assert_eq!(m.cell_at(point(px(110.0), px(60.0))), (0, 0));
        assert_eq!(m.cell_at(point(px(128.0), px(94.0))), (2, 2));
    }
}
