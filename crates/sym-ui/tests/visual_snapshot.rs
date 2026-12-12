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
            agent_session: None,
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

    let (daemon, _rx) = DaemonHandle::mock(snapshot.clone());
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

    // A complete visual gallery of every shell surface. Enabled with
    // `SYMBIOTE_SNAPSHOT_DIR=... cargo test -p sym-ui --test visual_snapshot`.
    if let Ok(dir) = std::env::var("SYMBIOTE_SNAPSHOT_DIR") {
        use sym_ui::settings::SettingsTab;

        macro_rules! shot {
            ($cx:expr, $win:expr, $name:expr) => {{
                $cx.update_window($win, |_, window, cx| {
                    window.render_frame(cx);
                })
                .expect("render gallery frame");
                let img = $cx
                    .capture_screenshot($win)
                    .expect("capture gallery screenshot");
                assert!(
                    img.pixels().any(|p| *p != *img.get_pixel(0, 0)),
                    "gallery frame {} must contain rendered pixels",
                    $name
                );
                let path = std::path::Path::new(&dir).join(format!("{}.png", $name));
                img.save(&path).expect("save gallery screenshot");
                println!("gallery: {}", path.display());
            }};
        }

        let _ = std::fs::create_dir_all(&dir);

        // Base workspace, then the collapsed sidebar.
        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                shell.set_sidebar_open(true);
                cx.notify();
            });
        });
        shot!(cx, win_handle, "01-workspace");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.set_sidebar_open(false);
                cx.notify();
            });
        });
        shot!(cx, win_handle, "02-sidebar-collapsed");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.set_sidebar_open(true);
                shell.open_context_menu(
                    sym_ui::menus::MenuTarget::Pane(PaneId("p1".into())),
                    gpui_kit::point(px(460.0), px(120.0)),
                );
                cx.notify();
            });
        });
        shot!(cx, win_handle, "03-pane-context-menu");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                shell.open_command_palette();
                cx.notify();
            });
        });
        shot!(cx, win_handle, "04-command-palette");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.set_command_palette_query("remote");
                cx.notify();
            });
        });
        shot!(cx, win_handle, "05-command-palette-filtered");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                shell.open_new_space_prompt();
                cx.notify();
            });
        });
        shot!(cx, win_handle, "06-new-space-prompt");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                shell.open_remote_box_dialog();
                cx.notify();
            });
        });
        shot!(cx, win_handle, "07-remote-box-dialog");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.fill_remote_box_dialog("build-01", "deploy@build-01.internal", "22");
                cx.notify();
            });
        });
        shot!(cx, win_handle, "08-remote-box-dialog-filled");

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                shell.open_attention();
                cx.notify();
            });
        });
        shot!(cx, win_handle, "09-agent-attention");

        for (tab, name) in [
            (SettingsTab::Appearance, "10-settings-appearance"),
            (SettingsTab::Typography, "11-settings-typography"),
            (SettingsTab::Terminal, "12-settings-terminal"),
            (SettingsTab::Agents, "13-settings-agents"),
            (SettingsTab::Shortcuts, "14-settings-shortcuts"),
        ] {
            cx.update(|cx| {
                shell_entity.update(cx, |shell, cx| {
                    shell.close_overlay();
                    shell.open_settings(tab);
                    cx.notify();
                });
            });
            shot!(cx, win_handle, name);
        }

        cx.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.close_overlay();
                cx.notify();
            });
        });
        shot!(cx, win_handle, "15-workspace-again");

        // First-run: no spaces at all.
        let (empty_daemon, _empty_rx) =
            DaemonHandle::mock(WorkspaceSnapshot::empty(Theme::default()));
        let (empty_win, empty_entity) = cx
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
                            let mut shell = Shell::with_daemon(empty_daemon, window, cx);
                            shell.sync_from_daemon(cx);
                            shell
                        })
                    },
                )
            })
            .expect("open empty headless window");
        shot!(cx, empty_win, "16-empty-workspace");

        cx.update(|cx| {
            empty_entity.update(cx, |shell, cx| {
                shell.set_sidebar_open(false);
                cx.notify();
            });
        });
        shot!(cx, empty_win, "17-empty-workspace-collapsed");

        // Light appearance: the same workspace under the bundled day theme.
        let day_theme = Theme::parse(
            "symbiote-day",
            "\
background = #f7f7fb
foreground = #2b2b3c
cursor-color = #2b6cb0
cursor-text = #f7f7fb
selection-background = #cfd8ea
selection-foreground = #1a1a26
palette = 0=#2b2b3c
palette = 1=#c0392b
palette = 2=#2f7d32
palette = 3=#a86800
palette = 4=#2b6cb0
palette = 5=#8e44ad
palette = 6=#0f7b8a
palette = 7=#5b6070
palette = 8=#8b8fa3
palette = 9=#d14b3c
palette = 10=#3f9450
palette = 11=#c28000
palette = 12=#3b7fd4
palette = 13=#a157c0
palette = 14=#1f95a6
palette = 15=#2b2b3c
[ui]
surface = #fdfdfd
raised = #eef0f6
border = #d7dbe6
text = #23232f
muted = #5f6478
accent = #2b6cb0
on-accent = #ffffff
attention = #b3202a
radius = 6
[terminal]
padding = 10
min-contrast = 3
scrollback = 10000
",
        )
        .expect("parse symbiote-day theme");
        let mut day_snapshot = snapshot.clone();
        day_snapshot.theme = day_theme;
        let (day_daemon, _day_rx) = DaemonHandle::mock(day_snapshot);
        let (day_win, day_entity) = cx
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
                            let mut shell = Shell::with_daemon(day_daemon, window, cx);
                            shell.sync_from_daemon(cx);
                            shell
                        })
                    },
                )
            })
            .expect("open day-theme headless window");
        shot!(cx, day_win, "18-workspace-day");
        cx.update(|cx| {
            day_entity.update(cx, |shell, cx| {
                shell.open_settings(SettingsTab::Appearance);
                cx.notify();
            });
        });
        shot!(cx, day_win, "19-settings-appearance-day");

        // A small contact sheet so the gallery can be reviewed in a browser.
        let mut cards = String::new();
        for (file, title) in [
            ("01-workspace", "Workspace"),
            ("02-sidebar-collapsed", "Sidebar collapsed"),
            ("03-pane-context-menu", "Pane context menu"),
            ("04-command-palette", "Command palette"),
            ("05-command-palette-filtered", "Command palette · filtered"),
            ("06-new-space-prompt", "New space prompt"),
            ("07-remote-box-dialog", "Add remote box"),
            ("08-remote-box-dialog-filled", "Add remote box · filled"),
            ("09-agent-attention", "Agent attention inbox"),
            ("10-settings-appearance", "Settings · Appearance"),
            ("11-settings-typography", "Settings · Typography"),
            ("12-settings-terminal", "Settings · Terminal"),
            ("13-settings-agents", "Settings · Agents"),
            ("14-settings-shortcuts", "Settings · Shortcuts"),
            ("15-workspace-again", "Workspace after overlays"),
            ("16-empty-workspace", "First run · no spaces"),
            (
                "17-empty-workspace-collapsed",
                "First run · sidebar collapsed",
            ),
            ("18-workspace-day", "Workspace · day theme"),
            (
                "19-settings-appearance-day",
                "Settings · Appearance · day theme",
            ),
        ] {
            cards.push_str(&format!(
                "<figure><a href=\"{file}.png\"><img src=\"{file}.png\" alt=\"{title}\"></a><figcaption>{title}</figcaption></figure>\n"
            ));
        }
        let html = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Symbiote visual gallery</title><style>\
body{{margin:0;padding:32px;background:#11121a;color:#e6e8f0;font:14px -apple-system,system-ui,sans-serif}}\
h1{{font-size:20px;font-weight:600;margin:0 0 4px}}p{{color:#9aa0b4;margin:0 0 28px}}\
main{{display:grid;grid-template-columns:repeat(auto-fill,minmax(420px,1fr));gap:24px}}\
figure{{margin:0;background:#1a1c27;border:1px solid #2b2e3d;border-radius:10px;overflow:hidden}}\
img{{display:block;width:100%;height:auto}}\
figcaption{{padding:10px 14px;color:#c7cbda}}\
</style></head><body><h1>Symbiote visual gallery</h1><p>Rendered headlessly from the current source with the mock workspace.</p><main>{cards}</main></body></html>"
        );
        std::fs::write(std::path::Path::new(&dir).join("index.html"), html)
            .expect("write gallery index.html");
        println!(
            "gallery: {}",
            std::path::Path::new(&dir).join("index.html").display()
        );
    }
}
