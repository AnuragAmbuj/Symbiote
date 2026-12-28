//! The Symbiote desktop shell: one GPU-driven multiplexed terminal window on
//! macOS and Linux.
//!
//! `sym-ui` owns no PTYs or workspace truth; it communicates exclusively through
//! `sym-protocol` (`ViewportSnapshot` + `manifest/v1` `Invocation`s) on a
//! background worker thread, keeping local UI viewport focus independent from
//! background agent focus.

pub mod agent_setup;
pub mod changes_dock;
pub mod client;
pub mod debug_log;
pub mod grid;
pub mod icons;
pub mod menus;
pub mod mouse;
pub mod settings;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Theme as KitTheme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, ClickEvent, ClipboardItem, Context, Div, FocusHandle, KeyBinding, KeyDownEvent, Menu,
    MenuItem, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    ScrollEvent, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
    actions, div, point, px, rgb, size,
};
use sym_protocol::crash_report::{self, GhAuthStatus, PendingCrashReport};
use sym_protocol::{
    AgentKind, AgentSessionSummary, AgentState, Layout, PaneId, PaneSnapshot, Rgb, SpaceId,
    SpaceSnapshot, SplitDir, TabGroupId, TabId, TabSnapshot, Theme, WorkspaceSnapshot,
};

use client::{DaemonHandle, DaemonState, SearchHit, SearchResult};
use grid::{
    SearchHighlight, Selection, SharedMetrics, extract_selected_text, find_visible_matches,
    hash_pane_id, line_bounds_at, link_at, terminal_canvas, word_bounds_at,
};
use icons::{
    AGENT_ANTIGRAVITY, AGENT_CLAUDE, AGENT_CODEX, AGENT_DONE, AGENT_FAILED, AGENT_GEMINI,
    AGENT_NEEDS_INPUT, AGENT_OPENCODE, AGENT_WORKING, BELL, CHEVRON_RIGHT, CLOSE, HISTORY, MENU,
    MONITOR, PLUS, SEARCH, SIDEBAR, SPLIT_DOWN, SPLIT_RIGHT, SWAP, TAB_GROUP, TERMINAL, UNZOOM,
    UiPalette, ZOOM, app_mark, group_color_u32, hex_u32, hsla_u32, icon, mix_u32, resolve_ui_font,
    rgb_u32, shared, space_avatar_char, space_avatar_color,
};

actions!(
    symbiote,
    [
        Quit,
        NewTab,
        NewSpace,
        NewWindow,
        NewTabGroup,
        SplitLeft,
        SplitRight,
        SplitUp,
        SplitDown,
        ClosePane,
        CloseTab,
        ToggleZoom,
        ToggleSidebar,
        FocusNextPane,
        FocusPrevPane,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        NextTab,
        PrevTab,
        NextTabGroup,
        PrevTabGroup,
        FontIncrease,
        FontDecrease,
        FontReset,
        ClearPane,
        OpenSettings,
        TogglePalette,
        ToggleSearch,
        ToggleChanges,
        FocusWorkspaceControls,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        SelectSpace1,
        SelectSpace2,
        SelectSpace3,
        SelectSpace4,
        SelectSpace5,
        SelectSpace6,
        SelectSpace7,
        SelectSpace8,
        SelectSpace9,
        CopySelection,
        PasteClipboard,
        SendTab,
        SendBackTab,
        CloseSettingsWindow,
        Refresh
    ]
);

/// Fallback poll interval for daemon snapshots while the window is idle.
///
/// Working animations do not run on a timer: they are driven by display frame
/// callbacks, so their pace follows the monitor's refresh rate.
const UI_TICK: Duration = Duration::from_millis(16);

trait TestIdSupport: Sized {
    type Output: IntoElement;
    fn test_observed(self) -> Self::Output;
}

#[cfg(test)]
impl<E: gpui_kit::test::TestSupportExt> TestIdSupport for E
where
    gpui_kit::base::test_support::Observed<E>: IntoElement,
{
    type Output = gpui_kit::base::test_support::Observed<E>;

    fn test_observed(self) -> Self::Output {
        self.test_support()
    }
}

#[cfg(not(test))]
impl<E: IntoElement> TestIdSupport for E {
    type Output = Self;

    fn test_observed(self) -> Self::Output {
        self
    }
}

pub(crate) const fn platform_shortcut_label_for(
    is_macos: bool,
    macos: &'static str,
    other: &'static str,
) -> &'static str {
    if is_macos { macos } else { other }
}

pub(crate) const fn platform_shortcut_label(
    macos: &'static str,
    other: &'static str,
) -> &'static str {
    platform_shortcut_label_for(cfg!(target_os = "macos"), macos, other)
}

#[derive(Clone)]
#[allow(dead_code)]
struct ToolbarFocusHandles {
    search: FocusHandle,
    split_right: FocusHandle,
    split_down: FocusHandle,
    palette: FocusHandle,
    add_tab: FocusHandle,
    history: FocusHandle,
    inbox: FocusHandle,
    settings: FocusHandle,
}

impl ToolbarFocusHandles {
    fn new(cx: &mut Context<Shell>) -> Self {
        let stop = |cx: &mut Context<Shell>| cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            search: stop(cx),
            split_right: stop(cx),
            split_down: stop(cx),
            palette: stop(cx),
            add_tab: stop(cx),
            history: stop(cx),
            inbox: stop(cx),
            settings: stop(cx),
        }
    }
}

fn accessible_toolbar_button(
    button: Stateful<Div>,
    focus_handle: &FocusHandle,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    palette: &UiPalette,
) -> Stateful<Div> {
    let tooltip = tooltip.into();
    button
        .track_focus(focus_handle)
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .aria_description(
            "Press Ctrl+F6 to focus workspace controls, then Tab or Shift+Tab to move between them.",
        )
        .tab_index(0)
        .border_1()
        .border_color(hsla_u32(palette.chrome, 0.0))
        .focus_visible(|style| style.border_color(rgb(palette.accent)))
        .on_key_down(|event: &KeyDownEvent, window, cx| {
            if event.keystroke.key.as_str() == "tab" {
                if event.keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
}

#[derive(Clone, Debug)]
enum PromptKind {
    NewSpace,
    RenameSpace(SpaceId),
    NewTabGroup(SpaceId, Option<TabId>),
    RenameTabGroup(TabGroupId),
    RenameTab(TabId),
    RenamePane(PaneId),
}

#[derive(Clone, Debug)]
struct PromptState {
    kind: PromptKind,
    label: String,
    value: String,
    color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemoteBoxAuthMode {
    Key,
    Password,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemoteBoxField {
    Name,
    Host,
    Port,
    IdentityFile,
    SshConfig,
    Password,
}

#[derive(Clone, Debug, Default)]
struct CrashDialogBgState {
    auth_status: Option<GhAuthStatus>,
    submitting: bool,
    submit_result: Option<Result<String, String>>,
    dirty: bool,
}

#[derive(Clone, Debug)]
struct CrashDialogState {
    report: PendingCrashReport,
    procedure: String,
    bg: Arc<Mutex<CrashDialogBgState>>,
}

impl CrashDialogState {
    fn new(report: PendingCrashReport) -> Self {
        let procedure = if report.procedure.trim().is_empty() {
            "1. ".to_string()
        } else {
            report.procedure.clone()
        };
        let state = Self {
            report,
            procedure,
            bg: Arc::new(Mutex::new(CrashDialogBgState::default())),
        };
        state.refresh_auth();
        state
    }

    fn refresh_auth(&self) {
        let bg = Arc::clone(&self.bg);
        std::thread::Builder::new()
            .name("sym-gh-auth".to_string())
            .spawn(move || {
                let status = crash_report::gh_auth_status();
                if let Ok(mut guard) = bg.lock() {
                    guard.auth_status = Some(status);
                    guard.dirty = true;
                }
            })
            .ok();
    }

    fn submit_issue(&self) {
        let log_tail = debug_log::read_recent_log_tail(60);
        let (title, body) =
            crash_report::format_github_issue(&self.report, &self.procedure, &log_tail);
        let report_path = self.report.path.clone();
        let bg = Arc::clone(&self.bg);
        if let Ok(mut guard) = bg.lock() {
            guard.submitting = true;
            guard.submit_result = None;
            guard.dirty = true;
        }
        std::thread::Builder::new()
            .name("sym-gh-issue".to_string())
            .spawn(move || {
                let res = crash_report::gh_create_bug_issue(&title, &body);
                if res.is_ok() {
                    let _ = crash_report::archive_report(&report_path);
                }
                if let Ok(mut guard) = bg.lock() {
                    guard.submitting = false;
                    guard.submit_result = Some(res);
                    guard.dirty = true;
                }
            })
            .ok();
    }
}

#[derive(Clone, Debug)]
struct RemoteBoxDialogState {
    name: String,
    host: String,
    port: String,
    auth: RemoteBoxAuthMode,
    identity_file: String,
    ssh_config: String,
    password: String,
    auto_reconnect: bool,
    focused: RemoteBoxField,
    error: Option<String>,
}

impl Default for RemoteBoxDialogState {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: "22".to_string(),
            auth: RemoteBoxAuthMode::Key,
            identity_file: String::new(),
            ssh_config: String::new(),
            password: String::new(),
            auto_reconnect: true,
            focused: RemoteBoxField::Name,
            error: None,
        }
    }
}

impl RemoteBoxDialogState {
    fn next_field(&mut self, forward: bool) {
        let order: &[RemoteBoxField] = match self.auth {
            RemoteBoxAuthMode::Key => &[
                RemoteBoxField::Name,
                RemoteBoxField::Host,
                RemoteBoxField::Port,
                RemoteBoxField::IdentityFile,
                RemoteBoxField::SshConfig,
            ],
            RemoteBoxAuthMode::Password => &[
                RemoteBoxField::Name,
                RemoteBoxField::Host,
                RemoteBoxField::Port,
                RemoteBoxField::Password,
            ],
        };
        let pos = order.iter().position(|f| *f == self.focused).unwrap_or(0);
        let next = if forward {
            (pos + 1) % order.len()
        } else {
            (pos + order.len() - 1) % order.len()
        };
        self.focused = order[next];
    }

    fn active_value_mut(&mut self) -> &mut String {
        match self.focused {
            RemoteBoxField::Name => &mut self.name,
            RemoteBoxField::Host => &mut self.host,
            RemoteBoxField::Port => &mut self.port,
            RemoteBoxField::IdentityFile => &mut self.identity_file,
            RemoteBoxField::SshConfig => &mut self.ssh_config,
            RemoteBoxField::Password => &mut self.password,
        }
    }

    fn push_str(&mut self, text: &str) {
        self.error = None;
        let clean: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        if self.focused == RemoteBoxField::Port {
            let digits: String = clean.chars().filter(|c| c.is_ascii_digit()).collect();
            self.port.push_str(&digits);
        } else {
            self.active_value_mut().push_str(&clean);
        }
    }
}

#[derive(Clone, Debug, Default)]
struct ImeState {
    marked_text: String,
    marked_selection: Option<std::ops::Range<usize>>,
    /// One-shot dedupe token for `on_key_down` -> `replace_text_in_range` pairs.
    last_keydown_text: Option<(String, std::time::Instant)>,
    /// One-shot dedupe token for `replace_text_in_range` -> `on_key_down` pairs.
    last_ime_commit: Option<(String, std::time::Instant)>,
}

const IME_DEDUPE_WINDOW: std::time::Duration = std::time::Duration::from_millis(50);

impl ImeState {
    fn consume_keydown_duplicate(&mut self, text: &str, now: std::time::Instant) -> bool {
        if let Some((ref prev, ts)) = self.last_ime_commit
            && prev == text
            && now.saturating_duration_since(ts) <= IME_DEDUPE_WINDOW
        {
            self.last_ime_commit = None;
            return true;
        }
        self.last_keydown_text = Some((text.to_string(), now));
        false
    }

    fn consume_ime_duplicate(&mut self, text: &str, now: std::time::Instant) -> bool {
        if let Some((ref prev, ts)) = self.last_keydown_text
            && prev == text
            && now.saturating_duration_since(ts) <= IME_DEDUPE_WINDOW
        {
            self.last_keydown_text = None;
            return true;
        }
        self.last_ime_commit = Some((text.to_string(), now));
        false
    }
}

#[derive(Clone, Debug)]
struct SearchState {
    pane_id: PaneId,
    query: String,
    case_sensitive: bool,
    active_index: usize,
    hits: Vec<SearchHit>,
    rows: usize,
}

impl SearchState {
    fn new(pane_id: PaneId) -> Self {
        Self {
            pane_id,
            query: String::new(),
            case_sensitive: false,
            active_index: 0,
            hits: Vec::new(),
            rows: 24,
        }
    }
}

#[derive(Clone, Debug)]
struct PaletteState {
    query: String,
    cursor: usize,
}

#[derive(Clone, Debug)]
enum PaletteAction {
    NewTab,
    NewSpace,
    NewTabGroup,
    SplitRight,
    SplitDown,
    ToggleZoom,
    ToggleSidebar,
    FocusNextPane,
    FocusPrevPane,
    ClosePane,
    Refresh,
    SelectSpace(SpaceId),
    SelectTab(SpaceId, TabId),
    FocusPane(PaneId),
    OpenSettings,
    AddRemoteBox,
    SetTheme(String),
}

#[derive(Clone, Debug)]
struct PaletteEntry {
    label: String,
    category: &'static str,
    shortcut: &'static str,
    action: PaletteAction,
}

#[derive(Clone, Debug)]
struct DividerDrag {
    pane: PaneId,
    dir: SplitDir,
    container_origin: f32,
    container_span: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
enum SidebarSplit {
    SpacesAgents,
    AgentsBoxes,
}

#[derive(Clone, Copy, Debug)]
struct SidebarDrag {
    split: SidebarSplit,
    start_y: f32,
    spaces_height: f32,
    agents_height: f32,
    boxes_height: f32,
}

/// Section heights measured during the last sidebar prepaint, so a drag starts
/// from the real rendered sizes rather than a guess.
#[derive(Clone, Copy, Debug, Default)]
struct SidebarGeometry {
    spaces_height: f32,
    agents_height: f32,
    boxes_height: f32,
}

#[derive(Clone, Debug)]
struct DraggedTab {
    space_id: SpaceId,
    tab_id: TabId,
    src_index: usize,
    title: String,
}

#[derive(Clone, Debug)]
struct DraggedSpace {
    space_id: SpaceId,
    src_index: usize,
    name: String,
}

#[derive(Clone, Debug)]
struct DraggedGroup {
    group_id: TabGroupId,
    src_index: usize,
    title: String,
    color: u32,
}

struct DragBadge {
    label: String,
    bg: u32,
    border: u32,
    fg: u32,
}

impl Render for DragBadge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(rgb(self.bg))
            .border_1()
            .border_color(rgb(self.border))
            .shadow_md()
            .text_size(px(12.0))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(rgb(self.fg))
            .child(shared(self.label.clone()))
    }
}

fn short_cwd(cwd: &str) -> String {
    let display = if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rest) = cwd.strip_prefix(&home)
    {
        if rest.is_empty() {
            "~".to_string()
        } else if rest.starts_with('/') {
            format!("~{rest}")
        } else {
            cwd.to_string()
        }
    } else {
        cwd.to_string()
    };
    if display.chars().count() <= 28 {
        return display;
    }
    let parts: Vec<&str> = display.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        display
    }
}

/// Sync `gpui-component`'s global theme with Symbiote's `theme/v1`.
pub fn sync_kit_theme(theme: &Theme, cx: &mut gpui_kit::App) {
    let p = UiPalette::from_theme(theme);
    let on_accent = hex_u32(&theme.chrome.on_accent, 0x16161e);

    let is_dark = Rgb::parse(&theme.chrome.surface)
        .map(|rgb| rgb.luminance() < 0.35)
        .unwrap_or(true);
    let desired_mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    if KitTheme::global(cx).mode != desired_mode {
        KitTheme::change(desired_mode, None, cx);
    }
    let kit = KitTheme::global_mut(cx);
    kit.colors.background = hsla_u32(p.term_bg, 1.0);
    kit.colors.title_bar = hsla_u32(p.chrome, 1.0);
    kit.colors.title_bar_border = hsla_u32(p.border, 1.0);
    kit.colors.foreground = hsla_u32(p.foreground, 1.0);
    kit.colors.border = hsla_u32(p.border, 1.0);
    kit.colors.accent = hsla_u32(p.accent, 1.0);
    kit.colors.accent_foreground = hsla_u32(on_accent, 1.0);
}

/// Application state for the Symbiote window.
pub struct Shell {
    focus_handle: FocusHandle,
    toolbar_focus: ToolbarFocusHandles,
    daemon: DaemonHandle,
    daemon_seq: u64,
    connected: bool,
    snapshot: WorkspaceSnapshot,
    themes: Vec<String>,
    agent_history: Vec<AgentSessionSummary>,
    history_filter: Option<AgentKind>,
    history_open: bool,
    status: String,
    status_is_error: bool,
    settings_status_pending: bool,
    sidebar_open: bool,
    last_window_title: String,
    agents_by_priority: bool,
    agent_setup_prompt: bool,
    attention_open: bool,
    app_menu_open: bool,
    had_spaces: bool,
    confirm_close_pane: Option<PaneId>,
    progress_phase: u16,
    /// Wall-clock time accumulated while an agent is working, so the border
    /// orbit advances at the same speed on 60 Hz and 120 Hz displays.
    progress_elapsed: Duration,
    progress_sampled_at: std::time::Instant,

    // Per-window UI viewport focus (kept separate from daemon/agent focus).
    ui_space: Option<SpaceId>,
    ui_tab: Option<TabId>,
    ui_pane: Option<PaneId>,
    last_server_space: Option<SpaceId>,
    last_server_tab: Option<TabId>,
    last_server_pane: Option<PaneId>,
    last_empty_refresh_rev: u64,

    // Terminal grid measurements & pointer state.
    metrics: SharedMetrics,
    last_sent_sizes: String,
    last_clipboard_seq: u64,
    last_bell_counts: HashMap<PaneId, u64>,
    last_agent_states: HashMap<PaneId, AgentState>,
    bell_flash_until: Option<std::time::Instant>,
    selection: Option<Selection>,
    selecting_pane: Option<PaneId>,
    mouse_reported_down: Option<(PaneId, mouse::MouseButton)>,
    last_mouse_cell: Option<(PaneId, mouse::MouseAction, usize, usize)>,
    scroll_accum: HashMap<PaneId, f32>,
    divider_drag: Option<DividerDrag>,
    sidebar_drag: Option<SidebarDrag>,
    sidebar_width: Option<f32>,
    sidebar_width_drag: Option<(f32, f32)>,
    sidebar_spaces_height: Option<f32>,
    sidebar_boxes_height: Option<f32>,
    sidebar_geometry: Arc<Mutex<SidebarGeometry>>,
    collapsed_spaces: std::collections::HashSet<SpaceId>,
    hovered_pane: Option<PaneId>,
    window_drag_pending: bool,

    // Overlays.
    settings: settings::SettingsState,
    settings_window: Option<(gpui_kit::AnyWindowHandle, gpui_kit::Entity<SettingsWindow>)>,
    remote_box_dialog: Option<RemoteBoxDialogState>,
    crash_dialog: Option<CrashDialogState>,
    prompt: Option<PromptState>,
    palette: Option<PaletteState>,
    search: Option<SearchState>,
    ime: ImeState,
    changes_dock: changes_dock::ChangesDockState,
    context_menu: Option<menus::ContextMenuState>,
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_daemon(DaemonHandle::spawn(), window, cx)
    }

    pub fn with_daemon(daemon: DaemonHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let toolbar_focus = ToolbarFocusHandles::new(cx);
        let mut settings = settings::SettingsState::default();
        let mut initial_crash = None;
        if cfg!(not(test)) {
            let cfg_path = sym_protocol::config::config_path();
            if let Ok(cfg) = sym_protocol::config::load_or_init_config(&cfg_path) {
                settings.sync_user_config(&cfg, &cfg_path);
            }
            agent_setup::sync_installed_hooks(&agent_setup::home_dir());
            if let Some(report) = crash_report::list_pending_reports().into_iter().next() {
                initial_crash = Some(CrashDialogState::new(report));
            }
        }
        Self {
            focus_handle,
            toolbar_focus,
            daemon,
            daemon_seq: 0,
            connected: false,
            snapshot: WorkspaceSnapshot::empty(Theme::default()),
            themes: vec!["symbiote-night".into(), "symbiote-day".into()],
            agent_history: Vec::new(),
            history_filter: None,
            history_open: false,
            status: String::new(),
            status_is_error: false,
            settings_status_pending: false,
            sidebar_open: true,
            last_window_title: String::new(),
            agents_by_priority: true,
            agent_setup_prompt: agent_setup::should_prompt_setup(&agent_setup::home_dir()),
            attention_open: false,
            app_menu_open: false,
            had_spaces: false,
            confirm_close_pane: None,
            progress_phase: 0,
            progress_elapsed: Duration::ZERO,
            progress_sampled_at: std::time::Instant::now(),
            ui_space: None,
            ui_tab: None,
            ui_pane: None,
            last_server_space: None,
            last_server_tab: None,
            last_server_pane: None,
            last_empty_refresh_rev: 0,
            metrics: Arc::new(Mutex::new(HashMap::new())),
            last_sent_sizes: String::new(),
            last_clipboard_seq: 0,
            last_bell_counts: HashMap::new(),
            last_agent_states: HashMap::new(),
            bell_flash_until: None,
            selection: None,
            selecting_pane: None,
            mouse_reported_down: None,
            last_mouse_cell: None,
            scroll_accum: HashMap::new(),
            divider_drag: None,
            sidebar_drag: None,
            sidebar_width: None,
            sidebar_width_drag: None,
            sidebar_spaces_height: None,
            sidebar_boxes_height: None,
            sidebar_geometry: Arc::new(Mutex::new(SidebarGeometry::default())),
            collapsed_spaces: std::collections::HashSet::new(),
            hovered_pane: None,
            window_drag_pending: false,
            settings,
            settings_window: None,
            remote_box_dialog: None,
            crash_dialog: initial_crash,
            prompt: None,
            palette: None,
            search: None,
            ime: ImeState::default(),
            changes_dock: changes_dock::ChangesDockState::default(),
            context_menu: None,
        }
    }

    pub fn is_sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub fn set_sidebar_open(&mut self, open: bool) {
        self.sidebar_open = open;
    }

    fn run_cmd(&mut self, command: &str, args: &[(&str, String)]) {
        let owned = args
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect();
        self.daemon.invoke(command, owned);
    }

    pub fn sync_from_daemon(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(dialog) = &self.crash_dialog
            && let Ok(mut bg) = dialog.bg.lock()
            && bg.dirty
        {
            bg.dirty = false;
            return true;
        }
        let Some(DaemonState {
            seq,
            connected,
            snapshot,
            themes,
            agent_history,
            search_result,
            status,
            status_is_error,
        }) = self.daemon.read_if_newer(self.daemon_seq)
        else {
            self.sync_pane_sizes();
            return false;
        };
        let theme_changed = snapshot.theme != self.snapshot.theme;
        let font_changed = snapshot.theme.fonts != self.snapshot.theme.fonts
            || (snapshot.theme.terminal.padding - self.snapshot.theme.terminal.padding).abs()
                > f32::EPSILON;
        self.daemon_seq = seq;
        self.connected = connected;
        self.snapshot = snapshot;
        self.themes = themes;
        self.agent_history = agent_history;
        if let Some(res) = search_result {
            self.apply_search_result(res);
        }
        self.observe_bells_and_notifications();
        self.status_is_error = status_is_error;
        self.status = if status == "connected" {
            String::new()
        } else {
            status.clone()
        };
        if self.status_is_error && !self.status.is_empty() {
            debug_log::error(format!("daemon status error: {}", self.status));
        }
        if self.settings_status_pending && status != "connected" {
            self.settings.set_status(status, status_is_error);
            self.settings_status_pending = false;
        }
        if self.snapshot.clipboard_seq > self.last_clipboard_seq {
            self.last_clipboard_seq = self.snapshot.clipboard_seq;
            if let Some(text) = self.snapshot.clipboard.as_deref() {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }
        }
        if theme_changed {
            sync_kit_theme(&self.snapshot.theme, cx);
        }
        if let Some((_win, entity)) = &self.settings_window {
            let synced_theme = self.snapshot.theme.clone();
            let synced_themes = self.themes.clone();
            let synced_status = self.settings.status_note.clone();
            let synced_status_is_error = self.settings.status_is_error;
            let agents_connecting = self.settings.agents_connecting;
            entity.update(cx, |win, cx| {
                win.theme = synced_theme;
                win.themes = synced_themes;
                win.settings.status_note = synced_status;
                win.settings.status_is_error = synced_status_is_error;
                win.settings.agents_connecting = agents_connecting;
                cx.notify();
            });
        }
        if font_changed {
            self.last_sent_sizes.clear();
        }
        if !self.snapshot.spaces.is_empty() {
            self.had_spaces = true;
        } else if self.had_spaces && self.connected {
            cx.quit();
            return true;
        }
        self.reconcile_viewport();
        self.sync_pane_sizes();
        true
    }

    /// Advance the working border one display frame using elapsed wall time.
    ///
    /// The phase is derived from time rather than incremented per tick, so the
    /// comet travels at the same speed whether the display runs at 60 Hz, 120 Hz
    /// or drops a frame under load.
    fn advance_progress(&mut self) {
        let now = std::time::Instant::now();
        if !self.has_working_agent() {
            self.progress_elapsed = Duration::ZERO;
            self.progress_sampled_at = now;
            return;
        }
        self.progress_elapsed += now.saturating_duration_since(self.progress_sampled_at);
        self.progress_sampled_at = now;
        let cycles = self.progress_elapsed.as_secs_f64() / WORKING_BORDER_ORBIT_SECS;
        let steps = (cycles * f64::from(WORKING_BORDER_STEPS)) as u64;
        self.progress_phase = (steps % u64::from(WORKING_BORDER_STEPS)) as u16;
    }

    /// Whether any pane currently has an agent in the working state.
    fn has_working_agent(&self) -> bool {
        self.snapshot
            .spaces
            .iter()
            .flat_map(|s| &s.tabs)
            .flat_map(|t| &t.panes)
            .any(|p| p.agent == AgentState::Working)
    }

    /// Keep local viewport IDs in sync with server focus/create changes (from UI
    /// or `sym` CLI) while keeping them valid if spaces/tabs/panes close.
    fn reconcile_viewport(&mut self) {
        if self.snapshot.spaces.is_empty() {
            self.ui_space = None;
            self.ui_tab = None;
            self.ui_pane = None;
            self.last_server_space = None;
            self.last_server_tab = None;
            self.last_server_pane = None;
            self.daemon.set_viewport_tab(None);
            return;
        }

        let prev_space = self.ui_space.clone();
        let server_space = self.snapshot.active_space.clone();
        let server_space_changed = server_space.is_some() && server_space != self.last_server_space;
        let valid_space = if server_space_changed {
            server_space.clone()
        } else {
            self.ui_space
                .as_ref()
                .filter(|id| self.snapshot.spaces.iter().any(|s| &s.id == *id))
                .cloned()
                .or_else(|| server_space.clone())
                .or_else(|| self.snapshot.spaces.first().map(|s| s.id.clone()))
        };
        self.ui_space = valid_space.clone();
        self.last_server_space = server_space;
        if self.ui_space != prev_space {
            self.ui_tab = None;
            self.ui_pane = None;
            self.last_server_tab = None;
            self.last_server_pane = None;
        }

        let prev_tab = self.ui_tab.clone();
        let space_ref = valid_space.as_ref().and_then(|id| self.snapshot.space(id));
        let server_tab = space_ref.and_then(|s| s.active_tab.clone());
        let server_tab_changed = server_tab.is_some() && server_tab != self.last_server_tab;
        let valid_tab = space_ref.and_then(|space| {
            if server_tab_changed {
                return server_tab.clone();
            }
            self.ui_tab
                .as_ref()
                .filter(|id| space.tabs.iter().any(|t| &t.id == *id))
                .cloned()
                .or_else(|| space.active_tab.clone())
                .or_else(|| space.tabs.first().map(|t| t.id.clone()))
        });
        self.ui_tab = valid_tab.clone();
        self.last_server_tab = server_tab;
        if self.ui_tab != prev_tab {
            self.last_empty_refresh_rev = 0;
            self.daemon.set_viewport_tab(valid_tab.clone());
        }

        let tab_ref = space_ref
            .zip(valid_tab.as_ref())
            .and_then(|(s, tid)| s.tabs.iter().find(|t| &t.id == tid));
        if self.connected
            && let Some(tab) = tab_ref
            && self.snapshot.revision > self.last_empty_refresh_rev
            && tab
                .panes
                .iter()
                .any(|p| p.cols > 0 && p.rows > 0 && p.cells.is_empty())
        {
            self.last_empty_refresh_rev = self.snapshot.revision;
            self.daemon.set_viewport_tab(valid_tab.clone());
            self.daemon.refresh_now();
        }
        let server_pane = self.snapshot.focused_pane.clone();
        let server_pane_changed = server_pane.is_some() && server_pane != self.last_server_pane;
        self.ui_pane = tab_ref.and_then(|tab| {
            if server_pane_changed
                && let Some(sp) = server_pane.as_ref()
                && tab.panes.iter().any(|p| &p.id == sp)
            {
                return Some(sp.clone());
            }
            self.ui_pane
                .as_ref()
                .filter(|id| tab.panes.iter().any(|p| &p.id == *id))
                .cloned()
                .or_else(|| Some(tab.focused.clone()))
        });
        self.last_server_pane = server_pane;
    }

    fn sync_pane_sizes(&mut self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Ok(guard) = self.metrics.lock() else {
            return;
        };
        let mut diffs = Vec::new();
        for pane in &tab.panes {
            if let Some(m) = guard.get(&pane.id)
                && (m.cols != pane.cols || m.rows != pane.rows)
            {
                diffs.push(format!("{}:{}x{}", pane.id.0, m.cols, m.rows));
            }
        }
        drop(guard);
        if diffs.is_empty() {
            return;
        }
        let payload = diffs.join(",");
        if payload != self.last_sent_sizes {
            self.last_sent_sizes = payload.clone();
            self.run_cmd("tab.layout_resize", &[("sizes", payload)]);
        }
    }

    fn active_space(&self) -> Option<&SpaceSnapshot> {
        let id = self.ui_space.as_ref()?;
        self.snapshot.space(id)
    }

    fn active_tab(&self) -> Option<&TabSnapshot> {
        let space = self.active_space()?;
        let id = self.ui_tab.as_ref()?;
        space.tabs.iter().find(|t| &t.id == id)
    }

    fn select_space(&mut self, id: SpaceId) {
        self.ui_space = Some(id.clone());
        if let Some(space) = self.snapshot.space(&id) {
            let next_tab = space
                .active_tab
                .clone()
                .or_else(|| space.tabs.first().map(|t| t.id.clone()));
            self.ui_tab = next_tab.clone();
            self.ui_pane = next_tab
                .as_ref()
                .and_then(|tid| space.tabs.iter().find(|t| &t.id == tid))
                .map(|t| t.focused.clone());
            self.daemon.set_viewport_tab(next_tab);
        }
        self.run_cmd("space.focus", &[("space", id.0)]);
    }

    fn select_tab(&mut self, space_id: SpaceId, tab_id: TabId) {
        self.ui_space = Some(space_id);
        self.ui_tab = Some(tab_id.clone());
        if let Some((_, tab)) = self.snapshot.find_tab(&tab_id) {
            self.ui_pane = Some(tab.focused.clone());
        }
        self.daemon.set_viewport_tab(Some(tab_id.clone()));
        self.run_cmd("tab.focus", &[("tab", tab_id.0)]);
    }

    fn select_pane(&mut self, pane_id: PaneId) {
        if let Some((space, tab, _)) = self.snapshot.find_pane(&pane_id) {
            self.ui_space = Some(space.id.clone());
            self.ui_tab = Some(tab.id.clone());
            self.daemon.set_viewport_tab(Some(tab.id.clone()));
        }
        self.ui_pane = Some(pane_id.clone());
        self.run_cmd("pane.focus", &[("pane", pane_id.0)]);
    }

    fn scroll_to_bottom_if_needed(&mut self, pane: &PaneId) {
        let scrolled_up = self
            .snapshot
            .find_pane(pane)
            .map(|(_, _, p)| p.scrolled_up)
            .unwrap_or(0);
        if scrolled_up > 0 {
            self.run_cmd(
                "pane.scroll",
                &[
                    ("pane", pane.0.clone()),
                    ("lines", format!("-{scrolled_up}")),
                ],
            );
        }
    }

    fn send_text(&mut self, text: &str) {
        let Some(pane) = self.ui_pane.clone() else {
            return;
        };
        self.scroll_to_bottom_if_needed(&pane);
        self.run_cmd("pane.send", &[("pane", pane.0), ("text", text.to_string())]);
    }

    fn send_key(&mut self, key: &str) {
        let Some(pane) = self.ui_pane.clone() else {
            return;
        };
        self.scroll_to_bottom_if_needed(&pane);
        self.run_cmd(
            "pane.send_keys",
            &[("pane", pane.0), ("keys", key.to_string())],
        );
    }

    fn split_pane(&mut self, pane: Option<PaneId>, dir: &str) {
        let Some(pane) = pane.or_else(|| self.ui_pane.clone()) else {
            return;
        };
        self.run_cmd("pane.split", &[("pane", pane.0), ("dir", dir.to_string())]);
    }

    fn close_pane(&mut self, pane: Option<PaneId>) {
        let Some(pane) = pane.or_else(|| self.ui_pane.clone()) else {
            return;
        };
        let running = self
            .snapshot
            .find_pane(&pane)
            .is_some_and(|(_, _, p)| p.running);
        if running && self.snapshot.theme.terminal.confirm_on_close {
            self.confirm_close_pane = Some(pane);
        } else {
            self.run_cmd("pane.close", &[("pane", pane.0)]);
        }
    }

    fn toggle_zoom(&mut self, pane: Option<PaneId>) {
        let Some(pane) = pane.or_else(|| self.ui_pane.clone()) else {
            return;
        };
        self.run_cmd("pane.zoom", &[("pane", pane.0)]);
    }

    fn focus_pane_dir(&mut self, dir: &str) {
        let Some(pane) = self.ui_pane.clone() else {
            return;
        };
        if let Some(tab) = self.active_tab()
            && let Some(target) = tab.layout.neighbor(&pane, dir)
        {
            self.ui_pane = Some(target);
        }
        self.run_cmd(
            "pane.focus_dir",
            &[("pane", pane.0), ("dir", dir.to_string())],
        );
    }

    fn ordered_space_tabs<'a>(&self, space: &'a SpaceSnapshot) -> Vec<&'a TabSnapshot> {
        let mut ordered = Vec::with_capacity(space.tabs.len());
        for group in &space.groups {
            for tab in &space.tabs {
                if tab.group.as_ref() == Some(&group.id) {
                    ordered.push(tab);
                }
            }
        }
        for tab in &space.tabs {
            if tab.group.is_none() {
                ordered.push(tab);
            }
        }
        ordered
    }

    fn cycle_tab(&mut self, dir: &str) {
        let Some(space) = self.active_space().cloned() else {
            return;
        };
        let ordered = self.ordered_space_tabs(&space);
        if ordered.is_empty() {
            return;
        }
        let cur_idx = self
            .ui_tab
            .as_ref()
            .and_then(|cur| ordered.iter().position(|t| &t.id == cur))
            .unwrap_or(0);
        let forward = dir != "prev";
        let next_idx = if forward {
            (cur_idx + 1) % ordered.len()
        } else {
            (cur_idx + ordered.len() - 1) % ordered.len()
        };
        let target = ordered[next_idx];
        if let Some(gid) = &target.group
            && space.groups.iter().any(|g| &g.id == gid && g.collapsed)
        {
            self.run_cmd(
                "tab_group.collapse",
                &[("group", gid.0.clone()), ("collapsed", "false".to_string())],
            );
        }
        self.select_tab(space.id.clone(), target.id.clone());
    }

    fn cycle_tab_group(&mut self, forward: bool) {
        let Some(space) = self.active_space().cloned() else {
            return;
        };
        let populated: Vec<&sym_protocol::TabGroupSnapshot> = space
            .groups
            .iter()
            .filter(|g| space.tabs.iter().any(|t| t.group.as_ref() == Some(&g.id)))
            .collect();
        if populated.is_empty() {
            return;
        }
        let active_gid = self.active_tab().and_then(|t| t.group.clone());
        let cur_idx = active_gid
            .as_ref()
            .and_then(|gid| populated.iter().position(|g| &g.id == gid));
        let next_idx = match cur_idx {
            Some(i) if forward => (i + 1) % populated.len(),
            Some(i) => (i + populated.len() - 1) % populated.len(),
            None if forward => 0,
            None => populated.len() - 1,
        };
        let target_group = populated[next_idx];
        if target_group.collapsed {
            self.run_cmd(
                "tab_group.collapse",
                &[
                    ("group", target_group.id.0.clone()),
                    ("collapsed", "false".to_string()),
                ],
            );
        }
        if let Some(tab) = space
            .tabs
            .iter()
            .find(|t| t.group.as_ref() == Some(&target_group.id))
        {
            self.select_tab(space.id.clone(), tab.id.clone());
        }
    }

    fn adjust_font_size(&mut self, delta: Option<f32>) {
        let next = match delta {
            Some(d) => (self.snapshot.theme.fonts.mono_size + d).clamp(9.0, 28.0),
            None => 13.0,
        };
        let family = self.snapshot.theme.fonts.mono.clone();
        self.snapshot.theme.fonts.mono_size = next;
        self.last_sent_sizes.clear();
        self.run_cmd(
            "theme.font",
            &[("family", family), ("size", format!("{next:.0}"))],
        );
        self.sync_pane_sizes();
    }

    fn swap_with_next(&mut self, pane: PaneId) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ids = tab.layout.panes();
        if ids.len() < 2 {
            return;
        }
        let idx = ids.iter().position(|id| id == &pane).unwrap_or(0);
        let other = ids[(idx + 1) % ids.len()].clone();
        self.run_cmd("pane.swap", &[("pane", pane.0), ("other", other.0)]);
    }

    fn cycle_pane(&mut self, forward: bool) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ids = tab.layout.panes();
        if ids.is_empty() {
            return;
        }
        let idx = self
            .ui_pane
            .as_ref()
            .and_then(|cur| ids.iter().position(|id| id == cur))
            .unwrap_or(0);
        let next = if forward {
            (idx + 1) % ids.len()
        } else {
            (idx + ids.len() - 1) % ids.len()
        };
        self.select_pane(ids[next].clone());
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(sel) = self.selection else {
            return;
        };
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(pane) = tab
            .panes
            .iter()
            .find(|p| hash_pane_id(&p.id) == sel.pane_id_hash)
        else {
            return;
        };
        let text = extract_selected_text(pane, sel);
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Open the "Add remote box" form. Public so visual tests and menu actions
    /// share exactly the same entry point.
    pub fn open_remote_box_dialog(&mut self) {
        self.settings.close();
        self.palette = None;
        self.prompt = None;
        self.context_menu = None;
        self.attention_open = false;
        self.history_open = false;
        self.app_menu_open = false;
        self.remote_box_dialog = Some(RemoteBoxDialogState::default());
    }

    fn has_modal_open(&self) -> bool {
        self.remote_box_dialog.is_some()
            || self.prompt.is_some()
            || self.palette.is_some()
            || self.settings.open
            || self.confirm_close_pane.is_some()
            || self.context_menu.is_some()
            || self.attention_open
            || self.history_open
            || self.app_menu_open
    }

    fn dismiss_modal_on_close(&mut self) -> bool {
        if self.confirm_close_pane.take().is_some() {
            return true;
        }
        if self.remote_box_dialog.take().is_some() {
            return true;
        }
        if self.prompt.take().is_some() {
            return true;
        }
        if self.palette.take().is_some() {
            return true;
        }
        if self.context_menu.take().is_some() {
            return true;
        }
        if self.snapshot.popup.is_some() {
            self.run_cmd("popup.close", &[]);
            return true;
        }
        if self.attention_open {
            self.attention_open = false;
            return true;
        }
        if self.history_open {
            self.history_open = false;
            return true;
        }
        if self.app_menu_open {
            self.app_menu_open = false;
            return true;
        }
        if self.settings.open {
            self.settings.close();
            return true;
        }
        false
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            if let Some(dialog) = self.remote_box_dialog.as_mut() {
                dialog.push_str(&text);
            } else if let Some(prompt) = self.prompt.as_mut() {
                let clean: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                prompt.value.push_str(&clean);
            } else if let Some(palette) = self.palette.as_mut() {
                let clean: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                palette.query.push_str(&clean);
                palette.cursor = 0;
            } else if self.settings.open {
                let clean: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                match self.settings.tab {
                    settings::SettingsTab::Appearance | settings::SettingsTab::Agents => {
                        self.settings.theme_query.push_str(&clean);
                    }
                    settings::SettingsTab::Typography => {
                        self.settings.font_query.push_str(&clean);
                    }
                    _ => {}
                }
            } else if !self.has_modal_open() {
                self.send_text(&text);
            }
        }
    }

    fn open_prompt(&mut self, kind: PromptKind, label: &str, initial: &str) {
        self.settings.close();
        self.palette = None;
        self.context_menu = None;
        let used: Vec<&str> = self
            .active_space()
            .map(|s| s.groups.iter().map(|g| g.color.as_str()).collect())
            .unwrap_or_default();
        let default_color = icons::random_group_color(&used).to_string();
        self.prompt = Some(PromptState {
            kind,
            label: label.to_string(),
            value: initial.to_string(),
            color: default_color,
        });
    }

    fn toggle_palette(&mut self) {
        if self.palette.is_some() {
            self.palette = None;
        } else {
            self.settings.close();
            self.prompt = None;
            self.context_menu = None;
            self.daemon.refresh_themes();
            self.palette = Some(PaletteState {
                query: String::new(),
                cursor: 0,
            });
        }
    }

    pub fn open_settings(&mut self, tab: settings::SettingsTab) {
        self.prompt = None;
        self.palette = None;
        self.context_menu = None;
        self.remote_box_dialog = None;
        self.settings.open_on(tab);
        self.daemon.refresh_themes();
    }

    /// Open the command palette through the same path the shortcut uses.
    pub fn open_command_palette(&mut self) {
        if self.palette.is_none() {
            self.toggle_palette();
        }
    }

    /// Set the command palette query so a test can capture filtered results.
    pub fn set_command_palette_query(&mut self, query: &str) {
        if let Some(palette) = self.palette.as_mut() {
            palette.query = query.to_string();
            palette.cursor = 0;
        }
    }

    /// Open the "New space" name prompt.
    pub fn open_new_space_prompt(&mut self) {
        self.open_prompt(PromptKind::NewSpace, "New space", "");
    }

    /// Open the agent attention popover.
    pub fn open_attention(&mut self) {
        self.settings.close();
        self.palette = None;
        self.prompt = None;
        self.context_menu = None;
        self.remote_box_dialog = None;
        self.attention_open = true;
    }

    /// Fill the remote-box form, for the screenshots of a completed form.
    pub fn fill_remote_box_dialog(&mut self, name: &str, host: &str, port: &str) {
        if let Some(dialog) = self.remote_box_dialog.as_mut() {
            dialog.name = name.to_string();
            dialog.host = host.to_string();
            dialog.port = port.to_string();
        }
    }

    /// Close whatever overlay is open, from the outside.
    pub fn close_overlay(&mut self) {
        while self.dismiss_modal_on_close() {}
    }

    pub fn open_settings_window(&mut self, tab: settings::SettingsTab, cx: &mut Context<Self>) {
        self.prompt = None;
        self.palette = None;
        self.context_menu = None;
        self.daemon.refresh_themes();

        if let Some((win_handle, entity)) = &self.settings_window {
            let theme = self.snapshot.theme.clone();
            let themes = self.themes.clone();
            let custom_profiles = self.settings.custom_profiles.clone();
            let active_profile = self.settings.active_profile.clone();
            let config_path = self.settings.config_path.clone();
            if win_handle
                .update(cx, |_, window, cx| {
                    entity.update(cx, |win, cx| {
                        win.settings.open_on(tab);
                        win.settings.custom_profiles = custom_profiles;
                        win.settings.active_profile = active_profile;
                        win.settings.config_path = config_path;
                        win.theme = theme;
                        win.themes = themes;
                        cx.notify();
                    });
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
        }

        let parent = cx.entity().downgrade();
        let theme = self.snapshot.theme.clone();
        let themes = self.themes.clone();
        let mut settings_state = settings::SettingsState {
            custom_profiles: self.settings.custom_profiles.clone(),
            active_profile: self.settings.active_profile.clone(),
            config_path: self.settings.config_path.clone(),
            ..Default::default()
        };
        settings_state.open_on(tab);

        let options = WindowOptions {
            window_background: gpui_kit::WindowBackgroundAppearance::Blurred,
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(680.0), px(540.0)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Settings".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.0), px(17.0))),
            }),
            is_movable: true,
            focus: true,
            show: true,
            ..Default::default()
        };

        if let Ok(handle) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let focus_handle = cx.focus_handle();
                window.focus(&focus_handle, cx);
                SettingsWindow {
                    parent,
                    focus_handle,
                    settings: settings_state,
                    theme,
                    themes,
                }
            })
        }) {
            self.settings_window = Some(handle);
        }
    }

    fn handle_settings_action(&mut self, action: settings::SettingsAction, cx: &mut Context<Self>) {
        match action {
            settings::SettingsAction::SetTheme(name) => {
                self.run_cmd("theme.set", &[("name", name)]);
            }
            settings::SettingsAction::SetFont { family, size } => {
                self.snapshot.theme.fonts.mono = family.clone();
                self.snapshot.theme.fonts.mono_size = size;
                self.last_sent_sizes.clear();
                self.sync_pane_sizes();
                self.settings.set_status("Saving terminal font…", false);
                self.settings_status_pending = true;
                self.run_cmd(
                    "theme.font",
                    &[("family", family), ("size", format!("{size:.0}"))],
                );
            }
            settings::SettingsAction::SetCursorStyle(style) => {
                self.set_terminal_option("cursor-style", style);
            }
            settings::SettingsAction::SetPadding(padding) => {
                self.set_terminal_option("padding", format!("{padding}"));
            }
            settings::SettingsAction::SetMinContrast(contrast) => {
                self.set_terminal_option("min-contrast", format!("{contrast}"));
            }
            settings::SettingsAction::SetScrollback(lines) => {
                self.set_terminal_option("scrollback", lines.to_string());
            }
            settings::SettingsAction::SetTerminalOption { key, value } => {
                self.set_terminal_option(key, value);
            }
            settings::SettingsAction::ApplyProfile(profile) => {
                self.apply_profile(*profile);
            }
            settings::SettingsAction::ReloadConfig => {
                let path = sym_protocol::config::config_path();
                match sym_protocol::config::load_or_init_config(&path) {
                    Ok(cfg) => {
                        self.settings.sync_user_config(&cfg, &path);
                        self.settings
                            .set_status(format!("Reloading {}…", path.display()), false);
                        self.settings_status_pending = true;
                        self.run_cmd("config.reload", &[]);
                    }
                    Err(err) => {
                        self.settings.set_status(err, true);
                    }
                }
            }
            settings::SettingsAction::ApplyCustomTheme(theme) => {
                let slug: String = theme
                    .name
                    .trim()
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                    .collect();
                let slug = if slug.is_empty() { "custom".to_string() } else { slug };
                let path = std::env::temp_dir().join(format!("{slug}.conf"));
                match std::fs::write(&path, format!("{}{}", theme.to_ghostty(), theme.to_extensions())) {
                    Ok(()) => {
                        self.snapshot.theme = *theme;
                        self.settings.set_status(format!("Applying {slug}…"), false);
                        self.settings_status_pending = true;
                        self.run_cmd("theme.import", &[("path", path.display().to_string())]);
                    }
                    Err(err) => {
                        self.settings.set_status(format!("Failed to write temp theme: {err}"), true);
                    }
                }
            }
            settings::SettingsAction::SaveThemeAs(theme) => {
                let slug: String = theme
                    .name
                    .trim()
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                    .collect();
                let slug = if slug.is_empty() { "custom".to_string() } else { slug };
                let dir = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
                    && !xdg.trim().is_empty()
                {
                    std::path::PathBuf::from(xdg).join("symbiote").join("themes")
                } else if let Ok(home) = std::env::var("HOME") {
                    std::path::PathBuf::from(home)
                        .join(".config")
                        .join("symbiote")
                        .join("themes")
                } else {
                    std::env::temp_dir()
                };
                if let Err(err) = std::fs::create_dir_all(&dir) {
                    self.settings.set_status(format!("Failed to create themes dir: {err}"), true);
                    return;
                }
                let path = dir.join(format!("{slug}.conf"));
                match std::fs::write(&path, format!("{}{}", theme.to_ghostty(), theme.to_extensions())) {
                    Ok(()) => {
                        self.snapshot.theme = *theme;
                        self.settings.set_status(format!("Saved theme `{slug}`"), false);
                        self.settings_status_pending = true;
                        self.run_cmd("theme.import", &[("path", path.display().to_string())]);
                        self.daemon.refresh_themes();
                    }
                    Err(err) => {
                        self.settings.set_status(format!("Failed to save theme: {err}"), true);
                    }
                }
            }
            settings::SettingsAction::ImportTheme => {
                let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(shared("Import Ghostty Theme")),
                });
                cx.spawn(async move |weak, cx| {
                    let Ok(Ok(Some(paths))) = rx.await else {
                        return;
                    };
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    let path_str = path.to_string_lossy().to_string();
                    let label = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("theme")
                        .to_string();
                    let _ = weak.update(cx, |this, cx| {
                        this.settings
                            .set_status(format!("Importing {label}…"), false);
                        this.settings_status_pending = true;
                        this.run_cmd("theme.import", &[("path", path_str)]);
                        this.daemon.refresh_themes();
                        cx.notify();
                    });
                })
                .detach();
            }
            settings::SettingsAction::SelectEndpoint(name) => {
                match sym_protocol::select_remote_endpoint(name.as_deref()) {
                    Ok(()) => {
                        self.settings.reload_endpoints();
                        let label = name.as_deref().unwrap_or("the local daemon");
                        self.settings
                            .set_status(format!("Switching to {label}…"), false);
                        self.status = format!("Switching to {label}…");
                        self.status_is_error = false;
                        self.daemon.reconnect();
                    }
                    Err(err) => {
                        self.settings
                            .set_status(format!("Cannot select server: {err}"), true);
                    }
                }
            }
            settings::SettingsAction::SaveEndpoint { endpoint, replaces } => {
                match sym_protocol::save_remote_endpoint(&endpoint, true) {
                    Ok(()) => {
                        // A rename saves the new name first, then drops the old
                        // record, so a failed write cannot lose the profile.
                        if let Some(previous) = replaces.as_deref()
                            && previous != endpoint.name
                        {
                            let _ = sym_protocol::remove_remote_endpoint(previous);
                        }
                        self.settings.reload_endpoints();
                        self.settings.close_endpoint_draft();
                        self.settings.set_status(
                            format!("Saved {} and switching to it…", endpoint.name),
                            false,
                        );
                        self.status = format!("Switching to {}…", endpoint.name);
                        self.status_is_error = false;
                        self.daemon.reconnect();
                    }
                    Err(err) => {
                        self.settings
                            .set_status(format!("Cannot save server: {err}"), true);
                    }
                }
            }
            settings::SettingsAction::RemoveEndpoint(name) => {
                let was_active = self.settings.active_endpoint.as_deref() == Some(name.as_str());
                match sym_protocol::remove_remote_endpoint(&name) {
                    Ok(true) => {
                        self.settings.reload_endpoints();
                        if was_active {
                            self.daemon.reconnect();
                        }
                        self.settings
                            .set_status(format!("Removed server {name}."), false);
                    }
                    Ok(false) => {
                        self.settings.reload_endpoints();
                        self.settings
                            .set_status(format!("No saved server named {name}."), true);
                    }
                    Err(err) => {
                        self.settings
                            .set_status(format!("Cannot remove server: {err}"), true);
                    }
                }
            }
            settings::SettingsAction::ProvisionEndpoint(name) => {
                let target = sym_protocol::list_remote_endpoints()
                    .ok()
                    .and_then(|profiles| profiles.into_iter().find(|p| p.name == name));
                if let Some(ep) = target {
                    let host = ep.target.host.clone();
                    let sym_bin = std::env::current_exe()
                        .ok()
                        .and_then(|exe| exe.parent().map(|d| d.join("sym")))
                        .filter(|p| p.is_file())
                        .unwrap_or_else(|| std::path::PathBuf::from("sym"));
                    self.settings
                        .set_status(format!("Provisioning agent toolchain on {host}…"), false);
                    let mut cmd = std::process::Command::new(sym_bin);
                    cmd.args(["remote", "setup", "--with-agent", &host]);
                    if let Some(port) = ep.target.port {
                        cmd.args(["--port", &port.to_string()]);
                    }
                    if let Some(id_file) = ep
                        .target
                        .identity_file
                        .as_deref()
                        .filter(|p| !p.as_os_str().is_empty())
                    {
                        cmd.arg("--identity").arg(id_file);
                    }
                    if let Some(cfg_file) = ep
                        .target
                        .ssh_config
                        .as_deref()
                        .filter(|p| !p.as_os_str().is_empty())
                    {
                        cmd.arg("--ssh-config").arg(cfg_file);
                    }
                    match cmd.spawn() {
                        Ok(_) => {
                            self.settings.set_status(
                                format!("Started `sym remote setup --with-agent {host}`."),
                                false,
                            );
                        }
                        Err(err) => {
                            self.settings.set_status(
                                format!("Failed to start provisioning on {host}: {err}"),
                                true,
                            );
                        }
                    }
                } else {
                    self.settings
                        .set_status(format!("No saved server named {name}."), true);
                }
            }
            settings::SettingsAction::RefreshEndpoints => {
                self.settings.reload_endpoints();
            }
            settings::SettingsAction::ConnectAgents => {
                if self.settings.agents_connecting {
                    return;
                }
                self.settings.agents_connecting = true;
                self.settings
                    .set_status("Connecting detected agents…", false);
                self.status = "Connecting detected agents…".into();
                self.status_is_error = false;
                let home = agent_setup::home_dir();
                let task = cx
                    .background_executor()
                    .spawn(async move { agent_setup::connect_all_detected(&home) });
                cx.spawn(async move |weak, cx| {
                    let result = task.await;
                    let _ = weak.update(cx, |this, cx| {
                        let (message, is_error) = match result {
                            Ok(list) if list.is_empty() => (
                                "Installed the shared hook and skill; no supported agents were detected."
                                    .to_string(),
                                false,
                            ),
                            Ok(list) => {
                                this.agent_setup_prompt = false;
                                (format!("Connected: {}", list.join(", ")), false)
                            }
                            Err(err) => (err, true),
                        };
                        this.settings.agents_connecting = false;
                        if !is_error {
                            this.agent_setup_prompt = false;
                        }
                        this.status = message.clone();
                        this.status_is_error = is_error;
                        this.settings.set_status(message, is_error);
                        if let Some((_, entity)) = this.settings_window.as_ref() {
                            let status_note = this.settings.status_note.clone();
                            let status_is_error = this.settings.status_is_error;
                            entity.update(cx, |win, cx| {
                                win.settings.status_note = status_note;
                                win.settings.status_is_error = status_is_error;
                                win.settings.agents_connecting = false;
                                cx.notify();
                            });
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            settings::SettingsAction::Close => self.settings.close(),
        }
    }

    fn apply_profile(&mut self, profile: sym_protocol::ProfileConfig) {
        self.settings.active_profile = Some(profile.name.clone());
        if let Some(theme_name) = profile.theme.clone() {
            self.run_cmd("theme.set", &[("name", theme_name)]);
        }
        if profile.font.is_some() || profile.font_size.is_some() {
            let family = profile
                .font
                .clone()
                .unwrap_or_else(|| self.snapshot.theme.fonts.mono.clone());
            let size = profile
                .font_size
                .unwrap_or(self.snapshot.theme.fonts.mono_size);
            self.snapshot.theme.fonts.mono = family.clone();
            self.snapshot.theme.fonts.mono_size = size;
            self.last_sent_sizes.clear();
            self.sync_pane_sizes();
            self.run_cmd(
                "theme.font",
                &[("family", family), ("size", format!("{size:.1}"))],
            );
        }
        let pairs: [(&'static str, Option<String>); 14] = [
            (
                "line-height",
                profile.line_height.map(|v| format!("{v:.2}")),
            ),
            ("cursor-style", profile.cursor_style.clone()),
            ("cursor-blink", profile.cursor_blink.map(|v| v.to_string())),
            ("padding", profile.padding.map(|v| format!("{v}"))),
            ("min-contrast", profile.min_contrast.map(|v| format!("{v}"))),
            ("scrollback", profile.scrollback.map(|v| v.to_string())),
            (
                "background-opacity",
                profile.background_opacity.map(|v| format!("{v:.2}")),
            ),
            (
                "bold-is-bright",
                profile.bold_is_bright.map(|v| v.to_string()),
            ),
            ("bell-mode", profile.bell_mode.clone()),
            (
                "copy-on-select",
                profile.copy_on_select.map(|v| v.to_string()),
            ),
            (
                "option-as-alt",
                profile.option_as_alt.map(|v| v.to_string()),
            ),
            (
                "confirm-on-close",
                profile.confirm_on_close.map(|v| v.to_string()),
            ),
            ("login-shell", profile.login_shell.map(|v| v.to_string())),
            (
                "scroll-multiplier",
                profile.scroll_multiplier.map(|v| format!("{v:.2}")),
            ),
        ];
        for (key, maybe_val) in pairs {
            if let Some(val) = maybe_val {
                self.set_terminal_option(key, val);
            }
        }
        self.settings
            .set_status(format!("Applied profile “{}”", profile.name), false);
    }

    fn set_terminal_option(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        let _ = self.snapshot.theme.set_terminal_option(key, &value);
        if matches!(key, "padding" | "line-height") {
            self.last_sent_sizes.clear();
            self.sync_pane_sizes();
        }
        self.settings.set_status("Saving terminal settings…", false);
        self.settings_status_pending = true;
        self.run_cmd(
            "theme.terminal.set",
            &[("key", key.to_string()), ("value", value)],
        );
    }

    pub fn open_context_menu(&mut self, target: menus::MenuTarget, pos: Point<Pixels>) {
        self.settings.close();
        self.prompt = None;
        self.palette = None;
        let has_selection = match &target {
            menus::MenuTarget::Pane(pane_id) => self
                .selection
                .is_some_and(|sel| sel.pane_id_hash == hash_pane_id(pane_id)),
            _ => false,
        };
        self.context_menu = Some(menus::ContextMenuState::open(
            target,
            (pos.x.into(), pos.y.into()),
            &self.snapshot,
            has_selection,
        ));
    }

    fn execute_menu_action(&mut self, action: menus::MenuAction, cx: &mut Context<Self>) {
        self.context_menu = None;
        match action {
            menus::MenuAction::Command { command, args } => {
                self.run_cmd(command, &args);
            }
            menus::MenuAction::Prompt(prompt) => match prompt {
                menus::MenuPrompt::NewSpace => {
                    self.open_prompt(PromptKind::NewSpace, "New space", "");
                }
                menus::MenuPrompt::RenameSpace(space_id, current) => {
                    self.open_prompt(PromptKind::RenameSpace(space_id), "Rename space", &current);
                }
                menus::MenuPrompt::NewTabGroup(space_id, tab_id) => {
                    self.open_prompt(
                        PromptKind::NewTabGroup(space_id, tab_id),
                        "New tab group",
                        "",
                    );
                }
                menus::MenuPrompt::RenameTabGroup(group_id, current) => {
                    self.open_prompt(
                        PromptKind::RenameTabGroup(group_id),
                        "Rename tab group",
                        &current,
                    );
                }
                menus::MenuPrompt::RenameTab(tab_id, current) => {
                    self.open_prompt(PromptKind::RenameTab(tab_id), "Rename tab", &current);
                }
                menus::MenuPrompt::RenamePane(pane_id, current) => {
                    self.open_prompt(PromptKind::RenamePane(pane_id), "Rename pane", &current);
                }
            },
            menus::MenuAction::Copy => self.copy_selection(cx),
            menus::MenuAction::Paste => self.paste_clipboard(cx),
            menus::MenuAction::SwapNextPane(pane_id) => self.swap_with_next(pane_id),
        }
    }

    fn pane_mouse_config(&self, pane_id: &PaneId) -> (mouse::MouseMode, bool) {
        self.snapshot
            .find_pane(pane_id)
            .map(|(_, _, p)| (p.mouse_mode, p.mouse_sgr))
            .unwrap_or((mouse::MouseMode::None, false))
    }

    fn pane_cell_at(&self, pane_id: &PaneId, pos: Point<Pixels>) -> Option<(usize, usize)> {
        let guard = self.metrics.lock().ok()?;
        let m = guard.get(pane_id)?;
        let (col, row) = m.cell_at(pos);
        Some(mouse::to_one_based(col, row))
    }

    fn toggle_search(&mut self) {
        if let Some(pane) = self.ui_pane.clone() {
            if self.search.as_ref().is_some_and(|s| s.pane_id == pane) {
                self.search = None;
            } else {
                self.search = Some(SearchState::new(pane));
            }
        } else {
            self.search = None;
        }
    }

    fn apply_search_result(&mut self, res: SearchResult) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        if search.pane_id != res.pane
            || search.query != res.query
            || search.case_sensitive != res.case_sensitive
        {
            return;
        }
        let changed = search.hits != res.hits;
        search.rows = res.rows.max(1);
        search.hits = res.hits;
        if search.hits.is_empty() {
            search.active_index = 0;
        } else if changed || search.active_index >= search.hits.len() {
            search.active_index = search.hits.len() - 1;
        }
    }

    fn request_search(&mut self) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        search.hits.clear();
        search.active_index = 0;
        if !search.query.is_empty() {
            self.daemon.search_pane(
                search.pane_id.clone(),
                search.query.clone(),
                search.case_sensitive,
            );
        }
    }

    fn jump_to_search_hit(&mut self) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let Some(hit) = search.hits.get(search.active_index) else {
            return;
        };
        let pane_id = search.pane_id.clone();
        let rows = search.rows.max(1);
        let desired_scrolled_up = hit.lines_from_bottom.saturating_sub(rows / 2);
        let current_scrolled_up = self
            .snapshot
            .find_pane(&pane_id)
            .map(|(_, _, p)| p.scrolled_up)
            .unwrap_or(0);
        let delta = desired_scrolled_up as i64 - current_scrolled_up as i64;
        if delta != 0 {
            self.run_cmd(
                "pane.scroll",
                &[("pane", pane_id.0), ("lines", delta.to_string())],
            );
        }
    }

    fn step_search(&mut self, forward: bool) {
        let len = self.search.as_ref().map(|s| s.hits.len()).unwrap_or(0);
        if len == 0 {
            return;
        }
        if let Some(search) = self.search.as_mut() {
            search.active_index = if forward {
                (search.active_index + 1) % len
            } else {
                (search.active_index + len - 1) % len
            };
        }
        self.jump_to_search_hit();
    }

    fn search_highlight_for(&self, pane: &PaneSnapshot) -> Option<SearchHighlight> {
        let search = self.search.as_ref()?;
        if search.pane_id != pane.id || search.query.is_empty() {
            return None;
        }
        let active_hit = search.hits.get(search.active_index);
        let spans = find_visible_matches(pane, &search.query, search.case_sensitive)
            .into_iter()
            .map(|(row, c0, c1)| {
                let row_from_bottom =
                    pane.scrolled_up + pane.rows.saturating_sub(1).saturating_sub(row);
                let is_active = active_hit.is_some_and(|h| {
                    h.lines_from_bottom == row_from_bottom && h.start_col == c0 && h.end_col == c1
                });
                (row, c0, c1, is_active)
            })
            .collect::<Vec<_>>();
        if spans.is_empty() {
            None
        } else {
            Some(SearchHighlight {
                pane_id_hash: hash_pane_id(&pane.id),
                spans,
            })
        }
    }

    fn handle_search_key(&mut self, event: &KeyDownEvent) -> bool {
        if self.search.is_none() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        // Let command chords (like Cmd+F to toggle/close, Cmd+V, etc.) pass through.
        if mods.platform || mods.control {
            return false;
        }
        match key {
            "escape" => {
                self.search = None;
                true
            }
            "enter" => {
                if mods.shift {
                    self.step_search(false);
                } else {
                    self.step_search(true);
                }
                true
            }
            "backspace" => {
                if let Some(search) = self.search.as_mut() {
                    search.query.pop();
                }
                self.request_search();
                true
            }
            _ => {
                let ch = if key == "space" {
                    Some(" ")
                } else {
                    event.keystroke.key_char.as_deref()
                };
                if let Some(text) = ch
                    && !text.is_empty()
                    && text.chars().all(|c| !c.is_control())
                {
                    if let Some(search) = self.search.as_mut() {
                        search.query.push_str(text);
                    }
                    self.request_search();
                    return true;
                }
                false
            }
        }
    }

    fn render_search_bar(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(search) = self.search.as_ref() else {
            return div().into_any_element();
        };
        let p = UiPalette::from_theme(&self.snapshot.theme);
        let count_text = if search.query.is_empty() {
            String::new()
        } else if search.hits.is_empty() {
            "No matches".to_string()
        } else {
            format!("{} / {}", search.active_index + 1, search.hits.len())
        };
        let case_active = search.case_sensitive;
        let query_display = if search.query.is_empty() {
            "Find in scrollback…"
        } else {
            search.query.as_str()
        };
        let query_color = if search.query.is_empty() {
            p.muted
        } else {
            p.foreground
        };

        div()
            .id("pane-search-bar")
            .absolute()
            .top(px(40.0))
            .right(px(16.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(6.0))
            .bg(rgb(p.chrome))
            .border_1()
            .border_color(rgb(p.border))
            .rounded(px(8.0))
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(180.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .bg(rgb(p.term_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .rounded(px(5.0))
                    .text_size(px(12.0))
                    .text_color(rgb(query_color))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(shared(query_display.to_string())),
            )
            .when(!count_text.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(p.muted))
                        .child(shared(count_text)),
                )
            })
            .child(
                div()
                    .id("search-case-toggle")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(if case_active {
                        hsla_u32(p.accent, 0.25)
                    } else {
                        hsla_u32(p.hover, 0.0)
                    })
                    .border_1()
                    .border_color(if case_active {
                        rgb(p.accent)
                    } else {
                        rgb(p.border)
                    })
                    .text_size(px(11.0))
                    .text_color(rgb(if case_active { p.accent } else { p.muted }))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(s) = this.search.as_mut() {
                            s.case_sensitive = !s.case_sensitive;
                        }
                        this.request_search();
                        cx.notify();
                    }))
                    .child(shared("Aa")),
            )
            .child(
                div()
                    .id("search-prev-btn")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.step_search(false);
                        cx.notify();
                    }))
                    .child(shared("↑")),
            )
            .child(
                div()
                    .id("search-next-btn")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.step_search(true);
                        cx.notify();
                    }))
                    .child(shared("↓")),
            )
            .child(
                div()
                    .id("search-close-btn")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search = None;
                        cx.notify();
                    }))
                    .child(shared("×")),
            )
            .into_any_element()
    }

    fn observe_bells_and_notifications(&mut self) {
        let bell_mode = self.snapshot.theme.terminal.bell_mode.to_ascii_lowercase();
        let want_visual = matches!(bell_mode.as_str(), "visual" | "flash" | "both");
        let want_audio = matches!(bell_mode.as_str(), "audio" | "sound" | "both");
        let mut saw_bell = false;
        let mut notify_msgs: Vec<String> = Vec::new();
        let mut seen_panes = std::collections::HashSet::new();

        for space in &self.snapshot.spaces {
            for tab in &space.tabs {
                for pane in &tab.panes {
                    seen_panes.insert(pane.id.clone());
                    let prev_bell = self
                        .last_bell_counts
                        .insert(pane.id.clone(), pane.bell_count);
                    if let Some(prev) = prev_bell
                        && pane.bell_count > prev
                    {
                        saw_bell = true;
                    }
                    let prev_state = self.last_agent_states.insert(pane.id.clone(), pane.agent);
                    if let Some(prev) = prev_state
                        && prev != pane.agent
                        && matches!(
                            pane.agent,
                            AgentState::NeedsInput | AgentState::Done | AgentState::Failed
                        )
                    {
                        let state_label = match pane.agent {
                            AgentState::NeedsInput => "needs input",
                            AgentState::Done => "done",
                            AgentState::Failed => "failed",
                            _ => continue,
                        };
                        let detail = if pane.agent_detail.is_empty() {
                            pane.title.clone()
                        } else {
                            pane.agent_detail.clone()
                        };
                        notify_msgs.push(format!("{}: {state_label} ({detail})", space.name));
                    }
                }
            }
        }
        self.last_bell_counts.retain(|k, _| seen_panes.contains(k));
        self.last_agent_states.retain(|k, _| seen_panes.contains(k));

        if saw_bell {
            if want_visual {
                self.bell_flash_until =
                    Some(std::time::Instant::now() + Duration::from_millis(180));
            }
            if want_audio && cfg!(not(test)) {
                play_system_bell();
            }
        }
        if cfg!(not(test)) {
            for msg in notify_msgs {
                send_os_notification("Symbiote", &msg);
            }
        }
    }

    fn send_mouse_report(&mut self, pane_id: &PaneId, seq: String) {
        self.run_cmd("pane.send", &[("pane", pane_id.0.clone()), ("text", seq)]);
    }

    fn handle_pane_mouse_down(
        &mut self,
        pane_id: &PaneId,
        button: MouseButton,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        window.focus(&self.focus_handle, cx);
        self.context_menu = None;
        let (mode, sgr) = self.pane_mouse_config(pane_id);
        if mouse::is_reporting_active(mode, event.modifiers.shift) {
            if self.ui_pane.as_ref() != Some(pane_id) {
                self.select_pane(pane_id.clone());
            }
            self.selection = None;
            self.selecting_pane = None;
            if let Some(btn) = mouse::MouseButton::from_gpui(button)
                && let Some((col, row)) = self.pane_cell_at(pane_id, event.position)
                && let Some(seq) = mouse::encode_mouse(
                    mode,
                    sgr,
                    btn,
                    mouse::MouseAction::Press,
                    mouse::MouseModifiers::from_gpui(event.modifiers),
                    col,
                    row,
                )
            {
                self.send_mouse_report(pane_id, seq);
                self.mouse_reported_down = Some((pane_id.clone(), btn));
                self.last_mouse_cell = Some((pane_id.clone(), mouse::MouseAction::Press, col, row));
            }
            return true;
        }

        match button {
            MouseButton::Left => {
                self.select_pane(pane_id.clone());
                let open_mod = if cfg!(target_os = "macos") {
                    event.modifiers.platform
                } else {
                    event.modifiers.control
                };
                if let Ok(guard) = self.metrics.lock()
                    && let Some(m) = guard.get(pane_id)
                {
                    let cell = m.cell_at(event.position);
                    if open_mod
                        && let Some((_, _, pane)) = self.snapshot.find_pane(pane_id)
                        && let Some(target) = link_at(pane, cell.0, cell.1)
                    {
                        let opener = if cfg!(target_os = "macos") {
                            "open"
                        } else {
                            "xdg-open"
                        };
                        let _ = std::process::Command::new(opener).arg(target).spawn();
                        return true;
                    }
                    let pane_hash = hash_pane_id(pane_id);
                    if event.click_count >= 3
                        && let Some((_, _, pane)) = self.snapshot.find_pane(pane_id)
                    {
                        let (anchor, focus) = line_bounds_at(pane, cell.1);
                        self.selection = Some(Selection {
                            pane_id_hash: pane_hash,
                            anchor,
                            focus,
                        });
                        self.selecting_pane = None;
                    } else if event.click_count == 2
                        && let Some((_, _, pane)) = self.snapshot.find_pane(pane_id)
                    {
                        let (anchor, focus) = word_bounds_at(pane, cell.0, cell.1);
                        self.selection = Some(Selection {
                            pane_id_hash: pane_hash,
                            anchor,
                            focus,
                        });
                        self.selecting_pane = None;
                    } else {
                        self.selection = Some(Selection {
                            pane_id_hash: pane_hash,
                            anchor: cell,
                            focus: cell,
                        });
                        self.selecting_pane = Some(pane_id.clone());
                    }
                }
                true
            }
            MouseButton::Right => {
                if self.ui_pane.as_ref() != Some(pane_id) {
                    self.select_pane(pane_id.clone());
                }
                self.open_context_menu(menus::MenuTarget::Pane(pane_id.clone()), event.position);
                true
            }
            _ => false,
        }
    }

    fn handle_pane_mouse_up(
        &mut self,
        pane_id: &PaneId,
        button: MouseButton,
        event: &MouseUpEvent,
    ) -> bool {
        let Some(btn) = mouse::MouseButton::from_gpui(button) else {
            return false;
        };
        let Some((down_pid, down_btn)) = self.mouse_reported_down.clone() else {
            return false;
        };
        if &down_pid != pane_id || down_btn != btn {
            return false;
        }
        self.mouse_reported_down = None;
        self.last_mouse_cell = None;
        let (mode, sgr) = self.pane_mouse_config(pane_id);
        if mode != mouse::MouseMode::None
            && let Some((col, row)) = self.pane_cell_at(pane_id, event.position)
            && let Some(seq) = mouse::encode_mouse(
                mode,
                sgr,
                btn,
                mouse::MouseAction::Release,
                mouse::MouseModifiers::from_gpui(event.modifiers),
                col,
                row,
            )
        {
            self.send_mouse_report(pane_id, seq);
        }
        true
    }

    fn handle_pane_mouse_move(&mut self, pane_id: &PaneId, event: &MouseMoveEvent) -> bool {
        if self.selecting_pane.as_ref() == Some(pane_id) {
            if let Ok(guard) = self.metrics.lock()
                && let Some(m) = guard.get(pane_id)
            {
                let cell = m.cell_at(event.position);
                if let Some(sel) = self.selection.as_mut() {
                    sel.focus = cell;
                }
                return true;
            }
            return false;
        }

        let (mode, sgr) = self.pane_mouse_config(pane_id);
        if !mouse::is_reporting_active(mode, event.modifiers.shift) {
            return false;
        }
        let (btn, action) = if let Some((down_pid, btn)) = self.mouse_reported_down.as_ref()
            && down_pid == pane_id
        {
            (*btn, mouse::MouseAction::Drag)
        } else if mode == mouse::MouseMode::Motion && event.pressed_button.is_none() {
            (mouse::MouseButton::Left, mouse::MouseAction::Move)
        } else {
            return false;
        };

        let Some((col, row)) = self.pane_cell_at(pane_id, event.position) else {
            return false;
        };
        if self.last_mouse_cell.as_ref() == Some(&(pane_id.clone(), action, col, row)) {
            return false;
        }
        if let Some(seq) = mouse::encode_mouse(
            mode,
            sgr,
            btn,
            action,
            mouse::MouseModifiers::from_gpui(event.modifiers),
            col,
            row,
        ) {
            self.last_mouse_cell = Some((pane_id.clone(), action, col, row));
            self.send_mouse_report(pane_id, seq);
            return true;
        }
        false
    }

    fn handle_pane_scroll(&mut self, pane_id: &PaneId, event: &ScrollEvent, dy: f32) -> bool {
        let (mode, sgr) = self.pane_mouse_config(pane_id);
        if mouse::is_reporting_active(mode, event.modifiers.shift) {
            let (col, row) = self.pane_cell_at(pane_id, event.position).unwrap_or((1, 1));
            let seqs = mouse::encode_wheel_delta(
                mode,
                sgr,
                mouse::MouseModifiers::from_gpui(event.modifiers),
                col,
                row,
                dy,
            );
            if !seqs.is_empty() {
                self.send_mouse_report(pane_id, seqs.concat());
                return true;
            }
            return false;
        }
        let mult = self
            .snapshot
            .theme
            .terminal
            .scroll_multiplier
            .clamp(0.25, 5.0);
        let acc = self.scroll_accum.entry(pane_id.clone()).or_insert(0.0);
        if (*acc > 0.0 && dy < 0.0) || (*acc < 0.0 && dy > 0.0) {
            *acc = 0.0;
        }
        *acc += dy * mult;
        let lines = (*acc / 14.0).trunc() as i64;
        if lines != 0 {
            *acc -= (lines as f32) * 14.0;
            let can_scroll = self.snapshot.find_pane(pane_id).is_none_or(|(_, _, p)| {
                if lines > 0 {
                    p.scrollback > p.scrolled_up
                } else {
                    p.scrolled_up > 0
                }
            });
            if can_scroll {
                self.run_cmd(
                    "pane.scroll",
                    &[("pane", pane_id.0.clone()), ("lines", lines.to_string())],
                );
                return true;
            }
            *acc = 0.0;
        }
        false
    }

    fn select_tab_index(&mut self, index: usize) {
        if let Some(space) = self.active_space()
            && let Some(tab) = space.tabs.get(index)
        {
            let sid = space.id.clone();
            let tid = tab.id.clone();
            self.select_tab(sid, tid);
        }
    }

    fn select_space_index(&mut self, index: usize) {
        if let Some(space) = self.snapshot.spaces.get(index) {
            let sid = space.id.clone();
            self.select_space(sid);
        }
    }

    fn palette_entries(&self, query: &str) -> Vec<PaletteEntry> {
        let mut all = vec![
            PaletteEntry {
                label: "New Tab".into(),
                category: "Command",
                shortcut: "⌘T",
                action: PaletteAction::NewTab,
            },
            PaletteEntry {
                label: "New Space".into(),
                category: "Command",
                shortcut: "⌘⇧N",
                action: PaletteAction::NewSpace,
            },
            PaletteEntry {
                label: "New Tab Group".into(),
                category: "Command",
                shortcut: "⌘⇧G",
                action: PaletteAction::NewTabGroup,
            },
            PaletteEntry {
                label: "Split Right".into(),
                category: "Command",
                shortcut: "⌘D",
                action: PaletteAction::SplitRight,
            },
            PaletteEntry {
                label: "Split Down".into(),
                category: "Command",
                shortcut: "⌘⇧D",
                action: PaletteAction::SplitDown,
            },
            PaletteEntry {
                label: "Toggle Zoom".into(),
                category: "Command",
                shortcut: "⌘Z",
                action: PaletteAction::ToggleZoom,
            },
            PaletteEntry {
                label: "Toggle Sidebar".into(),
                category: "Command",
                shortcut: "⌘\\",
                action: PaletteAction::ToggleSidebar,
            },
            PaletteEntry {
                label: "Focus Next Pane".into(),
                category: "Command",
                shortcut: "⌘]",
                action: PaletteAction::FocusNextPane,
            },
            PaletteEntry {
                label: "Focus Previous Pane".into(),
                category: "Command",
                shortcut: "⌘[",
                action: PaletteAction::FocusPrevPane,
            },
            PaletteEntry {
                label: "Close Pane".into(),
                category: "Command",
                shortcut: "⌘W",
                action: PaletteAction::ClosePane,
            },
            PaletteEntry {
                label: "Refresh Workspace".into(),
                category: "Command",
                shortcut: "⌘R",
                action: PaletteAction::Refresh,
            },
            PaletteEntry {
                label: "Settings…".into(),
                category: "Command",
                shortcut: "⌘,",
                action: PaletteAction::OpenSettings,
            },
            PaletteEntry {
                label: "Add Remote Box…".into(),
                category: "Remote",
                shortcut: "",
                action: PaletteAction::AddRemoteBox,
            },
        ];

        for (idx, space) in self.snapshot.spaces.iter().enumerate() {
            let slot = if idx < 9 {
                match idx {
                    0 => "⌘⌃1",
                    1 => "⌘⌃2",
                    2 => "⌘⌃3",
                    3 => "⌘⌃4",
                    4 => "⌘⌃5",
                    5 => "⌘⌃6",
                    6 => "⌘⌃7",
                    7 => "⌘⌃8",
                    _ => "⌘⌃9",
                }
            } else {
                ""
            };
            all.push(PaletteEntry {
                label: format!("Space: {}", space.name),
                category: "Space",
                shortcut: slot,
                action: PaletteAction::SelectSpace(space.id.clone()),
            });
            for (tidx, tab) in space.tabs.iter().enumerate() {
                let tslot = if Some(&space.id) == self.ui_space.as_ref() && tidx < 9 {
                    match tidx {
                        0 => "⌘1",
                        1 => "⌘2",
                        2 => "⌘3",
                        3 => "⌘4",
                        4 => "⌘5",
                        5 => "⌘6",
                        6 => "⌘7",
                        7 => "⌘8",
                        _ => "⌘9",
                    }
                } else {
                    ""
                };
                all.push(PaletteEntry {
                    label: format!("{} / {}", space.name, tab.title),
                    category: "Tab",
                    shortcut: tslot,
                    action: PaletteAction::SelectTab(space.id.clone(), tab.id.clone()),
                });
                for pane in &tab.panes {
                    all.push(PaletteEntry {
                        label: format!("{} / {} · {}", space.name, tab.title, pane.title),
                        category: "Pane",
                        shortcut: "",
                        action: PaletteAction::FocusPane(pane.id.clone()),
                    });
                }
            }
        }

        for name in &self.themes {
            all.push(PaletteEntry {
                label: format!("Theme: {name}"),
                category: "Theme",
                shortcut: "",
                action: PaletteAction::SetTheme(name.clone()),
            });
        }

        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|entry| {
                entry.label.to_lowercase().contains(&needle)
                    || entry.category.to_lowercase().contains(&needle)
            })
            .collect()
    }

    fn execute_palette_action(&mut self, action: PaletteAction) {
        self.palette = None;
        match action {
            PaletteAction::NewTab => {
                let space = self
                    .active_space()
                    .map(|s| s.id.0.clone())
                    .unwrap_or_default();
                self.run_cmd("tab.new", &[("space", space)]);
            }
            PaletteAction::NewSpace => self.open_prompt(PromptKind::NewSpace, "New space", ""),
            PaletteAction::NewTabGroup => {
                if let Some(space) = self.active_space() {
                    let sid = space.id.clone();
                    let tid = self.active_tab().map(|t| t.id.clone());
                    self.open_prompt(PromptKind::NewTabGroup(sid, tid), "New tab group", "");
                }
            }
            PaletteAction::SplitRight => self.split_pane(None, "right"),
            PaletteAction::SplitDown => self.split_pane(None, "down"),
            PaletteAction::ToggleZoom => self.toggle_zoom(None),
            PaletteAction::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            PaletteAction::FocusNextPane => self.cycle_pane(true),
            PaletteAction::FocusPrevPane => self.cycle_pane(false),
            PaletteAction::ClosePane => self.close_pane(None),
            PaletteAction::Refresh => self.daemon.refresh_now(),
            PaletteAction::SelectSpace(space) => self.select_space(space),
            PaletteAction::SelectTab(space, tab) => self.select_tab(space, tab),
            PaletteAction::FocusPane(pane) => self.select_pane(pane),
            PaletteAction::OpenSettings => {
                self.open_settings(settings::SettingsTab::Appearance);
            }
            PaletteAction::AddRemoteBox => {
                self.open_remote_box_dialog();
            }
            PaletteAction::SetTheme(name) => self.run_cmd("theme.set", &[("name", name)]),
        }
    }

    fn handle_palette_key(&mut self, event: &KeyDownEvent) -> bool {
        let Some(palette) = self.palette.as_ref() else {
            return false;
        };
        let query = palette.query.clone();
        let cursor = palette.cursor;
        let entries = self.palette_entries(&query);
        let max_idx = entries.len().saturating_sub(1);

        match event.keystroke.key.as_str() {
            "escape" => {
                self.palette = None;
            }
            "up" => {
                if let Some(p) = self.palette.as_mut() {
                    p.cursor = cursor.saturating_sub(1);
                }
            }
            "down" => {
                if let Some(p) = self.palette.as_mut() {
                    p.cursor = (cursor + 1).min(max_idx);
                }
            }
            "enter" => {
                if let Some(entry) = entries.get(cursor.min(max_idx)) {
                    let act = entry.action.clone();
                    self.execute_palette_action(act);
                } else {
                    self.palette = None;
                }
            }
            "backspace" => {
                if let Some(p) = self.palette.as_mut() {
                    p.query.pop();
                    p.cursor = 0;
                }
            }
            _ => {
                if !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                    && let Some(ch) = event.keystroke.key_char.as_deref()
                    && let Some(p) = self.palette.as_mut()
                {
                    p.query.push_str(ch);
                    p.cursor = 0;
                }
            }
        }
        true
    }

    fn submit_prompt(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let value = prompt.value.trim().to_string();
        if value.is_empty() {
            return;
        }
        match prompt.kind {
            PromptKind::NewSpace => self.run_cmd("space.new", &[("name", value)]),
            PromptKind::RenameSpace(space) => {
                self.run_cmd("space.rename", &[("space", space.0), ("name", value)]);
            }
            PromptKind::NewTabGroup(space, tab) => {
                let mut args = vec![("name", value), ("space", space.0), ("color", prompt.color)];
                if let Some(t) = tab {
                    args.push(("tab", t.0));
                }
                self.run_cmd("tab_group.new", &args);
            }
            PromptKind::RenameTabGroup(group) => {
                self.run_cmd("tab_group.rename", &[("group", group.0), ("name", value)]);
            }
            PromptKind::RenameTab(tab) => {
                self.run_cmd("tab.rename", &[("tab", tab.0), ("title", value)]);
            }
            PromptKind::RenamePane(pane) => {
                self.run_cmd("pane.rename", &[("pane", pane.0), ("title", value)]);
            }
        }
    }

    fn submit_remote_box_dialog(&mut self) {
        let Some(mut dialog) = self.remote_box_dialog.take() else {
            return;
        };
        let name = dialog.name.trim().to_string();
        let host = dialog.host.trim().to_string();
        let port = dialog.port.trim().to_string();
        if name.is_empty() || host.is_empty() {
            dialog.error = Some("Name and SSH host are required.".to_string());
            dialog.focused = if name.is_empty() {
                RemoteBoxField::Name
            } else {
                RemoteBoxField::Host
            };
            self.remote_box_dialog = Some(dialog);
            return;
        }
        let port_val = if port.is_empty() {
            "22".to_string()
        } else if port.parse::<u16>().is_ok() {
            port
        } else {
            dialog.error = Some("Port must be between 1 and 65535.".to_string());
            dialog.focused = RemoteBoxField::Port;
            self.remote_box_dialog = Some(dialog);
            return;
        };
        let mut args = vec![
            ("name", name),
            ("host", host),
            ("port", port_val),
            (
                "auto_reconnect",
                if dialog.auto_reconnect {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
        ];
        match dialog.auth {
            RemoteBoxAuthMode::Key => {
                let key = dialog.identity_file.trim().to_string();
                if !key.is_empty() {
                    args.push(("identity_file", key));
                }
                let config = dialog.ssh_config.trim().to_string();
                if !config.is_empty() {
                    args.push(("ssh_config", config));
                }
            }
            RemoteBoxAuthMode::Password => {
                if !dialog.password.is_empty() {
                    args.push(("password", dialog.password));
                }
            }
        }
        self.run_cmd("box.add", &args);
    }

    fn handle_remote_box_key(&mut self, event: &KeyDownEvent) -> bool {
        let Some(dialog) = self.remote_box_dialog.as_mut() else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.remote_box_dialog = None,
            "tab" => dialog.next_field(!event.keystroke.modifiers.shift),
            "enter" => self.submit_remote_box_dialog(),
            "backspace" => {
                dialog.error = None;
                dialog.active_value_mut().pop();
            }
            _ => {
                if !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                    && let Some(ch) = event.keystroke.key_char.as_deref()
                {
                    dialog.push_str(ch);
                }
            }
        }
        true
    }

    fn handle_prompt_key(&mut self, event: &KeyDownEvent) -> bool {
        let Some(prompt) = self.prompt.as_mut() else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.prompt = None,
            "enter" => self.submit_prompt(),
            "backspace" => {
                prompt.value.pop();
            }
            _ => {
                if !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                    && let Some(ch) = event.keystroke.key_char.as_deref()
                {
                    prompt.value.push_str(ch);
                }
            }
        }
        true
    }
}

fn agent_brand_icon(pane: &PaneSnapshot) -> Option<&'static [u8]> {
    let haystack = format!(
        "{} {}",
        pane.title.to_ascii_lowercase(),
        pane.agent_detail.to_ascii_lowercase()
    );
    if haystack.contains("claude") {
        Some(AGENT_CLAUDE)
    } else if haystack.contains("antigravity") || haystack.contains("agy") {
        Some(AGENT_ANTIGRAVITY)
    } else if haystack.contains("opencode") {
        Some(AGENT_OPENCODE)
    } else if haystack.contains("codex") {
        Some(AGENT_CODEX)
    } else if haystack.contains("gemini") {
        Some(AGENT_GEMINI)
    } else {
        None
    }
}

fn agent_icon_bytes(pane: &PaneSnapshot) -> Option<&'static [u8]> {
    if let Some(brand) = agent_brand_icon(pane) {
        return Some(brand);
    }
    match pane.agent {
        AgentState::Working => Some(AGENT_WORKING),
        AgentState::NeedsInput => Some(AGENT_NEEDS_INPUT),
        AgentState::Done => Some(AGENT_DONE),
        AgentState::Failed => Some(AGENT_FAILED),
        AgentState::Idle => None,
    }
}

fn agent_color(pane: &PaneSnapshot, theme: &Theme) -> u32 {
    let muted = hex_u32(&theme.chrome.muted, 0x7d86a8);
    let accent = hex_u32(&theme.chrome.accent, 0x7aa2f7);
    let attention = hex_u32(&theme.chrome.attention, 0xf7768e);
    match pane.agent {
        AgentState::Working => accent,
        AgentState::NeedsInput | AgentState::Failed => attention,
        AgentState::Done => rgb_u32(theme.palette.get(2)),
        AgentState::Idle => muted,
    }
}

/// The colour of a working pane's border glow, keyed to the agent running in
/// it so different agents read apart at a glance.
#[cfg_attr(not(test), allow(dead_code))]
fn agent_accent_color(pane: &PaneSnapshot, theme: &Theme) -> u32 {
    let haystack = format!(
        "{} {} {}",
        pane.title.to_ascii_lowercase(),
        pane.agent_detail.to_ascii_lowercase(),
        pane.agent_session
            .as_ref()
            .and_then(|s| s.title.as_deref())
            .unwrap_or_default()
            .to_ascii_lowercase()
    );
    let kind = pane.agent_session.as_ref().map(|s| s.agent);

    if kind == Some(AgentKind::ClaudeCode) || haystack.contains("claude") {
        0xe0855f // Anthropic clay
    } else if kind == Some(AgentKind::OpenCode) || haystack.contains("opencode") {
        0x64a9ff // OpenCode blue
    } else if kind == Some(AgentKind::Antigravity)
        || haystack.contains("antigravity")
        || haystack.contains("agy")
    {
        0xf2b64d // Antigravity amber
    } else if haystack.contains("codex") {
        0x7bd6a6 // Codex mint
    } else if haystack.contains("gemini") {
        0xa78bfa // Gemini violet
    } else if haystack.contains("cursor") {
        0xb9c7e6 // Cursor silver
    } else {
        hex_u32(&theme.chrome.accent, 0x6fe3b2)
    }
}

/// How far the border overlay reaches past the card so the outer glow is not
/// clipped by the card's own bounds.
#[allow(dead_code)]
const WORKING_BORDER_PAD: f32 = 9.0;

/// Discrete frames in one full orbit around the border.
const WORKING_BORDER_STEPS: u16 = 300;
/// Seconds for the comet to travel once around the border.
const WORKING_BORDER_ORBIT_SECS: f64 = 2.4;

/// A thin, glowing line that encircles a working pane's whole border, with a
/// brighter comet travelling around it.
///
/// The glow is drawn in an overlay canvas instead of changing the element's
/// fill or shadow, so only the border animates.
#[allow(dead_code)]
fn working_neon_border<T: gpui_kit::Styled + gpui_kit::ParentElement>(
    el: T,
    phase: u16,
    color: u32,
    radius: f32,
) -> T {
    el.relative()
        .child(working_border_overlay(phase, color, radius))
}

#[allow(dead_code)]
fn working_border_overlay(phase: u16, color: u32, radius: f32) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| paint_working_border(bounds, phase, color, radius, window),
    )
    .absolute()
    .inset(px(-WORKING_BORDER_PAD))
}

/// Point at `distance` along a rounded rectangle perimeter, measured clockwise
/// from just after the top-left corner.
#[allow(dead_code)]
fn rounded_rect_perimeter_point(w: f32, h: f32, r: f32, distance: f32) -> (f32, f32) {
    let top = (w - 2.0 * r).max(0.0);
    let side = (h - 2.0 * r).max(0.0);
    let arc = std::f32::consts::FRAC_PI_2 * r;
    let perimeter = 2.0 * top + 2.0 * side + 4.0 * arc;
    if perimeter <= 0.0 {
        return (0.0, 0.0);
    }
    let mut d = distance.rem_euclid(perimeter);

    if d <= top {
        return (r + d, 0.0);
    }
    d -= top;

    let arc_point = |cx: f32, cy: f32, start: f32, traveled: f32| {
        let angle = start + traveled / r;
        (cx + r * angle.cos(), cy + r * angle.sin())
    };

    if r > 0.0 && d <= arc {
        return arc_point(w - r, r, -std::f32::consts::FRAC_PI_2, d);
    }
    d -= arc;

    if d <= side {
        return (w, r + d);
    }
    d -= side;

    if r > 0.0 && d <= arc {
        return arc_point(w - r, h - r, 0.0, d);
    }
    d -= arc;

    if d <= top {
        return (w - r - d, h);
    }
    d -= top;

    if r > 0.0 && d <= arc {
        return arc_point(r, h - r, std::f32::consts::FRAC_PI_2, d);
    }
    d -= arc;

    if d <= side {
        return (0.0, h - r - d);
    }
    d -= side;

    if r > 0.0 {
        let (x, y) = arc_point(r, r, std::f32::consts::PI, d);
        return (x, y);
    }
    (0.0, 0.0)
}

/// Build a closed rounded-rectangle outline. Four lines and four arcs keep the
/// path cheap: a handful of curves per frame instead of hundreds of samples.
#[allow(dead_code)]
fn rounded_rect_outline(
    left: f32,
    top: f32,
    w: f32,
    h: f32,
    r: f32,
    stroke: f32,
) -> Option<gpui_kit::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let corner = point(px(r), px(r));
    let mut builder = gpui_kit::PathBuilder::stroke(px(stroke));
    builder.move_to(point(px(left + r), px(top)));
    builder.line_to(point(px(left + w - r), px(top)));
    if r > 0.0 {
        builder.arc_to(
            corner,
            px(0.0),
            false,
            true,
            point(px(left + w), px(top + r)),
        );
        builder.line_to(point(px(left + w), px(top + h - r)));
        builder.arc_to(
            corner,
            px(0.0),
            false,
            true,
            point(px(left + w - r), px(top + h)),
        );
        builder.line_to(point(px(left + r), px(top + h)));
        builder.arc_to(
            corner,
            px(0.0),
            false,
            true,
            point(px(left), px(top + h - r)),
        );
        builder.line_to(point(px(left), px(top + r)));
        builder.arc_to(corner, px(0.0), false, true, point(px(left + r), px(top)));
    } else {
        builder.line_to(point(px(left + w), px(top)));
        builder.line_to(point(px(left + w), px(top + h)));
        builder.line_to(point(px(left), px(top + h)));
    }
    builder.close();
    builder.build().ok()
}

#[allow(dead_code)]
fn paint_working_border(
    bounds: Bounds<Pixels>,
    phase: u16,
    color: u32,
    radius: f32,
    window: &mut Window,
) {
    let canvas_w: f32 = bounds.size.width.into();
    let canvas_h: f32 = bounds.size.height.into();
    let w = canvas_w - WORKING_BORDER_PAD * 2.0;
    let h = canvas_h - WORKING_BORDER_PAD * 2.0;
    if w <= 6.0 || h <= 6.0 {
        return;
    }
    let origin_x: f32 = bounds.origin.x.into();
    let origin_y: f32 = bounds.origin.y.into();
    let left = origin_x + WORKING_BORDER_PAD;
    let top = origin_y + WORKING_BORDER_PAD;

    let r = radius.clamp(0.0, w.min(h) / 2.0);
    let perimeter =
        2.0 * (w - 2.0 * r).max(0.0) + 2.0 * (h - 2.0 * r).max(0.0) + std::f32::consts::TAU * r;
    if perimeter <= 0.0 {
        return;
    }

    // The whole border is a lit hairline. A slow breath keeps it alive without
    // touching the card's fill or shadow.
    let cycle = (phase % WORKING_BORDER_STEPS) as f32 / WORKING_BORDER_STEPS as f32;
    let breath = (cycle * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    let base_alpha = 0.16 + 0.10 * breath;

    // Subtle hairline with a whisper-soft halo so working state stays calm.
    for (stroke, alpha) in [(2.5, 0.025), (1.0, base_alpha)] {
        if let Some(path) = rounded_rect_outline(left, top, w, h, r, stroke) {
            window.paint_path(path, hsla_u32(color, alpha));
        }
    }

    // A comet with a fading tail travels clockwise around the full perimeter.
    let head = cycle * perimeter;
    let tail = (perimeter * 0.24).clamp(48.0, 320.0);
    let chunks = 14usize;
    for i in 0..chunks {
        let u0 = i as f32 / chunks as f32;
        let u1 = (i + 1) as f32 / chunks as f32;
        let d0 = head - tail * (1.0 - u0);
        let d1 = head - tail * (1.0 - u1);
        let u = (u0 + u1) * 0.5;
        let eased = u * u;
        let alpha = 0.04 + 0.52 * eased;
        let stroke = 0.5 + 0.6 * u;
        let tint = mix_u32(color, 0xffffff, 0.10 + 0.62 * u);
        let sub = (((d1 - d0).abs() / 2.5).ceil() as usize).clamp(2, 12);
        let mut builder = gpui_kit::PathBuilder::stroke(px(stroke));
        for s in 0..=sub {
            let d = d0 + (d1 - d0) * s as f32 / sub as f32;
            let (x, y) = rounded_rect_perimeter_point(w, h, r, d);
            let p = point(px(left + x), px(top + y));
            if s == 0 {
                builder.move_to(p);
            } else {
                builder.line_to(p);
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, hsla_u32(tint, alpha));
        }
    }
}

/// OpenCode-style braille spinner used on tabs with a working agent.
const WORKING_SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn working_spinner(phase: u16) -> &'static str {
    WORKING_SPINNER[(phase as usize / 10) % WORKING_SPINNER.len()]
}

/// A compact, self-contained working indicator for a pane's top bar.
///
/// Keeping it inside the header avoids a second full-width line under the
/// header and keeps the only horizontal rule the header's own hairline.
fn render_working_progress_indicator(phase: u16, color: u32) -> Div {
    const WIDTH: f32 = 44.0;
    const SEGMENT: f32 = 12.0;
    let travel = WIDTH - SEGMENT;
    let step = (phase / 12) % 24;
    let fraction = if step <= 12 {
        step as f32 / 12.0
    } else {
        (24 - step) as f32 / 12.0
    };
    div()
        .w(px(WIDTH))
        .h(px(3.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(hsla_u32(color, 0.18))
        .overflow_hidden()
        .relative()
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(travel * fraction))
                .w(px(SEGMENT))
                .h_full()
                .rounded_full()
                .bg(rgb(color)),
        )
}

impl Shell {
    fn wire_drag_bar(&self, el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, _| {
                if !window.default_prevented() {
                    this.window_drag_pending = true;
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, _| {
                this.window_drag_pending = false;
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
            if event.pressed_button != Some(MouseButton::Left) {
                this.window_drag_pending = false;
                return;
            }
            if this.window_drag_pending {
                this.window_drag_pending = false;
                window.start_window_move();
            }
        }))
        .on_click(|event: &ClickEvent, window, _| {
            if event.click_count() == 2 && !window.default_prevented() {
                if cfg!(target_os = "macos") {
                    window.titlebar_double_click();
                } else {
                    window.zoom_window();
                }
            }
        })
    }

    fn render_tabs_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);
        let attention_count = self.snapshot.needing_input();

        let mut tabs_row = div()
            .id("tabs-scroll-row")
            .flex()
            .flex_row()
            .flex_1()
            .items_center()
            .gap(px(8.0))
            .min_w_0()
            .overflow_x_scroll()
            .when(!self.sidebar_open, |row| {
                let mac_inset = cfg!(target_os = "macos") && !window.is_fullscreen();
                row.pl(px(if mac_inset { 78.0 } else { 4.0 })).child(
                    div()
                        .id("toggle-sidebar-top")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_open = true;
                            cx.notify();
                        }))
                        .child(icon(SIDEBAR, 15.0, p.muted))
                        .test_observed(),
                )
            });

        if let Some(space) = self.active_space() {
            for (group_idx, group) in space.groups.iter().enumerate() {
                let g_color = group_color_u32(theme, &group.color);

                let gid_toggle = group.id.clone();
                let gid_ren = group.id.clone();
                let g_title_init = group.title.clone();
                let gid_ctx = group.id.clone();
                let gid_drop = group.id.clone();
                let sid_drop = space.id.clone();

                let member_tabs: Vec<(usize, &TabSnapshot)> = space
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.group.as_ref() == Some(&group.id))
                    .collect();
                let member_count = member_tabs.len();

                let gid_over = group.id.clone();
                let gid_drop_grp = group.id.clone();
                let drag_group = DraggedGroup {
                    group_id: group.id.clone(),
                    src_index: group_idx,
                    title: group.title.clone(),
                    color: g_color,
                };
                let chevron_icon = if group.collapsed {
                    icons::CHEVRON_RIGHT
                } else {
                    icons::CHEVRON_DOWN
                };
                let r = ((g_color >> 16) & 0xff) as f32;
                let g = ((g_color >> 8) & 0xff) as f32;
                let b = (g_color & 0xff) as f32;
                let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
                let pill_fg = if luma > 0.58 { 0x0b0e14 } else { 0xffffff };

                let mut pill = div()
                    .id(SharedString::from(format!("grp-col-{}", group.id.0)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(30.0))
                    .px(px(6.0))
                    .gap(px(6.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_drag(drag_group, move |drag, _, _, cx| {
                        cx.new(|_| DragBadge {
                            label: drag.title.clone(),
                            bg: drag.color,
                            border: p.accent,
                            fg: pill_fg,
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_context_menu(
                                menus::MenuTarget::TabGroup(gid_ctx.clone()),
                                event.position,
                            );
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            this.open_prompt(
                                PromptKind::RenameTabGroup(gid_ren.clone()),
                                "Rename tab group",
                                &g_title_init,
                            );
                        } else {
                            this.run_cmd(
                                "tab_group.collapse",
                                &[
                                    ("group", gid_toggle.0.clone()),
                                    ("collapsed", "toggle".to_string()),
                                ],
                            );
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(g_color)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(p.muted))
                            .whitespace_nowrap()
                            .child(shared(group.title.clone())),
                    );

                if group.collapsed && member_count > 0 {
                    pill = pill.child(
                        div()
                            .px(px(5.0))
                            .py(px(0.5))
                            .rounded(px(4.0))
                            .bg(hsla_u32(g_color, 0.18))
                            .text_size(px(10.5))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(g_color))
                            .child(shared(member_count.to_string())),
                    );
                }

                pill = pill.child(icon(chevron_icon, 11.0, p.dim));

                let pill = pill.test_observed();

                let mut group_row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(pill);

                let visible_members: Vec<(usize, &TabSnapshot)> = member_tabs
                    .into_iter()
                    .filter(|(_, tab)| !group.collapsed || self.ui_tab.as_ref() == Some(&tab.id))
                    .collect();

                for (tab_idx, tab) in visible_members.iter() {
                    group_row = group_row.child(self.render_tab_chip(
                        space,
                        *tab_idx,
                        tab,
                        Some(g_color),
                        cx,
                    ));
                }

                let grp_container = div()
                    .id(SharedString::from(format!("grp-pill-{}", group.id.0)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink_0()
                    .h(px(34.0))
                    .px(px(2.0))
                    .gap(px(4.0))
                    .drag_over::<DraggedTab>(move |style, _, _, _| {
                        style.bg(hsla_u32(g_color, 0.25))
                    })
                    .on_drop::<DraggedTab>(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                        this.run_cmd(
                            "tab_group.add",
                            &[
                                ("group", gid_drop.0.clone()),
                                ("tab", drag.tab_id.0.clone()),
                            ],
                        );
                        if drag.space_id != sid_drop {
                            this.run_cmd(
                                "tab.move",
                                &[
                                    ("tab", drag.tab_id.0.clone()),
                                    ("space", sid_drop.0.clone()),
                                    ("index", "-1".to_string()),
                                ],
                            );
                        }
                        cx.notify();
                    }))
                    .drag_over::<DraggedGroup>(move |style, drag, _, _| {
                        if drag.group_id == gid_over {
                            style
                        } else if group_idx > drag.src_index {
                            style.border_r_2().border_color(rgb(p.accent))
                        } else {
                            style.border_l_2().border_color(rgb(p.accent))
                        }
                    })
                    .on_drop::<DraggedGroup>(cx.listener(
                        move |this, drag: &DraggedGroup, _, cx| {
                            if drag.group_id != gid_drop_grp {
                                this.run_cmd(
                                    "tab_group.move",
                                    &[
                                        ("group", drag.group_id.0.clone()),
                                        ("index", group_idx.to_string()),
                                    ],
                                );
                                cx.notify();
                            }
                        },
                    ))
                    .child(group_row)
                    .test_observed();

                tabs_row = tabs_row.child(grp_container);
            }

            let ungrouped: Vec<(usize, &TabSnapshot)> = space
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.group.is_none())
                .collect();

            if !ungrouped.is_empty() {
                let mut ungrouped_track = div()
                    .id("tabs-ungrouped-track")
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink_0()
                    .h(px(34.0))
                    .px(px(2.0))
                    .gap(px(4.0));

                for (tab_idx, tab) in ungrouped.iter() {
                    ungrouped_track =
                        ungrouped_track.child(self.render_tab_chip(space, *tab_idx, tab, None, cx));
                }
                tabs_row = tabs_row.child(ungrouped_track);
            }
        }

        let active_space_id = self.active_space().map(|s| s.id.clone());
        let active_tab_id = self.active_tab().map(|t| t.id.clone());
        let space_for_tab = active_space_id.clone();
        let space_for_group = active_space_id;
        let tab_for_group = active_tab_id;

        tabs_row = tabs_row
            .child(
                accessible_toolbar_button(
                    div()
                        .id("add-tab-btn")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .cursor_pointer(),
                    &self.toolbar_focus.add_tab,
                    "Create new tab",
                    format!(
                        "Create a new tab ({})",
                        platform_shortcut_label("⌘T", "Ctrl+Shift+T")
                    ),
                    &p,
                )
                .hover(|s| s.bg(rgb(p.hover)))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let space_arg = space_for_tab
                        .as_ref()
                        .map(|id| id.0.clone())
                        .unwrap_or_default();
                    this.run_cmd("tab.new", &[("space", space_arg)]);
                    cx.notify();
                }))
                .child(icon(PLUS, 14.0, p.dim))
                .test_observed(),
            )
            .child(
                div()
                    .id("add-group-btn")
                    .w(px(26.0))
                    .h(px(26.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(sid) = space_for_group.clone() {
                            this.open_prompt(
                                PromptKind::NewTabGroup(sid, tab_for_group.clone()),
                                "New tab group",
                                "",
                            );
                            cx.notify();
                        }
                    }))
                    .child(icon(TAB_GROUP, 13.5, p.dim)),
            );

        let right_controls = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .child(
                accessible_toolbar_button(
                    div()
                        .id("history-btn")
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(4.0))
                        .h(px(26.0))
                        .px(px(6.0))
                        .rounded(px(6.0))
                        .bg(if self.history_open {
                            hsla_u32(p.accent, 0.2)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .cursor_pointer(),
                    &self.toolbar_focus.history,
                    "Open Session History",
                    "Open Session History (resume Claude, OpenCode, or Antigravity sessions)",
                    &p,
                )
                .hover(|s| s.bg(rgb(p.hover)))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.history_open = !this.history_open;
                    debug_log::info(format!(
                        "toolbar history clicked: history_open={}",
                        this.history_open
                    ));
                    if this.history_open {
                        this.attention_open = false;
                        this.settings.close();
                        this.palette = None;
                        this.context_menu = None;
                        let filter = this.history_filter.map(|k| k.as_str()).unwrap_or("all");
                        this.daemon.refresh_agent_history(filter, 50);
                    }
                    cx.notify();
                }))
                .child(icon(HISTORY, 13.0, p.muted))
                .test_observed(),
            )
            .child(
                accessible_toolbar_button(
                    div()
                        .id("inbox-btn")
                        .relative()
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .bg(if self.attention_open {
                            hsla_u32(p.selected, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .cursor_pointer(),
                    &self.toolbar_focus.inbox,
                    "Open Attention Inbox",
                    if attention_count == 1 {
                        "Open Attention Inbox (1 item)".to_string()
                    } else {
                        format!("Open Attention Inbox ({attention_count} items)")
                    },
                    &p,
                )
                .hover(|s| s.bg(rgb(p.hover)))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.attention_open = !this.attention_open;
                    debug_log::info(format!(
                        "toolbar attention bell clicked: attention_open={}",
                        this.attention_open
                    ));
                    if this.attention_open {
                        this.history_open = false;
                        this.settings.close();
                        this.palette = None;
                        this.context_menu = None;
                    }
                    cx.notify();
                }))
                .child(icon(
                    BELL,
                    13.0,
                    if attention_count > 0 {
                        p.foreground
                    } else {
                        p.muted
                    },
                ))
                .when(attention_count > 0, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(5.0))
                            .right(px(5.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgb(p.blocked))
                            .border_1()
                            .border_color(rgb(p.chrome)),
                    )
                })
                .test_observed(),
            )
            .child(
                accessible_toolbar_button(
                    div()
                        .id("theme-btn")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .bg(if self.settings.open {
                            hsla_u32(p.selected, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .cursor_pointer(),
                    &self.toolbar_focus.settings,
                    "Open Settings",
                    format!(
                        "Open Settings ({})",
                        platform_shortcut_label("⌘,", "Ctrl+,")
                    ),
                    &p,
                )
                .hover(|s| s.bg(rgb(p.hover)))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_settings_window(settings::SettingsTab::Appearance, cx);
                    cx.notify();
                }))
                .child(icon(
                    settings::SETTINGS_ICON,
                    14.0,
                    if self.settings.open {
                        p.foreground
                    } else {
                        p.muted
                    },
                ))
                .test_observed(),
            )
            .when(cfg!(target_os = "linux"), |row| {
                row.child(
                    div()
                        .id("win-min-btn")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .text_size(px(13.0))
                        .text_color(rgb(p.dim))
                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(|_, window, _| window.minimize_window())
                        .child(shared("−")),
                )
                .child(
                    div()
                        .id("win-max-btn")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .text_size(px(12.0))
                        .text_color(rgb(p.dim))
                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(|_, window, _| window.zoom_window())
                        .child(shared("□")),
                )
                .child(
                    div()
                        .id("win-close-btn")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(|_, window, _| window.remove_window())
                        .child(icon(CLOSE, 13.0, p.dim)),
                )
            });

        let bar = div()
            .id("tabs-bar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(44.0))
            .w_full()
            .flex_shrink_0()
            .px(px(8.0))
            .gap(px(4.0))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(hsla_u32(p.border, 0.55))
            .when(window.is_fullscreen(), |el| el.pl(px(12.0)))
            .child(tabs_row)
            .child(right_controls);
        self.wire_drag_bar(bar, cx)
    }

    fn render_tab_chip(
        &self,
        space: &SpaceSnapshot,
        tab_index: usize,
        tab: &TabSnapshot,
        group_color: Option<u32>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);

        let active = self.ui_tab.as_ref() == Some(&tab.id);
        let needs_you = tab
            .panes
            .iter()
            .any(|pane| matches!(pane.agent, AgentState::NeedsInput | AgentState::Failed));
        let has_done = !needs_you && tab.panes.iter().any(|pane| pane.agent == AgentState::Done);
        let is_working = !needs_you
            && !has_done
            && tab
                .panes
                .iter()
                .any(|pane| pane.agent == AgentState::Working);

        let space_id = space.id.clone();
        let space_id_ctx = space.id.clone();
        let space_id_over = space.id.clone();
        let space_id_drop = space.id.clone();
        let tab_id = tab.id.clone();
        let tab_id_ctx = tab.id.clone();
        let tab_id_over = tab.id.clone();
        let tab_id_drop = tab.id.clone();
        let tab_id_ren = tab.id.clone();
        let tab_title_init = tab.title.clone();
        let tab_id_close = tab.id.clone();

        let title = if tab.zoomed.is_some() {
            format!("{} Z", tab.title)
        } else {
            tab.title.clone()
        };

        // Show the connected agent's mark in the tab, preferring the focused
        // pane and falling back to any agent running in the tab.
        let agent_pane = tab
            .panes
            .iter()
            .find(|pane| pane.id == tab.focused && agent_brand_icon(pane).is_some())
            .or_else(|| {
                tab.panes
                    .iter()
                    .find(|pane| agent_brand_icon(pane).is_some())
            });
        let tab_icon = agent_pane.and_then(agent_brand_icon).unwrap_or(TERMINAL);
        let tab_icon_color = if active { p.foreground } else { p.dim };

        let drag_payload = DraggedTab {
            space_id: space.id.clone(),
            tab_id: tab.id.clone(),
            src_index: tab_index,
            title: tab.title.clone(),
        };

        let mut chip = div()
            .id(SharedString::from(format!("tab-{}", tab.id.0)))
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .gap(px(6.0))
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .text_size(px(12.5))
            .when(active, |d| {
                d.font_weight(gpui_kit::FontWeight::MEDIUM)
                    .bg(rgb(p.tab_active))
                    .text_color(rgb(p.foreground))
            })
            .when(!active, |d| {
                d.bg(hsla_u32(p.chrome, 0.0))
                    .text_color(rgb(p.muted))
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
            })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.prevent_default();
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_context_menu(
                        menus::MenuTarget::Tab(space_id_ctx.clone(), tab_id_ctx.clone()),
                        event.position,
                    );
                    cx.notify();
                }),
            )
            .on_drag(drag_payload, move |drag, _, _, cx| {
                cx.new(|_| DragBadge {
                    label: drag.title.clone(),
                    bg: p.raised,
                    border: p.accent,
                    fg: p.foreground,
                })
            })
            .drag_over::<DraggedTab>(move |style, drag, _, _| {
                if drag.tab_id == tab_id_over {
                    style
                } else if drag.space_id == space_id_over && tab_index > drag.src_index {
                    style.border_r_2().border_color(rgb(p.accent))
                } else {
                    style.border_l_2().border_color(rgb(p.accent))
                }
            })
            .on_drop::<DraggedTab>(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                if drag.tab_id != tab_id_drop {
                    this.run_cmd(
                        "tab.move",
                        &[
                            ("tab", drag.tab_id.0.clone()),
                            ("space", space_id_drop.0.clone()),
                            ("index", tab_index.to_string()),
                        ],
                    );
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.open_prompt(
                        PromptKind::RenameTab(tab_id_ren.clone()),
                        "Rename tab",
                        &tab_title_init,
                    );
                } else {
                    this.select_tab(space_id.clone(), tab_id.clone());
                }
                cx.notify();
            }))
            .child(icon(tab_icon, 14.5, group_color.unwrap_or(tab_icon_color)))
            .child(div().max_w(px(220.0)).truncate().child(shared(title)));

        if needs_you {
            chip = chip.child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(rgb(p.blocked)),
            );
        } else if has_done {
            chip = chip.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(p.done)));
        } else if is_working {
            chip = chip.child(
                div()
                    .w(px(13.0))
                    .h(px(14.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(rgb(p.working))
                    .child(shared(working_spinner(self.progress_phase))),
            );
        }

        if space.tabs.len() > 1 && active {
            chip = chip.child(
                div()
                    .id(SharedString::from(format!("close-tab-{}", tab.id.0)))
                    .p(px(2.0))
                    .rounded(px(4.0))
                    .text_color(rgb(p.dim))
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.run_cmd("tab.close", &[("tab", tab_id_close.0.clone())]);
                        cx.notify();
                    }))
                    .child(icon(CLOSE, 11.5, p.dim)),
            );
        }
        chip.test_observed()
    }

    fn render_history_popover(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = UiPalette::from_theme(&self.snapshot.theme);
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();

        let filters: [(Option<AgentKind>, &'static str, &'static str); 4] = [
            (None, "All", "hist-filter-all"),
            (Some(AgentKind::ClaudeCode), "Claude", "hist-filter-claude"),
            (
                Some(AgentKind::OpenCode),
                "OpenCode",
                "hist-filter-opencode",
            ),
            (Some(AgentKind::Antigravity), "Agy", "hist-filter-agy"),
        ];
        let mut filter_row = div().flex().flex_row().items_center().gap(px(4.0));
        for (kind, label, id) in filters {
            let active = self.history_filter == kind;
            filter_row = filter_row.child(
                div()
                    .id(id)
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(5.0))
                    .text_size(px(11.0))
                    .font_weight(if active {
                        gpui_kit::FontWeight::SEMIBOLD
                    } else {
                        gpui_kit::FontWeight::NORMAL
                    })
                    .bg(if active {
                        hsla_u32(p.accent, 0.2)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .text_color(rgb(if active { p.foreground } else { p.dim }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.history_filter = kind;
                        cx.notify();
                    }))
                    .child(shared(label)),
            );
        }

        let filtered: Vec<AgentSessionSummary> = self
            .agent_history
            .iter()
            .filter(|s| self.history_filter.is_none_or(|k| k == s.agent))
            .take(30)
            .cloned()
            .collect();

        let mut list = div()
            .id("history-list-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(4.0));

        if filtered.is_empty() {
            list = list.child(
                div()
                    .py(px(12.0))
                    .text_size(px(12.0))
                    .text_color(rgb(p.dim))
                    .child(shared("No previous agent sessions found.")),
            );
        } else {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            for (idx, session) in filtered.into_iter().enumerate() {
                let agent_icon = match session.agent {
                    AgentKind::ClaudeCode => AGENT_CLAUDE,
                    AgentKind::OpenCode => AGENT_OPENCODE,
                    AgentKind::Antigravity => AGENT_ANTIGRAVITY,
                    AgentKind::Other => TERMINAL,
                };
                let agent_color = p.muted;
                let age = format_relative_age(now_ms, session.updated_at_ms);
                let dir_label = session
                    .cwd
                    .as_deref()
                    .and_then(|c| std::path::Path::new(c).file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or(session.agent.display_name())
                    .to_string();
                let subtitle = if age.is_empty() {
                    format!("{} · {dir_label}", session.agent.display_name())
                } else {
                    format!("{} · {dir_label} · {age}", session.agent.display_name())
                };
                let title = session.title.clone();
                let session_for_click = session.clone();
                list = list.child(
                    div()
                        .id(("history-session", idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(rgb(p.raised))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.resume_agent_session(&session_for_click);
                            this.history_open = false;
                            cx.notify();
                        }))
                        .child(icon(agent_icon, 14.0, agent_color))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(rgb(p.foreground))
                                        .truncate()
                                        .child(shared(title)),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.dim))
                                        .truncate()
                                        .child(shared(subtitle)),
                                ),
                        ),
                );
            }
        }

        div()
            .id("history-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.history_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("history-popover")
                    .absolute()
                    .top(px(46.0))
                    .right(px(12.0))
                    .w(px(380.0))
                    .max_w(px((vp_w - 24.0).max(260.0)))
                    .max_h(px((vp_h - 64.0).clamp(220.0, 520.0)))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(rgb(p.popover))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground))
                                    .child(shared("Session History")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("history-refresh-btn")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(px(11.5))
                                            .text_color(rgb(p.muted))
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(rgb(p.hover)).text_color(rgb(p.foreground))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let filter = this
                                                    .history_filter
                                                    .map(|k| k.as_str())
                                                    .unwrap_or("all");
                                                this.daemon.refresh_agent_history(filter, 50);
                                                cx.notify();
                                            }))
                                            .child(shared("↻")),
                                    )
                                    .child(
                                        div()
                                            .id("history-close")
                                            .p(px(2.0))
                                            .rounded(px(4.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.history_open = false;
                                                cx.notify();
                                            }))
                                            .child(icon(CLOSE, 12.0, p.muted)),
                                    ),
                            ),
                    )
                    .child(filter_row)
                    .child(list),
            )
            .into_any_element()
    }

    fn resume_agent_session(&mut self, session: &AgentSessionSummary) {
        let mut args = vec![
            ("agent".to_string(), session.agent.as_str().to_string()),
            ("session".to_string(), session.id.clone()),
            ("title".to_string(), session.title.clone()),
        ];
        if let Some(cwd) = session.cwd.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(("cwd".to_string(), cwd.to_string()));
        }
        if let Some(space) = self.ui_space.as_ref() {
            args.push(("space".to_string(), space.0.clone()));
        }
        self.daemon.invoke("agent.resume", args);
    }

    fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);
        let collapsed = !self.sidebar_open;
        let width = if collapsed {
            if cfg!(target_os = "macos") {
                76.0
            } else {
                44.0
            }
        } else {
            self.sidebar_width.unwrap_or(252.0).clamp(196.0, 420.0)
        };

        // 1. Brand header (46px high, window-drag enabled, macOS traffic lights space).
        let mac_inset = cfg!(target_os = "macos") && !window.is_fullscreen();
        let (brand_title, brand_subtitle) = self.dynamic_brand_header();
        let brand_el = div()
            .id("sidebar-brand")
            .flex()
            .flex_row()
            .items_center()
            .h(px(44.0))
            .flex_shrink_0()
            .bg(rgb(p.chrome))
            .pl(px(if collapsed {
                6.0
            } else if mac_inset {
                78.0
            } else {
                14.0
            }))
            .pr(px(10.0))
            .gap(px(4.0))
            .when(!collapsed, |el| {
                let title = div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(app_mark(20.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground))
                                    .truncate()
                                    .child(shared(brand_title)),
                            )
                            .when(!mac_inset, |col| {
                                col.when_some(brand_subtitle, |col, sub| {
                                    col.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(p.dim))
                                            .truncate()
                                            .child(shared(sub)),
                                    )
                                })
                            }),
                    );
                el.when(!mac_inset, |el| {
                    el.child(
                        div()
                            .id("linux-menu-btn")
                            .w(px(26.0))
                            .h(px(26.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default();
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app_menu_open = !this.app_menu_open;
                                if this.app_menu_open {
                                    this.attention_open = false;
                                    this.history_open = false;
                                    this.settings.close();
                                    this.palette = None;
                                    this.context_menu = None;
                                }
                                cx.notify();
                            }))
                            .child(icon(MENU, 14.0, p.muted)),
                    )
                })
                .child(title)
                .child(
                    accessible_toolbar_button(
                        div()
                            .id("search-btn")
                            .w(px(26.0))
                            .h(px(26.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer(),
                        &self.toolbar_focus.search,
                        "Search commands",
                        format!(
                            "Search commands ({})",
                            platform_shortcut_label("⌘K", "Ctrl+Shift+K")
                        ),
                        &p,
                    )
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_palette();
                        cx.notify();
                    }))
                    .child(icon(SEARCH, 15.0, p.muted))
                    .test_observed(),
                )
            })
            .when(!(collapsed && cfg!(target_os = "macos")), |el| {
                el.child(
                    div()
                        .id("toggle-sidebar")
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        }))
                        .child(icon(SIDEBAR, 15.0, p.muted))
                        .test_observed(),
                )
            });
        let brand = self.wire_drag_bar(brand_el, cx);

        // 2. Spaces block (top weight 1).
        let multi_space = self.snapshot.spaces.len() > 1;
        let mut spaces_list = div()
            .id("spaces-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(if collapsed { 0.0 } else { 8.0 }))
            .pb(px(14.0))
            .gap(px(1.0))
            .overflow_y_scroll();

        for (idx, space) in self.snapshot.spaces.iter().enumerate() {
            let active = self.ui_space.as_ref() == Some(&space.id);
            let waiting = space.panes_needing_input();
            let space_id = space.id.clone();
            let space_id_ctx = space.id.clone();
            let space_id_over = space.id.clone();
            let space_id_drop = space.id.clone();
            let space_id_tab_over = space.id.clone();
            let space_id_tab_drop = space.id.clone();
            let space_id_ren = space.id.clone();
            let space_name_init = space.name.clone();
            let space_id_close = space.id.clone();
            let drag_space = DraggedSpace {
                space_id: space.id.clone(),
                src_index: idx,
                name: space.name.clone(),
            };

            if collapsed {
                let chip = div()
                    .id(SharedString::from(format!("space-{}", space.id.0)))
                    .relative()
                    .w(px(32.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .bg(if active {
                        hsla_u32(p.selected, 1.0)
                    } else {
                        hsla_u32(p.chrome, 0.0)
                    })
                    .hover(|s| s.bg(rgb(p.hover)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_context_menu(
                                menus::MenuTarget::Space(space_id_ctx.clone()),
                                event.position,
                            );
                            cx.notify();
                        }),
                    )
                    .on_drag(drag_space, move |drag, _, _, cx| {
                        cx.new(|_| DragBadge {
                            label: drag.name.clone(),
                            bg: p.raised,
                            border: p.accent,
                            fg: p.foreground,
                        })
                    })
                    .drag_over::<DraggedSpace>(move |style, drag, _, _| {
                        if drag.space_id == space_id_over {
                            style
                        } else if idx > drag.src_index {
                            style.border_b_2().border_color(rgb(p.accent))
                        } else {
                            style.border_t_2().border_color(rgb(p.accent))
                        }
                    })
                    .on_drop::<DraggedSpace>(cx.listener(
                        move |this, drag: &DraggedSpace, _, cx| {
                            if drag.space_id != space_id_drop {
                                this.run_cmd(
                                    "space.move",
                                    &[
                                        ("space", drag.space_id.0.clone()),
                                        ("index", idx.to_string()),
                                    ],
                                );
                                cx.notify();
                            }
                        },
                    ))
                    .drag_over::<DraggedTab>(move |style, drag, _, _| {
                        if drag.space_id != space_id_tab_over {
                            style
                                .bg(hsla_u32(p.accent, 0.16))
                                .border_1()
                                .border_color(rgb(p.accent))
                        } else {
                            style
                        }
                    })
                    .on_drop::<DraggedTab>(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                        if drag.space_id != space_id_tab_drop {
                            this.run_cmd(
                                "tab.move",
                                &[
                                    ("tab", drag.tab_id.0.clone()),
                                    ("space", space_id_tab_drop.0.clone()),
                                    ("index", "-1".to_string()),
                                ],
                            );
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_space(space_id.clone());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(if active { p.foreground } else { p.muted }))
                            .child(shared(format!("{}", idx + 1))),
                    )
                    .when(waiting > 0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .right(px(4.0))
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(rgb(p.blocked)),
                        )
                    });
                spaces_list = spaces_list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .child(chip.test_observed()),
                );
                continue;
            }

            let _ = space_avatar_color(idx);
            let avatar = space_avatar_char(&space.name);
            let is_collapsed_space = self.collapsed_spaces.contains(&space.id);
            let space_id_toggle = space.id.clone();
            let has_nested_tabs = active && space.tabs.len() > 1;
            let mut row = div()
                .id(SharedString::from(format!("space-{}", space.id.0)))
                .flex()
                .flex_row()
                .items_center()
                .h(px(29.0))
                .flex_shrink_0()
                .px(px(6.0))
                .gap(px(6.0))
                .rounded(px(6.0))
                .bg(if active {
                    hsla_u32(p.selected, 1.0)
                } else {
                    hsla_u32(p.chrome, 0.0)
                })
                .hover(|s| s.bg(rgb(p.hover)))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_context_menu(
                            menus::MenuTarget::Space(space_id_ctx.clone()),
                            event.position,
                        );
                        cx.notify();
                    }),
                )
                .on_drag(drag_space, move |drag, _, _, cx| {
                    cx.new(|_| DragBadge {
                        label: drag.name.clone(),
                        bg: p.raised,
                        border: p.accent,
                        fg: p.foreground,
                    })
                })
                .drag_over::<DraggedSpace>(move |style, drag, _, _| {
                    if drag.space_id == space_id_over {
                        style
                    } else if idx > drag.src_index {
                        style.border_b_2().border_color(rgb(p.accent))
                    } else {
                        style.border_t_2().border_color(rgb(p.accent))
                    }
                })
                .on_drop::<DraggedSpace>(cx.listener(move |this, drag: &DraggedSpace, _, cx| {
                    if drag.space_id != space_id_drop {
                        this.run_cmd(
                            "space.move",
                            &[
                                ("space", drag.space_id.0.clone()),
                                ("index", idx.to_string()),
                            ],
                        );
                        cx.notify();
                    }
                }))
                .drag_over::<DraggedTab>(move |style, drag, _, _| {
                    if drag.space_id != space_id_tab_over {
                        style
                            .bg(hsla_u32(p.accent, 0.16))
                            .border_1()
                            .border_color(rgb(p.accent))
                    } else {
                        style
                    }
                })
                .on_drop::<DraggedTab>(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                    if drag.space_id != space_id_tab_drop {
                        this.run_cmd(
                            "tab.move",
                            &[
                                ("tab", drag.tab_id.0.clone()),
                                ("space", space_id_tab_drop.0.clone()),
                                ("index", "-1".to_string()),
                            ],
                        );
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        this.open_prompt(
                            PromptKind::RenameSpace(space_id_ren.clone()),
                            "Rename space",
                            &space_name_init,
                        );
                    } else {
                        this.select_space(space_id.clone());
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .id(SharedString::from(format!("space-chevron-{}", space.id.0)))
                        .w(px(14.0))
                        .h(px(18.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .text_size(px(10.5))
                        .text_color(rgb(if has_nested_tabs { p.muted } else { p.chrome }))
                        .when(has_nested_tabs, |el| {
                            el.hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if !this.collapsed_spaces.remove(&space_id_toggle) {
                                        this.collapsed_spaces.insert(space_id_toggle.clone());
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(shared(if has_nested_tabs {
                            if is_collapsed_space { "›" } else { "⌄" }
                        } else {
                            ""
                        })),
                )
                .child(
                    div()
                        .w(px(18.0))
                        .h(px(18.0))
                        .flex_shrink_0()
                        .rounded(px(5.0))
                        .bg(rgb(p.raised))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.0))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(if active { p.foreground } else { p.muted }))
                        .child(shared(avatar)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(rgb(p.foreground))
                        .child(shared(space.name.clone())),
                );

            let space_added: usize = space
                .tabs
                .iter()
                .flat_map(|t| &t.panes)
                .map(|p| p.git_added)
                .sum();
            let space_deleted: usize = space
                .tabs
                .iter()
                .flat_map(|t| &t.panes)
                .map(|p| p.git_deleted)
                .sum();
            if space_added > 0 || space_deleted > 0 {
                row = row.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .when(space_added > 0, |r| {
                            r.child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(0x4ade80))
                                    .child(shared(format!("+{space_added}"))),
                            )
                        })
                        .when(space_deleted > 0, |r| {
                            r.child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(0xf87171))
                                    .child(shared(format!("-{space_deleted}"))),
                            )
                        }),
                );
            }
            if waiting > 0 {
                row = row.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(rgb(p.blocked)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(rgb(p.muted))
                                .child(shared(format!("{waiting}"))),
                        ),
                );
            } else {
                row = row.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.dim))
                        .child(shared(format!("{}t", space.tabs.len()))),
                );
            }

            if multi_space && active {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("close-space-{}", space.id.0)))
                        .p(px(2.0))
                        .rounded(px(4.0))
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.run_cmd("space.close", &[("space", space_id_close.0.clone())]);
                            cx.notify();
                        }))
                        .child(icon(CLOSE, 10.5, p.dim)),
                );
            }
            spaces_list = spaces_list.child(row.test_observed());
            if has_nested_tabs && !is_collapsed_space {
                let mut tree_group = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .mt(px(3.0))
                    .mb(px(4.0))
                    .ml(px(28.0))
                    .pl(px(10.0))
                    .gap(px(2.0))
                    .border_l_1()
                    .border_color(hsla_u32(p.border, 0.9));
                for tab in &space.tabs {
                    let tab_active = space.active_tab.as_ref() == Some(&tab.id);
                    let sid_pick = space.id.clone();
                    let tid_pick = tab.id.clone();
                    let tab_done = tab.panes.iter().any(|p| p.agent == AgentState::Done);
                    let tab_needs = tab.panes.iter().any(|p| p.agent == AgentState::NeedsInput);
                    let tab_working = tab.panes.iter().any(|p| p.agent == AgentState::Working);
                    let tab_added: usize = tab.panes.iter().map(|p| p.git_added).sum();
                    let tab_deleted: usize = tab.panes.iter().map(|p| p.git_deleted).sum();
                    let tab_branch = tab
                        .panes
                        .iter()
                        .find_map(|p| p.git_branch.as_deref())
                        .unwrap_or("");
                    let tab_label = if !tab_branch.is_empty() && tab.title == "shell" {
                        tab_branch.to_string()
                    } else {
                        tab.title.clone()
                    };
                    tree_group = tree_group.child(
                        div()
                            .id(SharedString::from(format!("nested-tab-{}", tab.id.0)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(if tab_active {
                                hsla_u32(p.raised, 0.9)
                            } else {
                                hsla_u32(p.chrome, 0.0)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_tab(sid_pick.clone(), tid_pick.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(rgb(if tab_active { p.foreground } else { p.muted }))
                                    .child(shared(tab_label)),
                            )
                            .when(tab_added > 0 || tab_deleted > 0, |r| {
                                r.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(3.0))
                                        .flex_shrink_0()
                                        .when(tab_added > 0, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(0x6bbf8a))
                                                    .child(shared(format!("+{tab_added}"))),
                                            )
                                        })
                                        .when(tab_deleted > 0, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(0xc97b7b))
                                                    .child(shared(format!("-{tab_deleted}"))),
                                            )
                                        }),
                                )
                            })
                            .when(tab_needs, |r| {
                                r.child(
                                    div()
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(rgb(p.blocked)),
                                )
                            })
                            .when(!tab_needs && tab_done, |r| {
                                r.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(rgb(p.dim))
                                        .child(shared("done")),
                                )
                            })
                            .when(!tab_needs && !tab_done && tab_working, |r| {
                                r.child(
                                    div()
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(hsla_u32(p.accent, 0.75)),
                                )
                            }),
                    );
                }
                spaces_list = spaces_list.child(tree_group);
            }
        }

        // Seamless Remote Boxes group inside SPACES (subtle "Remote" sub-label).
        if !collapsed && !self.snapshot.boxes.is_empty() {
            spaces_list = spaces_list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .mt(px(8.0))
                    .mb(px(2.0))
                    .px(px(8.0))
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(p.dim))
                            .child(shared("Remote")),
                    )
                    .child(
                        div()
                            .id("add-box-btn")
                            .w(px(18.0))
                            .h(px(18.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_remote_box_dialog();
                                cx.notify();
                            }))
                            .child(icon(PLUS, 11.0, p.dim)),
                    ),
            );
            for bx in &self.snapshot.boxes {
                let dot_color = match bx.status {
                    sym_protocol::RemoteBoxStatus::Connected => p.accent,
                    sym_protocol::RemoteBoxStatus::Connecting => p.muted,
                    sym_protocol::RemoteBoxStatus::Disconnected => p.dim,
                    sym_protocol::RemoteBoxStatus::Error => p.blocked,
                };
                let box_id_click = bx.id.clone();
                let box_id_ctx = bx.id.clone();
                spaces_list = spaces_list.child(
                    div()
                        .id(SharedString::from(format!("box-row-{}", bx.id)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(28.0))
                        .flex_shrink_0()
                        .px(px(8.0))
                        .gap(px(7.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .tooltip({
                            let tip = if bx.detail.is_empty() {
                                format!("{} ({})", bx.name, bx.host)
                            } else {
                                format!("{} ({}) — {}", bx.name, bx.host, bx.detail)
                            };
                            move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_context_menu(
                                    menus::MenuTarget::RemoteBox(box_id_ctx.clone()),
                                    event.position,
                                );
                                cx.notify();
                            }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_cmd("box.connect", &[("box_id", box_id_click.clone())]);
                            cx.notify();
                        }))
                        .child(icon(MONITOR, 13.0, p.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(rgb(p.foreground))
                                .child(shared(bx.name.clone())),
                        )
                        .child(
                            div()
                                .w(px(5.5))
                                .h(px(5.5))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(dot_color)),
                        ),
                );
            }
        }

        let spaces_section = div()
            .flex()
            .flex_col()
            .min_h(px(90.0))
            .when_some(self.sidebar_spaces_height, |el, height| {
                el.h(px(height)).flex_shrink_0()
            })
            .when(self.sidebar_spaces_height.is_none(), |el| el.flex_1())
            .bg(rgb(p.chrome))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(30.0))
                    .flex_shrink_0()
                    .pl(px(if collapsed { 0.0 } else { 14.0 }))
                    .pr(px(if collapsed { 0.0 } else { 8.0 }))
                    .when(collapsed, |el| el.justify_center())
                    .when(!collapsed, |el| el.justify_between())
                    .when(!collapsed, |el| {
                        el.child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.dim))
                                .child(shared("SPACES")),
                        )
                    })
                    .child(
                        div()
                            .id("new-space-btn")
                            .w(px(26.0))
                            .h(px(26.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_prompt(PromptKind::NewSpace, "New space", "");
                                cx.notify();
                            }))
                            .child(icon(PLUS, 14.0, p.dim)),
                    ),
            )
            .child(spaces_list.test_observed());

        // 3. Agents block (bottom weight 1, priority or grouped by space).
        let mut all_panes: Vec<(String, String, PaneSnapshot)> = Vec::new();
        for space in &self.snapshot.spaces {
            for tab in &space.tabs {
                for pane in &tab.panes {
                    all_panes.push((space.name.clone(), tab.title.clone(), pane.clone()));
                }
            }
        }
        if self.agents_by_priority {
            all_panes.sort_by_key(|(_, _, pane)| match pane.agent {
                AgentState::NeedsInput | AgentState::Failed => 0,
                AgentState::Done => 1,
                AgentState::Working => 2,
                AgentState::Idle => 3,
            });
        }

        let mut agents_list = div()
            .id("agents-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(if collapsed { 0.0 } else { 8.0 }))
            .gap(px(1.0))
            .overflow_y_scroll();

        if collapsed {
            for (idx, (_, _, pane)) in all_panes.iter().enumerate() {
                let is_focus = self.ui_pane.as_ref() == Some(&pane.id);
                let pid = pane.id.clone();
                let dot_color = agent_color(pane, theme);
                agents_list = agents_list.child(
                    div()
                        .id(SharedString::from(format!("agent-card-{}", pane.id.0)))
                        .mx(px(6.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .px(px(4.0))
                        .rounded(px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(4.0))
                        .bg(if is_focus {
                            hsla_u32(p.selected, 1.0)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .hover(|s| s.bg(rgb(p.hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_pane(pid.clone());
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(if is_focus { p.foreground } else { p.muted }))
                                .child(shared(format!("{}", idx + 1))),
                        )
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .bg(rgb(dot_color)),
                        ),
                );
            }
        } else {
            let mut last_bucket = String::new();
            for (space_name, tab_title, pane) in &all_panes {
                let (bucket, bucket_color) = if self.agents_by_priority {
                    match pane.agent {
                        AgentState::NeedsInput | AgentState::Failed => {
                            ("Needs you".to_string(), p.dim)
                        }
                        AgentState::Done => ("Done".to_string(), p.dim),
                        AgentState::Working => ("Working".to_string(), p.dim),
                        AgentState::Idle => ("Idle".to_string(), p.dim),
                    }
                } else {
                    (space_name.clone(), p.dim)
                };

                if bucket != last_bucket {
                    last_bucket = bucket.clone();
                    agents_list = agents_list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .px(px(8.0))
                            .pt(px(8.0))
                            .h(px(26.0))
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(bucket_color))
                            .child(shared(bucket)),
                    );
                }

                let is_focus = self.ui_pane.as_ref() == Some(&pane.id);
                let dot_color = match pane.agent {
                    AgentState::Working => p.accent,
                    AgentState::NeedsInput | AgentState::Failed => p.blocked,
                    AgentState::Done => p.muted,
                    AgentState::Idle => p.dim,
                };
                let pid = pane.id.clone();
                let icon_bytes = agent_icon_bytes(pane).unwrap_or(TERMINAL);
                let session_title = pane
                    .agent_session
                    .as_ref()
                    .and_then(|s| s.title.as_deref())
                    .filter(|s| !s.trim().is_empty());
                let location_label = match session_title {
                    Some(st) if tab_title.starts_with("tab ") || tab_title == "shell" => {
                        st.to_string()
                    }
                    _ => format!("{tab_title} · {}", pane.title),
                };
                let progress_label = if !pane.agent_detail.is_empty() {
                    pane.agent_detail.clone()
                } else if !pane.running {
                    "exited".to_string()
                } else {
                    match pane.agent {
                        AgentState::Idle => pane.cwd.clone().unwrap_or_else(|| "idle".to_string()),
                        AgentState::Working => "working…".to_string(),
                        AgentState::NeedsInput => "waiting for input".to_string(),
                        AgentState::Done => "done".to_string(),
                        AgentState::Failed => "failed".to_string(),
                    }
                };

                agents_list = agents_list.child(
                    div()
                        .id(SharedString::from(format!("agent-card-{}", pane.id.0)))
                        .flex()
                        .flex_row()
                        .items_start()
                        .flex_shrink_0()
                        .py(px(6.0))
                        .px(px(8.0))
                        .gap(px(9.0))
                        .rounded(px(8.0))
                        .bg(if is_focus {
                            hsla_u32(p.raised, 1.0)
                        } else if pane.agent == AgentState::Working {
                            hsla_u32(p.raised, 0.55)
                        } else {
                            hsla_u32(p.chrome, 0.0)
                        })
                        .when(is_focus, |card| {
                            card.border_1()
                                .border_color(hsla_u32(mix_u32(p.border, p.foreground, 0.10), 0.7))
                        })
                        .hover(|s| s.bg(rgb(p.hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_pane(pid.clone());
                            cx.notify();
                        }))
                        .child(
                            div()
                                .pt(px(2.0))
                                .child(icon(icon_bytes, 15.0, p.foreground)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .whitespace_nowrap()
                                                .flex_shrink_0()
                                                .text_size(px(12.5))
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .text_color(rgb(
                                                    if pane.agent == AgentState::Idle && !is_focus {
                                                        p.muted
                                                    } else {
                                                        p.foreground
                                                    },
                                                ))
                                                .child(shared(space_name.clone())),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .text_color(rgb(p.dim))
                                                .child(shared(location_label)),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_size(px(11.5))
                                        .text_color(rgb(if pane.agent == AgentState::Idle {
                                            p.dim
                                        } else {
                                            p.muted
                                        }))
                                        .child(shared(progress_label)),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(5.0))
                                .w(px(6.0))
                                .h(px(6.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(if pane.agent == AgentState::Working {
                                    let pulse = if self.progress_phase.is_multiple_of(30) {
                                        1.0
                                    } else {
                                        0.55
                                    };
                                    hsla_u32(dot_color, pulse)
                                } else {
                                    hsla_u32(dot_color, 1.0)
                                }),
                        ),
                );
            }
        }

        let has_any_agents = !self.snapshot.spaces.is_empty()
            && self
                .snapshot
                .spaces
                .iter()
                .flat_map(|s| &s.tabs)
                .flat_map(|t| &t.panes)
                .any(|p| p.agent != AgentState::Idle);
        if !collapsed && !has_any_agents {
            agents_list = agents_list.child(
                div()
                    .my(px(6.0))
                    .flex_shrink_0()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(rgb(p.raised))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.foreground))
                            .child(shared("No active agents")),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(p.dim))
                            .child(shared("Connect an AI coding agent or start one in a pane.")),
                    )
                    .child(
                        div()
                            .id("empty-connect-agents-btn")
                            .mt(px(2.0))
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(hsla_u32(p.accent, 0.16))
                            .border_1()
                            .border_color(hsla_u32(p.accent, 0.35))
                            .text_size(px(11.5))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground))
                            .cursor_pointer()
                            .hover(|s| s.bg(hsla_u32(p.accent, 0.24)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_settings_window(settings::SettingsTab::Agents, cx);
                                cx.notify();
                            }))
                            .child(shared("Connect Agents")),
                    ),
            );
        }

        let agents_section = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(90.0))
            .bg(rgb(p.chrome))
            .border_t_1()
            .border_color(rgb(p.border))
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(14.0))
                        .h(px(32.0))
                        .pt(px(8.0))
                        .pb(px(4.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.dim))
                                .child(shared("AGENTS")),
                        )
                        .child(
                            div()
                                .id("ag-sort-btn")
                                .px(px(5.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .text_size(px(11.0))
                                .text_color(rgb(p.dim))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.agents_by_priority = !this.agents_by_priority;
                                    cx.notify();
                                }))
                                .child(shared(if self.agents_by_priority {
                                    "Priority"
                                } else {
                                    "Space"
                                })),
                        ),
                )
            })
            .child(agents_list)
            .when(collapsed, |el| {
                el.child(
                    div()
                        .h(px(34.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id("toggle-sidebar-rail")
                                .w(px(32.0))
                                .h(px(26.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default();
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar_open = true;
                                    cx.notify();
                                }))
                                .child(icon(CHEVRON_RIGHT, 14.0, p.muted))
                                .test_observed(),
                        ),
                )
            });

        // 3b. Remote Boxes section.
        let boxes_height = self.sidebar_boxes_height;
        let boxes_section = div()
            .when_some(boxes_height, |el, height| el.h(px(height)))
            .when(!collapsed, |el| {
                let boxes_fixed = boxes_height.is_some();
                let mut rows = div()
                    .id("boxes-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .when(boxes_fixed, |el| el.flex_1().min_h_0().overflow_y_scroll());
                for bx in &self.snapshot.boxes {
                    let dot_color = match bx.status {
                        sym_protocol::RemoteBoxStatus::Connected => p.accent,
                        sym_protocol::RemoteBoxStatus::Connecting => p.muted,
                        sym_protocol::RemoteBoxStatus::Disconnected => p.dim,
                        sym_protocol::RemoteBoxStatus::Error => p.blocked,
                    };
                    let box_id_click = bx.id.clone();
                    let box_id_ctx = bx.id.clone();
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("box-row-{}", bx.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .min_h(px(28.0))
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(4.0))
                            .gap(px(7.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .tooltip({
                                let tip = if bx.detail.is_empty() {
                                    format!("{} ({})", bx.name, bx.host)
                                } else {
                                    format!("{} ({}) — {}", bx.name, bx.host, bx.detail)
                                };
                                move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_context_menu(
                                        menus::MenuTarget::RemoteBox(box_id_ctx.clone()),
                                        event.position,
                                    );
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_cmd("box.connect", &[("box_id", box_id_click.clone())]);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(dot_color)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(rgb(p.foreground))
                                    .flex_shrink_0()
                                    .child(shared(bx.name.clone())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .text_size(px(11.0))
                                            .text_color(rgb(p.dim))
                                            .truncate()
                                            .child(shared(bx.host.clone())),
                                    )
                                    .when(
                                        matches!(
                                            bx.status,
                                            sym_protocol::RemoteBoxStatus::Error
                                                | sym_protocol::RemoteBoxStatus::Connecting
                                        ) && !bx.detail.is_empty(),
                                        |col| {
                                            let detail_color = if bx.status
                                                == sym_protocol::RemoteBoxStatus::Error
                                            {
                                                p.blocked
                                            } else {
                                                p.working
                                            };
                                            col.child(
                                                div()
                                                    .w_full()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(detail_color))
                                                    .whitespace_normal()
                                                    .child(shared(bx.detail.clone())),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(rgb(dot_color))
                                    .child(shared(format!("{:?}", bx.status))),
                            ),
                    );
                }

                if self.snapshot.boxes.is_empty() {
                    rows = rows.child(
                        div()
                            .mt(px(4.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(rgb(p.raised))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground))
                                    .child(shared("No remote boxes")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(p.dim))
                                    .child(shared("Add an SSH host to run spaces remotely.")),
                            )
                            .child(
                                div()
                                    .id("empty-add-box-btn")
                                    .mt(px(2.0))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(hsla_u32(p.accent, 0.16))
                                    .border_1()
                                    .border_color(hsla_u32(p.accent, 0.35))
                                    .text_size(px(11.5))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(rgb(p.foreground))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hsla_u32(p.accent, 0.24)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_remote_box_dialog();
                                        cx.notify();
                                    }))
                                    .child(shared("Add Remote Box")),
                            ),
                    );
                }

                el.flex()
                    .flex_col()
                    .flex_shrink_0()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(22.0))
                            .px(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(10.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.dim))
                                    .child(shared("REMOTE BOXES")),
                            )
                            .child(
                                div()
                                    .id("add-box-btn")
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_remote_box_dialog();
                                        cx.notify();
                                    }))
                                    .child(icon(PLUS, 12.0, p.dim)),
                            ),
                    )
                    .child(rows)
                    .when(boxes_fixed, |el| el.min_h_0())
            });

        // 4. Minimal app-level footer: activity/token meter + History, New Window, Settings.
        let total_panes: usize = self
            .snapshot
            .spaces
            .iter()
            .flat_map(|s| &s.tabs)
            .map(|t| t.panes.len())
            .sum();
        let active_agents: usize = self
            .snapshot
            .spaces
            .iter()
            .flat_map(|s| &s.tabs)
            .flat_map(|t| &t.panes)
            .filter(|pane| pane.agent == AgentState::Working)
            .count();
        let meter_label = if !self.connected {
            "offline".to_string()
        } else if active_agents > 0 {
            format!("{active_agents} active · {total_panes}p")
        } else {
            format!("{total_panes} panes")
        };
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .flex_shrink_0()
            .bg(rgb(p.chrome))
            .border_t_1()
            .border_color(rgb(p.border))
            .px(px(if collapsed { 6.0 } else { 10.0 }))
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .id("footer-activity-meter")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .text_size(px(11.0))
                        .text_color(rgb(p.muted))
                        .tooltip(|window, cx| {
                            Tooltip::new("Daemon activity (token meter ready when agents report usage)")
                                .build(window, cx)
                        })
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(if !self.connected {
                                    p.blocked
                                } else if active_agents > 0 {
                                    p.accent
                                } else {
                                    p.dim
                                })),
                        )
                        .child(div().truncate().child(shared(meter_label))),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .when(!collapsed, |r| {
                        r.child(
                            div()
                                .id("footer-history-btn")
                                .w(px(26.0))
                                .h(px(26.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .tooltip(|window, cx| {
                                    Tooltip::new("Resume agent session history").build(window, cx)
                                })
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.history_open = !this.history_open;
                                    if this.history_open {
                                        let filter = this
                                            .history_filter
                                            .map(|k| k.as_str())
                                            .unwrap_or("");
                                        this.daemon.refresh_agent_history(filter, 50);
                                        this.attention_open = false;
                                        this.settings.close();
                                        this.palette = None;
                                    }
                                    cx.notify();
                                }))
                                .child(icon(HISTORY, 13.0, p.muted)),
                        )
                        .child(
                            div()
                                .id("footer-new-window-btn")
                                .w(px(26.0))
                                .h(px(26.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .tooltip(|window, cx| {
                                    Tooltip::new(format!(
                                        "New window ({})",
                                        platform_shortcut_label("⌘⇧N", "Ctrl+Shift+N")
                                    ))
                                    .build(window, cx)
                                })
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|_this, _, _, cx| {
                                    open_workspace_window(cx);
                                    cx.notify();
                                }))
                                .child(icon(MONITOR, 13.0, p.muted)),
                        )
                    })
                    .child(
                        div()
                            .id("footer-settings-btn")
                            .w(px(26.0))
                            .h(px(26.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .tooltip(|window, cx| {
                                Tooltip::new(format!(
                                    "Settings ({})",
                                    platform_shortcut_label("⌘,", "Ctrl+,")
                                ))
                                .build(window, cx)
                            })
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_settings_window(settings::SettingsTab::Appearance, cx);
                                cx.notify();
                            }))
                            .child(icon(settings::SETTINGS_ICON, 13.0, p.muted)),
                    ),
            );

        let _ = boxes_section;
        let spaces_divider = div()
            .id("sidebar-divider-spaces")
            .h(px(6.0))
            .w_full()
            .flex_shrink_0()
            .cursor_row_resize()
            .hover(|s| s.bg(hsla_u32(p.accent, 0.35)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let geometry = *this.sidebar_geometry.lock().unwrap();
                    this.sidebar_drag = Some(SidebarDrag {
                        split: SidebarSplit::SpacesAgents,
                        start_y: event.position.y.into(),
                        spaces_height: geometry.spaces_height,
                        agents_height: geometry.agents_height,
                        boxes_height: geometry.boxes_height,
                    });
                    cx.notify();
                }),
            )
            .test_observed();

        let mut sections = div().flex().flex_col().flex_1().min_h_0();
        sections = sections.child(spaces_section);
        if !collapsed {
            sections = sections.child(spaces_divider).child(agents_section);
        } else {
            sections = sections.child(agents_section);
        }
        if !collapsed {
            let geometry = self.sidebar_geometry.clone();
            sections = sections.on_children_prepainted(move |bounds, _, _| {
                if bounds.len() >= 3 {
                    let mut geometry = geometry.lock().unwrap();
                    geometry.spaces_height = f32::from(bounds[0].size.height);
                    geometry.agents_height = f32::from(bounds[2].size.height);
                }
            });
        }

        div()
            .relative()
            .flex()
            .flex_col()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(p.chrome))
            .border_r_1()
            .border_color(rgb(p.border))
            .when(!collapsed, |el| {
                let start_w = width;
                el.child(
                    div()
                        .id("sidebar-width-handle")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(-2.0))
                        .w(px(5.0))
                        .cursor_col_resize()
                        .hover(|s| s.bg(hsla_u32(p.accent, 0.35)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.sidebar_width_drag =
                                    Some((f32::from(event.position.x), start_w));
                                cx.notify();
                            }),
                        )
                        .test_observed(),
                )
            })
            .child(brand)
            .child(sections)
            .when(!collapsed, |el| {
                let review_open = self.changes_dock.open;
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(6.0))
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .id("sidebar-pill-agents")
                                .flex_1()
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if !review_open {
                                    hsla_u32(p.raised, 1.0)
                                } else {
                                    hsla_u32(p.chrome, 0.0)
                                })
                                .text_size(px(11.0))
                                .text_color(rgb(if !review_open {
                                    p.foreground
                                } else {
                                    p.muted
                                }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.changes_dock.open = false;
                                    cx.notify();
                                }))
                                .child(shared("Agents")),
                        )
                        .child(
                            div()
                                .id("sidebar-pill-review")
                                .flex_1()
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if review_open {
                                    hsla_u32(p.raised, 1.0)
                                } else {
                                    hsla_u32(p.chrome, 0.0)
                                })
                                .text_size(px(11.0))
                                .text_color(rgb(if review_open {
                                    p.accent
                                } else {
                                    p.muted
                                }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let cwd = this
                                        .ui_pane
                                        .as_ref()
                                        .and_then(|pid| this.snapshot.find_pane(pid))
                                        .and_then(|(_, _, p)| p.cwd.clone());
                                    this.changes_dock.toggle(cwd.as_deref());
                                    cx.notify();
                                }))
                                .child(shared("Review")),
                        ),
                )
            })
            .child(footer)
    }

    fn render_pane_card(
        &self,
        pane: &PaneSnapshot,
        tab: &TabSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);

        let focused = self.ui_pane.as_ref() == Some(&pane.id);
        let zoomed = tab.zoomed.as_ref() == Some(&pane.id);
        let multi_pane = tab.panes.len() > 1;
        let is_hovered = self.hovered_pane.as_ref() == Some(&pane.id);
        let bg_alpha = theme.terminal.background_opacity.clamp(0.4, 1.0);

        let pid_hover = pane.id.clone();
        let pid_focus = pane.id.clone();
        let pid_down_l = pane.id.clone();
        let pid_down_m = pane.id.clone();
        let pid_down_r = pane.id.clone();
        let pid_up_l = pane.id.clone();
        let pid_up_m = pane.id.clone();
        let pid_up_r = pane.id.clone();
        let pid_move_sel = pane.id.clone();
        let pid_scroll = pane.id.clone();
        let pid_head_ctx = pane.id.clone();
        let pid_split_r = pane.id.clone();
        let pid_split_d = pane.id.clone();
        let pid_swap = pane.id.clone();
        let pid_zoom = pane.id.clone();
        let pid_close = pane.id.clone();
        let pid_ren = pane.id.clone();
        let pane_title_init = pane.title.clone();

        let agent_c = agent_color(pane, theme);
        let search_highlight = self.search_highlight_for(pane);
        let canvas_el = terminal_canvas(
            pane.clone(),
            theme.clone(),
            focused,
            self.selection,
            search_highlight,
            Arc::clone(&self.metrics),
        );

        let pid_drop = pane.id.clone();
        let ime_focus = self.focus_handle.clone();
        let ime_entity = cx.entity();
        let ime_active_text = if focused && !self.ime.marked_text.is_empty() {
            Some(self.ime.marked_text.clone())
        } else {
            None
        };
        let ime_cursor_pos = if focused && !self.ime.marked_text.is_empty() {
            self.metrics.lock().ok().and_then(|g| {
                g.get(&pane.id).map(|m| {
                    (
                        m.padding + pane.cursor_col as f32 * m.cell_w,
                        m.padding + pane.cursor_row as f32 * m.cell_h,
                    )
                })
            })
        } else {
            None
        };
        let grid_wrap = div()
            .id(SharedString::from(format!("grid-{}", pane.id.0)))
            .relative()
            .flex_grow(1.0)
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(focused, |el| {
                el.child(
                    gpui_kit::canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            window.handle_input(
                                &ime_focus,
                                gpui_kit::ElementInputHandler::new(bounds, ime_entity.clone()),
                                cx,
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .when_some(
                ime_active_text.zip(ime_cursor_pos),
                |el, (preedit, (x, y))| {
                    el.child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .px(px(3.0))
                            .py(px(1.0))
                            .bg(rgb(p.chrome))
                            .border_b_1()
                            .border_color(rgb(p.accent))
                            .text_size(px(theme.fonts.mono_size))
                            .text_color(rgb(p.foreground))
                            .child(shared(preedit)),
                    )
                },
            )
            .on_drop::<gpui_kit::ExternalPaths>(cx.listener(
                move |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                    let joined = paths
                        .paths()
                        .iter()
                        .map(|p| shell_escape_path(&p.to_string_lossy()))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !joined.is_empty() {
                        this.scroll_to_bottom_if_needed(&pid_drop);
                        this.run_cmd(
                            "pane.send",
                            &[("pane", pid_drop.0.clone()), ("text", joined)],
                        );
                        cx.notify();
                    }
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if this.handle_pane_mouse_down(
                        &pid_down_l,
                        MouseButton::Left,
                        event,
                        window,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if this.handle_pane_mouse_down(
                        &pid_down_m,
                        MouseButton::Middle,
                        event,
                        window,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if this.handle_pane_mouse_down(
                        &pid_down_r,
                        MouseButton::Right,
                        event,
                        window,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if this.handle_pane_mouse_up(&pid_up_l, MouseButton::Left, event) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if this.handle_pane_mouse_up(&pid_up_m, MouseButton::Middle, event) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if this.handle_pane_mouse_up(&pid_up_r, MouseButton::Right, event) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if this.handle_pane_mouse_move(&pid_move_sel, event) {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let delta_px: Point<Pixels> = event.delta.pixel_delta(px(16.0));
                let dy: f32 = delta_px.y.into();
                if this.handle_pane_scroll(&pid_scroll, event, dy) {
                    cx.notify();
                }
            }))
            .child(canvas_el)
            .test_observed();

        let header = div()
            .id(SharedString::from(format!("pane-head-{}", pane.id.0)))
            .flex()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .flex_shrink_0()
            .px(px(9.0))
            .gap(px(7.0))
            .bg(hsla_u32(p.term_bg, bg_alpha))
            .border_b_1()
            .border_color(rgb(p.border))
            .text_size(px(12.0))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    if this.ui_pane.as_ref() != Some(&pid_head_ctx) {
                        this.select_pane(pid_head_ctx.clone());
                    }
                    cx.stop_propagation();
                    this.open_context_menu(
                        menus::MenuTarget::Pane(pid_head_ctx.clone()),
                        event.position,
                    );
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    if this.hovered_pane.as_ref() != Some(&pid_hover) {
                        this.hovered_pane = Some(pid_hover.clone());
                        cx.notify();
                    }
                } else if this.hovered_pane.as_ref() == Some(&pid_hover) {
                    this.hovered_pane = None;
                    cx.notify();
                }
            }))
            .child(icon(
                agent_icon_bytes(pane).unwrap_or(TERMINAL),
                14.0,
                if pane.agent != AgentState::Idle {
                    agent_c
                } else {
                    p.dim
                },
            ))
            .child(
                div()
                    .id(SharedString::from(format!("ren-pane-{}", pane.id.0)))
                    .max_w(px(220.0))
                    .truncate()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(rgb(p.foreground))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            cx.stop_propagation();
                            this.open_prompt(
                                PromptKind::RenamePane(pid_ren.clone()),
                                "Rename pane",
                                &pane_title_init,
                            );
                            cx.notify();
                        }
                    }))
                    .child(shared(pane.title.clone())),
            )
            .when_some(pane.cwd.as_deref().filter(|s| !s.is_empty()), |row, cwd| {
                row.child(
                    div()
                        .max_w(px(160.0))
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(rgb(p.dim))
                        .child(shared(short_cwd(cwd))),
                )
            })
            .when_some(
                pane.git_branch.as_deref().filter(|s| !s.is_empty()),
                |row, branch| {
                    row.child(
                        div()
                            .max_w(px(120.0))
                            .truncate()
                            .px(px(5.0))
                            .h(px(17.0))
                            .flex()
                            .items_center()
                            .rounded(px(4.0))
                            .bg(hsla_u32(p.accent, 0.14))
                            .text_size(px(10.5))
                            .text_color(rgb(p.accent))
                            .child(shared(format!("⎇ {branch}"))),
                    )
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(p.dim))
                    .child(shared(if !pane.running {
                        "exited · press Enter to close".to_string()
                    } else if !pane.agent_detail.is_empty() {
                        pane.agent_detail.clone()
                    } else if pane.agent == AgentState::Working {
                        "working…".to_string()
                    } else if agent_brand_icon(pane).is_some() {
                        "running".to_string()
                    } else if pane.scrolled_up > 0 {
                        format!("scrolled ↑{}", pane.scrolled_up)
                    } else {
                        String::new()
                    })),
            )
            .when(pane.agent == AgentState::Working, |row| {
                row.child(icon(AGENT_WORKING, 12.0, p.working))
            })
            .when(
                matches!(pane.agent, AgentState::NeedsInput | AgentState::Failed),
                |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.0))
                            .h(px(18.0))
                            .flex()
                            .items_center()
                            .rounded(px(5.0))
                            .bg(hsla_u32(p.blocked, 0.16))
                            .text_size(px(10.5))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.blocked))
                            .child(shared(if pane.agent == AgentState::Failed {
                                "Failed"
                            } else {
                                "Needs you"
                            })),
                    )
                },
            )
            .when(pane.agent == AgentState::Done, |row| {
                row.child(
                    div()
                        .w(px(7.0))
                        .h(px(7.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(p.done)),
                )
            })
            .when(is_hovered, |row| {
                row.child(
                    div()
                        .id(SharedString::from(format!("split-r-{}", pane.id.0)))
                        .p(px(3.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.split_pane(Some(pid_split_r.clone()), "right");
                            cx.notify();
                        }))
                        .child(icon(SPLIT_RIGHT, 13.5, p.dim)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("split-d-{}", pane.id.0)))
                        .p(px(3.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.split_pane(Some(pid_split_d.clone()), "down");
                            cx.notify();
                        }))
                        .child(icon(SPLIT_DOWN, 13.5, p.dim)),
                )
                .when(multi_pane, |bar| {
                    bar.child(
                        div()
                            .id(SharedString::from(format!("swap-{}", pane.id.0)))
                            .p(px(3.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.swap_with_next(pid_swap.clone());
                                cx.notify();
                            }))
                            .child(icon(SWAP, 13.5, p.dim)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("zoom-{}", pane.id.0)))
                            .p(px(3.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_zoom(Some(pid_zoom.clone()));
                                cx.notify();
                            }))
                            .child(icon(
                                if zoomed { UNZOOM } else { ZOOM },
                                13.5,
                                if zoomed { p.accent } else { p.dim },
                            )),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("close-pane-{}", pane.id.0)))
                        .p(px(3.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_pane(Some(pid_close.clone()));
                            cx.notify();
                        }))
                        .child(icon(CLOSE, 13.0, p.dim)),
                )
            });

        div()
            .id(SharedString::from(format!("pane-card-{}", pane.id.0)))
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .rounded(px(10.0))
            .border_1()
            .border_color(if focused {
                hsla_u32(mix_u32(p.border, p.foreground, 0.14), 0.78)
            } else {
                hsla_u32(p.border, 0.55)
            })
            .overflow_hidden()
            .bg(hsla_u32(p.term_bg, bg_alpha))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.select_pane(pid_focus.clone());
                    cx.notify();
                }),
            )
            .when(multi_pane, |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .child(header.test_observed()),
                )
            })
            .when(!multi_pane && pane.agent != AgentState::Idle, |card| {
                let (state_label, state_color) = match pane.agent {
                    AgentState::Working => ("Working", p.foreground),
                    AgentState::NeedsInput => ("Needs you", p.blocked),
                    AgentState::Done => ("Done", p.muted),
                    AgentState::Failed => ("Failed", p.blocked),
                    AgentState::Idle => ("Idle", p.dim),
                };
                let detail = if !pane.agent_detail.is_empty() {
                    pane.agent_detail.clone()
                } else {
                    match pane.agent {
                        AgentState::Working => "running…".to_string(),
                        AgentState::NeedsInput => "waiting for input".to_string(),
                        AgentState::Done => "finished".to_string(),
                        AgentState::Failed => "failed".to_string(),
                        AgentState::Idle => String::new(),
                    }
                };
                card.child(
                    div()
                        .id(SharedString::from(format!(
                            "pane-agent-strip-{}",
                            pane.id.0
                        )))
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .bg(hsla_u32(p.term_bg, bg_alpha))
                        .border_b_1()
                        .border_color(hsla_u32(p.border, 0.7))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .h(px(26.0))
                                .px(px(10.0))
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .child(icon(
                                    agent_icon_bytes(pane).unwrap_or(TERMINAL),
                                    13.0,
                                    state_color,
                                ))
                                .child(
                                    div()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(rgb(state_color))
                                        .child(shared(state_label)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .max_w_full()
                                                .truncate()
                                                .px(px(7.0))
                                                .py(px(1.5))
                                                .rounded(px(5.0))
                                                .bg(hsla_u32(p.raised, 0.85))
                                                .text_size(px(11.0))
                                                .text_color(rgb(p.muted))
                                                .child(shared(detail)),
                                        ),
                                )
                                .when(pane.agent == AgentState::Working, |row| {
                                    row.child(render_working_progress_indicator(
                                        self.progress_phase,
                                        p.accent,
                                    ))
                                }),
                        ),
                )
            })
            .child(if let Some(img_path) = pane.image_path.clone() {
                div()
                    .id(SharedString::from(format!("image-view-{}", pane.id.0)))
                    .flex_grow(1.0)
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .bg(rgb(p.term_bg))
                    .overflow_hidden()
                    .child(
                        gpui_kit::img(std::path::PathBuf::from(img_path))
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Contain),
                    )
                    .into_any_element()
            } else if let Some(bg_img) = self
                .snapshot
                .theme
                .terminal
                .background_image
                .clone()
                .filter(|path| !path.is_empty() && std::path::Path::new(path).is_file())
            {
                let bg_img_opacity = self
                    .snapshot
                    .theme
                    .terminal
                    .background_image_opacity
                    .clamp(0.0, 1.0);
                div()
                    .relative()
                    .flex_grow(1.0)
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        gpui_kit::img(std::path::PathBuf::from(bg_img))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Cover)
                            .opacity(bg_img_opacity),
                    )
                    .child(grid_wrap)
                    .into_any_element()
            } else {
                grid_wrap.into_any_element()
            })
            .when(!pane.running && pane.remain_on_exit, |el| {
                let pid_respawn = pane.id.clone();
                let exit_label = match pane.exit_code {
                    Some(code) => format!("Process exited ({code})"),
                    None => "Process exited".to_string(),
                };
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(rgb(p.chrome))
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.muted))
                                .child(shared(exit_label)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("respawn-btn-{}", pane.id.0)))
                                .px(px(10.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(rgb(p.accent))
                                .text_size(px(11.0))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(icons::contrast_text(p.accent)))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_cmd(
                                        "pane.respawn",
                                        &[("pane", pid_respawn.0.clone())],
                                    );
                                    cx.notify();
                                }))
                                .child(shared("Respawn")),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_layout(
        &self,
        layout: &Layout,
        tab: &TabSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);

        match layout {
            Layout::Leaf { pane } => match tab.pane(pane) {
                Some(snapshot) => self.render_pane_card(snapshot, tab, cx),
                None => div().child("missing pane").into_any_element(),
            },
            Layout::Split {
                dir,
                ratio,
                first,
                second,
            } => {
                let first_el = self.render_layout(first, tab, cx);
                let second_el = self.render_layout(second, tab, cx);
                let all_panes = layout.panes();
                let anchor_pane = first
                    .panes()
                    .into_iter()
                    .next()
                    .unwrap_or(tab.focused.clone());
                let split_dir = *dir;

                // 8px Herdr gap between rounded pane cards with subtle hover drag handle.
                let divider_id = SharedString::from(format!("div-{}", anchor_pane.0));
                let mut divider = div()
                    .id(divider_id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(hsla_u32(p.accent, 0.35)));
                divider = if matches!(dir, SplitDir::Right) {
                    divider.w(px(8.0)).h_full().cursor_col_resize()
                } else {
                    divider.h(px(8.0)).w_full().cursor_row_resize()
                };
                let divider = divider.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        let (container_origin, container_span) =
                            split_container_span(&this.metrics, &all_panes, split_dir, window);
                        this.divider_drag = Some(DividerDrag {
                            pane: anchor_pane.clone(),
                            dir: split_dir,
                            container_origin,
                            container_span,
                        });
                    }),
                );

                let mut box_el = div().flex().size_full().min_w_0().min_h_0();
                if matches!(dir, SplitDir::Right) {
                    box_el = box_el.flex_row();
                } else {
                    box_el = box_el.flex_col();
                }
                box_el
                    .child(
                        div()
                            .flex()
                            .flex_grow(*ratio)
                            .flex_basis(px(0.0))
                            .min_w_0()
                            .min_h_0()
                            .child(first_el),
                    )
                    .child(divider)
                    .child(
                        div()
                            .flex()
                            .flex_grow(1.0 - *ratio)
                            .flex_basis(px(0.0))
                            .min_w_0()
                            .min_h_0()
                            .child(second_el),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_attention_popover(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();

        let mut items = Vec::new();
        for space in &self.snapshot.spaces {
            for tab in &space.tabs {
                for pane in &tab.panes {
                    if matches!(pane.agent, AgentState::NeedsInput | AgentState::Failed) {
                        items.push((space.name.clone(), tab.title.clone(), pane));
                    }
                }
            }
        }

        let mut list = div()
            .id("attention-list-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(8.0));
        if items.is_empty() && self.snapshot.pending_approvals.is_empty() {
            list = list.child(
                div()
                    .py(px(12.0))
                    .text_size(px(12.0))
                    .text_color(rgb(p.dim))
                    .child(shared("No panes waiting for input.")),
            );
        } else {
            for apr in &self.snapshot.pending_approvals {
                let id_approve = apr.id.clone();
                let id_deny = apr.id.clone();
                let detail = if apr.reason.is_empty() {
                    apr.command.clone()
                } else {
                    format!("{} · {}", apr.command, apr.reason)
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(rgb(p.raised))
                        .border_1()
                        .border_color(rgb(p.blocked))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.blocked))
                                .child(shared(format!("Approval Required · {}", apr.id))),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.foreground))
                                .child(shared(detail)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("apr-ok-{}", apr.id)))
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(rgb(p.accent))
                                        .text_size(px(11.0))
                                        .text_color(rgb(icons::contrast_text(p.accent)))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.run_cmd(
                                                "approval.approve",
                                                &[("id", id_approve.clone())],
                                            );
                                            cx.notify();
                                        }))
                                        .child(shared("Approve")),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("apr-deny-{}", apr.id)))
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(rgb(p.hover))
                                        .text_size(px(11.0))
                                        .text_color(rgb(p.muted))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.run_cmd(
                                                "approval.deny",
                                                &[("id", id_deny.clone())],
                                            );
                                            cx.notify();
                                        }))
                                        .child(shared("Deny")),
                                ),
                        ),
                );
            }
            for (space_name, tab_title, pane) in items {
                let pid_yes = pane.id.clone();
                let pid_no = pane.id.clone();
                let pid_enter = pane.id.clone();
                let pid_jump = pane.id.clone();
                let snippet = pane
                    .text()
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| l.trim().to_string())
                    .unwrap_or_default();
                let detail = if !pane.agent_detail.is_empty() {
                    pane.agent_detail.clone()
                } else {
                    "waiting for input".to_string()
                };
                let detail = if let Some(last_cmd) = pane.commands.last() {
                    let cmd_name = last_cmd.command.split_whitespace().next().unwrap_or("cmd");
                    if last_cmd.summary.is_empty() {
                        format!("{detail} · ran {cmd_name}")
                    } else {
                        format!("{detail} · ran {cmd_name} ({})", last_cmd.summary)
                    }
                } else {
                    detail
                };

                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(rgb(p.raised))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.foreground))
                                        .truncate()
                                        .child(shared(format!(
                                            "{space_name} · {tab_title} · {}",
                                            pane.title
                                        ))),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("attn-jump-{}", pane.id.0)))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(hsla_u32(p.hover, 1.0))
                                        .text_size(px(11.0))
                                        .text_color(rgb(p.muted))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.attention_open = false;
                                            this.select_pane(pid_jump.clone());
                                            cx.notify();
                                        }))
                                        .child(shared("Jump")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.blocked))
                                .truncate()
                                .child(shared(detail)),
                        )
                        .when(!snippet.is_empty(), |col| {
                            col.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(p.term_bg))
                                    .text_size(px(11.0))
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(shared(snippet)),
                            )
                        })
                        .when(pane.agent == AgentState::NeedsInput, |col| {
                            col.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "attn-yes-{}",
                                                pane.id.0
                                            )))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(p.done))
                                            .text_size(px(11.5))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x0b0e14))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_cmd(
                                                    "pane.send",
                                                    &[
                                                        ("pane", pid_yes.0.clone()),
                                                        ("text", "y\r".to_string()),
                                                    ],
                                                );
                                                this.run_cmd(
                                                    "agent.status",
                                                    &[
                                                        ("pane", pid_yes.0.clone()),
                                                        ("state", "working".to_string()),
                                                        ("detail", "approved".to_string()),
                                                    ],
                                                );
                                                cx.notify();
                                            }))
                                            .child(shared("Approve (y)")),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "attn-no-{}",
                                                pane.id.0
                                            )))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(hsla_u32(p.blocked, 0.2))
                                            .text_size(px(11.5))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(rgb(p.blocked))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_cmd(
                                                    "pane.send",
                                                    &[
                                                        ("pane", pid_no.0.clone()),
                                                        ("text", "n\r".to_string()),
                                                    ],
                                                );
                                                this.run_cmd(
                                                    "agent.status",
                                                    &[
                                                        ("pane", pid_no.0.clone()),
                                                        ("state", "working".to_string()),
                                                        ("detail", "rejected".to_string()),
                                                    ],
                                                );
                                                cx.notify();
                                            }))
                                            .child(shared("Reject (n)")),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "attn-enter-{}",
                                                pane.id.0
                                            )))
                                            .px(px(8.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(p.hover))
                                            .text_size(px(11.5))
                                            .text_color(rgb(p.foreground))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_cmd(
                                                    "pane.send_keys",
                                                    &[
                                                        ("pane", pid_enter.0.clone()),
                                                        ("keys", "enter".to_string()),
                                                    ],
                                                );
                                                cx.notify();
                                            }))
                                            .child(shared("⏎")),
                                    ),
                            )
                        }),
                );
            }
        }

        div()
            .id("attention-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.attention_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("attention-popover")
                    .absolute()
                    .top(px(46.0))
                    .right(px(12.0))
                    .w(px(380.0))
                    .max_w(px((vp_w - 24.0).max(260.0)))
                    .max_h(px((vp_h - 64.0).clamp(180.0, 480.0)))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(rgb(p.popover))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground))
                                    .child(shared("Attention Inbox")),
                            )
                            .child(
                                div()
                                    .id("attention-close")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.attention_open = false;
                                        cx.notify();
                                    }))
                                    .child(icon(CLOSE, 12.0, p.muted)),
                            ),
                    )
                    .child(list),
            )
            .into_any_element()
    }

    fn handle_crash_dialog_key(&mut self, event: &KeyDownEvent) -> bool {
        let Some(dialog) = self.crash_dialog.as_mut() else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if key == "escape" {
            let _ = crash_report::archive_report(&dialog.report.path);
            self.crash_dialog = None;
            return true;
        }
        if key == "backspace" {
            dialog.procedure.pop();
            return true;
        }
        if key == "enter" {
            dialog.procedure.push('\n');
            return true;
        }
        if !mods.control
            && !mods.platform
            && !mods.alt
            && let Some(ch) = event.keystroke.key_char.as_deref()
        {
            dialog.procedure.push_str(ch);
            return true;
        }
        true
    }

    fn render_crash_dialog(
        &self,
        dialog: &CrashDialogState,
        p: &UiPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let bg = dialog.bg.lock().map(|g| g.clone()).unwrap_or_default();
        let auth_line = match &bg.auth_status {
            Some(GhAuthStatus::LoggedIn(acct)) => format!("GitHub: {acct}"),
            Some(GhAuthStatus::NotLoggedIn) => {
                "GitHub: not signed in — sign in with GitHub to file a bug issue".to_string()
            }
            Some(GhAuthStatus::GhMissing) => {
                "GitHub CLI (`gh`) not found — use Open in Browser".to_string()
            }
            None => "Checking GitHub login status…".to_string(),
        };
        let is_logged_in = matches!(bg.auth_status, Some(GhAuthStatus::LoggedIn(_)));
        let needs_login = matches!(bg.auth_status, Some(GhAuthStatus::NotLoggedIn));
        let proc_display = if dialog.procedure.trim().is_empty() {
            "Type steps to reproduce before approving…".to_string()
        } else {
            dialog.procedure.clone()
        };

        div()
            .id("crash-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla_u32(0x000000, 0.55))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(520.0))
                    .max_w(px(620.0))
                    .p(px(16.0))
                    .rounded(px(12.0))
                    .bg(rgb(p.popover))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.blocked))
                            .child(shared("Symbiote Crash Report (Approval Required)")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .child(shared(format!(
                                "Crash file: {}\n{}",
                                dialog.report.filename, dialog.report.summary
                            ))),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground))
                            .child(shared("Procedure / Steps to Reproduce (type to edit):")),
                    )
                    .child(
                        div()
                            .p(px(8.0))
                            .rounded(px(6.0))
                            .bg(rgb(p.term_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .max_h(px(110.0))
                            .overflow_hidden()
                            .text_size(px(11.5))
                            .text_color(rgb(p.foreground))
                            .child(shared(proc_display)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(if is_logged_in { p.done } else { p.blocked }))
                            .child(shared(auth_line)),
                    )
                    .when_some(bg.submit_result.clone(), |col, res| {
                        let (msg, color) = match res {
                            Ok(url) => (format!("Issue filed: {url}"), p.done),
                            Err(err) => (format!("Failed: {err}"), p.blocked),
                        };
                        col.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(color))
                                .child(shared(msg)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("crash-dismiss-btn")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.hover))
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.foreground))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(d) = this.crash_dialog.take() {
                                            let _ = crash_report::archive_report(&d.report.path);
                                        }
                                        cx.notify();
                                    }))
                                    .child(shared("Dismiss")),
                            )
                            .when(needs_login, |row| {
                                row.child(
                                    div()
                                        .id("crash-gh-login-btn")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(hsla_u32(p.accent, 0.25))
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.foreground))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_cmd("tab.new", &[]);
                                            this.run_cmd(
                                                "pane.send",
                                                &[(
                                                    "text",
                                                    "gh auth login --web -h github.com\n".into(),
                                                )],
                                            );
                                            cx.notify();
                                        }))
                                        .child(shared("Login with GitHub")),
                                )
                                .child(
                                    div()
                                        .id("crash-gh-recheck-btn")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(p.hover))
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.foreground))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(d) = &this.crash_dialog {
                                                d.refresh_auth();
                                            }
                                            cx.notify();
                                        }))
                                        .child(shared("Recheck Login")),
                                )
                            })
                            .child(
                                div()
                                    .id("crash-browser-btn")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.hover))
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.foreground))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(d) = this.crash_dialog.take() {
                                            let tail = debug_log::read_recent_log_tail(60);
                                            let (title, body) = crash_report::format_github_issue(
                                                &d.report,
                                                &d.procedure,
                                                &tail,
                                            );
                                            let url =
                                                crash_report::github_new_issue_url(&title, &body);
                                            let opener = if cfg!(target_os = "macos") {
                                                "open"
                                            } else {
                                                "xdg-open"
                                            };
                                            let _ =
                                                std::process::Command::new(opener).arg(url).spawn();
                                            let _ = crash_report::archive_report(&d.report.path);
                                        }
                                        cx.notify();
                                    }))
                                    .child(shared("Open in Browser")),
                            )
                            .when(is_logged_in, |row| {
                                row.child(
                                    div()
                                        .id("crash-submit-btn")
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(p.accent))
                                        .text_size(px(11.5))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x0b0e14))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(d) = &this.crash_dialog {
                                                d.submit_issue();
                                            }
                                            cx.notify();
                                        }))
                                        .child(shared(if bg.submitting {
                                            "Filing Issue…"
                                        } else {
                                            "Approve & File Bug Issue"
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn space_title(&self) -> &str {
        self.active_space()
            .map(|space| space.name.as_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Symbiote")
    }

    fn dynamic_brand_header(&self) -> (String, Option<String>) {
        let title = self.space_title().to_owned();
        if cfg!(target_os = "linux") {
            return (title, None);
        }
        let Some(space) = self.active_space() else {
            return (title, None);
        };
        let subtitle = if let Some(box_id) = space.remote_box.as_deref() {
            self.snapshot
                .boxes
                .iter()
                .find(|b| b.id == box_id)
                .map(|b| format!("{} ({})", b.name, b.host))
        } else {
            self.active_tab()
                .and_then(|tab| {
                    self.ui_pane
                        .as_ref()
                        .and_then(|pid| tab.pane(pid))
                        .or_else(|| tab.pane(&tab.focused))
                })
                .and_then(|pane| {
                    pane.git_branch.clone().or_else(|| {
                        pane.cwd.as_deref().and_then(|c| {
                            std::path::Path::new(c)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(str::to_string)
                        })
                    })
                })
        };
        (title, subtitle)
    }

    fn render_app_menu_popover(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = UiPalette::from_theme(&self.snapshot.theme);
        let items: [(&'static str, &'static str); 10] = [
            ("New Tab", "tab.new"),
            ("New Space", "space.new"),
            ("New Window", "ui.window"),
            ("Split Right", "pane.split.right"),
            ("Split Down", "pane.split.down"),
            ("Toggle Zoom", "pane.zoom"),
            ("Toggle Sidebar", "ui.sidebar"),
            ("Copy Selection", "ui.copy"),
            ("Settings…", "ui.settings"),
            ("Quit Symbiote", "ui.quit"),
        ];
        let mut menu_col = div()
            .id("app-menu-popover")
            .absolute()
            .top(px(46.0))
            .left(px(14.0))
            .w(px(210.0))
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(rgb(p.popover))
            .border_1()
            .border_color(rgb(p.border))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        for (idx, (label, action_id)) in items.into_iter().enumerate() {
            menu_col = menu_col.child(
                div()
                    .id(("app-menu-item", idx))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .text_size(px(12.0))
                    .text_color(rgb(p.foreground))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.app_menu_open = false;
                        match action_id {
                            "tab.new" => this.run_cmd("tab.new", &[]),
                            "space.new" => {
                                this.open_prompt(PromptKind::NewSpace, "New space name", "")
                            }
                            "ui.window" => open_workspace_window(cx),
                            "pane.split.right" => this.split_pane(None, "right"),
                            "pane.split.down" => this.split_pane(None, "down"),
                            "pane.zoom" => this.run_cmd("pane.zoom", &[]),
                            "ui.sidebar" => this.sidebar_open = !this.sidebar_open,
                            "ui.copy" => this.copy_selection(cx),
                            "ui.settings" => {
                                this.open_settings_window(settings::SettingsTab::Appearance, cx)
                            }
                            "ui.quit" => cx.quit(),
                            _ => {}
                        }
                        cx.notify();
                    }))
                    .child(shared(label)),
            );
        }

        div()
            .id("app-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.app_menu_open = false;
                    cx.notify();
                }),
            )
            .child(menu_col)
            .into_any_element()
    }

    fn render_overlays(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);

        if let Some(menu) = &self.context_menu {
            let vp = window.viewport_size();
            let viewport = (vp.width.into(), vp.height.into());
            let entity_act = cx.entity().clone();
            let entity_dismiss = cx.entity().clone();
            return Some(menus::render_context_menu(
                menu,
                theme,
                viewport,
                move |action, _window, cx| {
                    entity_act.update(cx, |this, cx| {
                        this.execute_menu_action(action, cx);
                        cx.notify();
                    });
                },
                move |_window, cx| {
                    entity_dismiss.update(cx, |this, cx| {
                        this.context_menu = None;
                        cx.notify();
                    });
                },
            ));
        }

        if let Some(popup) = self.snapshot.popup.clone() {
            let p = UiPalette::from_theme(&self.snapshot.theme);
            return Some(
                div()
                    .id("popup-overlay-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(hsla_u32(0x000000, 0.45))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.run_cmd("popup.close", &[]);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("popup-overlay-card")
                            .w(px(520.0))
                            .max_h(px(420.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .p(px(16.0))
                            .bg(rgb(p.chrome))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(10.0))
                            .shadow_lg()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.foreground))
                                            .child(shared(popup.title)),
                                    )
                                    .child(
                                        div()
                                            .id("popup-close-btn")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(px(12.0))
                                            .text_color(rgb(p.muted))
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(rgb(p.hover)).text_color(rgb(p.foreground))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.run_cmd("popup.close", &[]);
                                                cx.notify();
                                            }))
                                            .child(shared("×")),
                                    ),
                            )
                            .when(!popup.body.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(p.foreground))
                                        .child(shared(popup.body)),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }

        if self.attention_open {
            return Some(self.render_attention_popover(window, cx));
        }

        if self.history_open {
            return Some(self.render_history_popover(window, cx));
        }

        if self.app_menu_open {
            return Some(self.render_app_menu_popover(cx));
        }

        if let Some(pane_id) = self.confirm_close_pane.clone() {
            let pid_ok = pane_id.clone();
            return Some(
                div()
                    .id("confirm-close-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(hsla_u32(0x000000, 0.45))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.confirm_close_pane = None;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("confirm-close-modal")
                            .w(px(340.0))
                            .p(px(16.0))
                            .rounded(px(12.0))
                            .bg(rgb(p.popover))
                            .border_1()
                            .border_color(rgb(p.border))
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground))
                                    .child(shared("Close running process?")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(p.muted))
                                    .child(shared(
                                        "A shell or process is still running in this pane.",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("confirm-close-cancel")
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(p.hover))
                                            .text_size(px(12.0))
                                            .text_color(rgb(p.foreground))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.confirm_close_pane = None;
                                                cx.notify();
                                            }))
                                            .child(shared("Cancel")),
                                    )
                                    .child(
                                        div()
                                            .id("confirm-close-ok")
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(p.blocked))
                                            .text_size(px(12.0))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x0b0e14))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.confirm_close_pane = None;
                                                this.run_cmd(
                                                    "pane.close",
                                                    &[("pane", pid_ok.0.clone())],
                                                );
                                                cx.notify();
                                            }))
                                            .child(shared("Close")),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(palette) = &self.palette {
            let entries = self.palette_entries(&palette.query);
            let total = entries.len();
            let active_idx = palette.cursor.min(total.saturating_sub(1));
            let window_start = active_idx.saturating_sub(4);
            let window_end = (window_start + 9).min(total);
            let vp = window.viewport_size();
            let vp_h: f32 = vp.height.into();

            let mut list = div()
                .id("palette-overlay")
                .w(px(520.0))
                .max_w_full()
                .max_h(px((vp_h - 84.0).max(200.0)))
                .p(px(14.0))
                .rounded(px(12.0))
                .bg(rgb(p.popover))
                .border_1()
                .border_color(rgb(p.border))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(36.0))
                        .px(px(10.0))
                        .gap(px(10.0))
                        .rounded(px(9.0))
                        .bg(rgb(p.term_bg))
                        .border_1()
                        .border_color(hsla_u32(mix_u32(p.border, p.foreground, 0.14), 0.78))
                        .cursor_text()
                        .child(icon(SEARCH, 15.0, p.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .overflow_hidden()
                                .when(palette.query.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(15.0))
                                            .mr(px(2.0))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(rgb(p.accent)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.8))
                                            .text_color(rgb(p.dim))
                                            .child(shared("Type a command, space, tab, or theme…")),
                                    )
                                })
                                .when(!palette.query.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.8))
                                            .text_color(rgb(p.foreground))
                                            .child(shared(palette.query.clone())),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(15.0))
                                            .ml(px(1.0))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(rgb(p.accent)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(p.dim))
                                .child(shared("Esc")),
                        ),
                );

            if entries.is_empty() {
                list = list.child(
                    div()
                        .px(px(12.0))
                        .py(px(12.0))
                        .text_size(px(12.5))
                        .text_color(rgb(p.dim))
                        .child(shared(format!("No match for \"{}\"", palette.query))),
                );
            } else {
                let mut rows = div().flex().flex_col().gap(px(2.0));
                for (offset, entry) in entries[window_start..window_end].iter().enumerate() {
                    let idx = window_start + offset;
                    let selected = idx == active_idx;
                    let act = entry.action.clone();
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("pal-row-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(30.0))
                            .px(px(9.0))
                            .gap(px(8.0))
                            .rounded(px(7.0))
                            .bg(if selected {
                                hsla_u32(p.selected, 1.0)
                            } else {
                                hsla_u32(p.popover, 0.0)
                            })
                            .hover(|s| s.bg(rgb(p.hover)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.execute_palette_action(act.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w(px(54.0))
                                    .text_size(px(11.0))
                                    .text_color(rgb(p.dim))
                                    .child(shared(entry.category)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_size(px(12.8))
                                    .text_color(rgb(if selected { p.foreground } else { p.muted }))
                                    .child(shared(entry.label.clone())),
                            )
                            .when(!entry.shortcut.is_empty(), |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(p.dim))
                                        .child(shared(entry.shortcut)),
                                )
                            }),
                    );
                }
                list = list.child(rows);
            }

            return Some(
                div()
                    .id("palette-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(56.0))
                    .px(px(16.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.palette = None;
                            cx.notify();
                        }),
                    )
                    .child(list)
                    .into_any_element(),
            );
        }

        if let Some(dialog) = &self.crash_dialog {
            return Some(self.render_crash_dialog(dialog, &p, cx));
        }

        if let Some(dialog) = &self.remote_box_dialog {
            let render_field = |id: &'static str,
                                label: &'static str,
                                value: String,
                                placeholder: &'static str,
                                field: RemoteBoxField,
                                masked: bool,
                                cx: &mut Context<Self>| {
                let is_focused = dialog.focused == field;
                let empty = value.is_empty();
                let display = if empty {
                    placeholder.to_string()
                } else if masked {
                    "•".repeat(value.chars().count())
                } else {
                    value
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(rgb(p.muted))
                            .child(shared(label)),
                    )
                    .child(
                        div()
                            .id(id)
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(rgb(p.chrome))
                            .border_1()
                            .border_color(rgb(if is_focused { p.accent } else { p.border }))
                            .cursor_text()
                            .flex()
                            .flex_row()
                            .items_center()
                            .overflow_hidden()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = &mut this.remote_box_dialog {
                                    d.focused = field;
                                    cx.notify();
                                }
                            }))
                            .when(is_focused && empty, |row| {
                                row.child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(15.0))
                                        .mr(px(2.0))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(rgb(p.accent)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .text_color(rgb(p.dim))
                                        .child(shared(display.clone())),
                                )
                            })
                            .when(!is_focused && empty, |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .text_color(rgb(p.dim))
                                        .child(shared(display.clone())),
                                )
                            })
                            .when(!empty, |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .text_color(rgb(p.foreground))
                                        .child(shared(display.clone())),
                                )
                                .when(is_focused, |r| {
                                    r.child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(15.0))
                                            .ml(px(1.0))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(rgb(p.accent)),
                                    )
                                })
                            }),
                    )
            };

            let name_field = render_field(
                "rbox-field-name",
                "Display Name",
                dialog.name.clone(),
                "e.g. prod-gpu",
                RemoteBoxField::Name,
                false,
                cx,
            );
            let host_field = render_field(
                "rbox-field-host",
                "SSH User & Host",
                dialog.host.clone(),
                "e.g. ubuntu@10.0.1.42 or host-alias",
                RemoteBoxField::Host,
                false,
                cx,
            );
            let port_field = render_field(
                "rbox-field-port",
                "Port",
                dialog.port.clone(),
                "22",
                RemoteBoxField::Port,
                false,
                cx,
            );
            let key_field = render_field(
                "rbox-field-key",
                "SSH Private Key (optional)",
                dialog.identity_file.clone(),
                "~/.ssh/id_ed25519 (leave blank for ssh-agent)",
                RemoteBoxField::IdentityFile,
                false,
                cx,
            );
            let config_field = render_field(
                "rbox-field-config",
                "OpenSSH Config (optional)",
                dialog.ssh_config.clone(),
                "~/.ssh/config-build (leave blank for the default)",
                RemoteBoxField::SshConfig,
                false,
                cx,
            );
            let pw_field = render_field(
                "rbox-field-password",
                "SSH Password (stored in OS Keychain / Keyring)",
                dialog.password.clone(),
                "Enter SSH password…",
                RemoteBoxField::Password,
                true,
                cx,
            );

            let key_active = dialog.auth == RemoteBoxAuthMode::Key;
            let pw_active = dialog.auth == RemoteBoxAuthMode::Password;
            let auto_relogin = dialog.auto_reconnect;

            let mut modal = div()
                .id("remote-box-dialog")
                .w(px(460.0))
                .max_w_full()
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(rgb(p.popover))
                .border_1()
                .border_color(rgb(p.border))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.foreground))
                                .child(shared("Add Remote Box")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(p.dim))
                                .child(shared("Tab between fields · Cmd/Ctrl+V to paste")),
                        ),
                )
                .child(name_field)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .child(div().flex_1().min_w_0().child(host_field))
                        .child(div().w(px(86.0)).flex_shrink_0().child(port_field)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(rgb(p.muted))
                                .child(shared("Authentication")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("rbox-auth-key")
                                        .flex_1()
                                        .h(px(30.0))
                                        .rounded(px(7.0))
                                        .border_1()
                                        .border_color(rgb(if key_active {
                                            p.accent
                                        } else {
                                            p.border
                                        }))
                                        .bg(rgb(if key_active { p.selected } else { p.chrome }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.0))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(rgb(if key_active {
                                            p.foreground
                                        } else {
                                            p.muted
                                        }))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(d) = &mut this.remote_box_dialog {
                                                d.auth = RemoteBoxAuthMode::Key;
                                                d.focused = RemoteBoxField::IdentityFile;
                                                cx.notify();
                                            }
                                        }))
                                        .child(shared("SSH Key / Agent")),
                                )
                                .child(
                                    div()
                                        .id("rbox-auth-password")
                                        .flex_1()
                                        .h(px(30.0))
                                        .rounded(px(7.0))
                                        .border_1()
                                        .border_color(rgb(if pw_active {
                                            p.accent
                                        } else {
                                            p.border
                                        }))
                                        .bg(rgb(if pw_active { p.selected } else { p.chrome }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.0))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(rgb(if pw_active {
                                            p.foreground
                                        } else {
                                            p.muted
                                        }))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(d) = &mut this.remote_box_dialog {
                                                d.auth = RemoteBoxAuthMode::Password;
                                                d.focused = RemoteBoxField::Password;
                                                cx.notify();
                                            }
                                        }))
                                        .child(shared("Password (Keychain)")),
                                ),
                        ),
                );

            if key_active {
                modal = modal.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(key_field))
                        .child(
                            div()
                                .id("rbox-browse-key")
                                .h(px(34.0))
                                .px(px(10.0))
                                .rounded(px(7.0))
                                .bg(rgb(p.chrome))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .text_color(rgb(p.foreground))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: Some(shared("Select SSH Private Key")),
                                    });
                                    cx.spawn(async move |view, cx| {
                                        if let Ok(Ok(Some(paths))) = rx.await
                                            && let Some(path) = paths.into_iter().next()
                                        {
                                            let _ = view.update(cx, |this, cx| {
                                                if let Some(d) = &mut this.remote_box_dialog {
                                                    d.identity_file = path.display().to_string();
                                                    cx.notify();
                                                }
                                            });
                                        }
                                    })
                                    .detach();
                                }))
                                .child(shared("Browse…")),
                        ),
                );
                modal = modal.child(config_field);
            } else {
                modal = modal.child(pw_field);
            }

            modal = modal.child(
                div()
                    .id("rbox-auto-reconnect")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(4.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = &mut this.remote_box_dialog {
                            d.auto_reconnect = !d.auto_reconnect;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(rgb(if auto_relogin { p.accent } else { p.border }))
                            .bg(rgb(if auto_relogin { p.accent } else { p.chrome }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(rgb(0x0b0e14))
                            .child(shared(if auto_relogin { "✓" } else { "" })),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(p.foreground))
                            .child(shared("Auto-relogin & keep SSH connection alive")),
                    ),
            );

            if let Some(err) = &dialog.error {
                modal = modal.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(hsla_u32(p.blocked, 0.14))
                        .border_1()
                        .border_color(hsla_u32(p.blocked, 0.4))
                        .text_size(px(11.5))
                        .text_color(rgb(p.blocked))
                        .child(shared(err.clone())),
                );
            }

            modal = modal.child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(2.0))
                    .child(
                        div()
                            .id("rbox-cancel")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(7.0))
                            .bg(rgb(p.chrome))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.remote_box_dialog = None;
                                cx.notify();
                            }))
                            .child(shared("Cancel")),
                    )
                    .child(
                        div()
                            .id("rbox-submit")
                            .px(px(14.0))
                            .py(px(6.0))
                            .rounded(px(7.0))
                            .bg(rgb(p.accent))
                            .text_size(px(12.5))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(0x0b0e14))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_remote_box_dialog();
                                cx.notify();
                            }))
                            .child(shared("Add Remote Box")),
                    ),
            );

            return Some(
                div()
                    .id("remote-box-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(hsla_u32(0x000000, 0.45))
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(56.0))
                    .px(px(16.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.remote_box_dialog = None;
                            cx.notify();
                        }),
                    )
                    .child(modal)
                    .into_any_element(),
            );
        }

        if let Some(prompt) = &self.prompt {
            let is_new_group = matches!(prompt.kind, PromptKind::NewTabGroup(..));
            let mut modal = div()
                .id("prompt-overlay")
                .w(px(380.0))
                .max_w_full()
                .p(px(14.0))
                .rounded(px(10.0))
                .bg(rgb(p.popover))
                .border_1()
                .border_color(rgb(p.border))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.foreground))
                        .child(shared(prompt.label.clone())),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(rgb(p.chrome))
                        .border_1()
                        .border_color(hsla_u32(mix_u32(p.border, p.foreground, 0.14), 0.78))
                        .cursor_text()
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .when(prompt.value.is_empty(), |row| {
                            row.child(
                                div()
                                    .w(px(1.5))
                                    .h(px(15.0))
                                    .mr(px(2.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(p.accent)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .text_color(rgb(p.dim))
                                    .child(shared("type name…")),
                            )
                        })
                        .when(!prompt.value.is_empty(), |row| {
                            row.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .text_color(rgb(p.foreground))
                                    .child(shared(prompt.value.clone())),
                            )
                            .child(
                                div()
                                    .w(px(1.5))
                                    .h(px(15.0))
                                    .ml(px(1.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(p.accent)),
                            )
                        }),
                );

            if is_new_group {
                let mut swatches = div().flex().flex_row().items_center().gap(px(8.0)).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.muted))
                        .child(shared("Color")),
                );
                for (name, hex) in icons::GROUP_SWATCHES {
                    let selected = prompt.color.eq_ignore_ascii_case(name);
                    let picked = (*name).to_string();
                    swatches = swatches.child(
                        div()
                            .id(SharedString::from(format!("prompt-grp-swatch-{name}")))
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded_full()
                            .bg(rgb(*hex))
                            .shadow_sm()
                            .border_2()
                            .border_color(if selected {
                                hsla_u32(p.foreground, 1.0)
                            } else {
                                hsla_u32(p.popover, 0.0)
                            })
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(pr) = &mut this.prompt {
                                    pr.color = picked.clone();
                                    cx.notify();
                                }
                            })),
                    );
                }
                modal = modal.child(swatches);
            }

            let modal = modal.child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(p.dim))
                    .child(shared("Enter to confirm · Esc to cancel")),
            );
            return Some(
                div()
                    .id("prompt-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(hsla_u32(0x000000, 0.45))
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(64.0))
                    .px(px(16.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.prompt = None;
                            cx.notify();
                        }),
                    )
                    .child(modal)
                    .into_any_element(),
            );
        }

        if self.settings.open {
            return Some(settings::render_settings_modal(
                &self.settings,
                theme,
                &self.themes,
                window,
                cx,
                |this| &mut this.settings,
                |this, action, cx| this.handle_settings_action(action, cx),
            ));
        }

        None
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = &self.snapshot.theme;
        let p = UiPalette::from_theme(theme);

        let pane_count: usize = self
            .snapshot
            .spaces
            .iter()
            .flat_map(|s| &s.tabs)
            .map(|t| t.panes.len())
            .sum();
        let needs = self.snapshot.needing_input();
        let mut working_count = 0usize;
        let mut working_detail = String::new();
        for space in &self.snapshot.spaces {
            for tab in &space.tabs {
                for pane in &tab.panes {
                    if pane.agent == AgentState::Working {
                        working_count += 1;
                        if working_detail.is_empty() || self.ui_pane.as_ref() == Some(&pane.id) {
                            working_detail = pane.agent_detail.clone();
                        }
                    }
                }
            }
        }
        let scrolled_up = self
            .ui_pane
            .as_ref()
            .and_then(|pid| self.snapshot.find_pane(pid))
            .map(|(_, _, pane)| pane.scrolled_up)
            .unwrap_or(0);
        let focused_pane_snap = self
            .ui_pane
            .as_ref()
            .and_then(|pid| self.snapshot.find_pane(pid))
            .map(|(_, _, pane)| pane);
        let git_dirty = focused_pane_snap.map(|p| p.git_dirty_count).unwrap_or(0);
        let git_added = focused_pane_snap.map(|p| p.git_added).unwrap_or(0);
        let git_deleted = focused_pane_snap.map(|p| p.git_deleted).unwrap_or(0);
        let changes_open = self.changes_dock.open;
        let last_cmd_summary = focused_pane_snap.and_then(|p| p.commands.last()).map(|c| {
            let name = c.command.split_whitespace().next().unwrap_or("cmd");
            if c.summary.is_empty() {
                name.to_string()
            } else {
                format!("{name} · {}", c.summary)
            }
        });
        let active_tab_sync = self.active_tab().map(|t| (t.id.clone(), t.sync_panes));
        let space_name = self
            .active_space()
            .map(|s| s.name.as_str())
            .unwrap_or("This computer");
        let cmd_hint = if cfg!(target_os = "macos") {
            "⌘K commands"
        } else {
            "Ctrl+K commands"
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(26.0))
            .flex_shrink_0()
            .px(px(12.0))
            .gap(px(14.0))
            .bg(rgb(p.chrome))
            .border_t_1()
            .border_color(rgb(p.border))
            .text_size(px(11.5))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(MONITOR, 13.0, p.muted))
                    .child(shared(space_name.to_string())),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgb(if self.connected { p.accent } else { p.blocked })),
                    )
                    .child(shared(format!(
                        "{pane_count} {}",
                        if pane_count == 1 { "pane" } else { "panes" }
                    )))
                    .when(needs > 0, |el| {
                        el.child(div().text_color(rgb(p.blocked)).child(shared(format!(
                            "· {needs} {} you",
                            if needs == 1 { "needs" } else { "need" }
                        ))))
                    })
                    .when(git_dirty > 0, |el| {
                        el.child(
                            div()
                                .id("status-changes-toggle")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(if changes_open {
                                    hsla_u32(p.accent, 0.22)
                                } else {
                                    hsla_u32(p.hover, 0.0)
                                })
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let cwd = this
                                        .ui_pane
                                        .as_ref()
                                        .and_then(|pid| this.snapshot.find_pane(pid))
                                        .and_then(|(_, _, p)| p.cwd.clone());
                                    this.changes_dock.toggle(cwd.as_deref());
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .text_color(rgb(if changes_open { p.accent } else { p.muted }))
                                        .child(shared(format!("{git_dirty} chg"))),
                                )
                                .when(git_added > 0, |r| {
                                    r.child(
                                        div()
                                            .text_color(rgb(0x4ade80))
                                            .child(shared(format!("+{git_added}"))),
                                    )
                                })
                                .when(git_deleted > 0, |r| {
                                    r.child(
                                        div()
                                            .text_color(rgb(0xf87171))
                                            .child(shared(format!("-{git_deleted}"))),
                                    )
                                }),
                        )
                    })
                    .when(git_dirty == 0, |el| {
                        el.child(
                            div()
                                .id("status-changes-toggle-clean")
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(if changes_open {
                                    hsla_u32(p.accent, 0.22)
                                } else {
                                    hsla_u32(p.hover, 0.0)
                                })
                                .text_color(rgb(if changes_open { p.accent } else { p.dim }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let cwd = this
                                        .ui_pane
                                        .as_ref()
                                        .and_then(|pid| this.snapshot.find_pane(pid))
                                        .and_then(|(_, _, p)| p.cwd.clone());
                                    this.changes_dock.toggle(cwd.as_deref());
                                    cx.notify();
                                }))
                                .child(shared("changes")),
                        )
                    })
                    .when_some(last_cmd_summary, |el, summary| {
                        el.child(
                            div()
                                .text_color(rgb(p.dim))
                                .child(shared(format!("· {summary}"))),
                        )
                    })
                    .when_some(active_tab_sync, |el, (tid, is_sync)| {
                        let next = if is_sync { "false" } else { "true" };
                        el.child(
                            div()
                                .id("status-sync-panes-toggle")
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(if is_sync {
                                    hsla_u32(p.accent, 0.25)
                                } else {
                                    hsla_u32(p.hover, 0.0)
                                })
                                .text_color(rgb(if is_sync { p.accent } else { p.dim }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_cmd(
                                        "tab.sync_panes",
                                        &[("tab", tid.0.clone()), ("enabled", next.to_string())],
                                    );
                                    cx.notify();
                                }))
                                .child(shared(if is_sync { "SYNC ON" } else { "sync" })),
                        )
                    })
                    .when(working_count > 0, |el| {
                        let label = if working_count == 1 && !working_detail.is_empty() {
                            format!("· working: {working_detail}")
                        } else {
                            format!("· {working_count} working")
                        };
                        el.child(
                            div()
                                .max_w(px(280.0))
                                .truncate()
                                .text_color(rgb(p.muted))
                                .child(shared(label)),
                        )
                    }),
            )
            .when(!self.status.is_empty(), |el| {
                el.child(
                    div()
                        .text_color(rgb(if self.status_is_error {
                            p.blocked
                        } else {
                            p.dim
                        }))
                        .child(shared(format!("· {}", self.status))),
                )
            })
            .when(scrolled_up > 0, |el| {
                el.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(4.0))
                        .bg(hsla_u32(p.accent, 0.14))
                        .text_size(px(11.0))
                        .text_color(rgb(p.accent))
                        .child(shared(format!("↑ {scrolled_up} scrolled"))),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .id("status-palette-pill")
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .text_color(rgb(p.dim))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_palette();
                        cx.notify();
                    }))
                    .child(shared(cmd_hint)),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Pull the newest daemon snapshot at paint time so terminal output is
        // shown on the frame that is actually presented.
        self.sync_from_daemon(cx);
        // Animate working borders on display frames rather than a free-running
        // timer: motion follows the monitor's refresh rate and stays locked to
        // vsync. Reduced motion freezes the border at a calm hairline.
        if self.has_working_agent() && !cx.reduce_motion() {
            self.advance_progress();
            window.request_animation_frame();
        } else {
            self.progress_elapsed = Duration::ZERO;
            self.progress_sampled_at = std::time::Instant::now();
            self.progress_phase = 0;
        }
        if self.last_window_title != self.space_title() {
            self.last_window_title = self.space_title().to_owned();
            window.set_window_title(&self.last_window_title);
        }
        let theme = &self.snapshot.theme;
        let ui_font = resolve_ui_font(&theme.fonts.ui, window.text_system());
        let p = UiPalette::from_theme(theme);
        let term_alpha = if self.active_tab().is_some() {
            theme.terminal.background_opacity.clamp(0.4, 1.0)
        } else {
            1.0
        };

        let work_body = {
            let mut box_el = div()
                .flex()
                .flex_grow(1.0)
                .size_full()
                .min_w_0()
                .min_h_0()
                .bg(hsla_u32(p.chrome, 0.0));
            if let Some(tab) = self.active_tab() {
                if let Some(zoomed_id) = &tab.zoomed
                    && let Some(zoomed_pane) = tab.pane(zoomed_id)
                {
                    box_el = box_el.child(self.render_pane_card(zoomed_pane, tab, cx));
                } else {
                    box_el = box_el.child(self.render_layout(&tab.layout, tab, cx));
                }
            } else if !self.connected {
                box_el = box_el.items_center().justify_center().child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .p_6()
                        .rounded(px(10.0))
                        .bg(rgb(p.chrome))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(app_mark(40.0))
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.foreground))
                                .child(shared("Starting Symbiote daemon")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(p.muted))
                                .child(shared("Connecting workspace runtime…")),
                        ),
                );
            } else {
                let message = if self.snapshot.spaces.is_empty() {
                    "No spaces yet — press ⌘N to create one"
                } else {
                    "Empty space — press ⌘T to open a terminal tab"
                };
                box_el = box_el.items_center().justify_center().child(
                    div()
                        .text_size(px(13.0))
                        .text_color(rgb(p.muted))
                        .child(shared(message)),
                );
            }
            box_el
        };

        let status_bar = self.render_status_bar(cx);
        let overlay = self.render_overlays(window, cx);
        let sidebar = self.render_sidebar(window, cx);
        let tabs_bar = self.render_tabs_bar(window, cx);

        div()
            .id("root")
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .bg(hsla_u32(p.canvas, term_alpha))
            .text_color(rgb(p.foreground))
            .font_family(ui_font)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_width_drag {
                    let dx = f32::from(event.position.x) - start_x;
                    this.sidebar_width = Some((start_w + dx).clamp(196.0, 420.0));
                    cx.notify();
                }
                if let Some(drag) = this.sidebar_drag {
                    let dy = f32::from(event.position.y) - drag.start_y;
                    match drag.split {
                        SidebarSplit::SpacesAgents => {
                            let max = (drag.spaces_height + drag.agents_height - 90.0).max(90.0);
                            this.sidebar_spaces_height =
                                Some((drag.spaces_height + dy).clamp(90.0, max));
                        }
                        SidebarSplit::AgentsBoxes => {
                            let max = (drag.boxes_height + drag.agents_height - 90.0).max(60.0);
                            this.sidebar_boxes_height =
                                Some((drag.boxes_height - dy).clamp(60.0, max));
                        }
                    }
                    cx.notify();
                }
                if let Some(drag) = this.divider_drag.clone()
                    && drag.container_span > 1.0
                {
                    let pos: f32 = match drag.dir {
                        SplitDir::Right => event.position.x.into(),
                        SplitDir::Down => event.position.y.into(),
                    };
                    let pct = (((pos - drag.container_origin) / drag.container_span) * 100.0)
                        .round()
                        .clamp(15.0, 85.0) as i64;
                    this.run_cmd(
                        "pane.resize_split",
                        &[("pane", drag.pane.0), ("percent", pct.to_string())],
                    );
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let finished_select = this.selecting_pane.take().is_some();
                    if finished_select
                        && this.snapshot.theme.terminal.copy_on_select
                        && this.selection.is_some_and(|s| s.anchor != s.focus)
                    {
                        this.copy_selection(cx);
                    }
                    this.mouse_reported_down = None;
                    this.last_mouse_cell = None;
                    this.divider_drag = None;
                    this.sidebar_drag = None;
                    this.sidebar_width_drag = None;
                    this.window_drag_pending = false;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.mouse_reported_down = None;
                    this.last_mouse_cell = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.mouse_reported_down = None;
                    this.last_mouse_cell = None;
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .on_action(cx.listener(|_, _: &NewWindow, _, cx| {
                open_workspace_window(cx);
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.daemon.refresh_now();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_open = !this.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| {
                let space = this
                    .active_space()
                    .map(|s| s.id.0.clone())
                    .unwrap_or_default();
                this.run_cmd("tab.new", &[("space", space)]);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewSpace, _, cx| {
                this.open_prompt(PromptKind::NewSpace, "New space", "");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewTabGroup, _, cx| {
                if let Some(space) = this.active_space() {
                    let sid = space.id.clone();
                    let tid = this.active_tab().map(|t| t.id.clone());
                    this.open_prompt(PromptKind::NewTabGroup(sid, tid), "New tab group", "");
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SplitLeft, _, cx| {
                this.split_pane(None, "left");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SplitRight, _, cx| {
                this.split_pane(None, "right");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SplitUp, _, cx| {
                this.split_pane(None, "up");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SplitDown, _, cx| {
                this.split_pane(None, "down");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ClosePane, _, cx| {
                if !this.dismiss_modal_on_close() {
                    this.close_pane(None);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(tab) = this.active_tab() {
                    let tid = tab.id.0.clone();
                    this.run_cmd("tab.close", &[("tab", tid)]);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleZoom, _, cx| {
                this.toggle_zoom(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, _, cx| {
                this.cycle_pane(true);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusPrevPane, _, cx| {
                this.cycle_pane(false);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneLeft, _, cx| {
                this.focus_pane_dir("left");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneRight, _, cx| {
                this.focus_pane_dir("right");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneUp, _, cx| {
                this.focus_pane_dir("up");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneDown, _, cx| {
                this.focus_pane_dir("down");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                if this.settings.open {
                    this.settings.tab = this.settings.tab.next();
                } else if !this.has_modal_open() {
                    this.cycle_tab("next");
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| {
                if this.settings.open {
                    this.settings.tab = this.settings.tab.previous();
                } else if !this.has_modal_open() {
                    this.cycle_tab("prev");
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextTabGroup, _, cx| {
                this.cycle_tab_group(true);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PrevTabGroup, _, cx| {
                this.cycle_tab_group(false);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FontIncrease, _, cx| {
                this.adjust_font_size(Some(1.0));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FontDecrease, _, cx| {
                this.adjust_font_size(Some(-1.0));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FontReset, _, cx| {
                this.adjust_font_size(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ClearPane, _, cx| {
                if let Some(pane) = this.ui_pane.clone() {
                    this.run_cmd("pane.clear", &[("pane", pane.0)]);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.open_settings_window(settings::SettingsTab::Appearance, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &TogglePalette, _, cx| {
                this.toggle_palette();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSearch, _, cx| {
                this.toggle_search();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleChanges, _, cx| {
                let cwd = this
                    .ui_pane
                    .as_ref()
                    .and_then(|pid| this.snapshot.find_pane(pid))
                    .and_then(|(_, _, p)| p.cwd.clone());
                this.changes_dock.toggle(cwd.as_deref());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab1, _, cx| {
                this.select_tab_index(0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab2, _, cx| {
                this.select_tab_index(1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab3, _, cx| {
                this.select_tab_index(2);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab4, _, cx| {
                this.select_tab_index(3);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab5, _, cx| {
                this.select_tab_index(4);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab6, _, cx| {
                this.select_tab_index(5);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab7, _, cx| {
                this.select_tab_index(6);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab8, _, cx| {
                this.select_tab_index(7);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab9, _, cx| {
                this.select_tab_index(8);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace1, _, cx| {
                this.select_space_index(0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace2, _, cx| {
                this.select_space_index(1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace3, _, cx| {
                this.select_space_index(2);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace4, _, cx| {
                this.select_space_index(3);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace5, _, cx| {
                this.select_space_index(4);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace6, _, cx| {
                this.select_space_index(5);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace7, _, cx| {
                this.select_space_index(6);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace8, _, cx| {
                this.select_space_index(7);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectSpace9, _, cx| {
                this.select_space_index(8);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopySelection, _, cx| {
                this.copy_selection(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PasteClipboard, _, cx| {
                this.paste_clipboard(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusWorkspaceControls, window, cx| {
                if this.focus_handle.is_focused(window) {
                    if this.sidebar_open {
                        window.focus(&this.toolbar_focus.search, cx);
                    } else {
                        window.focus(&this.toolbar_focus.add_tab, cx);
                    }
                } else {
                    window.focus_next(cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SendTab, window, cx| {
                if let Some(dialog) = this.remote_box_dialog.as_mut() {
                    dialog.next_field(true);
                } else if this.settings.open || !this.focus_handle.is_focused(window) {
                    window.focus_next(cx);
                } else if !this.has_modal_open()
                    && this
                        .ui_pane
                        .as_ref()
                        .and_then(|id| this.snapshot.find_pane(id).map(|(_, _, p)| p.running))
                        .unwrap_or(true)
                {
                    this.send_key("tab");
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SendBackTab, window, cx| {
                if let Some(dialog) = this.remote_box_dialog.as_mut() {
                    dialog.next_field(false);
                } else if this.settings.open || !this.focus_handle.is_focused(window) {
                    window.focus_prev(cx);
                } else if !this.has_modal_open()
                    && this
                        .ui_pane
                        .as_ref()
                        .and_then(|id| this.snapshot.find_pane(id).map(|(_, _, p)| p.running))
                        .unwrap_or(true)
                {
                    this.send_key("backtab");
                }
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if window.default_prevented() {
                    return;
                }
                if this.handle_crash_dialog_key(event) {
                    cx.notify();
                    return;
                }
                if this.handle_remote_box_key(event) {
                    cx.notify();
                    return;
                }
                if this.handle_palette_key(event) {
                    cx.notify();
                    return;
                }
                if this.handle_prompt_key(event) {
                    cx.notify();
                    return;
                }
                if this.handle_search_key(event) {
                    cx.notify();
                    return;
                }
                if this.changes_dock.handle_filter_key(
                    event.keystroke.key.as_str(),
                    event.keystroke.key_char.as_deref(),
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                ) {
                    cx.notify();
                    return;
                }
                let settings_key = this.settings.handle_key(event);
                if settings_key.consumed {
                    if let Some(action) = settings_key.action {
                        this.handle_settings_action(action, cx);
                    }
                    cx.notify();
                    return;
                }
                if let Some(pid) = this.confirm_close_pane.clone() {
                    match event.keystroke.key.as_str() {
                        "enter" => {
                            this.confirm_close_pane = None;
                            this.run_cmd("pane.close", &[("pane", pid.0)]);
                            cx.notify();
                        }
                        "escape" => {
                            this.confirm_close_pane = None;
                            cx.notify();
                        }
                        _ => {}
                    }
                    return;
                }
                if this.snapshot.popup.is_some() && event.keystroke.key.as_str() == "escape" {
                    this.run_cmd("popup.close", &[]);
                    cx.notify();
                    return;
                }
                if this.attention_open && event.keystroke.key.as_str() == "escape" {
                    this.attention_open = false;
                    cx.notify();
                    return;
                }
                if this.history_open && event.keystroke.key.as_str() == "escape" {
                    this.history_open = false;
                    cx.notify();
                    return;
                }
                if this.app_menu_open && event.keystroke.key.as_str() == "escape" {
                    this.app_menu_open = false;
                    cx.notify();
                    return;
                }
                if this.context_menu.is_some() && event.keystroke.key.as_str() == "escape" {
                    this.context_menu = None;
                    cx.notify();
                    return;
                }
                if !this.focus_handle.is_focused(window) {
                    if event.keystroke.key.as_str() == "escape" {
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }
                    return;
                }
                if this
                    .ui_pane
                    .as_ref()
                    .and_then(|id| this.snapshot.find_pane(id).map(|(_, _, p)| p))
                    .is_some_and(|p| !p.running)
                {
                    if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                        this.close_pane(None);
                        cx.notify();
                    }
                    return;
                }
                if !this.ime.marked_text.is_empty() {
                    return;
                }
                match encode_pty_key_chord(
                    event.keystroke.key.as_str(),
                    event.keystroke.key_char.as_deref(),
                    event.keystroke.modifiers,
                    this.snapshot.theme.terminal.option_as_alt,
                ) {
                    PtyKeyDispatch::Key(chord) => this.send_key(&chord),
                    PtyKeyDispatch::Text(text) => {
                        if !this
                            .ime
                            .consume_keydown_duplicate(&text, std::time::Instant::now())
                        {
                            this.send_text(&text);
                        }
                    }
                    PtyKeyDispatch::Ignore => {}
                }
                cx.notify();
            }))
            .when(self.sidebar_open, |root| root.child(sidebar))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(tabs_bar)
                    .when(self.agent_setup_prompt, |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(12.0))
                                .py(px(6.0))
                                .bg(hsla_u32(p.accent, 0.14))
                                .border_b_1()
                                .border_color(hsla_u32(p.accent, 0.35))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(p.foreground))
                                        .child(shared("Coding agents detected — install Symbiote hooks, MCP (`sym mcp`), and skill in one click?")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("one-click-connect-agents")
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(rgb(p.accent))
                                                .text_size(px(11.5))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(rgb(icons::contrast_text(p.accent)))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.handle_settings_action(
                                                        settings::SettingsAction::ConnectAgents,
                                                        cx,
                                                    );
                                                    cx.notify();
                                                }))
                                                .child(shared(if self.settings.agents_connecting {
                                                    "Connecting…"
                                                } else {
                                                    "Connect Agents"
                                                })),
                                        )
                                        .child(
                                            div()
                                                .id("dismiss-agent-setup")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .text_size(px(11.5))
                                                .text_color(rgb(p.muted))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.hover)))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    agent_setup::mark_setup_dismissed(
                                                        &agent_setup::home_dir(),
                                                    );
                                                    this.agent_setup_prompt = false;
                                                    cx.notify();
                                                }))
                                                .child(shared("Dismiss")),
                                        ),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .gap(px(6.0))
                            .p(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(work_body),
                            )
                            .when(self.changes_dock.open, |row| {
                                row.child(changes_dock::render_changes_dock(
                                    &self.changes_dock,
                                    &p,
                                    cx,
                                    |this, path| this.changes_dock.select_file(path),
                                    |this, tab| {
                                        let cwd = this
                                            .ui_pane
                                            .as_ref()
                                            .and_then(|pid| this.snapshot.find_pane(pid))
                                            .and_then(|(_, _, p)| p.cwd.clone());
                                        this.changes_dock.set_tab(tab, cwd.as_deref());
                                    },
                                    |this, path| this.changes_dock.open_tree_file(path),
                                    |this, path| this.changes_dock.close_open_file(&path),
                                    |this| this.changes_dock.filter_focused = true,
                                    |this| {
                                        this.changes_dock.tree_filter.clear();
                                        this.changes_dock.filter_focused = true;
                                    },
                                    |this| {
                                        let cwd = this
                                            .ui_pane
                                            .as_ref()
                                            .and_then(|pid| this.snapshot.find_pane(pid))
                                            .and_then(|(_, _, p)| p.cwd.clone());
                                        if this.changes_dock.tab == changes_dock::DockTab::Files {
                                            this.changes_dock.load_tree(cwd.as_deref());
                                        } else {
                                            this.changes_dock.refresh(cwd.as_deref());
                                        }
                                    },
                                    |this| this.changes_dock.open = false,
                                ))
                            }),
                    )
                    .child(status_bar),
            )
            .when(self.search.is_some(), |root| {
                root.child(self.render_search_bar(cx))
            })
            .when(
                self.bell_flash_until
                    .is_some_and(|until| until > std::time::Instant::now()),
                |root| {
                    root.child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_2()
                            .border_color(hsla_u32(p.accent, 0.75)),
                    )
                },
            )
            .children(overlay)
    }
}

fn split_container_span(
    metrics: &SharedMetrics,
    panes: &[PaneId],
    dir: SplitDir,
    window: &Window,
) -> (f32, f32) {
    if let Ok(guard) = metrics.lock() {
        let mut min_pos = f32::INFINITY;
        let mut max_end = f32::NEG_INFINITY;
        for id in panes {
            if let Some(m) = guard.get(id) {
                let (origin, span): (f32, f32) = match dir {
                    SplitDir::Right => (m.bounds.origin.x.into(), m.bounds.size.width.into()),
                    SplitDir::Down => (m.bounds.origin.y.into(), m.bounds.size.height.into()),
                };
                min_pos = min_pos.min(origin);
                max_end = max_end.max(origin + span);
            }
        }
        if min_pos.is_finite() && max_end > min_pos + 20.0 {
            return (min_pos, max_end - min_pos);
        }
    }
    let vp = window.viewport_size();
    match dir {
        SplitDir::Right => {
            let w: f32 = vp.width.into();
            (276.0, (w - 284.0).max(100.0))
        }
        SplitDir::Down => {
            let h: f32 = vp.height.into();
            (50.0, (h - 86.0).max(100.0))
        }
    }
}

pub fn herdr_window_options() -> WindowOptions {
    WindowOptions {
        window_background: gpui_kit::WindowBackgroundAppearance::Blurred,
        titlebar: Some(TitlebarOptions {
            title: None,
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.0), px(17.0))),
        }),
        app_owns_titlebar_drag: true,
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
macro_rules! mod_chord {
    ($k:expr) => {
        concat!("cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! mod_chord {
    ($k:expr) => {
        concat!("ctrl-shift-", $k)
    };
}

#[cfg(target_os = "macos")]
macro_rules! dir_focus_chord {
    ($k:expr) => {
        concat!("cmd-alt-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! dir_focus_chord {
    ($k:expr) => {
        concat!("ctrl-alt-", $k)
    };
}

#[cfg(target_os = "macos")]
macro_rules! space_slot_chord {
    ($k:expr) => {
        concat!("cmd-ctrl-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! space_slot_chord {
    ($k:expr) => {
        concat!("ctrl-alt-", $k)
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PtyKeyDispatch {
    Key(String),
    Text(String),
    Ignore,
}

fn named_pty_key(key: &str) -> Option<&'static str> {
    match key {
        "enter" => Some("enter"),
        "tab" => Some("tab"),
        "escape" => Some("esc"),
        "backspace" => Some("backspace"),
        "delete" => Some("delete"),
        "up" => Some("up"),
        "down" => Some("down"),
        "left" => Some("left"),
        "right" => Some("right"),
        "home" => Some("home"),
        "end" => Some("end"),
        "pageup" => Some("page-up"),
        "pagedown" => Some("page-down"),
        " " => Some("space"),
        _ => None,
    }
}

fn shifted_ascii(ch: char) -> char {
    match ch {
        'a'..='z' => ch.to_ascii_uppercase(),
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        other => other,
    }
}

fn format_modified_named(mods: gpui_kit::Modifiers, named: &str) -> String {
    if named == "tab" && mods.shift && !mods.control && !mods.alt {
        return "backtab".to_string();
    }
    let mut out = String::new();
    if mods.control {
        out.push_str("ctrl-");
    }
    if mods.alt {
        out.push_str("alt-");
    }
    if mods.shift {
        out.push_str("shift-");
    }
    out.push_str(named);
    out
}

fn encode_pty_key_chord(
    key: &str,
    key_char: Option<&str>,
    modifiers: gpui_kit::Modifiers,
    option_as_alt: bool,
) -> PtyKeyDispatch {
    let linux_mod = cfg!(not(target_os = "macos")) && modifiers.control && modifiers.shift;
    if modifiers.platform || linux_mod {
        return PtyKeyDispatch::Ignore;
    }

    let named = named_pty_key(key);

    if modifiers.control {
        if let Some(n) = named {
            return PtyKeyDispatch::Key(format_modified_named(modifiers, n));
        }
        if key.chars().count() == 1 {
            let base = key.chars().next().unwrap();
            let effective = if modifiers.shift {
                shifted_ascii(base)
            } else {
                base
            };
            let prefix = if modifiers.alt && option_as_alt {
                "ctrl-alt-"
            } else {
                "ctrl-"
            };
            return PtyKeyDispatch::Key(format!("{prefix}{effective}"));
        }
        return PtyKeyDispatch::Ignore;
    }

    if modifiers.alt {
        if option_as_alt {
            if let Some(n) = named {
                return PtyKeyDispatch::Key(format_modified_named(modifiers, n));
            }
            if key.chars().count() == 1 {
                let base = key.chars().next().unwrap();
                let effective = if modifiers.shift {
                    shifted_ascii(base)
                } else {
                    base
                };
                return PtyKeyDispatch::Key(format!("alt-{effective}"));
            }
            return PtyKeyDispatch::Ignore;
        }
        if let Some(text) = key_char {
            return PtyKeyDispatch::Text(text.to_string());
        }
        if let Some(n) = named {
            return PtyKeyDispatch::Key(n.to_string());
        }
        return PtyKeyDispatch::Ignore;
    }

    if let Some(n) = named {
        if modifiers.shift
            && matches!(
                n,
                "tab"
                    | "enter"
                    | "backspace"
                    | "space"
                    | "up"
                    | "down"
                    | "left"
                    | "right"
                    | "home"
                    | "end"
                    | "delete"
                    | "page-up"
                    | "page-down"
            )
        {
            return PtyKeyDispatch::Key(format_modified_named(modifiers, n));
        }
        return PtyKeyDispatch::Key(n.to_string());
    }

    if let Some(text) = key_char {
        return PtyKeyDispatch::Text(text.to_string());
    }

    PtyKeyDispatch::Ignore
}

fn shell_escape_path(path: &str) -> String {
    if path.is_empty() {
        return "''".to_string();
    }
    if path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '@' | ':'))
    {
        return path.to_string();
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

fn play_system_bell() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("afplay")
            .arg("/System/Library/Sounds/Tink.aiff")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("canberra-gtk-play")
            .args(["-i", "bell"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

fn send_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            esc(body),
            esc(title)
        );
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("notify-send")
            .args([title, body])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

fn open_workspace_window(cx: &mut gpui_kit::App) {
    let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
    let _ = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Symbiote".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Shell::new(window, cx)),
    );
}

fn utf16_offset_to_byte(text: &str, utf16_offset: usize) -> usize {
    let mut u16_count = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if u16_count >= utf16_offset {
            return byte_idx;
        }
        u16_count += ch.len_utf16();
    }
    text.len()
}

impl gpui_kit::EntityInputHandler for Shell {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let len_u16 = self.ime.marked_text.encode_utf16().count();
        let start = range.start.min(len_u16);
        let end = range.end.min(len_u16).max(start);
        *adjusted_range = Some(start..end);
        let b0 = utf16_offset_to_byte(&self.ime.marked_text, start);
        let b1 = utf16_offset_to_byte(&self.ime.marked_text, end);
        Some(self.ime.marked_text[b0..b1].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<gpui_kit::UTF16Selection> {
        let range = self.ime.marked_selection.clone().unwrap_or(0..0);
        Some(gpui_kit::UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        if self.ime.marked_text.is_empty() {
            None
        } else {
            Some(0..self.ime.marked_text.encode_utf16().count())
        }
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.ime.marked_text.is_empty() || self.ime.marked_selection.is_some() {
            self.ime.marked_text.clear();
            self.ime.marked_selection = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<std::ops::Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_composing = !self.ime.marked_text.is_empty();
        self.ime.marked_text.clear();
        self.ime.marked_selection = None;
        if !text.is_empty()
            && (was_composing
                || !self
                    .ime
                    .consume_ime_duplicate(text, std::time::Instant::now()))
        {
            self.send_text(text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(r) = range {
            let b0 = utf16_offset_to_byte(&self.ime.marked_text, r.start);
            let b1 = utf16_offset_to_byte(&self.ime.marked_text, r.end);
            self.ime.marked_text.replace_range(b0..b1, new_text);
        } else {
            self.ime.marked_text = new_text.to_string();
        }
        let len_u16 = self.ime.marked_text.encode_utf16().count();
        self.ime.marked_selection = Some(
            new_selected_range
                .map(|r| r.start.min(len_u16)..r.end.min(len_u16).max(r.start.min(len_u16)))
                .unwrap_or(len_u16..len_u16),
        );
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let pane_id = self.ui_pane.clone()?;
        let (_, _, pane) = self.snapshot.find_pane(&pane_id)?;
        let metrics = self.metrics.lock().ok()?.get(&pane_id).copied()?;
        let ox: f32 = metrics.bounds.origin.x.into();
        let oy: f32 = metrics.bounds.origin.y.into();
        let x = ox + metrics.padding + pane.cursor_col as f32 * metrics.cell_w;
        let y = oy + metrics.padding + pane.cursor_row as f32 * metrics.cell_h;
        let _ = element_bounds;
        Some(Bounds {
            origin: point(px(x), px(y)),
            size: size(px(metrics.cell_w.max(8.0)), px(metrics.cell_h.max(16.0))),
        })
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

pub fn bindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    let quit = "cmd-q";
    #[cfg(not(target_os = "macos"))]
    let quit = "ctrl-q";

    let ws = Some("Workspace");
    let settings_ctx = Some("Settings");

    vec![
        KeyBinding::new(quit, Quit, None),
        KeyBinding::new(mod_chord!(","), OpenSettings, None),
        KeyBinding::new(mod_chord!("c"), CopySelection, None),
        KeyBinding::new(mod_chord!("v"), PasteClipboard, None),
        KeyBinding::new("tab", SendTab, ws),
        KeyBinding::new("shift-tab", SendBackTab, ws),
        KeyBinding::new(mod_chord!("\\"), ToggleSidebar, ws),
        KeyBinding::new(mod_chord!("b"), ToggleSidebar, ws),
        KeyBinding::new("ctrl-f6", FocusWorkspaceControls, ws),
        KeyBinding::new(mod_chord!("t"), NewTab, ws),
        KeyBinding::new(mod_chord!("n"), NewSpace, ws),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-n"
            } else {
                "ctrl-shift-n"
            },
            NewWindow,
            ws,
        ),
        KeyBinding::new(mod_chord!("g"), NewTabGroup, ws),
        // 4-way directional pane splitting: Cmd+Arrow (macOS) / Ctrl+Shift+Arrow (Linux)
        KeyBinding::new(mod_chord!("left"), SplitLeft, ws),
        KeyBinding::new(mod_chord!("right"), SplitRight, ws),
        KeyBinding::new(mod_chord!("up"), SplitUp, ws),
        KeyBinding::new(mod_chord!("down"), SplitDown, ws),
        KeyBinding::new(mod_chord!("d"), SplitRight, ws),
        KeyBinding::new(dir_focus_chord!("left"), FocusPaneLeft, ws),
        KeyBinding::new(dir_focus_chord!("right"), FocusPaneRight, ws),
        KeyBinding::new(dir_focus_chord!("up"), FocusPaneUp, ws),
        KeyBinding::new(dir_focus_chord!("down"), FocusPaneDown, ws),
        KeyBinding::new(mod_chord!("w"), ClosePane, ws),
        KeyBinding::new(mod_chord!("z"), ToggleZoom, ws),
        KeyBinding::new(mod_chord!("enter"), ToggleZoom, ws),
        KeyBinding::new(mod_chord!("]"), FocusNextPane, ws),
        KeyBinding::new(mod_chord!("["), FocusPrevPane, ws),
        KeyBinding::new("ctrl-tab", NextTab, ws),
        KeyBinding::new("ctrl-shift-tab", PrevTab, ws),
        KeyBinding::new("ctrl-alt-tab", NextTabGroup, ws),
        KeyBinding::new("ctrl-alt-shift-tab", PrevTabGroup, ws),
        KeyBinding::new("ctrl-pagedown", NextTab, ws),
        KeyBinding::new("ctrl-pageup", PrevTab, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-ctrl-g", NextTabGroup, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-ctrl-shift-g", PrevTabGroup, ws),
        KeyBinding::new(mod_chord!("k"), TogglePalette, ws),
        KeyBinding::new(mod_chord!("f"), ToggleSearch, ws),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-d"
            } else {
                "ctrl-shift-d"
            },
            ToggleChanges,
            ws,
        ),
        KeyBinding::new(mod_chord!("="), FontIncrease, ws),
        KeyBinding::new(mod_chord!("+"), FontIncrease, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-=", FontIncrease, ws),
        KeyBinding::new(mod_chord!("-"), FontDecrease, ws),
        KeyBinding::new(mod_chord!("0"), FontReset, ws),
        KeyBinding::new(mod_chord!("1"), SelectTab1, ws),
        KeyBinding::new(mod_chord!("2"), SelectTab2, ws),
        KeyBinding::new(mod_chord!("3"), SelectTab3, ws),
        KeyBinding::new(mod_chord!("4"), SelectTab4, ws),
        KeyBinding::new(mod_chord!("5"), SelectTab5, ws),
        KeyBinding::new(mod_chord!("6"), SelectTab6, ws),
        KeyBinding::new(mod_chord!("7"), SelectTab7, ws),
        KeyBinding::new(mod_chord!("8"), SelectTab8, ws),
        KeyBinding::new(mod_chord!("9"), SelectTab9, ws),
        KeyBinding::new(space_slot_chord!("1"), SelectSpace1, ws),
        KeyBinding::new(space_slot_chord!("2"), SelectSpace2, ws),
        KeyBinding::new(space_slot_chord!("3"), SelectSpace3, ws),
        KeyBinding::new(space_slot_chord!("4"), SelectSpace4, ws),
        KeyBinding::new(space_slot_chord!("5"), SelectSpace5, ws),
        KeyBinding::new(space_slot_chord!("6"), SelectSpace6, ws),
        KeyBinding::new(space_slot_chord!("7"), SelectSpace7, ws),
        KeyBinding::new(space_slot_chord!("8"), SelectSpace8, ws),
        KeyBinding::new(space_slot_chord!("9"), SelectSpace9, ws),
        KeyBinding::new(mod_chord!("r"), Refresh, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-n", NewSpace, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-g", NewTabGroup, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-d", SplitDown, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-w", CloseTab, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-]", NextTab, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-[", PrevTab, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-}", NextTab, ws),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-{", PrevTab, ws),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-alt-w", CloseTab, ws),
        KeyBinding::new(mod_chord!("w"), CloseSettingsWindow, settings_ctx),
        KeyBinding::new("ctrl-tab", NextTab, settings_ctx),
        KeyBinding::new("ctrl-shift-tab", PrevTab, settings_ctx),
    ]
}

struct SettingsWindow {
    parent: gpui_kit::WeakEntity<Shell>,
    focus_handle: FocusHandle,
    settings: settings::SettingsState,
    theme: Theme,
    themes: Vec<String>,
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.clone();
        let themes = self.themes.clone();
        let settings_state = self.settings.clone();
        div()
            .id("settings-window-root")
            .key_context("Settings")
            .track_focus(&self.focus_handle)
            .w_full()
            .h_full()
            .bg(rgb(UiPalette::from_theme(&theme).canvas))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .on_action(cx.listener(|_, _: &NewWindow, _, cx| {
                open_workspace_window(cx);
            }))
            .on_action(cx.listener(|_, _: &CloseSettingsWindow, window, _| {
                window.remove_window();
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                this.settings.tab = this.settings.tab.next();
                if this.settings.tab == settings::SettingsTab::Servers {
                    this.settings.reload_endpoints();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| {
                this.settings.tab = this.settings.tab.previous();
                if this.settings.tab == settings::SettingsTab::Servers {
                    this.settings.reload_endpoints();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PasteClipboard, _, cx| {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(text) = item.text()
                {
                    let clean: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                    match this.settings.tab {
                        settings::SettingsTab::Appearance | settings::SettingsTab::Agents => {
                            this.settings.theme_query.push_str(&clean);
                        }
                        settings::SettingsTab::Typography => {
                            this.settings.font_query.push_str(&clean);
                        }
                        settings::SettingsTab::Servers => {
                            this.settings.paste_into_endpoint_draft(&clean);
                        }
                        _ => {}
                    }
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let res = this.settings.handle_key(event);
                if res.consumed {
                    if let Some(settings::SettingsAction::Close) = res.action {
                        window.remove_window();
                        return;
                    }
                    cx.notify();
                }
            }))
            .child(settings::render_settings_window(
                &settings_state,
                &theme,
                &themes,
                window,
                cx,
                |this| &mut this.settings,
                |this, action, cx| {
                    if let Some(parent) = this.parent.upgrade() {
                        parent.update(cx, |view, cx| {
                            view.handle_settings_action(action, cx);
                            this.theme = view.snapshot.theme.clone();
                            this.themes = view.themes.clone();
                            this.settings.status_note = view.settings.status_note.clone();
                            this.settings.status_is_error = view.settings.status_is_error;
                            this.settings.agents_connecting = view.settings.agents_connecting;
                            this.settings.custom_profiles = view.settings.custom_profiles.clone();
                            this.settings.active_profile = view.settings.active_profile.clone();
                            this.settings.config_path = view.settings.config_path.clone();
                            this.settings.endpoints = view.settings.endpoints.clone();
                            this.settings.active_endpoint = view.settings.active_endpoint.clone();
                            this.settings.endpoint_error = view.settings.endpoint_error.clone();
                            this.settings.endpoint_env_override =
                                view.settings.endpoint_env_override.clone();
                        });
                    }
                },
            ))
    }
}

fn is_ubuntu_linux() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    std::fs::read_to_string("/etc/os-release")
        .map(|content| {
            let lower = content.to_ascii_lowercase();
            lower.contains("id=ubuntu") || lower.contains("id_like=ubuntu")
        })
        .unwrap_or(false)
}

fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Symbiote").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Refresh", Refresh),
            MenuItem::separator(),
            MenuItem::action("Quit Symbiote", Quit),
        ]),
        Menu::new("Shell").items([
            MenuItem::action("New Tab", NewTab),
            MenuItem::action("New Tab Group", NewTabGroup),
            MenuItem::action("New Space", NewSpace),
            MenuItem::separator(),
            MenuItem::action("Split Right", SplitRight),
            MenuItem::action("Split Down", SplitDown),
            MenuItem::separator(),
            MenuItem::action("Close Pane", ClosePane),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Copy", CopySelection),
            MenuItem::action("Paste", PasteClipboard),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette…", TogglePalette),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PrevTab),
            MenuItem::action("Next Tab Group", NextTabGroup),
            MenuItem::separator(),
            MenuItem::action("Focus Next Pane", FocusNextPane),
            MenuItem::action("Focus Previous Pane", FocusPrevPane),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Zoom", ToggleZoom),
        ]),
    ]
}

pub fn run() {
    debug_log::init();
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        sync_kit_theme(&Theme::default(), cx);
        cx.bind_keys(bindings());
        if cfg!(target_os = "macos") || is_ubuntu_linux() {
            cx.set_menus(menus());
        }
        let options = WindowOptions {
            window_background: gpui_kit::WindowBackgroundAppearance::Blurred,
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1320.0), px(840.0)),
                cx,
            ))),
            window_min_size: Some(size(px(760.0), px(520.0))),
            ..herdr_window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let weak = cx.weak_entity();
                let shell = Shell::new(window, cx);
                cx.spawn(async move |_weak, cx| {
                    loop {
                        // Render pulls its own snapshot each frame; this loop
                        // only has to notice output while the window is idle.
                        let ok = weak.update(cx, |shell: &mut Shell, cx: &mut Context<Shell>| {
                            if shell.sync_from_daemon(cx) {
                                cx.notify();
                            }
                        });
                        if ok.is_err() {
                            break;
                        }
                        cx.background_executor().timer(UI_TICK).await;
                    }
                })
                .detach();
                shell
            })
        })
        .expect("failed to open the Symbiote window");
        cx.activate(true);
    });
}

fn format_relative_age(now_ms: u64, updated_ms: u64) -> String {
    if updated_ms == 0 || now_ms <= updated_ms {
        return String::new();
    }
    let mins = (now_ms - updated_ms) / 60_000;
    if mins < 1 {
        "now".into()
    } else if mins < 60 {
        format!("{mins}m")
    } else if mins < 1_440 {
        format!("{}h", mins / 60)
    } else {
        format!("{}d", mins / 1_440)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client::WorkerMsg;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::{TestQueryExt, TestWindowExt};
    use sym_protocol::{
        Cell, CursorShape, MouseMode, PaneSnapshot, SpaceSnapshot, TabGroupSnapshot, TabSnapshot,
    };

    fn test_pane(id: &str, title: &str) -> PaneSnapshot {
        PaneSnapshot {
            id: PaneId(id.to_string()),
            title: title.to_string(),
            cwd: None,
            git_branch: None,
            cols: 80,
            rows: 24,
            cells: vec![Cell::default(); 80 * 24],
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

    fn test_snapshot() -> WorkspaceSnapshot {
        let mut p1 = test_pane("p1", "zsh");
        p1.cells[0].ch = '$';
        p1.cells[1].ch = ' ';
        p1.cells[2].ch = '日';
        p1.cells[2].attrs = sym_protocol::Attrs::WIDE;
        p1.cells[3].ch = ' ';
        p1.cells[3].attrs = sym_protocol::Attrs::WIDE_SPACER;
        p1.cells[4].ch = '\u{e0b0}';
        p1.cells[5].ch = '🚀';
        p1.cells[5].attrs = sym_protocol::Attrs::WIDE;
        p1.cells[6].ch = ' ';
        p1.cells[6].attrs = sym_protocol::Attrs::WIDE_SPACER;
        let p2 = test_pane("p2", "nvim");
        WorkspaceSnapshot {
            revision: 1,
            theme: Theme::default(),
            active_space: Some(SpaceId("s1".into())),
            focused_pane: Some(PaneId("p1".into())),
            clipboard: None,
            clipboard_seq: 0,
            boxes: Vec::new(),
            buffers: Vec::new(),
            popup: None,
            pending_approvals: Vec::new(),
            spaces: vec![SpaceSnapshot {
                id: SpaceId("s1".into()),
                name: "main".into(),
                remote_box: None,
                active_tab: Some(TabId("t1".into())),
                groups: Vec::new(),
                tabs: vec![
                    TabSnapshot {
                        id: TabId("t1".into()),
                        title: "shell".into(),
                        group: None,
                        layout: Layout::Leaf {
                            pane: PaneId("p1".into()),
                        },
                        focused: PaneId("p1".into()),
                        zoomed: None,
                        sync_panes: false,
                        panes: vec![p1],
                    },
                    TabSnapshot {
                        id: TabId("t2".into()),
                        title: "editor".into(),
                        group: None,
                        layout: Layout::Leaf {
                            pane: PaneId("p2".into()),
                        },
                        focused: PaneId("p2".into()),
                        zoomed: None,
                        sync_panes: false,
                        panes: vec![p2],
                    },
                ],
            }],
        }
    }

    #[gpui_kit::test]
    fn typing_shortcuts_and_titlebar_clicks_work(cx: &mut TestAppContext) {
        let (daemon, rx) = DaemonHandle::mock(test_snapshot());
        let (win_handle, shell_entity) = cx.update(|cx| {
            gpui_kit::init(cx);
            sync_kit_theme(&Theme::default(), cx);
            cx.bind_keys(bindings());
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1240.0), px(800.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut shell = Shell::with_daemon(daemon, window, cx);
                        shell.sync_from_daemon(cx);
                        shell
                    })
                },
            )
            .expect("open test window")
        });

        let drain_invokes = || -> Vec<(String, Vec<(String, String)>)> {
            let mut out = Vec::new();
            while let Ok(msg) = rx.try_recv() {
                if let WorkerMsg::Invoke { command, args } = msg {
                    out.push((command, args));
                }
            }
            out
        };
        let _ = drain_invokes();

        cx.update_window(win_handle, |_, window, cx| {
            // 1. Typing & enter on launch without clicking first.
            window.input("hi", cx);
            window.press("enter", cx);

            let sent = drain_invokes();
            assert!(
                sent.iter().any(
                    |(c, a)| c == "pane.send" && a.iter().any(|(k, v)| k == "text" && v == "h")
                ),
                "expected pane.send 'h', got {sent:?}"
            );
            assert!(
                sent.iter().any(|(c, a)| c == "pane.send_keys"
                    && a.iter().any(|(k, v)| k == "keys" && v == "enter")),
                "expected pane.send_keys 'enter', got {sent:?}"
            );

            // 2. Keyboard shortcuts for a new tab and a split.
            window.press(mod_chord!("t"), cx);
            window.press(mod_chord!("d"), cx);
            let shortcuts = drain_invokes();
            assert!(
                shortcuts.iter().any(|(c, _)| c == "tab.new"),
                "expected tab.new from shortcut, got {shortcuts:?}"
            );
            assert!(
                shortcuts
                    .iter()
                    .any(|(c, a)| c == "pane.split"
                        && a.iter().any(|(k, v)| k == "dir" && v == "right")),
                "expected pane.split right from shortcut, got {shortcuts:?}"
            );

            // 3. Titlebar button clicks (add-tab-btn, tab-t2, theme-btn, toggle-sidebar).
            window.click("add-tab-btn", cx);
            window.click("tab-t2", cx);
            window.click("theme-btn", cx);
            window.click("toggle-sidebar", cx);
            window.click("toggle-sidebar-top", cx);
            window.click("toggle-sidebar", cx);
            let clicks = drain_invokes();
            assert!(
                clicks.iter().any(|(c, _)| c == "tab.new"),
                "expected tab.new from add-tab-btn click, got {clicks:?}"
            );
            assert!(
                clicks.iter().any(
                    |(c, a)| c == "tab.focus" && a.iter().any(|(k, v)| k == "tab" && v == "t2")
                ),
                "expected tab.focus t2 from tab-t2 click, got {clicks:?}"
            );

            // 4. Rune-style Cmd+2 tab slot switching & Herdr Cmd+K palette.
            window.press(mod_chord!("2"), cx);
            window.press(mod_chord!("k"), cx);
            window.input("split down", cx);
            window.press("enter", cx);
            let slot_and_pal = drain_invokes();
            assert!(
                slot_and_pal.iter().any(
                    |(c, a)| c == "tab.focus" && a.iter().any(|(k, v)| k == "tab" && v == "t2")
                ),
                "expected tab.focus t2 from shortcut, got {slot_and_pal:?}"
            );
            assert!(
                slot_and_pal
                    .iter()
                    .any(|(c, a)| c == "pane.split"
                        && a.iter().any(|(k, v)| k == "dir" && v == "down")),
                "expected pane.split down from Cmd+K palette, got {slot_and_pal:?}"
            );

            // 5. Typing still works after clicking pane grid, and theme-btn opens picker.
            window.click("grid-p2", cx);
            window.input("x", cx);
            window.click("theme-btn", cx);
            let after_grid = drain_invokes();
            assert!(
                after_grid.iter().any(
                    |(c, a)| c == "pane.send" && a.iter().any(|(k, v)| k == "text" && v == "x")
                ),
                "expected pane.send 'x' after clicking grid-p2, got {after_grid:?}"
            );
        })
        .expect("update test window");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.settings_window.is_some(),
                "theme-btn click should open settings window"
            );
            assert!(
                !shell.sidebar_open,
                "toggle-sidebar click should toggle sidebar"
            );
        });
    }

    fn open_test_shell(
        cx: &mut TestAppContext,
        snapshot: WorkspaceSnapshot,
    ) -> (
        gpui_kit::AnyWindowHandle,
        gpui_kit::Entity<Shell>,
        std::sync::mpsc::Receiver<WorkerMsg>,
    ) {
        let (daemon, rx) = DaemonHandle::mock(snapshot);
        let (win_handle, shell_entity) = cx.update(|cx| {
            gpui_kit::init(cx);
            sync_kit_theme(&Theme::default(), cx);
            cx.bind_keys(bindings());
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut shell = Shell::with_daemon(daemon, window, cx);
                        shell.sync_from_daemon(cx);
                        shell
                    })
                },
            )
            .expect("open test window")
        });
        (win_handle, shell_entity, rx)
    }

    fn drain_worker_invokes(
        rx: &std::sync::mpsc::Receiver<WorkerMsg>,
    ) -> Vec<(String, Vec<(String, String)>)> {
        let mut out = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let WorkerMsg::Invoke { command, args } = msg {
                out.push((command, args));
            }
        }
        out
    }

    #[gpui_kit::test]
    fn working_border_phase_follows_wall_clock_and_resets_when_idle(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (daemon, _rx) = DaemonHandle::mock(test_snapshot());
        let mut shell_entity = None;
        let _win = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(800.0), px(600.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    let entity = cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.sync_from_daemon(cx);
                        s
                    });
                    shell_entity = Some(entity.clone());
                    entity
                },
            )
            .expect("open window")
        });
        let shell_entity = shell_entity.expect("shell entity");

        shell_entity.update(cx, |shell, _| {
            shell.snapshot.spaces[0].tabs[0].panes[0].agent = AgentState::Working;
            assert!(shell.has_working_agent());

            // Halfway through the 2.4 s orbit the comet sits on the far side.
            shell.progress_elapsed = Duration::from_millis(1200);
            shell.progress_sampled_at = std::time::Instant::now();
            shell.advance_progress();
            assert_eq!(shell.progress_phase, WORKING_BORDER_STEPS / 2);

            // An orbit plus a bit wraps back around instead of drifting.
            shell.progress_elapsed = Duration::from_secs_f64(WORKING_BORDER_ORBIT_SECS + 0.6);
            shell.progress_sampled_at = std::time::Instant::now();
            shell.advance_progress();
            assert_eq!(shell.progress_phase, 75);

            // With nothing working the clock resets so the next session
            // starts the comet from the top again.
            shell.snapshot.spaces[0].tabs[0].panes[0].agent = AgentState::Idle;
            shell.advance_progress();
            assert_eq!(shell.progress_elapsed, Duration::ZERO);
        });
    }

    #[gpui_kit::test]
    fn context_menus_open_execute_and_dismiss(cx: &mut TestAppContext) {
        let mut snap = test_snapshot();
        snap.spaces[0].tabs[0].group = Some(TabGroupId("g1".into()));
        snap.spaces[0].groups.push(TabGroupSnapshot {
            id: TabGroupId("g1".into()),
            title: "dev".into(),
            color: "cyan".into(),
            collapsed: false,
        });
        snap.spaces[0].tabs[0].group = Some(TabGroupId("g1".into()));

        let (win_handle, shell_entity, rx) = open_test_shell(cx, snap);
        let _ = drain_worker_invokes(&rx);

        cx.update_window(win_handle, |_, window, cx| {
            // 1. Tab right-click -> Duplicate Tab.
            window.right_click("tab-t1", cx);
            assert!(window.try_find("context-menu-card").is_some());
            window.click("ctx-tab-duplicate-1", cx);
            let after_tab = drain_worker_invokes(&rx);
            assert!(
                after_tab.iter().any(|(c, a)| {
                    c == "tab.duplicate" && a.iter().any(|(k, v)| k == "tab" && v == "t1")
                }),
                "expected tab.duplicate t1, got {after_tab:?}"
            );
            assert!(window.try_find("context-menu-card").is_none());

            // 2. TabGroup right-click -> Collapse Group.
            window.right_click("grp-col-g1", cx);
            assert!(window.try_find("context-menu-card").is_some());
            window.click("ctx-group-collapse-1", cx);
            let after_grp = drain_worker_invokes(&rx);
            assert!(
                after_grp.iter().any(|(c, a)| {
                    c == "tab_group.collapse" && a.iter().any(|(k, v)| k == "group" && v == "g1")
                }),
                "expected tab_group.collapse g1, got {after_grp:?}"
            );

            // 3. Pane header right-click -> Escape dismiss.
            window.right_click("grid-p1", cx);
            assert!(window.try_find("context-menu-card").is_some());
            window.press("escape", cx);
            assert!(window.try_find("context-menu-card").is_none());

            // 4. Space right-click -> backdrop click dismiss.
            window.right_click("space-s1", cx);
            assert!(window.try_find("context-menu-card").is_some());
            window.click_at("context-menu-backdrop", point(px(10.0), px(10.0)), cx);
            assert!(window.try_find("context-menu-card").is_none());
        })
        .expect("update window");

        shell_entity.read_with(cx, |shell, _| {
            assert!(shell.context_menu.is_none());
        });
    }

    #[gpui_kit::test]
    fn mouse_reporting_vs_shift_text_selection(cx: &mut TestAppContext) {
        let mut snap = test_snapshot();
        snap.spaces[0].tabs[0].panes[0].mouse_mode = MouseMode::Click;
        snap.spaces[0].tabs[0].panes[0].mouse_sgr = true;

        let (win_handle, shell_entity, rx) = open_test_shell(cx, snap);
        let _ = drain_worker_invokes(&rx);

        cx.update_window(win_handle, |_, window, cx| {
            // Left click inside mouse-reporting pane sends SGR press + release, no local selection.
            window.click("grid-p1", cx);
            let click_cmds = drain_worker_invokes(&rx);
            let sends: Vec<&str> = click_cmds
                .iter()
                .filter(|(c, _)| c == "pane.send")
                .filter_map(|(_, a)| a.iter().find(|(k, _)| k == "text").map(|(_, v)| v.as_str()))
                .collect();
            assert!(
                sends
                    .iter()
                    .any(|s| s.starts_with("\x1b[<0;") && s.ends_with('M')),
                "expected SGR mouse press, got {sends:?}"
            );
            assert!(
                sends
                    .iter()
                    .any(|s| s.starts_with("\x1b[<0;") && s.ends_with('m')),
                "expected SGR mouse release, got {sends:?}"
            );

            // Scroll wheel inside mouse-reporting pane sends SGR wheel up instead of pane.scroll.
            window.scroll(
                "grid-p1",
                gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(28.0))),
                cx,
            );
            let scroll_cmds = drain_worker_invokes(&rx);
            assert!(
                !scroll_cmds.iter().any(|(c, _)| c == "pane.scroll"),
                "mouse reporting should intercept scroll instead of pane.scroll"
            );
            assert!(
                scroll_cmds.iter().any(|(c, a)| {
                    c == "pane.send"
                        && a.iter()
                            .any(|(k, v)| k == "text" && v.contains("\x1b[<64;"))
                }),
                "expected SGR wheel up sequence, got {scroll_cmds:?}"
            );
        })
        .expect("update window");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.selection.is_none(),
                "mouse reporting click should not start local text selection"
            );
        });

        // Holding Shift overrides mouse reporting and creates a local text selection.
        cx.update_window(win_handle, |_, window, cx| {
            window.click_with_modifiers("grid-p1", gpui_kit::Modifiers::shift(), cx);
            let shift_cmds = drain_worker_invokes(&rx);
            assert!(
                !shift_cmds.iter().any(|(c, _)| c == "pane.send"),
                "Shift-click should suppress mouse reporting, got {shift_cmds:?}"
            );
        })
        .expect("shift click window");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.selection.is_some(),
                "Shift-click should start local text selection"
            );
        });
    }

    #[gpui_kit::test]
    fn drag_reorder_tabs_spaces_and_osc52_clipboard(cx: &mut TestAppContext) {
        let mut snap = test_snapshot();
        snap.clipboard = Some("osc52-copied-text".into());
        snap.clipboard_seq = 1;
        snap.spaces.push(SpaceSnapshot {
            id: SpaceId("s2".into()),
            name: "docs".into(),
            remote_box: None,
            active_tab: Some(TabId("t3".into())),
            groups: Vec::new(),
            tabs: vec![TabSnapshot {
                id: TabId("t3".into()),
                title: "notes".into(),
                group: None,
                layout: Layout::Leaf {
                    pane: PaneId("p3".into()),
                },
                focused: PaneId("p3".into()),
                zoomed: None,
                sync_panes: false,
                panes: vec![test_pane("p3", "nvim")],
            }],
        });

        let (win_handle, _shell_entity, rx) = open_test_shell(cx, snap);
        let _ = drain_worker_invokes(&rx);

        cx.update(|cx| {
            let clip = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(clip.as_deref(), Some("osc52-copied-text"));
        });

        cx.update_window(win_handle, |_, window, cx| {
            // Normal click focuses tab without emitting tab.move.
            window.click("tab-t2", cx);
            let click_cmds = drain_worker_invokes(&rx);
            assert!(
                click_cmds.iter().any(|(c, _)| c == "tab.focus"),
                "expected tab.focus on normal click"
            );
            assert!(
                !click_cmds.iter().any(|(c, _)| c == "tab.move"),
                "normal click must not trigger tab.move"
            );

            // Dragging tab-t1 onto tab-t2 emits tab.move.
            window.drag_to("tab-t1", "tab-t2", cx);
            let tab_drag_cmds = drain_worker_invokes(&rx);
            assert!(
                tab_drag_cmds.iter().any(|(c, a)| {
                    c == "tab.move"
                        && a.iter().any(|(k, v)| k == "tab" && v == "t1")
                        && a.iter().any(|(k, v)| k == "index" && v == "1")
                }),
                "expected tab.move t1 -> index 1, got {tab_drag_cmds:?}"
            );

            // Dragging space-s1 onto space-s2 emits space.move.
            window.drag_to("space-s1", "space-s2", cx);
            let space_drag_cmds = drain_worker_invokes(&rx);
            assert!(
                space_drag_cmds.iter().any(|(c, a)| {
                    c == "space.move"
                        && a.iter().any(|(k, v)| k == "space" && v == "s1")
                        && a.iter().any(|(k, v)| k == "index" && v == "1")
                }),
                "expected space.move s1 -> index 1, got {space_drag_cmds:?}"
            );
        })
        .expect("update drag window");
    }

    #[gpui_kit::test]
    fn sidebar_sections_resize_by_dragging_dividers(cx: &mut TestAppContext) {
        let (win_handle, shell_entity, _rx) = open_test_shell(cx, test_snapshot());

        shell_entity.read_with(cx, |shell, _| {
            assert_eq!(shell.sidebar_spaces_height, None);
            assert_eq!(shell.sidebar_boxes_height, None);
        });

        let (before_spaces, after_spaces, spaces_height) = cx
            .update_window(win_handle, |_, window, cx| {
                let before = f32::from(window.find("spaces-scroll").bounds().size.height);
                let divider = window.find("sidebar-divider-spaces").bounds();
                window.drag(
                    divider.center(),
                    point(divider.center().x, divider.center().y + px(60.0)),
                    cx,
                );
                let after = f32::from(window.find("spaces-scroll").bounds().size.height);
                (before, after, after - before)
            })
            .expect("drag spaces divider");

        assert!(
            spaces_height > 20.0,
            "dragging the spaces divider down should grow the spaces list (before {before_spaces}, after {after_spaces})"
        );
        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.sidebar_spaces_height.is_some_and(|h| h > 90.0),
                "spaces section height should be recorded, got {:?}",
                shell.sidebar_spaces_height
            );
            assert!(shell.sidebar_drag.is_none(), "drag ends on mouse up");
        });

        cx.update_window(win_handle, |_, window, cx| {
            let handle = window.find("sidebar-width-handle").bounds();
            window.drag(
                handle.center(),
                point(handle.center().x + px(48.0), handle.center().y),
                cx,
            );
        })
        .expect("drag sidebar width handle");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.sidebar_width.is_some_and(|w| w > 280.0),
                "sidebar width should grow when dragging the right-edge handle, got {:?}",
                shell.sidebar_width
            );
            assert!(shell.sidebar_width_drag.is_none(), "drag ends on mouse up");
        });
    }

    #[gpui_kit::test]
    fn settings_shortcut_palette_and_theme_font_actions_emit_commands(cx: &mut TestAppContext) {
        let (win_handle, shell_entity, rx) = open_test_shell(cx, test_snapshot());
        let _ = drain_worker_invokes(&rx);

        cx.update_window(win_handle, |_, window, cx| {
            // 1. Cmd-, opens Settings on Appearance; Escape closes it.
            window.press(mod_chord!(","), cx);
        })
        .expect("open settings via shortcut");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.settings_window.is_some(),
                "settings shortcut should open settings window"
            );
            assert_eq!(shell.settings.tab, settings::SettingsTab::Appearance);
        });

        cx.update_window(win_handle, |_, window, cx| {
            window.press("escape", cx);
        })
        .expect("close settings via escape");

        shell_entity.read_with(cx, |shell, _| {
            assert!(!shell.settings.open, "escape should close settings");
        });

        cx.update_window(win_handle, |_, window, cx| {
            // 2. Command Palette "Settings…" opens Settings.
            window.press(mod_chord!("k"), cx);
            window.input("settings", cx);
            window.press("enter", cx);
        })
        .expect("open settings via command palette");

        shell_entity.read_with(cx, |shell, _| {
            assert!(shell.settings.open, "Cmd+K Settings… should open settings");
        });

        cx.update_window(win_handle, |_, window, cx| {
            // 3. Pick a theme, switch to Typography, step size & pick a font.
            window.click("settings-theme-symbiote-day", cx);
            window.click("settings-tab-typography", cx);
            window.click("settings-font-inc", cx);
            window.click("settings-font-opt-0", cx);
        })
        .expect("interact with settings tabs, theme, and font");

        let cmds = drain_worker_invokes(&rx);
        assert!(
            cmds.iter().any(|(c, a)| {
                c == "theme.set" && a.iter().any(|(k, v)| k == "name" && v == "symbiote-day")
            }),
            "expected theme.set symbiote-day, got {cmds:?}"
        );
        assert!(
            cmds.iter().any(|(c, a)| {
                c == "theme.font" && a.iter().any(|(k, v)| k == "size" && v == "14")
            }),
            "expected theme.font size 14 after increment, got {cmds:?}"
        );
        assert!(
            cmds.iter().filter(|(c, _)| c == "theme.font").count() >= 2,
            "expected second theme.font from picking font row, got {cmds:?}"
        );

        // 4. Top-right Settings button toggles Settings cleanly.
        cx.update_window(win_handle, |_, window, cx| {
            window.click("settings-close-btn", cx);
            window.click("theme-btn", cx);
        })
        .expect("reopen via top-right settings button");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.settings_window.is_some(),
                "theme-btn click should open settings window"
            );
            assert!(
                (shell.snapshot.theme.fonts.mono_size - 14.0).abs() < 0.01,
                "font size should update to 14pt"
            );
        });

        cx.update_window(win_handle, |_, window, cx| {
            window.click("theme-btn", cx);
        })
        .expect("toggle closed via top-right settings button");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                !shell.settings.open,
                "theme-btn click should close open settings"
            );
        });
    }

    #[gpui_kit::test]
    fn drag_reorder_tab_groups_and_swatch_color_menu(cx: &mut TestAppContext) {
        let mut snap = test_snapshot();
        snap.spaces[0].tabs[0].group = Some(TabGroupId("g1".into()));
        snap.spaces[0].groups.push(TabGroupSnapshot {
            id: TabGroupId("g1".into()),
            title: "core".into(),
            color: "blue".into(),
            collapsed: false,
        });
        snap.spaces[0].groups.push(TabGroupSnapshot {
            id: TabGroupId("g2".into()),
            title: "build".into(),
            color: "cyan".into(),
            collapsed: false,
        });
        snap.spaces[0].tabs[1].group = Some(TabGroupId("g2".into()));

        let (win_handle, shell_entity, rx) = open_test_shell(cx, snap);
        let _ = drain_worker_invokes(&rx);

        cx.update_window(win_handle, |_, window, cx| {
            window.drag_to("grp-col-g1", "grp-pill-g2", cx);
            let drag_cmds = drain_worker_invokes(&rx);
            assert!(
                drag_cmds.iter().any(|(c, a)| {
                    c == "tab_group.move"
                        && a.iter().any(|(k, v)| k == "group" && v == "g1")
                        && a.iter().any(|(k, v)| k == "index" && v == "1")
                }),
                "expected tab_group.move g1 -> 1, got {drag_cmds:?}"
            );
        })
        .expect("drag_to group");

        shell_entity.update(cx, |shell, cx| {
            shell.open_context_menu(
                menus::MenuTarget::TabGroup(TabGroupId("g1".into())),
                gpui_kit::Point {
                    x: px(120.0),
                    y: px(60.0),
                },
            );
            cx.notify();
        });

        cx.update_window(win_handle, |_, window, cx| {
            window.click("ctx-group-swatch-rose", cx);
            let swatch_cmds = drain_worker_invokes(&rx);
            assert!(
                swatch_cmds.iter().any(|(c, a)| {
                    c == "tab_group.color"
                        && a.iter().any(|(k, v)| k == "group" && v == "g1")
                        && a.iter().any(|(k, v)| k == "color" && v == "rose")
                }),
                "expected tab_group.color g1 rose, got {swatch_cmds:?}"
            );
        })
        .expect("click swatch");
    }

    #[gpui_kit::test]
    fn workspace_toolbar_controls_have_accessible_names_and_keyboard_activation(
        cx: &mut TestAppContext,
    ) {
        let (win_handle, shell_entity, _) = open_test_shell(cx, test_snapshot());
        cx.update_window(win_handle, |_, window, cx| {
            window.render_frame(cx);

            for label in [
                "Create new tab",
                "Open Attention Inbox",
                "Open Settings",
                "Search commands",
            ] {
                assert_eq!(
                    window.find_by_label(label).role(),
                    Some(gpui_kit::Role::Button),
                    "{label} should be exposed as a named button"
                );
            }

            let initial_focus = window.focused(cx).expect("workspace initially focused");
            window.press("ctrl-f6", cx);
            let search_focus = window.focused(cx).expect("toolbar control focused");
            assert!(!initial_focus.is_focused(window));
            assert!(search_focus.is_focused(window));
            window.press("enter", cx);
        })
        .expect("focus and activate the Search toolbar control");

        shell_entity.read_with(cx, |shell, _| {
            assert!(
                shell.palette.is_some(),
                "Enter on the keyboard-focused Search control should open the command palette"
            );
        });
    }

    #[gpui_kit::test]
    fn toolbar_tab_navigation_activates_add_tab_and_split_controls(cx: &mut TestAppContext) {
        let (win_handle, _, rx) = open_test_shell(cx, test_snapshot());
        cx.update_window(win_handle, |_, window, cx| {
            window.render_frame(cx);
            window.press("ctrl-f6", cx);
            window.press("tab", cx);
            window.press("enter", cx);
        })
        .expect("focus and activate the Add Tab toolbar control");
        let new_tab = drain_worker_invokes(&rx);
        assert!(
            new_tab.iter().any(|(command, _)| command == "tab.new"),
            "Enter on the keyboard-focused Add Tab control should create a tab: {new_tab:?}"
        );
    }

    #[test]
    fn pty_key_chord_encoding_handles_option_ctrl_and_shift_modifiers() {
        let alt = gpui_kit::Modifiers {
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            encode_pty_key_chord("left", None, alt, true),
            PtyKeyDispatch::Key("alt-left".into())
        );
        assert_eq!(
            encode_pty_key_chord("backspace", None, alt, true),
            PtyKeyDispatch::Key("alt-backspace".into())
        );
        assert_eq!(
            encode_pty_key_chord("a", Some("å"), alt, false),
            PtyKeyDispatch::Text("å".into())
        );

        let alt_shift = gpui_kit::Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode_pty_key_chord(".", Some("˘"), alt_shift, true),
            PtyKeyDispatch::Key("alt->".into())
        );

        let ctrl = gpui_kit::Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(
            encode_pty_key_chord(" ", Some(" "), ctrl, true),
            PtyKeyDispatch::Key("ctrl-space".into())
        );
        assert_eq!(
            encode_pty_key_chord("left", None, ctrl, true),
            PtyKeyDispatch::Key("ctrl-left".into())
        );

        let shift = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode_pty_key_chord("right", None, shift, true),
            PtyKeyDispatch::Key("shift-right".into())
        );
    }

    #[gpui_kit::test]
    fn modals_protect_pty_from_tab_paste_close_and_ctrl_tab(cx: &mut TestAppContext) {
        let (win_handle, shell_entity, rx) = open_test_shell(cx, test_snapshot());
        let _ = drain_worker_invokes(&rx);

        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("secret-filter".into()));
        });
        shell_entity.update(cx, |shell, cx| {
            shell.open_settings(settings::SettingsTab::Appearance);
            cx.notify();
        });

        let paste_cmd = if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-shift-v"
        };
        let close_cmd = if cfg!(target_os = "macos") {
            "cmd-w"
        } else {
            "ctrl-shift-w"
        };

        cx.update_window(win_handle, |_, window, cx| {
            window.render_frame(cx);
            window.press("tab", cx);
            window.press("ctrl-tab", cx);
            window.press(paste_cmd, cx);
        })
        .expect("interact with open settings modal");

        let leaked = drain_worker_invokes(&rx);
        assert!(
            leaked.is_empty(),
            "Tab / Ctrl+Tab / Paste in settings modal must not invoke PTY commands: {leaked:?}"
        );
        shell_entity.read_with(cx, |shell, _| {
            assert_eq!(shell.settings.tab, settings::SettingsTab::Typography);
            assert_eq!(shell.settings.font_query, "secret-filter");
        });

        cx.update_window(win_handle, |_, window, cx| {
            window.press(close_cmd, cx);
        })
        .expect("press close shortcut while settings modal open");
        let after_close = drain_worker_invokes(&rx);
        assert!(
            after_close.is_empty(),
            "Close shortcut must dismiss modal rather than closing background pane: {after_close:?}"
        );
        shell_entity.read_with(cx, |shell, _| {
            assert!(!shell.settings.open);
        });
    }

    #[gpui_kit::test]
    fn micro_scroll_accumulates_and_empty_cells_re_request_viewport(cx: &mut TestAppContext) {
        let mut snap = test_snapshot();
        snap.spaces[0].tabs[0].panes[0].scrollback = 50;
        let (win_handle, shell_entity, rx) = open_test_shell(cx, snap.clone());
        let _ = drain_worker_invokes(&rx);

        // Micro-scrolls under 14px should not trigger `pane.scroll` immediately.
        shell_entity.update(cx, |shell, _| {
            let pid = PaneId("p1".into());
            let ev = gpui_kit::ScrollEvent::default();
            assert!(!shell.handle_pane_scroll(&pid, &ev, 6.0));
            assert!(!shell.handle_pane_scroll(&pid, &ev, 5.0));
            assert!(shell.handle_pane_scroll(&pid, &ev, 4.0));
        });
        let cmds = drain_worker_invokes(&rx);
        assert!(
            cmds.iter().any(|(c, args)| {
                c == "pane.scroll" && args.iter().any(|(k, v)| k == "lines" && v == "1")
            }),
            "accumulated 15px delta should emit 1-line scroll: {cmds:?}"
        );

        // Active tab with empty cells (desync) should re-trigger RefreshNow.
        snap.revision = 42;
        snap.spaces[0].tabs[0].panes[0].cells.clear();
        let (daemon, rx2) = DaemonHandle::mock(snap);
        let win2 = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(800.0), px(600.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.sync_from_daemon(cx);
                        s
                    })
                },
            )
            .expect("open window")
        });
        let _ = win_handle;
        let _ = win2;
        let msgs: Vec<WorkerMsg> = std::iter::from_fn(|| rx2.try_recv().ok()).collect();
        assert!(
            msgs.iter().any(|m| matches!(m, WorkerMsg::RefreshNow)),
            "empty cells on active tab should trigger RefreshNow: {msgs:?}"
        );
    }

    #[gpui_kit::test]
    fn history_section_resumes_selected_agent_session(cx: &mut gpui_kit::TestAppContext) {
        let (daemon, rx) = DaemonHandle::mock(test_snapshot());
        daemon.set_mock_agent_history(vec![
            AgentSessionSummary {
                id: "4c287450-bcbd-4030-9353-6d4aeb4359e1".into(),
                agent: AgentKind::ClaudeCode,
                title: "Fix SSH reconnect timeout".into(),
                cwd: Some("/Users/test/Symbiote".into()),
                updated_at_ms: 1_797_050_000_000,
                status: None,
            },
            AgentSessionSummary {
                id: "ses_dbad5e17cffe9ByzjFTjbpg4cg".into(),
                agent: AgentKind::OpenCode,
                title: "symd client/server on sshed".into(),
                cwd: Some("/Users/test/Symbiote".into()),
                updated_at_ms: 1_797_050_942_872,
                status: None,
            },
            AgentSessionSummary {
                id: "891f76e7-1930-4ede-bef2-2f7d376a8419".into(),
                agent: AgentKind::Antigravity,
                title: "UI/UX Improvement".into(),
                cwd: None,
                updated_at_ms: 1_797_040_000_000,
                status: Some("active".into()),
            },
        ]);

        let mut shell_entity = None;
        let win_handle = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1000.0), px(700.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    let entity = cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.sync_from_daemon(cx);
                        s
                    });
                    shell_entity = Some(entity.clone());
                    entity
                },
            )
            .expect("open window")
        });
        let shell_entity = shell_entity.expect("shell entity");
        let _ = drain_worker_invokes(&rx);

        shell_entity.update(cx, |shell, _| {
            assert_eq!(shell.agent_history.len(), 3);
            let session = shell.agent_history[1].clone();
            shell.resume_agent_session(&session);
        });

        let cmds = drain_worker_invokes(&rx);
        assert!(
            cmds.iter().any(|(cmd, args)| {
                cmd == "agent.resume"
                    && args.iter().any(|(k, v)| k == "agent" && v == "opencode")
                    && args
                        .iter()
                        .any(|(k, v)| k == "session" && v == "ses_dbad5e17cffe9ByzjFTjbpg4cg")
            }),
            "expected agent.resume invocation for opencode, got: {cmds:?}"
        );
        let _ = win_handle;
    }

    #[gpui_kit::test]
    fn attention_inbox_renders_and_closes_without_panicking(cx: &mut gpui_kit::TestAppContext) {
        let mut snap = test_snapshot();
        snap.spaces[0].tabs[0].panes[0].agent = AgentState::NeedsInput;
        snap.spaces[0].tabs[0].panes[0].agent_detail = "Allow bash command?".into();
        let (daemon, _rx) = DaemonHandle::mock(snap);

        let mut shell_entity = None;
        let win_handle = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1000.0), px(700.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    let entity = cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.sync_from_daemon(cx);
                        s.attention_open = true;
                        s
                    });
                    shell_entity = Some(entity.clone());
                    entity
                },
            )
            .expect("open window")
        });
        cx.run_until_parked();
        let shell_entity = shell_entity.expect("shell entity");
        shell_entity.update(cx, |shell, cx| {
            assert!(shell.attention_open);
            shell.attention_open = false;
            cx.notify();
        });
        cx.run_until_parked();
        let _ = win_handle;
    }

    #[gpui_kit::test]
    fn crash_dialog_renders_and_archives_on_dismiss(cx: &mut gpui_kit::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("sym-ui-crash-dlg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let report_path = crash_report::write_panic_report(
            &dir,
            "sym-ui",
            "main",
            "crates/sym-ui/src/lib.rs:99:1",
            "clicked bell",
            "0: frame_one",
        )
        .expect("write panic report");
        let pending = crash_report::list_pending_reports_in(&dir);
        assert_eq!(pending.len(), 1);

        let (daemon, _rx) = DaemonHandle::mock(test_snapshot());
        let mut shell_entity = None;
        let win_handle = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1000.0), px(700.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    let entity = cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.crash_dialog = Some(CrashDialogState::new(pending[0].clone()));
                        s
                    });
                    shell_entity = Some(entity.clone());
                    entity
                },
            )
            .expect("open window")
        });
        cx.run_until_parked();
        let shell_entity = shell_entity.expect("shell entity");
        shell_entity.update(cx, |shell, _| {
            assert!(shell.crash_dialog.is_some());
            if let Some(d) = shell.crash_dialog.take() {
                crash_report::archive_report(&d.report.path).expect("archive");
            }
        });
        assert!(!report_path.exists());
        assert!(
            dir.join("archive")
                .join(report_path.file_name().unwrap())
                .is_file()
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = win_handle;
    }

    #[gpui_kit::test]
    fn dynamic_brand_header_tracks_active_space_and_menu_popover(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut snap = test_snapshot();
        snap.spaces[0].name = "symbiote-core".into();
        snap.spaces[0].tabs[0].panes[0].git_branch = Some("mainline".into());
        let (daemon, _rx) = DaemonHandle::mock(snap);

        let mut shell_entity = None;
        let win_handle = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1000.0), px(700.0)),
                    ))),
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    let entity = cx.new(|cx| {
                        let mut s = Shell::with_daemon(daemon, window, cx);
                        s.sync_from_daemon(cx);
                        s.app_menu_open = true;
                        s
                    });
                    shell_entity = Some(entity.clone());
                    entity
                },
            )
            .expect("open window")
        });
        cx.run_until_parked();
        let shell_entity = shell_entity.expect("shell entity");
        shell_entity.update(cx, |shell, _| {
            let (title, sub) = shell.dynamic_brand_header();
            assert_eq!(title, "symbiote-core");
            if cfg!(target_os = "linux") {
                assert!(sub.is_none());
            } else {
                assert_eq!(sub.as_deref(), Some("mainline"));
            }
            assert!(shell.has_modal_open());
            assert!(shell.dismiss_modal_on_close());
            assert!(!shell.app_menu_open);
        });
        let _ = win_handle;
    }

    #[test]
    fn working_border_color_is_keyed_to_the_agent() {
        let theme = Theme::default();
        let fallback = hex_u32(&theme.chrome.accent, 0x6fe3b2);

        let mut pane = test_pane("p1", "shell");
        assert_eq!(agent_accent_color(&pane, &theme), fallback);

        pane.title = "claude".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0xe0855f);

        pane.title = "opencode".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0x64a9ff);

        pane.title = "agy".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0xf2b64d);

        pane.title = "codex".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0x7bd6a6);

        pane.title = "gemini".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0xa78bfa);

        pane.title = "cursor-agent".into();
        assert_eq!(agent_accent_color(&pane, &theme), 0xb9c7e6);

        // An explicit session kind wins over a generic pane title.
        pane.title = "shell".into();
        pane.agent_session = Some(sym_protocol::PaneAgentSession {
            agent: AgentKind::ClaudeCode,
            session_id: "claude-1".into(),
            title: None,
        });
        assert_eq!(agent_accent_color(&pane, &theme), 0xe0855f);
    }

    #[test]
    fn ime_dedupes_paired_events_without_dropping_repeats() {
        let mut ime = ImeState::default();
        let t0 = std::time::Instant::now();

        // Order 1: on_key_down then replace_text_in_range -> send once.
        assert!(!ime.consume_keydown_duplicate("a", t0));
        assert!(ime.consume_ime_duplicate("a", t0 + std::time::Duration::from_millis(2)));

        // Rapid second `a` keystroke is NOT dropped.
        let t1 = t0 + std::time::Duration::from_millis(5);
        assert!(!ime.consume_keydown_duplicate("a", t1));
        assert!(ime.consume_ime_duplicate("a", t1 + std::time::Duration::from_millis(1)));

        // Order 2: replace_text_in_range then on_key_down -> send once.
        let t2 = t1 + std::time::Duration::from_millis(10);
        assert!(!ime.consume_ime_duplicate("b", t2));
        assert!(ime.consume_keydown_duplicate("b", t2 + std::time::Duration::from_millis(2)));

        // After the window expires, the next identical char sends normally.
        let t3 = t2 + std::time::Duration::from_millis(80);
        assert!(!ime.consume_ime_duplicate("c", t2));
        assert!(!ime.consume_keydown_duplicate("c", t3));
    }
}
