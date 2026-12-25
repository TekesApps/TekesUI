//! Public A2UI wire to mounted Content semantics. No platform announcement is requested.
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiConfig, BASIC_CORE_V1_CATALOG_ID, BasicCatalogHostPorts, BasicCoreAssembly,
    assemble_basic_core_v1,
};
use tekes_ui_controls::composition::{ComponentId, ContentLiveRegion, ContentSemantics};
use tekes_ui_dynamic::{
    DynamicNodeSpec, DynamicSurfaceMutation, EvalExpr, RecordingSink, ResourceQuota,
    RuntimeErrorKind, SessionId,
};

fn send(asm: &mut BasicCoreAssembly, session: &SessionId, message: Value) -> Vec<String> {
    asm.adapter
        .process_json(&mut asm.runtime, session, &message.to_string())
}

fn read(asm: &BasicCoreAssembly, session: &SessionId, id: ComponentId) -> ContentSemantics {
    asm.runtime
        .surface_host(session, "live")
        .unwrap()
        .semantic_scope()
        .semantics()
        .into_iter()
        .find(|n| n.id == id)
        .unwrap()
        .semantics
}

fn live(asm: &BasicCoreAssembly, session: &SessionId, id: ComponentId) -> ContentLiveRegion {
    asm.runtime
        .surface_host(session, "live")
        .unwrap()
        .semantic_scope()
        .live_region(id)
}

#[test]
fn live_regions_update_without_moving_focus_and_failed_batches_keep_prior_semantics() {
    use ContentLiveRegion::{Assertive, Off, Polite};
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        BasicCatalogHostPorts::default(),
    )
    .unwrap();
    let session = SessionId::from("live-test");
    let field = json!({"id":"editor", "component":"TextField", "label":"Notes", "value":{"@path":"/notes"}});
    let create = json!({"version":"1.0","createSurface":{
        "surfaceId":"live","catalogId":BASIC_CORE_V1_CATALOG_ID,"dataModel":{"notes":"draft"},
        "components":[
            {"id":"root","component":"Column","children":["message","editor","hidden"]},
            {"id":"message","component":"Text","text":"Saved","@accessibility":{
                "live":"polite","label":"Status","description":"Current state"}},
            field.clone(),
            {"id":"hidden","component":"Text","text":"decoration","@accessibility":{"hidden":true,"live":"assertive"}}
        ]
    }});
    let replies = send(&mut asm, &session, create);
    assert!(replies.is_empty(), "{replies:?}");
    let id = |key: &str| {
        asm.runtime
            .node_component_id(&session, "live", &key.into())
            .unwrap()
    };
    let (message, editor, hidden) = (id("message"), id("editor"), id("hidden"));
    let status = read(&asm, &session, message);
    assert_eq!(live(&asm, &session, message), Polite);
    assert_eq!(status.name, "Status");
    assert_eq!(status.description.as_deref(), Some("Current state"));
    assert_eq!(live(&asm, &session, editor), Off);
    let host = asm.runtime.surface_host_mut(&session, "live").unwrap();
    assert!(!host.semantics().iter().any(|n| n.id == hidden));
    let scope = host.semantic_scope();
    assert_eq!(scope.live_region(message), Polite);
    assert_eq!(scope.live_region(hidden), Off);
    assert_eq!(scope.live_region(ComponentId(u64::MAX)), Off);
    assert!(host.focus(Some(editor), true));
    let mount = host.semantic_mount(editor).unwrap();
    let update = |priority: Option<&str>| {
        let mut node = field.clone();
        if let Some(value) = priority {
            node["@accessibility"] = json!({"live":value});
        }
        json!({"version":"1.0","updateComponents":{"surfaceId":"live","components":[node]}})
    };
    for (wire, expected) in [
        (Some("polite"), Polite),
        (Some("off"), Off),
        (Some("assertive"), Assertive),
        (None, Off),
    ] {
        let replies = send(&mut asm, &session, update(wire));
        assert!(replies.is_empty(), "{replies:?}");
        assert_eq!(live(&asm, &session, editor), expected);
        let host = asm.runtime.surface_host(&session, "live").unwrap();
        assert_eq!(host.focused(), Some(editor));
        assert_eq!(host.semantic_mount(editor), Some(mount));
    }
    let errors = send(&mut asm, &session, update(Some("urgent")));
    assert!(
        errors.iter().any(|e| e.contains("VALIDATION_FAILED")),
        "{errors:?}"
    );
    assert_eq!(live(&asm, &session, editor), Off);

    // Bypass wire validation so the second child fails inside the native adapter,
    // after the first child's live-region update was prepared.
    let mut first = DynamicNodeSpec::new("message", "Text");
    first
        .props
        .insert("text".into(), EvalExpr::Literal("Changed".into()));
    first.accessibility.live = Some(Assertive);
    let mut second = DynamicNodeSpec::new("editor", "TextField");
    second
        .props
        .insert("variant".into(), EvalExpr::Literal("obscured".into()));
    let err = asm
        .runtime
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "live".into(),
                nodes: vec![first, second],
            },
            &mut RecordingSink::default(),
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::InvalidNodeSpec);
    assert_eq!(read(&asm, &session, message), status);
    assert_eq!(live(&asm, &session, message), Polite);
    let host = asm.runtime.surface_host(&session, "live").unwrap();
    assert_eq!(host.focused(), Some(editor));
    assert_eq!(host.semantic_mount(editor), Some(mount));
}
