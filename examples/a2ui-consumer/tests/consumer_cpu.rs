//! Pure-CPU integration tests for `examples/a2ui-consumer`.
//!
//! No GPU adapter, offscreen window, or native GUI is launched here.

use tekes_ui_a2ui_consumer::cpu_replay::{
    run_flow_a, run_flow_b, run_flow_c, run_ime_draft_and_scroll_faults,
    verify_official_target_fixtures_separate,
};

#[test]
fn flow_a_subset_post_layout_roundtrip_and_rejection() {
    let report = run_flow_a().expect("flow A");
    assert_eq!(report["status"], "passed");
    assert_eq!(report["sessionIsolationVerified"], true);
    assert_eq!(
        report["a2uiRendererDataModel"]["surfaces"]["ticket_form_1"]["ticket"],
        report["context"]
    );
}

#[test]
fn flow_b_bidirectional_rpc_and_permission_enforcement() {
    let report = run_flow_b().expect("flow B");
    assert_eq!(report["status"], "passed");
    assert_eq!(report["formatNumberResult"], "1,234.50");
}

#[test]
fn flow_c_multicatalog_index_and_real_error_envelopes() {
    let report = run_flow_c().expect("flow C");
    assert_eq!(report["status"], "passed");
    assert_eq!(report["integrityErrorCode"], "INTEGRITY_ERROR");
    assert_eq!(report["validationErrorCode"], "VALIDATION_FAILED");
}

#[test]
fn ime_draft_and_streaming_scroll_anchor_protection() {
    let report = run_ime_draft_and_scroll_faults().expect("fault scenarios");
    assert_eq!(report["imeDeferredAndEscapeFlushed"], true);
    assert_eq!(report["localDraftProtected"], true);
    assert_eq!(report["lateAcknowledgementPreservedNewerRevision"], true);
    assert_eq!(report["undoRedoPreservedAcrossRemotePatch"], true);
    assert_eq!(report["scrollAnchorPreservedOnTailAppend"], true);
    assert_eq!(report["explicitReturnToLatestVerified"], true);
    assert_eq!(report["automaticFollowVerified"], true);
    assert!(
        report["historyItem"]
            .as_str()
            .unwrap()
            .starts_with("日志条目 ")
    );
    let value = |key: &str| report[key].as_f64().unwrap();
    assert!((value("historyScreenY") - value("historyScreenYAfterAppend")).abs() < 0.001);
    assert!((value("explicitFollowOffset") - value("limitAfter")).abs() < 0.001);
    assert!(value("limitAfterFollowAppend") > value("limitAfter"));
    assert!((value("offsetAfterFollowAppend") - value("limitAfterFollowAppend")).abs() < 0.001);
}

#[test]
fn official_target_fixtures_stay_separate_from_subset() {
    let report = verify_official_target_fixtures_separate().expect("separation check");
    assert_eq!(
        report["targetStructureChecks"],
        serde_json::json!({"A":7, "B":6, "C":3})
    );
    assert_eq!(
        report["targetFixturesRejectedBySubset"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[cfg(target_os = "macos")]
#[test]
fn apphost_local_container_from_source_cpu_smoke() {
    let report = tekes_ui_a2ui_consumer::apphost_embed::verify_apphost_local_container_cpu()
        .expect("AppHost LocalContainer::from_source CPU check");
    assert_eq!(report["status"], "passed");
    assert_eq!(report["borrowedHostClosedLoop"], true);
    assert_eq!(report["actionCount"], 1);
}

#[cfg(target_os = "macos")]
#[test]
fn apphost_with_host_preserves_geometry_ax_and_pointer_click_path() {
    let report =
        tekes_ui_a2ui_consumer::apphost_embed::verify_apphost_with_host_ax_and_pointer_click_cpu()
            .expect("with_host AX & pointer click regression");
    assert_eq!(report["status"], "passed");
    assert_eq!(report["geometryCurrentAfterReadOnly"], true);
    assert_eq!(report["axStampStable"], true);
    assert_eq!(report["pointerClickSubmitted"], true);
    assert_eq!(report["actionCount"], 1);
}

#[test]
fn layout_mounts_only_with_v2_and_renders_at_both_widths() {
    use tekes_ui_a2ui::assemble_basic_core_v2;
    use tekes_ui_a2ui_consumer::cpu_replay::render_all_themes;
    use tekes_ui_a2ui_consumer::fixtures::{
        SceneKind, assemble_consumer, default_strict_config, mount_scene,
    };
    use tekes_ui_dynamic::SessionId;
    use tekes_ui_scene::Rect;

    let scene = SceneKind::parse("layout").unwrap();
    assert!(SceneKind::ALL.contains(&scene));
    let session = SessionId::from("layout-test");
    let mut v1 = assemble_consumer(default_strict_config()).unwrap();
    assert!(mount_scene(&mut v1, &session, scene).is_err());
    let mut v2 = assemble_basic_core_v2(
        default_strict_config(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let surface = mount_scene(&mut v2, &session, scene).unwrap();
    for width in [600.0, 840.0] {
        render_all_themes(
            &mut v2.runtime,
            &session,
            &surface,
            Rect::new(0.0, 0.0, width, 640.0),
        )
        .unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn layout_borrowed_host_clicks_swap_widths_and_keep_the_draft() {
    use tekes_ui_a2ui_consumer::apphost_embed::A2uiContainerSource;
    use tekes_ui_a2ui_consumer::cpu_replay::CpuTextHost;
    use tekes_ui_a2ui_consumer::fixtures::SceneKind;
    use tekes_ui_app_host::LocalContainer;
    use tekes_ui_controls::composition::ContentEvent;
    use tekes_ui_scene::{Point, Rect, Scene};
    use tekes_ui_tokens::{Palette, Theme};

    let source = A2uiContainerSource::open(SceneKind::Layout).unwrap();
    let log = source.outbound_log();
    let [problem, plan, expand] =
        ["problem", "plan", "expand"].map(|key| source.node_component_id(key).unwrap());
    let mut container = LocalContainer::from_source("layout-click", source);
    let draft = "核对下载日志";
    for (step, width) in [600.0, 600.0, 840.0, 840.0].into_iter().enumerate() {
        let frame = Rect::new(0.0, 0.0, width, 640.0);
        container.with_host(&mut |host| {
            host.set_window_active(true);
            host.render(
                &mut Scene::new(),
                &mut CpuTextHost,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .unwrap();
            let nodes = host.semantics();
            let node = |id| nodes.iter().find(|n| n.id == id).unwrap();
            let left = node(problem).frame;
            let right = node(plan).frame;
            assert!(left.max_x() <= right.min_x() && right.max_x() <= frame.max_x());
            let gap = right.min_x() - left.max_x();
            assert!((gap - 8.0).abs() <= 0.5, "step {step} gap {gap}");
            let (wide, narrow) = if step == 2 {
                (right, left)
            } else {
                (left, right)
            };
            assert!((wide.size.width - narrow.size.width * 2.0).abs() <= 2.0);
            if step > 0 {
                assert_eq!(node(plan).semantics.value.as_deref(), Some(draft));
            }
            if step == 3 {
                return;
            }
            let target = if step == 0 { plan } else { expand };
            let rect = node(target).frame;
            let point = Point::new(
                rect.min_x() + rect.size.width * 0.5,
                rect.min_y() + rect.size.height * 0.5,
            );
            assert_eq!(host.pointer_hit_test(point), Some(target));
            host.event(&ContentEvent::PointerDown(point));
            host.event(&ContentEvent::PointerUp(point));
            if step == 0 {
                assert_eq!(host.focused(), Some(plan));
                host.event(&ContentEvent::Commit {
                    text: draft.to_owned(),
                    replacement: None,
                });
            }
        });
    }
    let frames = log.lock().unwrap();
    assert_eq!(frames.len(), 2, "{frames:?}");
    for (raw, expected) in frames.iter().zip(["expandPlan", "expandProblem"]) {
        let frame: serde_json::Value = serde_json::from_str(raw).unwrap();
        assert_eq!(frame["action"]["name"], expected);
    }
}

#[test]
fn error_scene_exposes_empty_list_and_both_diagnostics_in_reading_order() {
    use tekes_ui_a2ui_consumer::cpu_replay::CpuTextHost;
    use tekes_ui_a2ui_consumer::fixtures::{
        SceneKind, assemble_consumer, default_strict_config, mount_scene,
    };
    use tekes_ui_controls::composition::ListContent;
    use tekes_ui_dynamic::{NodeKey, SessionId};
    use tekes_ui_scene::{Rect, Scene};
    use tekes_ui_tokens::{Palette, Theme};
    let mut asm = assemble_consumer(default_strict_config()).unwrap();
    let session = SessionId::from("error-scene");
    let sid = mount_scene(&mut asm, &session, SceneKind::Error).unwrap();
    for width in [600.0, 840.0] {
        let frame = Rect::new(0.0, 0.0, width, 640.0);
        for theme in Theme::ALL {
            asm.runtime
                .render_surface(
                    &session,
                    &sid,
                    &mut Scene::default(),
                    &mut CpuTextHost,
                    frame,
                    frame,
                    Palette::from(theme),
                )
                .unwrap();
            let id = |key: &str| {
                asm.runtime
                    .node_component_id(&session, &sid, &NodeKey::from(key))
                    .unwrap()
            };
            let host = asm.runtime.surface_host(&session, &sid).unwrap();
            assert!(
                host.get(id("empty_list"))
                    .unwrap()
                    .component::<ListContent>()
                    .unwrap()
                    .items()
                    .is_empty()
            );
            let nodes = host.semantics();
            let mut bottom = 0.0;
            for (key, label) in [
                ("empty_heading", "空态展示"),
                ("empty_title", "暂无巡检任务"),
                ("err_heading", "安全与校验拦截"),
                ("err_obscured_text", "密码"),
                (
                    "err_obscured_diag",
                    "VALIDATION_FAILED · 路径：/createSurface/components/1/variant",
                ),
                ("err_val_text", "必须为字符串"),
                (
                    "err_val_diag",
                    "VALIDATION_FAILED · 路径：/createSurface/components/0/text",
                ),
            ] {
                let n = nodes
                    .iter()
                    .find(|n| n.id == id(key))
                    .unwrap_or_else(|| panic!("missing {key}"));
                assert!(n.semantics.name.contains(label), "{key} {:?}", n.semantics);
                let r = n.frame;
                assert!(
                    r.min_y() >= bottom
                        && r.max_y() <= frame.max_y()
                        && r.size.height > 0.0
                        && r.min_x() >= 0.0
                        && r.max_x() <= width
                        && r.size.width > 0.0,
                    "{key} {r:?}"
                );
                bottom = r.max_y();
            }
        }
    }
}
