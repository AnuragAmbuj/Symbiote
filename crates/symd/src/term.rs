//! Alacritty-backed terminal emulator (`alacritty_terminal`) producing
//! theme-independent [`PaneSnapshot`]s.
//!
//! Cells keep palette *indices* ([`ColorSpec::Index`]), never resolved colours, so
//! a theme change is a repaint and truecolour writes keep their RGB.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event as AlacrittyEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Osc52, Term as AlacrittyTerm, TermMode};
use alacritty_terminal::vte::ansi::{
    Color, CursorShape as AlacrittyCursorShape, NamedColor, Processor, Rgb as AnsiRgb,
    StdSyncHandler,
};
use sym_protocol::{Attrs, Cell, ColorSpec, CursorShape, MouseMode, Palette, PaneId, PaneSnapshot};

#[derive(Clone, Copy, Debug)]
struct TermDimensions {
    columns: usize,
    screen_lines: usize,
}

impl TermDimensions {
    fn new(columns: usize, screen_lines: usize) -> Self {
        Self {
            columns: columns.max(2),
            screen_lines: screen_lines.max(1),
        }
    }
}

impl Dimensions for TermDimensions {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

#[derive(Clone, Default)]
struct TermListener {
    title: Arc<Mutex<String>>,
    pty_writes: Arc<Mutex<Vec<String>>>,
    palette: Arc<Mutex<Palette>>,
    clipboard: Arc<Mutex<Option<String>>>,
    clipboard_update: Arc<Mutex<Option<String>>>,
    bell_count: Arc<AtomicU64>,
}

fn resolve_palette_color(palette: &Palette, idx: usize) -> sym_protocol::Rgb {
    if idx == NamedColor::Foreground as usize || idx == NamedColor::BrightForeground as usize {
        palette.foreground
    } else if idx == NamedColor::Background as usize {
        palette.background
    } else if idx == NamedColor::Cursor as usize {
        palette.cursor
    } else if idx < 256 {
        palette.get(idx as u16)
    } else if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&idx) {
        palette.get((idx - NamedColor::DimBlack as usize) as u16)
    } else {
        palette.foreground
    }
}

impl EventListener for TermListener {
    fn send_event(&self, event: AlacrittyEvent) {
        match event {
            AlacrittyEvent::Title(title) => {
                if let Ok(mut guard) = self.title.lock() {
                    *guard = title;
                }
            }
            AlacrittyEvent::ResetTitle => {
                if let Ok(mut guard) = self.title.lock() {
                    guard.clear();
                }
            }
            AlacrittyEvent::PtyWrite(text) => {
                if let Ok(mut guard) = self.pty_writes.lock() {
                    guard.push(text);
                }
            }
            AlacrittyEvent::Bell => {
                self.bell_count.fetch_add(1, Ordering::Relaxed);
            }
            AlacrittyEvent::ColorRequest(idx, formatter) => {
                let rgb = self
                    .palette
                    .lock()
                    .map(|p| resolve_palette_color(&p, idx))
                    .unwrap_or_else(|_| Palette::default().foreground);
                let reply = formatter(AnsiRgb {
                    r: rgb.r,
                    g: rgb.g,
                    b: rgb.b,
                });
                if let Ok(mut guard) = self.pty_writes.lock() {
                    guard.push(reply);
                }
            }
            AlacrittyEvent::ClipboardStore(_, text) => {
                if let Ok(mut guard) = self.clipboard.lock() {
                    *guard = Some(text.clone());
                }
                if let Ok(mut guard) = self.clipboard_update.lock() {
                    *guard = Some(text);
                }
            }
            AlacrittyEvent::ClipboardLoad(_, formatter) => {
                let text = self
                    .clipboard
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .unwrap_or_default();
                let reply = formatter(&text);
                if let Ok(mut guard) = self.pty_writes.lock() {
                    guard.push(reply);
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Osc7State {
    #[default]
    Idle,
    Esc,
    OscStart,
    Osc7Prefix,
    Osc7Body,
    Osc7Esc,
}

/// Incremental byte scanner for OSC 7 current-working-directory notifications
/// (`\x1b]7;file://host/path\x07` or `\x1b\\`), resilient to chunked PTY reads.
#[derive(Debug, Default)]
pub struct Osc7Scanner {
    state: Osc7State,
    buf: Vec<u8>,
}

impl Osc7Scanner {
    /// Scan `bytes` and return the latest decoded `PathBuf`, if any complete OSC 7
    /// sequence ended within `bytes`.
    pub fn scan(&mut self, bytes: &[u8]) -> Option<PathBuf> {
        let mut latest = None;
        for &b in bytes {
            match self.state {
                Osc7State::Idle => {
                    if b == 0x1b {
                        self.state = Osc7State::Esc;
                    }
                }
                Osc7State::Esc => {
                    self.state = match b {
                        b']' => Osc7State::OscStart,
                        0x1b => Osc7State::Esc,
                        _ => Osc7State::Idle,
                    };
                }
                Osc7State::OscStart => {
                    self.state = match b {
                        b'7' => Osc7State::Osc7Prefix,
                        0x1b => Osc7State::Esc,
                        _ => Osc7State::Idle,
                    };
                }
                Osc7State::Osc7Prefix => {
                    if b == b';' {
                        self.buf.clear();
                        self.state = Osc7State::Osc7Body;
                    } else if b == 0x1b {
                        self.state = Osc7State::Esc;
                    } else {
                        self.state = Osc7State::Idle;
                    }
                }
                Osc7State::Osc7Body => {
                    if b == 0x07 {
                        if let Some(path) = parse_osc7_uri(&self.buf) {
                            latest = Some(path);
                        }
                        self.buf.clear();
                        self.state = Osc7State::Idle;
                    } else if b == 0x1b {
                        self.state = Osc7State::Osc7Esc;
                    } else if b < 0x20 {
                        self.buf.clear();
                        self.state = Osc7State::Idle;
                    } else if self.buf.len() < 4096 {
                        self.buf.push(b);
                    } else {
                        self.buf.clear();
                        self.state = Osc7State::Idle;
                    }
                }
                Osc7State::Osc7Esc => {
                    if b == b'\\' {
                        if let Some(path) = parse_osc7_uri(&self.buf) {
                            latest = Some(path);
                        }
                        self.buf.clear();
                        self.state = Osc7State::Idle;
                    } else if b == 0x1b {
                        self.state = Osc7State::Osc7Esc;
                    } else if b == b']' {
                        self.buf.clear();
                        self.state = Osc7State::OscStart;
                    } else {
                        self.buf.clear();
                        self.state = Osc7State::Idle;
                    }
                }
            }
        }
        latest
    }
}

fn parse_osc7_uri(raw: &[u8]) -> Option<PathBuf> {
    let text = std::str::from_utf8(raw).ok()?.trim();
    let rest = text
        .strip_prefix("file://")
        .or_else(|| text.strip_prefix("FILE://"))?;
    let slash = rest.find('/')?;
    let encoded_path = &rest[slash..];
    if encoded_path.is_empty() {
        return None;
    }
    let decoded = percent_decode(encoded_path);
    if decoded.is_empty() {
        None
    } else {
        Some(PathBuf::from(decoded))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Events emitted by shell integration via OSC 133 (`\x1b]133;A|B|C|D...`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Osc133Event {
    /// Prompt start (`A`).
    PromptStart,
    /// Prompt end / command input start (`B`).
    CommandInputStart,
    /// Command execution start (`C`).
    CommandStart,
    /// Command finished (`D;<exit_code>`).
    CommandFinished(Option<i32>),
}

/// Lightweight incremental scanner for OSC 133 semantic command markers.
#[derive(Clone, Debug, Default)]
pub struct Osc133Scanner {
    buf: Vec<u8>,
}

impl Osc133Scanner {
    /// Feed a chunk of PTY output and return any complete OSC 133 events found.
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<Osc133Event> {
        let mut events = Vec::new();
        self.buf.extend_from_slice(bytes);
        // Keep buffer bounded so pathological streams never grow memory.
        if self.buf.len() > 8192 {
            let drain = self.buf.len() - 4096;
            self.buf.drain(..drain);
        }
        let mut i = 0;
        while i + 6 < self.buf.len() {
            if &self.buf[i..i + 6] == b"\x1b]133;" {
                let start = i + 6;
                let mut end = None;
                let mut consume = 0;
                for j in start..self.buf.len() {
                    if self.buf[j] == 0x07 {
                        end = Some(j);
                        consume = j + 1;
                        break;
                    }
                    if self.buf[j] == 0x1b && j + 1 < self.buf.len() && self.buf[j + 1] == b'\\' {
                        end = Some(j);
                        consume = j + 2;
                        break;
                    }
                }
                if let Some(end_idx) = end {
                    let payload = &self.buf[start..end_idx];
                    if let Ok(text) = std::str::from_utf8(payload) {
                        if let Some(first) = text.as_bytes().first().copied() {
                            match first {
                                b'A' => events.push(Osc133Event::PromptStart),
                                b'B' => events.push(Osc133Event::CommandInputStart),
                                b'C' => events.push(Osc133Event::CommandStart),
                                b'D' => {
                                    let code = text
                                        .split(';')
                                        .nth(1)
                                        .and_then(|s| s.trim().parse::<i32>().ok());
                                    events.push(Osc133Event::CommandFinished(code));
                                }
                                _ => {}
                            }
                        }
                    }
                    i = consume;
                    continue;
                } else {
                    // Incomplete sequence at tail of buffer; wait for more bytes.
                    let kept = self.buf[i..].to_vec();
                    self.buf = kept;
                    return events;
                }
            }
            i += 1;
        }
        // Retain at most the last 6 bytes in case an `\x1b]133;` spans chunks.
        let keep_from = self.buf.len().saturating_sub(6);
        self.buf.drain(..keep_from);
        events
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Terminal screen powered by `alacritty_terminal`.
pub struct Term {
    inner: AlacrittyTerm<TermListener>,
    parser: Processor<StdSyncHandler>,
    scrollback_limit: usize,
    listener: TermListener,
    cols: usize,
    rows: usize,
}

impl fmt::Debug for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Term")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("scrollback", &self.scrollback_len())
            .finish()
    }
}

impl Term {
    /// New grid of `cols` x `rows`, keeping up to `scrollback_limit` rows.
    pub fn new(cols: usize, rows: usize, scrollback_limit: usize) -> Self {
        Self::with_shared(
            cols,
            rows,
            scrollback_limit,
            Arc::new(Mutex::new(Palette::default())),
            Arc::new(Mutex::new(None)),
        )
    }

    /// New grid sharing an active theme palette and workspace clipboard store.
    pub fn with_shared(
        cols: usize,
        rows: usize,
        scrollback_limit: usize,
        palette: Arc<Mutex<Palette>>,
        clipboard: Arc<Mutex<Option<String>>>,
    ) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let listener = TermListener {
            title: Arc::new(Mutex::new(String::new())),
            pty_writes: Arc::new(Mutex::new(Vec::new())),
            palette,
            clipboard,
            clipboard_update: Arc::new(Mutex::new(None)),
            bell_count: Arc::new(AtomicU64::new(0)),
        };
        let config = Config {
            scrolling_history: scrollback_limit,
            osc52: Osc52::CopyPaste,
            ..Config::default()
        };
        let dims = TermDimensions::new(cols, rows);
        let inner = AlacrittyTerm::new(config, &dims, listener.clone());
        Self {
            inner,
            parser: Processor::new(),
            scrollback_limit,
            listener,
            cols,
            rows,
        }
    }

    /// Active mouse reporting mode and whether SGR (`?1006h`) encoding is enabled.
    pub fn mouse_reporting(&self) -> (MouseMode, bool) {
        let mode = self.inner.mode();
        let mouse_mode = if mode.contains(TermMode::MOUSE_MOTION) {
            MouseMode::Motion
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            MouseMode::Drag
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            MouseMode::Click
        } else {
            MouseMode::None
        };
        let mouse_sgr = mode.contains(TermMode::SGR_MOUSE);
        (mouse_mode, mouse_sgr)
    }

    /// Update the palette used to answer OSC 4/10/11/12 color queries.
    pub fn set_palette(&self, palette: &Palette) {
        if let Ok(mut guard) = self.listener.palette.lock() {
            *guard = palette.clone();
        }
    }

    /// Take the latest OSC 52 clipboard text stored during `advance()`, if any.
    pub fn take_clipboard_update(&self) -> Option<String> {
        self.listener
            .clipboard_update
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    /// True when the program asked for bracketed paste (`?2004h`).
    pub fn bracketed_paste(&self) -> bool {
        self.inner.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// True when the program switched cursor keys to application mode (`?1h`).
    pub fn app_cursor(&self) -> bool {
        self.inner.mode().contains(TermMode::APP_CURSOR)
    }

    /// True while an alternate-screen TUI (`?1049h` / `?1047h` / `?47h`) is active.
    pub fn in_alt_screen(&self) -> bool {
        self.inner.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// How many lines currently sit in scrollback behind the viewport.
    pub fn scrollback_len(&self) -> usize {
        self.inner.grid().history_size()
    }

    /// How many lines the viewport is scrolled up.
    pub fn scrolled_up(&self) -> usize {
        self.inner.grid().display_offset()
    }

    /// Scroll the viewport (`+` up into scrollback, `-` down toward live).
    pub fn scroll(&mut self, delta: i64) {
        let clamped = delta.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.inner.scroll_display(Scroll::Delta(clamped));
    }

    /// Resize the grid, keeping the tail of the screen visible.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.inner.resize(TermDimensions::new(cols, rows));
    }

    /// Feed raw bytes from the pty.
    pub fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.inner, bytes);
    }

    /// The visible screen, honouring `scrolled_up`, as a row-major vector plus OSC 8 spans.
    pub fn viewport_with_hyperlinks(&self) -> (Vec<Cell>, Vec<sym_protocol::HyperlinkSpan>) {
        let content = self.inner.renderable_content();
        let display_offset = content.display_offset as i32;
        let mut cells = vec![Cell::default(); self.cols * self.rows];
        let mut hyperlinks: Vec<sym_protocol::HyperlinkSpan> = Vec::new();

        for indexed in content.display_iter {
            let row_i = indexed.point.line.0 + display_offset;
            if row_i < 0 {
                continue;
            }
            let row = row_i as usize;
            let col = indexed.point.column.0;
            if row >= self.rows || col >= self.cols {
                continue;
            }
            let acell = indexed.cell;
            let (fg, fg_dim) = map_color(acell.fg, true);
            let (bg, _) = map_color(acell.bg, false);
            let mut attrs = map_flags(acell.flags);
            if fg_dim {
                attrs = attrs | Attrs::DIM;
            }
            let is_spacer = acell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            let ch = if is_spacer || acell.c == '\0' {
                ' '
            } else {
                acell.c
            };
            cells[row * self.cols + col] = Cell { ch, fg, bg, attrs };

            if let Some(link) = acell.hyperlink() {
                let uri = link.uri();
                if !uri.is_empty() {
                    if let Some(last) = hyperlinks.last_mut()
                        && last.row == row
                        && last.end_col + 1 == col
                        && last.uri == uri
                    {
                        last.end_col = col;
                    } else {
                        hyperlinks.push(sym_protocol::HyperlinkSpan {
                            row,
                            start_col: col,
                            end_col: col,
                            uri: uri.to_string(),
                        });
                    }
                }
            }
        }
        (cells, hyperlinks)
    }

    /// The visible screen, honouring `scrolled_up`, as a row-major vector.
    pub fn viewport(&self) -> Vec<Cell> {
        self.viewport_with_hyperlinks().0
    }

    /// Build the snapshot clients paint, with the pane's live state folded in.
    pub fn snapshot(
        &self,
        id: PaneId,
        title: String,
        agent: sym_protocol::AgentState,
        agent_detail: String,
        running: bool,
    ) -> PaneSnapshot {
        let content = self.inner.renderable_content();
        let display_offset = content.display_offset;
        let cursor_line = content.cursor.point.line.0 + display_offset as i32;
        let cursor_row = cursor_line.clamp(0, self.rows.saturating_sub(1) as i32) as usize;
        let cursor_col = content
            .cursor
            .point
            .column
            .0
            .min(self.cols.saturating_sub(1));
        let cursor_shape = match content.cursor.shape {
            AlacrittyCursorShape::Block | AlacrittyCursorShape::HollowBlock => CursorShape::Block,
            AlacrittyCursorShape::Beam => CursorShape::Bar,
            AlacrittyCursorShape::Underline => CursorShape::Underline,
            AlacrittyCursorShape::Hidden => CursorShape::Block,
        };
        let cursor_visible = content.mode.contains(TermMode::SHOW_CURSOR)
            && content.cursor.shape != AlacrittyCursorShape::Hidden
            && cursor_line >= 0
            && (cursor_line as usize) < self.rows;

        let (mouse_mode, mouse_sgr) = self.mouse_reporting();
        let (cells, hyperlinks) = self.viewport_with_hyperlinks();

        PaneSnapshot {
            id,
            title,
            cwd: None,
            git_branch: None,
            cols: self.cols,
            rows: self.rows,
            cells,
            cursor_col,
            cursor_row,
            cursor_visible,
            cursor_shape,
            scrollback: self.scrollback_len(),
            scrolled_up: display_offset,
            mouse_mode,
            mouse_sgr,
            agent,
            agent_detail,
            agent_session: None,
            running,
            bell_count: self.listener.bell_count.load(Ordering::Relaxed),
            hyperlinks,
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

    /// Read the last `limit` lines across scrollback and the active viewport.
    pub fn tail_text(&self, limit: usize) -> String {
        let grid = self.inner.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let mut lines = Vec::new();
        for line_idx in top..=bottom {
            let line = Line(line_idx);
            let mut text = String::new();
            for col_idx in 0..self.cols {
                let cell = &grid[line][Column(col_idx)];
                let is_spacer = cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                let ch = if is_spacer || cell.c == '\0' {
                    ' '
                } else {
                    cell.c
                };
                text.push(ch);
            }
            while text.ends_with(' ') {
                text.pop();
            }
            lines.push(text);
        }
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        if limit > 0 && lines.len() > limit {
            lines = lines.split_off(lines.len() - limit);
        }
        if lines.is_empty() {
            return String::new();
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }

    /// Search across scrollback and the active screen for `query`.
    ///
    /// Returns matches ordered from oldest (largest `lines_from_bottom`) to newest,
    /// where `lines_from_bottom == 0` is the bottom row of the live screen.
    pub fn search_scrollback(
        &self,
        query: &str,
        case_sensitive: bool,
        limit: usize,
    ) -> Vec<(usize, usize, usize, String)> {
        if query.is_empty() {
            return Vec::new();
        }
        let needle = if case_sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        let grid = self.inner.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let mut matches = Vec::new();

        for line_idx in top..=bottom {
            let line = Line(line_idx);
            let mut text = String::with_capacity(self.cols);
            for col_idx in 0..self.cols {
                let cell = &grid[line][Column(col_idx)];
                let is_spacer = cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                let ch = if is_spacer || cell.c == '\0' {
                    ' '
                } else {
                    cell.c
                };
                text.push(ch);
            }
            while text.ends_with(' ') {
                text.pop();
            }
            if text.is_empty() {
                continue;
            }
            let hay = if case_sensitive {
                text.clone()
            } else {
                text.to_lowercase()
            };
            let mut search_from = 0;
            while let Some(rel_idx) = hay[search_from..].find(&needle) {
                let byte_start = search_from + rel_idx;
                let byte_end = byte_start + needle.len();
                let start_col = hay[..byte_start].chars().count();
                let match_chars = hay[byte_start..byte_end].chars().count().max(1);
                let end_col = start_col + match_chars - 1;
                let lines_from_bottom = (bottom - line_idx).max(0) as usize;
                matches.push((lines_from_bottom, start_col, end_col, text.clone()));
                if limit > 0 && matches.len() >= limit {
                    return matches;
                }
                search_from = byte_start + needle.len();
                if search_from >= hay.len() {
                    break;
                }
            }
        }
        matches
    }

    /// Clear the screen and scrollback, as a shell does on start.
    pub fn clear(&mut self) {
        if let Ok(mut guard) = self.listener.title.lock() {
            guard.clear();
        }
        let config = Config {
            scrolling_history: self.scrollback_limit,
            osc52: Osc52::CopyPaste,
            ..Config::default()
        };
        let dims = TermDimensions::new(self.cols, self.rows);
        self.inner = AlacrittyTerm::new(config, &dims, self.listener.clone());
        self.parser = Processor::new();
    }

    /// The title the program last set with an OSC sequence, if any.
    pub fn title(&self) -> String {
        self.listener
            .title
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Drain terminal query responses (e.g., DSR/DA) that need writing to the PTY.
    pub fn take_pty_writes(&self) -> Vec<String> {
        self.listener
            .pty_writes
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }
}

fn map_flags(flags: Flags) -> Attrs {
    let mut out = Attrs::default();
    if flags.contains(Flags::BOLD) {
        out = out | Attrs::BOLD;
    }
    if flags.contains(Flags::ITALIC) {
        out = out | Attrs::ITALIC;
    }
    if flags.intersects(Flags::ALL_UNDERLINES) {
        out = out | Attrs::UNDERLINE;
    }
    if flags.contains(Flags::INVERSE) {
        out = out | Attrs::INVERSE;
    }
    if flags.contains(Flags::DIM) {
        out = out | Attrs::DIM;
    }
    if flags.contains(Flags::STRIKEOUT) {
        out = out | Attrs::STRIKETHROUGH;
    }
    if flags.contains(Flags::WIDE_CHAR) {
        out = out | Attrs::WIDE;
    }
    if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        out = out | Attrs::WIDE_SPACER;
    }
    if flags.contains(Flags::HIDDEN) {
        out = out | Attrs::HIDDEN;
    }
    out
}

fn map_color(color: Color, default_is_fg: bool) -> (Option<ColorSpec>, bool) {
    match color {
        Color::Spec(rgb) => (
            Some(ColorSpec::Rgb {
                r: rgb.r,
                g: rgb.g,
                b: rgb.b,
            }),
            false,
        ),
        Color::Indexed(index) => (
            Some(ColorSpec::Index {
                index: index as u16,
            }),
            false,
        ),
        Color::Named(named) => match named {
            NamedColor::Black
            | NamedColor::Red
            | NamedColor::Green
            | NamedColor::Yellow
            | NamedColor::Blue
            | NamedColor::Magenta
            | NamedColor::Cyan
            | NamedColor::White
            | NamedColor::BrightBlack
            | NamedColor::BrightRed
            | NamedColor::BrightGreen
            | NamedColor::BrightYellow
            | NamedColor::BrightBlue
            | NamedColor::BrightMagenta
            | NamedColor::BrightCyan
            | NamedColor::BrightWhite => (
                Some(ColorSpec::Index {
                    index: named as u16,
                }),
                false,
            ),
            NamedColor::DimBlack
            | NamedColor::DimRed
            | NamedColor::DimGreen
            | NamedColor::DimYellow
            | NamedColor::DimBlue
            | NamedColor::DimMagenta
            | NamedColor::DimCyan
            | NamedColor::DimWhite => (
                Some(ColorSpec::Index {
                    index: (named as u16).saturating_sub(NamedColor::DimBlack as u16),
                }),
                true,
            ),
            NamedColor::Foreground | NamedColor::BrightForeground => (
                if default_is_fg {
                    None
                } else {
                    Some(ColorSpec::Index { index: 15 })
                },
                false,
            ),
            NamedColor::DimForeground => (
                if default_is_fg {
                    None
                } else {
                    Some(ColorSpec::Index { index: 7 })
                },
                true,
            ),
            NamedColor::Background => (
                if default_is_fg {
                    Some(ColorSpec::Index { index: 0 })
                } else {
                    None
                },
                false,
            ),
            NamedColor::Cursor => (None, false),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sym_protocol::AgentState;

    fn term() -> Term {
        Term::new(20, 5, 100)
    }

    fn text(term: &Term) -> String {
        term.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        )
        .text()
    }

    #[test]
    fn plain_text_lands_on_the_grid() {
        let mut t = term();
        t.advance(b"hello");
        assert_eq!(text(&t), "hello\n");
    }

    #[test]
    fn carriage_return_overwrites_the_line() {
        let mut t = term();
        t.advance(b"$ lss\r$ ls\x1b[K");
        assert_eq!(text(&t), "$ ls\n");
    }

    #[test]
    fn newline_moves_down_and_keeps_columns() {
        let mut t = term();
        t.advance(b"a\nb");
        assert_eq!(text(&t), "a\n b\n");
    }

    #[test]
    fn wrapping_at_the_right_edge_moves_to_the_next_row() {
        let mut t = Term::new(4, 3, 10);
        t.advance(b"abcdefgh");
        assert_eq!(text(&t), "abcd\nefgh\n");
    }

    #[test]
    fn scrolling_pushes_lines_into_scrollback() {
        let mut t = Term::new(10, 2, 100);
        t.advance(b"one\r\ntwo\r\nthree\r\n");
        assert!(t.scrollback_len() >= 2, "scrollback {}", t.scrollback_len());
        assert_eq!(text(&t), "three\n");
        t.scroll(2);
        assert_eq!(t.scrolled_up(), 2);
        assert_eq!(text(&t), "one\ntwo\n");
        t.scroll(-5);
        assert_eq!(t.scrolled_up(), 0);
        assert_eq!(text(&t), "three\n");
    }

    #[test]
    fn sgr_sets_palette_indices_and_truecolour() {
        let mut t = term();
        t.advance(b"\x1b[31mR\x1b[38;5;200mP\x1b[38;2;1;2;3mT\x1b[0m.");
        let cells = t.viewport();
        assert_eq!(cells[0].fg, Some(ColorSpec::Index { index: 1 }));
        assert_eq!(cells[1].fg, Some(ColorSpec::Index { index: 200 }));
        assert_eq!(cells[2].fg, Some(ColorSpec::Rgb { r: 1, g: 2, b: 3 }));
        assert_eq!(cells[3].fg, None, "reset returns to the default foreground");
    }

    #[test]
    fn bold_and_italic_are_recorded_as_attributes() {
        let mut t = term();
        t.advance(b"\x1b[1;3mX\x1b[0mY");
        let cells = t.viewport();
        assert!(cells[0].attrs.contains(Attrs::BOLD));
        assert!(cells[0].attrs.contains(Attrs::ITALIC));
        assert!(!cells[1].attrs.contains(Attrs::BOLD));
    }

    #[test]
    fn erase_line_and_screen_work() {
        let mut t = term();
        t.advance(b"abcdef\x1b[1;4H\x1b[K");
        assert_eq!(text(&t), "abc\n");
        t.advance(b"\x1b[2J");
        assert_eq!(text(&t), "");
    }

    #[test]
    fn cursor_positioning_is_one_based() {
        let mut t = term();
        t.advance(b"\x1b[2;3HX");
        let snapshot = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert_eq!(snapshot.cursor_row, 1);
        assert_eq!(snapshot.cursor_col, 3);
        assert_eq!(text(&t), "\n  X\n");
    }

    #[test]
    fn cursor_can_be_hidden() {
        let mut t = term();
        t.advance(b"\x1b[?25l");
        let snapshot = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert!(!snapshot.cursor_visible);
        t.advance(b"\x1b[?25h");
        let snapshot = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert!(snapshot.cursor_visible);
    }

    #[test]
    fn osc_title_sequences_are_recorded_and_swallowed() {
        let mut t = term();
        t.advance(b"\x1b]0;my title\x07visible");
        assert_eq!(text(&t), "visible\n");
        assert_eq!(t.title(), "my title");
    }

    #[test]
    fn utf8_sequences_arrive_whole() {
        let mut t = term();
        t.advance(b"caf");
        t.advance(&[0xc3]);
        t.advance(&[0xa9]);
        assert_eq!(text(&t), "café\n");
    }

    #[test]
    fn wide_characters_and_nerdfont_glyphs_are_marked() {
        let mut t = Term::new(8, 2, 10);
        t.advance("日本\u{e0b0}".as_bytes());
        let snapshot = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert_eq!(snapshot.cursor_col, 5);
        assert_eq!(snapshot.cells[0].ch, '日');
        assert!(snapshot.cells[0].attrs.contains(Attrs::WIDE));
        assert_eq!(snapshot.cells[1].ch, ' ');
        assert!(snapshot.cells[1].attrs.contains(Attrs::WIDE_SPACER));
        assert_eq!(snapshot.cells[4].ch, '\u{e0b0}');
    }

    #[test]
    fn resize_keeps_the_tail_of_the_screen() {
        let mut t = Term::new(10, 4, 100);
        t.advance(b"a\r\nb\r\nc\r\nd");
        t.resize(12, 2);
        assert_eq!(t.cols(), 12);
        assert_eq!(t.rows(), 2);
        let text = text(&t);
        assert!(text.contains('c') && text.contains('d'), "{text:?}");
        assert!(
            !text.contains('a'),
            "oldest lines scroll away, got {text:?}"
        );
    }

    #[test]
    fn resize_back_and_forth_keeps_the_cursor_inside_the_grid() {
        let mut t = Term::new(20, 6, 100);
        t.advance(b"\x1b[6;20Hx");
        t.resize(5, 2);
        let snapshot = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert!(snapshot.cursor_row < 2);
        assert!(snapshot.cursor_col < 5);
    }

    #[test]
    fn clear_wipes_screen_and_scrollback() {
        let mut t = Term::new(10, 2, 100);
        t.advance(b"a\r\nb\r\nc\r\n");
        t.clear();
        assert_eq!(t.scrollback_len(), 0);
        assert_eq!(text(&t), "");
    }

    #[test]
    fn alt_screen_restores_primary_buffer_and_cursor() {
        let mut t = Term::new(12, 3, 20);
        t.advance(b"shell prompt");
        t.advance(b"\x1b[?1049h\x1b[1;1Hvim screen");
        assert!(t.in_alt_screen());
        assert_eq!(text(&t), "vim screen\n");
        t.advance(b"\x1b[?1049l");
        assert!(!t.in_alt_screen());
        assert_eq!(text(&t), "shell prompt\n");
    }

    #[test]
    fn scroll_region_and_insert_delete_lines_work() {
        let mut t = Term::new(10, 4, 10);
        t.advance(b"top\r\nr1\r\nr2\r\nbot");
        // Set scroll region to rows 2..3 (1-based) and insert line at row 2.
        t.advance(b"\x1b[2;3r\x1b[2;1H\x1b[Lmid");
        assert_eq!(text(&t), "top\nmid\nr1\nbot\n");
    }

    #[test]
    fn insert_delete_erase_chars_and_cursor_shape_work() {
        let mut t = Term::new(10, 2, 10);
        t.advance(b"abcd\x1b[1;2H\x1b[@X");
        assert_eq!(text(&t), "aXbcd\n");
        t.advance(b"\x1b[1;2H\x1b[P");
        assert_eq!(text(&t), "abcd\n");
        t.advance(b"\x1b[1;3H\x1b[2X");
        assert_eq!(text(&t), "ab\n");
        t.advance(b"\x1b[5 q");
        let snap = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert_eq!(snap.cursor_shape, CursorShape::Bar);
    }

    #[test]
    fn osc133_scanner_parses_command_lifecycle_and_exit_code() {
        let mut s = Osc133Scanner::default();
        assert_eq!(
            s.scan(b"\x1b]133;A\x07$ ls\r\n\x1b]133;C\x1b\\out\r\n\x1b]133;D;0\x07"),
            vec![
                Osc133Event::PromptStart,
                Osc133Event::CommandStart,
                Osc133Event::CommandFinished(Some(0)),
            ]
        );
        // Split across chunks
        assert!(s.scan(b"\x1b]13").is_empty());
        assert_eq!(
            s.scan(b"3;D;42\x07"),
            vec![Osc133Event::CommandFinished(Some(42))]
        );
    }

    #[test]
    fn osc7_scanner_decodes_percent_escapes_across_chunks_and_terminators() {
        let mut scanner = Osc7Scanner::default();
        assert_eq!(scanner.scan(b"prompt \x1b]7;file://local"), None);
        assert_eq!(
            scanner.scan(b"host/Users/me/my%20repo\x07after"),
            Some(PathBuf::from("/Users/me/my repo"))
        );
        assert_eq!(
            scanner.scan(b"\x1b]7;file:///tmp/a%2Bb\x1b\\"),
            Some(PathBuf::from("/tmp/a+b"))
        );
    }

    #[test]
    fn osc_color_queries_reply_with_active_palette_and_update() {
        let mut t = term();
        let mut palette = Palette {
            foreground: sym_protocol::Rgb::new(0x12, 0x34, 0x56),
            background: sym_protocol::Rgb::new(0xab, 0xcd, 0xef),
            cursor: sym_protocol::Rgb::new(0xfe, 0xdc, 0xba),
            ..Palette::default()
        };
        palette.set(1, sym_protocol::Rgb::new(0xde, 0xad, 0xbe));
        t.set_palette(&palette);

        t.advance(b"\x1b]10;?\x07\x1b]11;?\x07\x1b]12;?\x07\x1b]4;1;?\x07");
        let writes = t.take_pty_writes();
        assert_eq!(
            writes,
            vec![
                "\x1b]10;rgb:1212/3434/5656\x07",
                "\x1b]11;rgb:abab/cdcd/efef\x07",
                "\x1b]12;rgb:fefe/dcdc/baba\x07",
                "\x1b]4;1;rgb:dede/adad/bebe\x07",
            ]
        );

        palette.foreground = sym_protocol::Rgb::new(0x01, 0x02, 0x03);
        t.set_palette(&palette);
        t.advance(b"\x1b]10;?\x1b\\");
        assert_eq!(
            t.take_pty_writes(),
            vec!["\x1b]10;rgb:0101/0202/0303\x1b\\"]
        );
    }

    #[test]
    fn osc52_stores_and_loads_clipboard() {
        let mut t = term();
        t.advance(b"\x1b]52;c;aGVsbG8gd29ybGQ=\x07");
        assert_eq!(t.take_clipboard_update(), Some("hello world".to_string()));
        t.advance(b"\x1b]52;c;?\x07");
        assert_eq!(t.take_pty_writes(), vec!["\x1b]52;c;aGVsbG8gd29ybGQ=\x07"]);
    }

    #[test]
    fn mouse_mode_and_sgr_reflect_terminal_modes() {
        let mut t = term();
        let snap0 = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert_eq!(snap0.mouse_mode, MouseMode::None);
        assert!(!snap0.mouse_sgr);

        t.advance(b"\x1b[?1000h");
        assert_eq!(t.mouse_reporting(), (MouseMode::Click, false));

        t.advance(b"\x1b[?1002h\x1b[?1006h");
        let snap1 = t.snapshot(
            PaneId("p".into()),
            "t".into(),
            AgentState::Idle,
            String::new(),
            true,
        );
        assert_eq!(snap1.mouse_mode, MouseMode::Drag);
        assert!(snap1.mouse_sgr);

        t.advance(b"\x1b[?1003h");
        assert_eq!(t.mouse_reporting(), (MouseMode::Motion, true));

        t.advance(b"\x1b[?1003l\x1b[?1006l");
        assert_eq!(t.mouse_reporting(), (MouseMode::None, false));
    }
}
