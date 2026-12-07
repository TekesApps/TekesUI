#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use serde_json::json;
    use tekes_ui_app_host::navigation::{Entry, History, scope_directory};
    use tekes_ui_app_host::{
        AppWindow, ContainerContent, LocalContainer, NavigationActivation,
        NavigationActivationKind, NavigationFailureKind, NavigationOptions, NavigationScope,
        NavigationScopeUpdate, NavigationStatus, NavigationWorkspaceSwitch, PresentationOptions,
        SettingsDisplayMode, SettingsWindow,
    };
    use tekes_ui_controls::ButtonVariant;
    use tekes_ui_controls::composition::{
        Button, ComponentId, Content, ContentActionKind, ContentHost, StackContent,
        TextFieldContent,
    };
    use tekes_ui_platform_macos::Modifiers;
    use tekes_ui_platform_macos::selftest::{Action, SelftestHook, run_script};

    const CHILD_ENV: &str = "TEKES_NAV_SCOPE_CHILD";
    const ROOT_ENV: &str = "TEKES_NAV_SCOPE_ROOT";

    const SIDEBAR_STACK_ID: ComponentId = ComponentId(10);
    const SIDEBAR_PING_ID: ComponentId = ComponentId(11);
    const SIDEBAR_SEARCH_ID: ComponentId = ComponentId(12);
    const TARGET_SUBMIT_ID: ComponentId = ComponentId(21);

    const SETTINGS_SCHEMA: &str = r#"
schema_version = 1
namespace = "tekes-navigation-scope-native"
provider = "navigation.scope.native.settings"

[[pages]]
id = "general"
label = "General"

[[groups]]
id = "workspace"
page = "general"
label = "Workspace"

[[groups.items]]
id = "general"
label = "Identity"

[[groups.items.fields]]
id = "font-size"
path = ["workspace", "font_size"]
label = "Font Size"
type = "integer"
default = 14
min = 10
max = 32
step = 1
"#;

    fn cmd_modifiers() -> Modifiers {
        Modifiers {
            shift: false,
            control: false,
            alt: false,
            command: true,
            caps_lock: false,
            function: false,
        }
    }

    fn hook(f: impl Fn() + Send + Sync + 'static) -> Action {
        Action::Hook(SelftestHook(Arc::new(f)))
    }

    fn entry(id: &str, title: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            route: "document".to_owned(),
            params: json!({ "title": title }),
        }
    }

    fn write_history_file(path: &Path, history_id: &str, entries: &[&str], cursor: usize) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create history directory");
        }
        let entries: Vec<Entry> = entries.iter().map(|id| entry(id, id)).collect();
        let history = History {
            version: 1,
            history_id: history_id.to_owned(),
            revision: 4,
            last_commit_id: Some("commit-4".to_owned()),
            cursor: (!entries.is_empty()).then_some(cursor),
            entries,
        };
        std::fs::write(path, serde_json::to_vec_pretty(&history).unwrap()).expect("write nav.json");
    }

    struct DetailContent {
        host: ContentHost,
        activations: Arc<Mutex<Vec<NavigationActivation>>>,
        statuses: Arc<Mutex<Vec<NavigationStatus>>>,
    }

    impl ContainerContent for DetailContent {
        fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
            visit(&mut self.host);
        }

        fn on_navigation_entry(&mut self, activation: &NavigationActivation) -> anyhow::Result<()> {
            self.activations.lock().unwrap().push(activation.clone());
            Ok(())
        }

        fn on_navigation_status(&mut self, status: &NavigationStatus) {
            self.statuses.lock().unwrap().push(status.clone());
        }
    }

    fn build_two_panel_containers(
        sidebar_pings: &Arc<AtomicUsize>,
        target_submits: &Arc<AtomicUsize>,
        activations: &Arc<Mutex<Vec<NavigationActivation>>>,
        detail_statuses: &Arc<Mutex<Vec<NavigationStatus>>>,
        search_host_ref: &Arc<Mutex<Option<String>>>,
    ) -> (LocalContainer, LocalContainer) {
        let search = TextFieldContent::new("Search Query", "");
        let ping = Button::new("Sidebar Ping").with_variant(ButtonVariant::Quiet);
        let mut sidebar_host = ContentHost::new(Content::new(
            SIDEBAR_STACK_ID,
            StackContent::vertical(
                8.0,
                vec![
                    Content::new(SIDEBAR_PING_ID, ping),
                    Content::new(SIDEBAR_SEARCH_ID, search),
                ],
            ),
        ))
        .expect("sidebar host");
        sidebar_host.set_action_events(true);

        let pings = sidebar_pings.clone();
        let search_snap = search_host_ref.clone();
        let sidebar = LocalContainer::from_source("sidebar", sidebar_host)
            .title("Sidebar")
            .search_entry(SIDEBAR_SEARCH_ID)
            .on_action(move |host, records| {
                for record in records {
                    if record.action.target == SIDEBAR_PING_ID
                        && record.action.kind == ContentActionKind::Activate
                    {
                        pings.fetch_add(1, Ordering::SeqCst);
                    }
                }
                if let Some(field) = host
                    .get(SIDEBAR_SEARCH_ID)
                    .and_then(|node| node.component::<TextFieldContent>())
                {
                    *search_snap.lock().unwrap() = Some(field.text().to_owned());
                }
            });

        let mut detail_host = ContentHost::new(Content::new(
            TARGET_SUBMIT_ID,
            Button::new("Target Submit").with_variant(ButtonVariant::Primary),
        ))
        .expect("detail host");
        detail_host.set_action_events(true);

        let submits = target_submits.clone();
        let detail = LocalContainer::from_source(
            "detail",
            DetailContent {
                host: detail_host,
                activations: activations.clone(),
                statuses: detail_statuses.clone(),
            },
        )
        .title("Detail")
        .on_action(move |_host, records| {
            for record in records {
                if record.action.target == TARGET_SUBMIT_ID
                    && record.action.kind == ContentActionKind::Activate
                {
                    submits.fetch_add(1, Ordering::SeqCst);
                }
            }
        });

        (sidebar, detail)
    }

    fn run_scope_a_1(data_root: &Path) {
        let sidebar_pings = Arc::new(AtomicUsize::new(0));
        let target_submits = Arc::new(AtomicUsize::new(0));
        let activations = Arc::new(Mutex::new(Vec::new()));
        let detail_statuses = Arc::new(Mutex::new(Vec::new()));
        let search_text = Arc::new(Mutex::new(None));
        let nav_statuses = Arc::new(Mutex::new(Vec::new()));

        let nav_statuses_cb = nav_statuses.clone();
        let options = NavigationOptions::scoped(data_root, "workspace-alpha")
            .expect("scope A")
            .initial_entries(vec![
                entry("a-1", "Alpha One"),
                entry("a-2", "Alpha Two"),
                entry("a-3", "Alpha Three"),
            ])
            .on_status_change(move |status| {
                nav_statuses_cb.lock().unwrap().push(status.clone());
            });
        let history_path = options.history_path();

        let (sidebar, detail) = build_two_panel_containers(
            &sidebar_pings,
            &target_submits,
            &activations,
            &detail_statuses,
            &search_text,
        );
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let app = AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
            .expect("window")
            .navigation(options);

        let act_check = activations.clone();
        let nav_check = nav_statuses.clone();
        let path_check = history_path.clone();
        run_script(vec![
            (100, Action::ActivateApp),
            (
                900,
                hook(move || {
                    let statuses = nav_check.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-alpha" && cur.id == "a-3"
                        ),
                        "expected Ready on a-3 in A-1, got {statuses:?}"
                    );
                }),
            ),
            (
                1000,
                Action::KeyCharactersModified {
                    key_code: 33,
                    chars: "[",
                    modifiers: cmd_modifiers(),
                },
            ),
            (
                1500,
                hook(move || {
                    let acts = act_check.lock().unwrap();
                    let last = acts.last().expect("Back activation in A-1");
                    assert_eq!(last.kind, NavigationActivationKind::Back);
                    assert_eq!(last.entry.id, "a-2");

                    let raw: serde_json::Value = serde_json::from_slice(
                        &std::fs::read(&path_check).expect("read scope A nav.json"),
                    )
                    .expect("parse scope A nav.json");
                    assert_eq!(raw["history_id"], "workspace-alpha");
                    assert_eq!(raw["cursor"], 1);
                    let ids: Vec<&str> = raw["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|e| e["id"].as_str().unwrap())
                        .collect();
                    assert_eq!(ids, vec!["a-1", "a-2", "a-3"]);
                }),
            ),
            (1600, Action::Quit),
        ]);

        app.run().expect("run scope A-1");
        println!("NAV_SCOPE_CHILD_OK scenario=scope-a-1");
    }

    fn run_scope_b(data_root: &Path) {
        let sidebar_pings = Arc::new(AtomicUsize::new(0));
        let target_submits = Arc::new(AtomicUsize::new(0));
        let activations = Arc::new(Mutex::new(Vec::new()));
        let detail_statuses = Arc::new(Mutex::new(Vec::new()));
        let search_text = Arc::new(Mutex::new(None));
        let nav_statuses = Arc::new(Mutex::new(Vec::new()));

        let alpha_path = scope_directory(data_root, "workspace-alpha")
            .unwrap()
            .join("nav.json");
        let alpha_bytes_before = std::fs::read(&alpha_path).expect("alpha nav.json exists");

        let nav_statuses_cb = nav_statuses.clone();
        let options = NavigationOptions::scoped(data_root, "workspace-beta")
            .expect("scope B")
            .initial_entries(vec![entry("b-1", "Beta One"), entry("b-2", "Beta Two")])
            .on_status_change(move |status| {
                nav_statuses_cb.lock().unwrap().push(status.clone());
            });
        let beta_path = options.history_path();

        let (sidebar, detail) = build_two_panel_containers(
            &sidebar_pings,
            &target_submits,
            &activations,
            &detail_statuses,
            &search_text,
        );
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let app = AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
            .expect("window")
            .navigation(options);

        let nav_check = nav_statuses.clone();
        run_script(vec![
            (100, Action::ActivateApp),
            (
                1000,
                hook(move || {
                    let statuses = nav_check.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-beta" && cur.id == "b-2"
                        ),
                        "expected Ready on b-2 in B, got {statuses:?}"
                    );
                    assert_eq!(
                        std::fs::read(&alpha_path).expect("alpha after B"),
                        alpha_bytes_before,
                        "scope B must not mutate scope A nav.json"
                    );
                    let raw: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(&beta_path).expect("beta nav.json"))
                            .unwrap();
                    assert_eq!(raw["history_id"], "workspace-beta");
                }),
            ),
            (1150, Action::Quit),
        ]);

        app.run().expect("run scope B");
        println!("NAV_SCOPE_CHILD_OK scenario=scope-b");
    }

    fn run_scope_a_2(data_root: &Path) {
        let sidebar_pings = Arc::new(AtomicUsize::new(0));
        let target_submits = Arc::new(AtomicUsize::new(0));
        let activations = Arc::new(Mutex::new(Vec::new()));
        let detail_statuses = Arc::new(Mutex::new(Vec::new()));
        let search_text = Arc::new(Mutex::new(None));
        let nav_statuses = Arc::new(Mutex::new(Vec::new()));

        let nav_statuses_cb = nav_statuses.clone();
        let options = NavigationOptions::scoped(data_root, "workspace-alpha")
            .expect("scope A reopen")
            .on_status_change(move |status| {
                nav_statuses_cb.lock().unwrap().push(status.clone());
            });
        let history_path = options.history_path();

        let (sidebar, detail) = build_two_panel_containers(
            &sidebar_pings,
            &target_submits,
            &activations,
            &detail_statuses,
            &search_text,
        );
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let app = AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
            .expect("window")
            .navigation(options);

        let nav_check = nav_statuses.clone();
        let act_restore = activations.clone();
        let act_forward = activations.clone();
        let act_back = activations.clone();
        let path_check = history_path.clone();
        run_script(vec![
            (100, Action::ActivateApp),
            (
                1000,
                hook(move || {
                    let statuses = nav_check.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-alpha" && cur.id == "a-2"
                        ),
                        "expected cold reopen of scope A to restore cursor 1 (a-2), got {statuses:?}"
                    );
                    let acts = act_restore.lock().unwrap();
                    let last = acts.last().expect("Restore activation in A-2");
                    assert_eq!(last.kind, NavigationActivationKind::Restore);
                    assert_eq!(last.entry.id, "a-2");

                    let raw: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(&path_check).unwrap()).unwrap();
                    assert_eq!(raw["cursor"], 1);
                    let ids: Vec<&str> = raw["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|e| e["id"].as_str().unwrap())
                        .collect();
                    assert_eq!(ids, vec!["a-1", "a-2", "a-3"]);
                }),
            ),
            (
                1150,
                Action::KeyCharactersModified {
                    key_code: 30,
                    chars: "]",
                    modifiers: cmd_modifiers(),
                },
            ),
            (
                1600,
                hook(move || {
                    let acts = act_forward.lock().unwrap();
                    let last = acts.last().expect("Forward activation in A-2");
                    assert_eq!(last.kind, NavigationActivationKind::Forward);
                    assert_eq!(last.entry.id, "a-3");
                }),
            ),
            (
                1700,
                Action::KeyCharactersModified {
                    key_code: 33,
                    chars: "[",
                    modifiers: cmd_modifiers(),
                },
            ),
            (
                2150,
                hook(move || {
                    let acts = act_back.lock().unwrap();
                    let last = acts.last().expect("Back activation in A-2");
                    assert_eq!(last.kind, NavigationActivationKind::Back);
                    assert_eq!(last.entry.id, "a-2");
                }),
            ),
            (2250, Action::Quit),
        ]);

        app.run().expect("run scope A-2");
        println!("NAV_SCOPE_CHILD_OK scenario=scope-a-2");
    }

    fn run_mismatch_recovery(data_root: &Path) {
        let sidebar_pings = Arc::new(AtomicUsize::new(0));
        let target_submits = Arc::new(AtomicUsize::new(0));
        let activations = Arc::new(Mutex::new(Vec::new()));
        let detail_statuses = Arc::new(Mutex::new(Vec::new()));
        let search_text = Arc::new(Mutex::new(None));
        let nav_statuses = Arc::new(Mutex::new(Vec::new()));

        let settings_path = data_root.join("settings/settings.toml");
        let settings = SettingsWindow::from_toml(SETTINGS_SCHEMA, settings_path)
            .expect("valid settings schema")
            .display_mode(SettingsDisplayMode::Independent);

        let nav_statuses_cb = nav_statuses.clone();
        let options = NavigationOptions::scoped(data_root, "workspace-alpha")
            .expect("scoped mismatch")
            .on_status_change(move |status| {
                nav_statuses_cb.lock().unwrap().push(status.clone());
            });
        let history_path = options.history_path();
        let original_bytes = std::fs::read(&history_path).expect("original mismatched nav.json");

        let (sidebar, detail) = build_two_panel_containers(
            &sidebar_pings,
            &target_submits,
            &activations,
            &detail_statuses,
            &search_text,
        );
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let app = AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
            .expect("window")
            .navigation(options)
            .settings(settings);

        let nav_1 = nav_statuses.clone();
        let detail_1 = detail_statuses.clone();
        let acts_1 = activations.clone();
        let orig_1 = original_bytes.clone();
        let path_1 = history_path.clone();

        let acts_2 = activations.clone();

        let pings_check = sidebar_pings.clone();
        let search_check = search_text.clone();

        let nav_3 = nav_statuses.clone();
        let orig_3 = original_bytes.clone();
        let path_3 = history_path.clone();

        let path_fix = history_path.clone();
        let nav_4 = nav_statuses.clone();
        let acts_4 = activations.clone();
        let submits_4 = target_submits.clone();
        let acts_5 = activations.clone();

        run_script(vec![
            (100, Action::ActivateApp),
            (
                1000,
                hook(move || {
                    let statuses = nav_1.lock().unwrap();
                    match statuses.last() {
                        Some(NavigationStatus::Failed(failure)) => {
                            assert_eq!(
                                failure.kind,
                                NavigationFailureKind::ScopeMismatch {
                                    expected: "workspace-alpha".into(),
                                    found: "tekes-workbench".into(),
                                }
                            );
                            assert!(failure.original_files_preserved);
                        }
                        other => panic!("expected ScopeMismatch failure, got {other:?}"),
                    }
                    let d_statuses = detail_1.lock().unwrap();
                    assert!(
                        d_statuses
                            .iter()
                            .any(|s| matches!(s, NavigationStatus::Failed(_))),
                        "ContainerContent::on_navigation_status must observe failure: {d_statuses:?}"
                    );
                    assert_eq!(
                        std::fs::read(&path_1).unwrap(),
                        orig_1,
                        "original mismatched file must stay untouched"
                    );
                    assert!(acts_1.lock().unwrap().is_empty());
                }),
            ),
            (
                1050,
                Action::ExpectPublishedLabel {
                    label: "Retry",
                    present: true,
                },
            ),
            (
                1080,
                Action::ExpectPublishedLabel {
                    label: "Settings",
                    present: true,
                },
            ),
            (
                1110,
                Action::ExpectPublishedLabel {
                    label: "Target Submit",
                    present: false,
                },
            ),
            (
                1150,
                Action::KeyCharactersModified {
                    key_code: 33,
                    chars: "[",
                    modifiers: cmd_modifiers(),
                },
            ),
            (
                1350,
                hook(move || {
                    assert!(
                        acts_2.lock().unwrap().is_empty(),
                        "target-dependent Cmd+[ must stay disabled while recovery failed"
                    );
                }),
            ),
            // Keyboard: Tab -> Retry, Tab -> Settings, Enter -> open Settings window.
            (1450, Action::Key { key_code: 48 }),
            (1550, Action::Key { key_code: 48 }),
            (1650, Action::Key { key_code: 36 }),
            (
                2900,
                Action::ExpectLifecycle {
                    label: "settings_opened_via_keyboard",
                    primary_visible: Some(true),
                    primary_dormant: Some(false),
                    visible_windows: Some(2),
                    close_menu_title: None,
                    close_menu_enabled: None,
                    new_window_enabled: None,
                    redraws_delta_zero_since: None,
                },
            ),
            (
                3050,
                Action::KeyEquivalent {
                    chars: "w",
                    key_code: 13,
                    control: false,
                    alt: false,
                    shift: false,
                    command: true,
                },
            ),
            (
                3450,
                Action::ExpectLifecycle {
                    label: "settings_closed_after_keyboard",
                    primary_visible: Some(true),
                    primary_dormant: Some(false),
                    visible_windows: Some(1),
                    close_menu_title: None,
                    close_menu_enabled: None,
                    new_window_enabled: None,
                    redraws_delta_zero_since: None,
                },
            ),
            (3550, Action::ActivateApp),
            // Independent sidebar UI remains interactive while navigation failed.
            (
                3750,
                Action::ClickPublished {
                    label: "Sidebar Ping",
                    secondary: false,
                },
            ),
            (
                3950,
                hook(move || {
                    assert_eq!(
                        pings_check.load(Ordering::SeqCst),
                        1,
                        "independent sidebar button must respond while navigation failed"
                    );
                }),
            ),
            (
                4050,
                Action::ClickPublished {
                    label: "Search Query",
                    secondary: false,
                },
            ),
            (4250, Action::Text("scope-ok".into())),
            (
                4450,
                hook(move || {
                    let current = search_check.lock().unwrap().clone().unwrap_or_default();
                    assert!(
                        current.contains("scope-ok"),
                        "independent sidebar Search must accept text while navigation failed: {current:?}"
                    );
                }),
            ),
            // AX actions while file is still broken -> Retry preserves file, Settings opens Settings.
            (4600, Action::AXPressPublished { label: "Retry" }),
            (
                5200,
                hook(move || {
                    let statuses = nav_3.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Failed(f))
                                if matches!(f.kind, NavigationFailureKind::ScopeMismatch { .. })
                        ),
                        "retrying broken file must stay ScopeMismatch: {statuses:?}"
                    );
                    assert_eq!(
                        std::fs::read(&path_3).unwrap(),
                        orig_3,
                        "Retry failure must keep original bytes untouched"
                    );
                }),
            ),
            (5350, Action::AXPressPublished { label: "Settings" }),
            (
                6200,
                Action::ExpectLifecycle {
                    label: "settings_opened_via_ax",
                    primary_visible: Some(true),
                    primary_dormant: Some(false),
                    visible_windows: Some(2),
                    close_menu_title: None,
                    close_menu_enabled: None,
                    new_window_enabled: None,
                    redraws_delta_zero_since: None,
                },
            ),
            (
                6350,
                Action::KeyEquivalent {
                    chars: "w",
                    key_code: 13,
                    control: false,
                    alt: false,
                    shift: false,
                    command: true,
                },
            ),
            (
                6750,
                Action::ExpectLifecycle {
                    label: "settings_closed_after_ax",
                    primary_visible: Some(true),
                    primary_dormant: Some(false),
                    visible_windows: Some(1),
                    close_menu_title: None,
                    close_menu_enabled: None,
                    new_window_enabled: None,
                    redraws_delta_zero_since: None,
                },
            ),
            (6850, Action::ActivateApp),
            // Fix the test copy on disk in place, then click Retry via mouse without restarting.
            (
                7050,
                hook(move || {
                    write_history_file(&path_fix, "workspace-alpha", &["doc-1", "doc-2"], 1);
                }),
            ),
            (
                7200,
                Action::ClickPublished {
                    label: "Retry",
                    secondary: false,
                },
            ),
            (
                7950,
                Action::ExpectPublishedLabel {
                    label: "Retry",
                    present: false,
                },
            ),
            (
                8000,
                Action::ExpectPublishedLabel {
                    label: "Target Submit",
                    present: true,
                },
            ),
            (
                8050,
                hook(move || {
                    let statuses = nav_4.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-alpha" && cur.id == "doc-2"
                        ),
                        "expected Ready on doc-2 after in-place Retry, got {statuses:?}"
                    );
                    let acts = acts_4.lock().unwrap();
                    let last = acts.last().expect("Restore activation after Retry");
                    assert_eq!(last.kind, NavigationActivationKind::Restore);
                    assert_eq!(last.entry.id, "doc-2");
                }),
            ),
            (
                8150,
                Action::ClickPublished {
                    label: "Target Submit",
                    secondary: false,
                },
            ),
            (
                8350,
                hook(move || {
                    assert_eq!(
                        submits_4.load(Ordering::SeqCst),
                        1,
                        "target panel button must re-enable after in-place Retry"
                    );
                }),
            ),
            (
                8450,
                Action::KeyCharactersModified {
                    key_code: 33,
                    chars: "[",
                    modifiers: cmd_modifiers(),
                },
            ),
            (
                8850,
                hook(move || {
                    let acts = acts_5.lock().unwrap();
                    let last = acts.last().expect("Back activation after Retry");
                    assert_eq!(last.kind, NavigationActivationKind::Back);
                    assert_eq!(last.entry.id, "doc-1");
                }),
            ),
            (8950, Action::Quit),
        ]);

        app.run().expect("run mismatch recovery");
        println!("NAV_SCOPE_CHILD_OK scenario=mismatch-recovery");
    }

    fn run_switch_workspace(data_root: &Path) {
        let sidebar_pings = Arc::new(AtomicUsize::new(0));
        let target_submits = Arc::new(AtomicUsize::new(0));
        let activations = Arc::new(Mutex::new(Vec::new()));
        let detail_statuses = Arc::new(Mutex::new(Vec::new()));
        let search_text = Arc::new(Mutex::new(None));
        let nav_statuses = Arc::new(Mutex::new(Vec::new()));
        let select_gamma = Arc::new(AtomicUsize::new(0));
        let gamma_requested = select_gamma.clone();
        let gamma_root = data_root.join("gamma-root");
        let scope_update_root = gamma_root.clone();
        let gamma_path = scope_directory(&gamma_root, "workspace-gamma")
            .unwrap()
            .join("nav.json");
        let beta_path = scope_directory(data_root, "workspace-beta")
            .unwrap()
            .join("nav.json");
        let beta_bytes = std::fs::read(&beta_path).unwrap();

        let nav_statuses_cb = nav_statuses.clone();
        let options = NavigationOptions::scoped(data_root, "workspace-alpha")
            .expect("scoped mismatch")
            .on_prepare(move |root, scope| {
                if scope.as_str() == "workspace-gamma" {
                    assert_eq!(root, gamma_root);
                    assert!(!scope.lock_path(root).unwrap().exists());
                    write_history_file(&gamma_path, scope.as_str(), &["c-restored"], 0);
                }
                Ok(())
            })
            .on_status_change(move |status| {
                nav_statuses_cb.lock().unwrap().push(status.clone());
            })
            .on_scope_change(move |scope| {
                if scope.as_str() != "workspace-beta" || gamma_requested.load(Ordering::SeqCst) == 0
                {
                    return Ok(None);
                }
                Ok(Some(NavigationScopeUpdate {
                    data_root: Some(scope_update_root.clone()),
                    scope: NavigationScope::new("workspace-gamma")?,
                    initial_entries: vec![entry("c-fallback", "Gamma fallback")],
                    window_title: Some("Gamma Workspace".into()),
                }))
            })
            .on_workspace_switch(|failure| {
                assert!(matches!(
                    failure.kind,
                    NavigationFailureKind::ScopeMismatch { .. }
                ));
                Ok(NavigationWorkspaceSwitch::Rebind {
                    data_root: None,
                    scope: NavigationScope::new("workspace-beta")?,
                    initial_entries: Vec::new(),
                    window_title: Some("Beta Workspace".into()),
                })
            });

        let (sidebar, detail) = build_two_panel_containers(
            &sidebar_pings,
            &target_submits,
            &activations,
            &detail_statuses,
            &search_text,
        );
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let app = AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
            .expect("window")
            .navigation(options);

        let nav_check = nav_statuses.clone();
        let act_check = activations.clone();
        let submit_check = target_submits.clone();
        run_script(vec![
            (100, Action::ActivateApp),
            (
                950,
                Action::ExpectPublishedLabel {
                    label: "Switch Workspace",
                    present: true,
                },
            ),
            (
                1000,
                Action::ExpectPublishedLabel {
                    label: "Target Submit",
                    present: false,
                },
            ),
            (
                1100,
                Action::AXPressPublished {
                    label: "Switch Workspace",
                },
            ),
            (
                1950,
                Action::ExpectPublishedLabel {
                    label: "Switch Workspace",
                    present: false,
                },
            ),
            (
                2000,
                Action::ExpectPublishedLabel {
                    label: "Target Submit",
                    present: true,
                },
            ),
            (
                2050,
                hook(move || {
                    let statuses = nav_check.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-beta" && cur.id == "b-only"
                        ),
                        "expected Ready on rebound workspace-beta, got {statuses:?}"
                    );
                    let acts = act_check.lock().unwrap();
                    let last = acts.last().expect("Restore on rebound workspace");
                    assert_eq!(last.kind, NavigationActivationKind::Restore);
                    assert_eq!(last.entry.id, "b-only");
                }),
            ),
            (
                2150,
                Action::ClickPublished {
                    label: "Target Submit",
                    secondary: false,
                },
            ),
            (
                2350,
                hook(move || {
                    assert_eq!(submit_check.load(Ordering::SeqCst), 1);
                }),
            ),
            (2450, hook(move || select_gamma.store(1, Ordering::SeqCst))),
            (2500, Action::WakeRedraw),
            (
                3300,
                hook(move || {
                    let statuses = nav_statuses.lock().unwrap();
                    assert!(
                        matches!(
                            statuses.last(),
                            Some(NavigationStatus::Ready { scope, current: Some(cur), .. })
                                if scope == "workspace-gamma" && cur.id == "c-restored"
                        ),
                        "expected new scope to restore prepared history, got {statuses:?}"
                    );
                    assert_eq!(std::fs::read(&beta_path).unwrap(), beta_bytes);
                }),
            ),
            (3400, Action::Quit),
        ]);

        app.run().expect("run switch workspace");
        println!("NAV_SCOPE_CHILD_OK scenario=switch-workspace");
    }

    fn spawn_child(exe: &Path, scenario: &str, data_root: &Path) {
        let output = std::process::Command::new(exe)
            .env(CHILD_ENV, scenario)
            .env(ROOT_ENV, data_root)
            .output()
            .unwrap_or_else(|e| panic!("spawn {scenario}: {e}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            panic!(
                "child scenario `{scenario}` failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status
            );
        }
        let marker = format!("NAV_SCOPE_CHILD_OK scenario={scenario}");
        assert!(
            stdout.contains(&marker),
            "child `{scenario}` missing success marker `{marker}`\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        eprintln!("PASS {scenario}");
    }

    pub fn run() {
        let args: Vec<String> = std::env::args().collect();
        if tekes_ui_app_host::run_component_worker_from_args(&args)
            .expect("component worker dispatch")
        {
            return;
        }
        if let Ok(scenario) = std::env::var(CHILD_ENV) {
            let root = PathBuf::from(std::env::var_os(ROOT_ENV).expect("child root env"));
            match scenario.as_str() {
                "scope-a-1" => run_scope_a_1(&root),
                "scope-b" => run_scope_b(&root),
                "scope-a-2" => run_scope_a_2(&root),
                "mismatch-recovery" => run_mismatch_recovery(&root),
                "switch-workspace" => run_switch_workspace(&root),
                other => panic!("unknown child scenario `{other}`"),
            }
            return;
        }

        let base = std::env::temp_dir().join(format!(
            "tekes-nav-scope-native-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let exe = std::env::current_exe().expect("current test exe");

        // 1. A -> B -> A cold start under one shared data_root.
        let aba_root = base.join("aba");
        std::fs::create_dir_all(&aba_root).unwrap();
        spawn_child(&exe, "scope-a-1", &aba_root);
        spawn_child(&exe, "scope-b", &aba_root);
        spawn_child(&exe, "scope-a-2", &aba_root);

        // 2. Real-window ScopeMismatch recovery + independent UI + target gating + in-place Retry.
        let mismatch_root = base.join("mismatch");
        let mismatch_alpha = scope_directory(&mismatch_root, "workspace-alpha").unwrap();
        write_history_file(
            &mismatch_alpha.join("nav.json"),
            "tekes-workbench",
            &["doc-1", "doc-2"],
            1,
        );
        spawn_child(&exe, "mismatch-recovery", &mismatch_root);

        // 3. Real-window Switch Workspace rebinding via AXPress, then a host selection change.
        let switch_root = base.join("switch");
        let switch_alpha = scope_directory(&switch_root, "workspace-alpha").unwrap();
        let switch_beta = scope_directory(&switch_root, "workspace-beta").unwrap();
        write_history_file(&switch_alpha.join("nav.json"), "other-scope", &["a-x"], 0);
        write_history_file(
            &switch_beta.join("nav.json"),
            "workspace-beta",
            &["b-only"],
            0,
        );
        spawn_child(&exe, "switch-workspace", &switch_root);

        if base.exists() {
            let _ = std::fs::remove_dir_all(&base);
        }
        println!("NAV_SCOPE_NATIVE_ALL_OK");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}
