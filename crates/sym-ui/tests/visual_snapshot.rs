//! Headless offscreen GPU screenshot verification for `sym-ui` using
//! `gpui-kit`'s real Metal (macOS) / WGPU (Linux) offscreen renderer.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    println!("visual_snapshot: skipped on unsupported platform");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    use std::sync::Arc;

    use gpui_kit::assets::Assets;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext as _, Bounds, HeadlessAppContext, WindowBounds, WindowOptions, px, size,
    };
    use sym_protocol::{
        AgentState, Attrs, Cell, ColorSpec, CursorShape, Layout, MouseMode, PaneId, PaneSnapshot,
        SpaceId, SpaceSnapshot, TabGroupId, TabGroupSnapshot, TabId, TabSnapshot, Theme,
        WorkspaceSnapshot,
    };
    use sym_ui::client::DaemonHandle;
    use sym_ui::{Shell, bindings, herdr_window_options, sync_kit_theme};

    fn make_pane(id: &str, title: &str) -> PaneSnapshot {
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
            running: true,
            bell_count: 0,
        }
    }

    fn write_line(pane: &mut PaneSnapshot, row: usize, text: &str, fg: Option<ColorSpec>) {
        let mut col = 0usize;
        for ch in text.chars() {
            if col >= pane.cols {
                break;
            }
            let idx = row * pane.cols + col;
            pane.cells[idx].ch = ch;
            pane.cells[idx].fg = fg;
            let is_wide = matches!(ch, '日' | '本' | '語' | '🚀');
            if is_wide && col + 1 < pane.cols {
                pane.cells[idx].attrs = Attrs::WIDE;
                col += 1;
                pane.cells[row * pane.cols + col].ch = ' ';
                pane.cells[row * pane.cols + col].attrs = Attrs::WIDE_SPACER;
            }
            col += 1;
        }
    }

    let mut p1 = make_pane("p1", "zsh");
    write_line(
        &mut p1,
        0,
        "󰀵 anuragambuj  ~/Symbiote   18:19 ",
        Some(ColorSpec::Index { index: 6 }),
    );
    write_line(&mut p1, 1, " cargo run -p sym-ui  日本語 🚀", None);
    p1.cwd = Some("~/Developer/Symbiote".into());
    p1.git_branch = Some("main".into());
    p1.agent = AgentState::Working;
    p1.agent_detail = "running alacritty backend".into();
    p1.cursor_row = 2;
    p1.cursor_col = 2;

    let mut p2 = make_pane("p2", "claude");
    write_line(
        &mut p2,
        0,
        "Assistant ready — waiting on confirmation",
        Some(ColorSpec::Index { index: 3 }),
    );
    p2.cwd = Some("~/Developer/Symbiote/crates/symd".into());
    p2.git_branch = Some("track-1".into());
    p2.agent = AgentState::NeedsInput;
    p2.agent_detail = "approve migration?".into();

    let snapshot = WorkspaceSnapshot {
        revision: 1,
        theme: Theme::default(),
        active_space: Some(SpaceId("s1".into())),
        focused_pane: Some(PaneId("p1".into())),
        clipboard: None,
        clipboard_seq: 0,
        boxes: vec![
            sym_protocol::RemoteBoxSnapshot {
                id: "b1".into(),
                name: "prod-gpu".into(),
                host: "ubuntu@10.0.1.42".into(),
                port: None,
                status: sym_protocol::RemoteBoxStatus::Connected,
                detail: String::new(),
                identity_file: None,
                has_password: false,
                auto_reconnect: true,
            },
            sym_protocol::RemoteBoxSnapshot {
                id: "b2".into(),
                name: "staging".into(),
                host: "dev@staging.internal".into(),
                port: Some(2222),
                status: sym_protocol::RemoteBoxStatus::Disconnected,
                detail: String::new(),
                identity_file: None,
                has_password: false,
                auto_reconnect: true,
            },
        ],
        spaces: vec![
            SpaceSnapshot {
                id: SpaceId("s1".into()),
                name: "Symbiote".into(),
                remote_box: None,
                active_tab: Some(TabId("t1".into())),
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
                        layout: Layout::Leaf {
                            pane: PaneId("p1".into()),
                        },
                        focused: PaneId("p1".into()),
                        zoomed: None,
                        panes: vec![p1],
                    },
                    TabSnapshot {
                        id: TabId("t2".into()),
                        title: "agent".into(),
                        group: None,
                        layout: Layout::Leaf {
                            pane: PaneId("p2".into()),
                        },
                        focused: PaneId("p2".into()),
                        zoomed: None,
                        panes: vec![p2],
                    },
                ],
            },
            SpaceSnapshot {
                id: SpaceId("s2".into()),
                name: "Herdr".into(),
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
                    panes: vec![make_pane("p3", "nvim")],
                }],
            },
        ],
    };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        sync_kit_theme(&Theme::default(), cx);
        cx.bind_keys(bindings());
    });

    let (daemon, _rx) = DaemonHandle::mock(snapshot);
    let (win_handle, shell_entity) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    focus: false,
                    show: false,
                    ..herdr_window_options()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut shell = Shell::with_daemon(daemon, window, cx);
                        shell.sync_from_daemon(cx);
                        if let Ok(mode) = std::env::var("SYMBIOTE_SNAPSHOT_SETTINGS") {
                            let tab = match mode.to_ascii_lowercase().as_str() {
                                "typography" | "fonts" => sym_ui::settings::SettingsTab::Typography,
                                "terminal" => sym_ui::settings::SettingsTab::Terminal,
                                "agents" => sym_ui::settings::SettingsTab::Agents,
                                "shortcuts" => sym_ui::settings::SettingsTab::Shortcuts,
                                _ => sym_ui::settings::SettingsTab::Appearance,
                            };
                            shell.open_settings(tab);
                        }
                        shell
                    })
                },
            )
        })
        .expect("open headless Metal window");

    cx.update_window(win_handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render headless frame");

    let img = cx
        .capture_screenshot(win_handle)
        .expect("capture Metal screenshot");
    assert!(img.width() >= 1280 && img.height() >= 800);
    assert!(
        img.pixels().any(|p| *p != *img.get_pixel(0, 0)),
        "screenshot must contain rendered UI pixels"
    );

    if let Ok(out_path) = std::env::var("SYMBIOTE_SNAPSHOT_OUT") {
        img.save(&out_path).expect("save screenshot PNG");
        println!("saved Metal screenshot to {out_path}");
    }

    // Verify sidebar collapse and reopen also produce distinct rendered Metal frames.
    cx.update(|cx| {
        shell_entity.update(cx, |shell, cx| {
            shell.set_sidebar_open(false);
            cx.notify();
        });
    });
    cx.update_window(win_handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render collapsed frame");

    let collapsed_img = cx
        .capture_screenshot(win_handle)
        .expect("capture collapsed Metal screenshot");
    assert_ne!(
        collapsed_img.as_raw(),
        img.as_raw(),
        "collapsed sidebar frame must differ visually from expanded sidebar frame"
    );

    if let Ok(out_path) = std::env::var("SYMBIOTE_COLLAPSED_SNAPSHOT_OUT") {
        collapsed_img
            .save(&out_path)
            .expect("save collapsed screenshot PNG");
    }

    cx.update(|cx| {
        shell_entity.update(cx, |shell, cx| {
            assert!(!shell.is_sidebar_open());
            shell.set_sidebar_open(true);
            cx.notify();
        });
    });
    cx.update_window(win_handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render reopened frame");

    if let Ok(out_path) = std::env::var("SYMBIOTE_CONTEXT_MENU_OUT") {
        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.open_context_menu(
                    sym_ui::menus::MenuTarget::Pane(PaneId("p1".into())),
                    gpui_kit::point(px(460.0), px(120.0)),
                );
                cx.notify();
            });
        });
        cx.update_window(win_handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("render context menu frame");
        let ctx_img = cx
            .capture_screenshot(win_handle)
            .expect("capture context menu Metal screenshot");
        ctx_img
            .save(&out_path)
            .expect("save context menu screenshot PNG");
        println!("saved context menu Metal screenshot to {out_path}");
    }
}
