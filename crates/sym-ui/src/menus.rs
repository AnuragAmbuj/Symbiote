//! Herdr-styled context menu models, command builders, and GPUI overlay renderer.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, MouseButton, SharedString, Window, div, px, rgb};
use sym_protocol::{PaneId, SpaceId, TabGroupId, TabId, Theme, WorkspaceSnapshot};

use crate::icons::{UiPalette, hsla_u32, next_group_color, shared};

trait MenuTestSupport: Sized {
    type Output: IntoElement;
    fn test_observed(self) -> Self::Output;
}

#[cfg(test)]
impl<E: gpui_kit::test::TestSupportExt> MenuTestSupport for E
where
    gpui_kit::base::test_support::Observed<E>: IntoElement,
{
    type Output = gpui_kit::base::test_support::Observed<E>;

    fn test_observed(self) -> Self::Output {
        self.test_support()
    }
}

#[cfg(not(test))]
impl<E: IntoElement> MenuTestSupport for E {
    type Output = Self;

    fn test_observed(self) -> Self::Output {
        self
    }
}

const MENU_WIDTH: f32 = 228.0;
const MENU_PAD: f32 = 5.0;
const ITEM_HEIGHT: f32 = 28.0;
const SEPARATOR_HEIGHT: f32 = 9.0;
const EDGE_MARGIN: f32 = 8.0;

/// What UI entity a right-click context menu targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    Space(SpaceId),
    Tab(SpaceId, TabId),
    TabGroup(TabGroupId),
    Pane(PaneId),
    RemoteBox(String),
}

/// Inline prompt modal opened by a context menu item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuPrompt {
    NewSpace,
    RenameSpace(SpaceId, String),
    NewTabGroup(SpaceId, Option<TabId>),
    RenameTabGroup(TabGroupId, String),
    RenameTab(TabId, String),
    RenamePane(PaneId, String),
}

/// Action executed when a context menu item is clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Invoke a `manifest/v1` daemon command directly.
    Command {
        command: &'static str,
        args: Vec<(&'static str, String)>,
    },
    /// Open an inline text prompt modal.
    Prompt(MenuPrompt),
    /// Copy the active terminal selection in the target pane.
    Copy,
    /// Paste clipboard text into the target pane.
    Paste,
    /// Swap the target pane with the next pane in its tab layout.
    SwapNextPane(PaneId),
}

/// One row or divider inside a context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item {
        id: &'static str,
        label: String,
        shortcut: &'static str,
        danger: bool,
        disabled: bool,
        action: MenuAction,
    },
    ColorSwatches {
        group_id: TabGroupId,
        active_color: String,
    },
    Separator,
}

/// Active right-click context menu overlay state.
#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub target: MenuTarget,
    pub position: (f32, f32),
    pub entries: Vec<MenuEntry>,
}

impl ContextMenuState {
    /// Build a context menu for `target` from the current `snapshot` at `position`.
    pub fn open(
        target: MenuTarget,
        position: (f32, f32),
        snapshot: &WorkspaceSnapshot,
        has_selection: bool,
    ) -> Self {
        let entries = build_menu_entries(&target, snapshot, has_selection);
        Self {
            target,
            position,
            entries,
        }
    }
}

fn cmd(command: &'static str, args: &[(&'static str, String)]) -> MenuAction {
    MenuAction::Command {
        command,
        args: args.to_vec(),
    }
}

fn item(
    id: &'static str,
    label: impl Into<String>,
    shortcut: &'static str,
    action: MenuAction,
) -> MenuEntry {
    MenuEntry::Item {
        id,
        label: label.into(),
        shortcut,
        danger: false,
        disabled: false,
        action,
    }
}

fn danger_item(
    id: &'static str,
    label: impl Into<String>,
    shortcut: &'static str,
    disabled: bool,
    action: MenuAction,
) -> MenuEntry {
    MenuEntry::Item {
        id,
        label: label.into(),
        shortcut,
        danger: true,
        disabled,
        action,
    }
}

/// Build the ordered context menu entries for a `MenuTarget`.
pub fn build_menu_entries(
    target: &MenuTarget,
    snapshot: &WorkspaceSnapshot,
    has_selection: bool,
) -> Vec<MenuEntry> {
    match target {
        MenuTarget::RemoteBox(box_id) => {
            let is_connected = snapshot
                .boxes
                .iter()
                .any(|b| b.id == *box_id && b.status == sym_protocol::RemoteBoxStatus::Connected);
            vec![
                MenuEntry::Item {
                    id: "box-connect",
                    label: "Connect".into(),
                    shortcut: "",
                    danger: false,
                    disabled: is_connected,
                    action: MenuAction::Command {
                        command: "box.connect",
                        args: vec![("box_id", box_id.clone())],
                    },
                },
                MenuEntry::Item {
                    id: "box-disconnect",
                    label: "Disconnect".into(),
                    shortcut: "",
                    danger: false,
                    disabled: !is_connected,
                    action: MenuAction::Command {
                        command: "box.disconnect",
                        args: vec![("box_id", box_id.clone())],
                    },
                },
                MenuEntry::Separator,
                MenuEntry::Item {
                    id: "box-remove",
                    label: "Remove".into(),
                    shortcut: "",
                    danger: true,
                    disabled: false,
                    action: MenuAction::Command {
                        command: "box.remove",
                        args: vec![("box_id", box_id.clone())],
                    },
                },
            ]
        }
        MenuTarget::Space(space_id) => {
            let Some(space) = snapshot.space(space_id) else {
                return Vec::new();
            };
            let multi_space = snapshot.spaces.len() > 1;
            vec![
                item(
                    "ctx-space-new-tab",
                    "New Tab in Space",
                    "⌘T",
                    cmd("tab.new", &[("space", space_id.0.clone())]),
                ),
                item(
                    "ctx-space-new-group",
                    "New Tab Group…",
                    "⌘⇧G",
                    MenuAction::Prompt(MenuPrompt::NewTabGroup(
                        space_id.clone(),
                        space.active_tab.clone(),
                    )),
                ),
                item(
                    "ctx-space-new",
                    "New Space…",
                    "⌘⇧N",
                    MenuAction::Prompt(MenuPrompt::NewSpace),
                ),
                MenuEntry::Separator,
                item(
                    "ctx-space-rename",
                    "Rename Space…",
                    "",
                    MenuAction::Prompt(MenuPrompt::RenameSpace(
                        space_id.clone(),
                        space.name.clone(),
                    )),
                ),
                danger_item(
                    "ctx-space-close",
                    "Close Space",
                    "",
                    !multi_space,
                    cmd("space.close", &[("space", space_id.0.clone())]),
                ),
            ]
        }
        MenuTarget::Tab(space_id, tab_id) => {
            let Some((space, tab)) = snapshot.find_tab(tab_id) else {
                return Vec::new();
            };
            let multi_tab = space.tabs.len() > 1;
            let mut entries = vec![
                item(
                    "ctx-tab-new",
                    "New Tab",
                    "⌘T",
                    cmd("tab.new", &[("space", space_id.0.clone())]),
                ),
                item(
                    "ctx-tab-duplicate",
                    "Duplicate Tab",
                    "",
                    cmd("tab.duplicate", &[("tab", tab_id.0.clone())]),
                ),
                item(
                    "ctx-tab-rename",
                    "Rename Tab…",
                    "",
                    MenuAction::Prompt(MenuPrompt::RenameTab(tab_id.clone(), tab.title.clone())),
                ),
                MenuEntry::Separator,
            ];

            if tab.group.is_some() {
                entries.push(item(
                    "ctx-tab-ungroup",
                    "Remove from Group",
                    "",
                    cmd("tab_group.remove", &[("tab", tab_id.0.clone())]),
                ));
            } else {
                entries.push(item(
                    "ctx-tab-new-group",
                    "New Group with Tab…",
                    "",
                    MenuAction::Prompt(MenuPrompt::NewTabGroup(
                        space_id.clone(),
                        Some(tab_id.clone()),
                    )),
                ));
                if let Some(first_group) = space.groups.first() {
                    entries.push(item(
                        "ctx-tab-add-group",
                        format!("Add to “{}”", first_group.title),
                        "",
                        cmd(
                            "tab_group.add",
                            &[
                                ("group", first_group.id.0.clone()),
                                ("tab", tab_id.0.clone()),
                            ],
                        ),
                    ));
                }
            }

            entries.push(MenuEntry::Separator);
            entries.push(danger_item(
                "ctx-tab-close",
                "Close Tab",
                "",
                !multi_tab,
                cmd("tab.close", &[("tab", tab_id.0.clone())]),
            ));
            entries
        }
        MenuTarget::TabGroup(group_id) => {
            let Some((space, group)) = snapshot
                .spaces
                .iter()
                .find_map(|s| s.group(group_id).map(|g| (s, g)))
            else {
                return Vec::new();
            };
            let next_color = next_group_color(&group.color);
            vec![
                item(
                    "ctx-group-new-tab",
                    "New Tab in Group",
                    "",
                    cmd(
                        "tab.new",
                        &[("space", space.id.0.clone()), ("group", group_id.0.clone())],
                    ),
                ),
                item(
                    "ctx-group-collapse",
                    if group.collapsed {
                        "Expand Group"
                    } else {
                        "Collapse Group"
                    },
                    "",
                    cmd(
                        "tab_group.collapse",
                        &[
                            ("group", group_id.0.clone()),
                            ("collapsed", "toggle".to_string()),
                        ],
                    ),
                ),
                item(
                    "ctx-group-rename",
                    "Rename Group…",
                    "",
                    MenuAction::Prompt(MenuPrompt::RenameTabGroup(
                        group_id.clone(),
                        group.title.clone(),
                    )),
                ),
                MenuEntry::ColorSwatches {
                    group_id: group_id.clone(),
                    active_color: group.color.clone(),
                },
                item(
                    "ctx-group-color",
                    format!("Cycle Color ({next_color})"),
                    "",
                    cmd(
                        "tab_group.color",
                        &[
                            ("group", group_id.0.clone()),
                            ("color", next_color.to_string()),
                        ],
                    ),
                ),
                MenuEntry::Separator,
                item(
                    "ctx-group-ungroup",
                    "Ungroup Tabs",
                    "",
                    cmd(
                        "tab_group.close",
                        &[
                            ("group", group_id.0.clone()),
                            ("keep_tabs", "true".to_string()),
                        ],
                    ),
                ),
                danger_item(
                    "ctx-group-close",
                    "Close Group & Tabs",
                    "",
                    false,
                    cmd(
                        "tab_group.close",
                        &[
                            ("group", group_id.0.clone()),
                            ("keep_tabs", "false".to_string()),
                        ],
                    ),
                ),
            ]
        }
        MenuTarget::Pane(pane_id) => {
            let Some((_, tab, pane)) = snapshot.find_pane(pane_id) else {
                return Vec::new();
            };
            let multi_pane = tab.panes.len() > 1;
            let zoomed = tab.zoomed.as_ref() == Some(pane_id);
            let mut entries = vec![
                MenuEntry::Item {
                    id: "ctx-pane-copy",
                    label: "Copy".into(),
                    shortcut: "⌘C",
                    danger: false,
                    disabled: !has_selection,
                    action: MenuAction::Copy,
                },
                item("ctx-pane-paste", "Paste", "⌘V", MenuAction::Paste),
                MenuEntry::Separator,
                item(
                    "ctx-pane-split-right",
                    "Split Right",
                    "⌘D",
                    cmd(
                        "pane.split",
                        &[("pane", pane_id.0.clone()), ("dir", "right".to_string())],
                    ),
                ),
                item(
                    "ctx-pane-split-down",
                    "Split Down",
                    "⌘⇧D",
                    cmd(
                        "pane.split",
                        &[("pane", pane_id.0.clone()), ("dir", "down".to_string())],
                    ),
                ),
            ];

            if multi_pane {
                entries.push(item(
                    "ctx-pane-swap",
                    "Swap with Next Pane",
                    "",
                    MenuAction::SwapNextPane(pane_id.clone()),
                ));
                entries.push(item(
                    "ctx-pane-zoom",
                    if zoomed { "Unzoom Pane" } else { "Zoom Pane" },
                    "⌘Z",
                    cmd("pane.zoom", &[("pane", pane_id.0.clone())]),
                ));
            } else if zoomed {
                entries.push(item(
                    "ctx-pane-zoom",
                    "Unzoom Pane",
                    "⌘Z",
                    cmd("pane.zoom", &[("pane", pane_id.0.clone())]),
                ));
            }

            entries.push(MenuEntry::Separator);
            if pane.scrolled_up > 0 {
                entries.push(item(
                    "ctx-pane-scroll-bottom",
                    "Scroll to Bottom",
                    "",
                    cmd(
                        "pane.scroll",
                        &[
                            ("pane", pane_id.0.clone()),
                            ("lines", (-(pane.scrolled_up as i64)).to_string()),
                        ],
                    ),
                ));
            } else if pane.scrollback > 0 {
                entries.push(item(
                    "ctx-pane-scroll-up",
                    "Scroll Up",
                    "",
                    cmd(
                        "pane.scroll",
                        &[("pane", pane_id.0.clone()), ("lines", "10".to_string())],
                    ),
                ));
            }
            entries.push(item(
                "ctx-pane-rename",
                "Rename Pane…",
                "",
                MenuAction::Prompt(MenuPrompt::RenamePane(pane_id.clone(), pane.title.clone())),
            ));
            entries.push(MenuEntry::Separator);
            entries.push(danger_item(
                "ctx-pane-close",
                "Close Pane",
                "⌘W",
                false,
                cmd("pane.close", &[("pane", pane_id.0.clone())]),
            ));
            entries
        }
    }
}

/// Estimate rendered `(width, height)` for a menu entry list.
pub fn estimate_menu_size(entries: &[MenuEntry]) -> (f32, f32) {
    let body_h: f32 = entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { .. } => ITEM_HEIGHT,
            MenuEntry::ColorSwatches { .. } => 32.0,
            MenuEntry::Separator => SEPARATOR_HEIGHT,
        })
        .sum();
    (MENU_WIDTH, MENU_PAD * 2.0 + 2.0 + body_h)
}

/// Clamp `(x, y)` so the context menu stays inside the window viewport.
pub fn clamp_menu_position(
    pos: (f32, f32),
    menu_size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let max_x = (viewport.0 - menu_size.0 - EDGE_MARGIN).max(EDGE_MARGIN);
    let max_y = (viewport.1 - menu_size.1 - EDGE_MARGIN).max(EDGE_MARGIN);
    (
        pos.0.clamp(EDGE_MARGIN, max_x),
        pos.1.clamp(EDGE_MARGIN, max_y),
    )
}

/// Render a Herdr-styled context menu overlay with an outside-click backdrop.
pub fn render_context_menu(
    menu: &ContextMenuState,
    theme: &Theme,
    viewport: (f32, f32),
    on_action: impl Fn(MenuAction, &mut Window, &mut gpui_kit::App) + Clone + 'static,
    on_dismiss: impl Fn(&mut Window, &mut gpui_kit::App) + Clone + 'static,
) -> AnyElement {
    let p = UiPalette::from_theme(theme);
    let size = estimate_menu_size(&menu.entries);
    let (x, y) = clamp_menu_position(menu.position, size, viewport);

    let mut card = div()
        .id("context-menu-card")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(MENU_WIDTH))
        .p(px(MENU_PAD))
        .rounded(px(10.0))
        .bg(rgb(p.popover))
        .border_1()
        .border_color(rgb(p.border))
        .shadow_lg()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_, _, cx| {
            cx.stop_propagation();
        });

    for (idx, entry) in menu.entries.iter().enumerate() {
        match entry {
            MenuEntry::Separator => {
                card = card.child(
                    div()
                        .w_full()
                        .h(px(SEPARATOR_HEIGHT))
                        .flex()
                        .items_center()
                        .px(px(6.0))
                        .child(div().w_full().h(px(1.0)).bg(hsla_u32(p.border, 0.7))),
                );
            }
            MenuEntry::ColorSwatches {
                group_id,
                active_color,
            } => {
                let mut row = div()
                    .w_full()
                    .h(px(32.0))
                    .px(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between();
                for (name, hex) in crate::icons::GROUP_SWATCHES {
                    let is_active = active_color.eq_ignore_ascii_case(name);
                    let gid = group_id.clone();
                    let color_name = (*name).to_string();
                    let on_action_c = on_action.clone();
                    let on_dismiss_c = on_dismiss.clone();
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("ctx-group-swatch-{name}")))
                            .w(px(18.0))
                            .h(px(18.0))
                            .rounded_full()
                            .bg(rgb(*hex))
                            .border_2()
                            .border_color(if is_active {
                                hsla_u32(p.foreground, 1.0)
                            } else {
                                hsla_u32(p.border, 0.0)
                            })
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                on_action_c(
                                    cmd(
                                        "tab_group.color",
                                        &[("group", gid.0.clone()), ("color", color_name.clone())],
                                    ),
                                    window,
                                    cx,
                                );
                                on_dismiss_c(window, cx);
                            })
                            .test_observed(),
                    );
                }
                card = card.child(row);
            }
            MenuEntry::Item {
                id,
                label,
                shortcut,
                danger,
                disabled,
                action,
            } => {
                let text_color = if *disabled {
                    p.dim
                } else if *danger {
                    p.blocked
                } else {
                    p.foreground
                };
                let mut row = div()
                    .id(SharedString::from(format!("{id}-{idx}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(ITEM_HEIGHT))
                    .px(px(9.0))
                    .rounded(px(6.0))
                    .text_size(px(12.5))
                    .text_color(rgb(text_color));

                if !*disabled {
                    let act = action.clone();
                    let on_action = on_action.clone();
                    row = row
                        .cursor_pointer()
                        .hover(move |s| {
                            if *danger {
                                s.bg(hsla_u32(p.blocked, 0.14))
                            } else {
                                s.bg(rgb(p.hover))
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_action(act.clone(), window, cx);
                        });
                }

                row = row
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(shared(label.clone())),
                    )
                    .when(!shortcut.is_empty(), |r| {
                        r.child(
                            div()
                                .ml(px(12.0))
                                .text_size(px(11.0))
                                .text_color(rgb(p.dim))
                                .child(shared(*shortcut)),
                        )
                    });
                card = card.child(row.test_observed());
            }
        }
    }

    let dismiss_left = on_dismiss.clone();
    let dismiss_right = on_dismiss;
    div()
        .id("context-menu-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            dismiss_left(window, cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            window.prevent_default();
            dismiss_right(window, cx);
        })
        .child(card.test_observed())
        .test_observed()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sym_protocol::{
        AgentState, Cell, CursorShape, Layout, MouseMode, PaneSnapshot, SpaceSnapshot,
        TabGroupSnapshot, TabSnapshot,
    };

    fn pane(id: &str, title: &str) -> PaneSnapshot {
        PaneSnapshot {
            id: PaneId(id.into()),
            title: title.into(),
            cols: 80,
            rows: 24,
            cells: vec![Cell::default(); 80 * 24],
            cursor_col: 0,
            cursor_row: 0,
            cursor_visible: true,
            cursor_shape: CursorShape::Block,
            scrollback: 120,
            scrolled_up: 0,
            agent: AgentState::Idle,
            agent_detail: String::new(),
            agent_session: None,
            running: true,
            cwd: None,
            git_branch: None,
            mouse_mode: MouseMode::None,
            mouse_sgr: false,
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

    fn sample_snapshot() -> WorkspaceSnapshot {
        let mut layout = Layout::Leaf {
            pane: PaneId("p1".into()),
        };
        layout.split(
            &PaneId("p1".into()),
            sym_protocol::SplitDir::Right,
            PaneId("p2".into()),
        );
        let mut p2 = pane("p2", "vim");
        p2.scrolled_up = 15;

        WorkspaceSnapshot {
            revision: 1,
            boxes: Vec::new(),
            spaces: vec![SpaceSnapshot {
                id: SpaceId("s1".into()),
                name: "main".into(),
                remote_box: None,
                groups: vec![TabGroupSnapshot {
                    id: TabGroupId("g1".into()),
                    title: "dev".into(),
                    color: "cyan".into(),
                    collapsed: false,
                }],
                tabs: vec![
                    TabSnapshot {
                        id: TabId("t1".into()),
                        title: "shell".into(),
                        group: Some(TabGroupId("g1".into())),
                        zoomed: None,
                        sync_panes: false,
                        layout,
                        focused: PaneId("p1".into()),
                        panes: vec![pane("p1", "zsh"), p2],
                    },
                    TabSnapshot {
                        id: TabId("t2".into()),
                        title: "logs".into(),
                        group: None,
                        zoomed: None,
                        sync_panes: false,
                        layout: Layout::Leaf {
                            pane: PaneId("p3".into()),
                        },
                        focused: PaneId("p3".into()),
                        panes: vec![pane("p3", "tail")],
                    },
                ],
                active_tab: Some(TabId("t1".into())),
            }],
            active_space: Some(SpaceId("s1".into())),
            focused_pane: Some(PaneId("p1".into())),
            theme: Theme::default(),
            clipboard: None,
            clipboard_seq: 0,
            buffers: Vec::new(),
            popup: None,
            pending_approvals: Vec::new(),
        }
    }

    fn ids(entries: &[MenuEntry]) -> Vec<&'static str> {
        entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Item { id, .. } => Some(*id),
                MenuEntry::ColorSwatches { .. } | MenuEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn space_menu_disables_close_when_only_space() {
        let snap = sample_snapshot();
        let entries = build_menu_entries(&MenuTarget::Space(SpaceId("s1".into())), &snap, false);
        assert!(ids(&entries).contains(&"ctx-space-new-tab"));
        assert!(ids(&entries).contains(&"ctx-space-rename"));
        let close = entries.iter().find(|e| {
            matches!(
                e,
                MenuEntry::Item {
                    id: "ctx-space-close",
                    ..
                }
            )
        });
        assert!(matches!(
            close,
            Some(MenuEntry::Item {
                disabled: true,
                danger: true,
                ..
            })
        ));
    }

    #[test]
    fn tab_menu_reflects_group_membership() {
        let snap = sample_snapshot();
        let grouped = build_menu_entries(
            &MenuTarget::Tab(SpaceId("s1".into()), TabId("t1".into())),
            &snap,
            false,
        );
        assert!(ids(&grouped).contains(&"ctx-tab-ungroup"));
        assert!(ids(&grouped).contains(&"ctx-tab-duplicate"));

        let ungrouped = build_menu_entries(
            &MenuTarget::Tab(SpaceId("s1".into()), TabId("t2".into())),
            &snap,
            false,
        );
        assert!(ids(&ungrouped).contains(&"ctx-tab-new-group"));
        assert!(ids(&ungrouped).contains(&"ctx-tab-add-group"));
    }

    #[test]
    fn tab_group_menu_cycles_color_and_supports_ungroup_or_close() {
        let snap = sample_snapshot();
        let entries =
            build_menu_entries(&MenuTarget::TabGroup(TabGroupId("g1".into())), &snap, false);
        assert!(ids(&entries).contains(&"ctx-group-collapse"));
        assert!(ids(&entries).contains(&"ctx-group-ungroup"));
        assert!(ids(&entries).contains(&"ctx-group-close"));
        let color_item = entries.iter().find_map(|e| match e {
            MenuEntry::Item {
                id: "ctx-group-color",
                action,
                ..
            } => Some(action),
            _ => None,
        });
        assert_eq!(
            color_item,
            Some(&MenuAction::Command {
                command: "tab_group.color",
                args: vec![("group", "g1".to_string()), ("color", "violet".to_string()),],
            })
        );
    }

    #[test]
    fn pane_menu_includes_copy_paste_splits_swap_zoom_and_scroll() {
        let snap = sample_snapshot();
        let no_sel = build_menu_entries(&MenuTarget::Pane(PaneId("p2".into())), &snap, false);
        assert!(ids(&no_sel).contains(&"ctx-pane-scroll-bottom"));
        assert!(ids(&no_sel).contains(&"ctx-pane-swap"));
        assert!(ids(&no_sel).contains(&"ctx-pane-zoom"));
        let copy_disabled = no_sel.iter().find(|e| {
            matches!(
                e,
                MenuEntry::Item {
                    id: "ctx-pane-copy",
                    disabled: true,
                    ..
                }
            )
        });
        assert!(copy_disabled.is_some());

        let with_sel = build_menu_entries(&MenuTarget::Pane(PaneId("p1".into())), &snap, true);
        assert!(ids(&with_sel).contains(&"ctx-pane-scroll-up"));
        let copy_enabled = with_sel.iter().find(|e| {
            matches!(
                e,
                MenuEntry::Item {
                    id: "ctx-pane-copy",
                    disabled: false,
                    ..
                }
            )
        });
        assert!(copy_enabled.is_some());
    }

    #[test]
    fn menu_position_clamps_within_viewport() {
        let (w, h) = (228.0, 260.0);
        assert_eq!(
            clamp_menu_position((1200.0, 740.0), (w, h), (1280.0, 800.0)),
            (1280.0 - w - 8.0, 800.0 - h - 8.0)
        );
        assert_eq!(
            clamp_menu_position((-10.0, 2.0), (w, h), (1280.0, 800.0)),
            (8.0, 8.0)
        );
    }
}
