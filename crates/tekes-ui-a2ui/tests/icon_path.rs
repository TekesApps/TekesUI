//! The wire can select only host-registered immutable paths.
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiAdapter, A2uiConfig, BASIC_CORE_V3_CATALOG_ID, ICON_PATH_CATALOG_ID, IconPathCatalog,
    basic_core_v3_catalog_definition, validate_catalog_definition,
};
use tekes_ui_controls::composition::IconContent;
use tekes_ui_dynamic::{DynamicRuntime, LocalCatalogRegistry, NodeKey, ProtocolAdapter, SessionId};
use tekes_ui_icons::Glyph;

const PATH: &str = "M 2 2 L 22 12 L 2 22 Z";
macro_rules! glyph {
    ($name:literal, $path:literal) => { Glyph{name:$name,svg:concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="currentColor" d=""#,$path,r#""/></svg>"#)} };
}
const APPROVED: Glyph = glyph!("host-play", "M 2 2 L 22 12 L 2 22 Z");
const SECOND: Glyph = glyph!(
    "host-heart",
    "M 12 22 Q 0 12 2 6 C 3 1 10 1 12 6 C 14 1 21 1 22 6 Q 24 12 12 22 Z"
);

fn enabled() -> A2uiConfig {
    A2uiConfig {
        allow_svg_path: true,
        ..Default::default()
    }
}
fn message(id: &str, name: Value) -> String {
    json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":id,"components":[{"id":"root","component":"Icon","name":name}]}}).to_string()
}

#[test]
fn endpoint_requires_both_host_opt_in_and_exact_catalog_registration() {
    let cfg = enabled();
    assert!(IconPathCatalog::new(&A2uiConfig::default(), &[APPROVED]).is_err());
    let paths = IconPathCatalog::new(&cfg, &[APPROVED, SECOND]).unwrap();
    assert_eq!(paths.extensions(), &[APPROVED, SECOND]);
    let schema = paths.definition();
    assert_eq!(
        schema["components"]["Icon"]["properties"]["name"]["properties"]["svgPath"]["enum"][0],
        PATH
    );
    let meta = validate_catalog_definition(&schema).unwrap();
    let msg = message(ICON_PATH_CATALOG_ID, json!({"svgPath":PATH}));
    let mut adapter = A2uiAdapter::new(cfg);
    assert!(adapter.decode(msg.clone()).is_err());
    let mut disabled = A2uiAdapter::new(Default::default());
    disabled.register_catalog_metadata(meta.clone()).unwrap();
    assert!(disabled.decode(msg.clone()).is_err());
    adapter.register_catalog_metadata(meta).unwrap();
    adapter
        .register_catalog_metadata(
            validate_catalog_definition(&basic_core_v3_catalog_definition()).unwrap(),
        )
        .unwrap();
    assert!(
        adapter
            .decode(message(BASIC_CORE_V3_CATALOG_ID, json!({"svgPath":PATH})))
            .is_err()
    );
    for invalid in [
        json!("camera"),
        json!({"@path":"/name"}),
        json!({"svgPath":{"@path":"/data"}}),
        json!({"svgPath":PATH,"extra":true}),
        json!({"svgPath":"M 4 4 L 8 8 L 2 8 Z"}),
        json!({"svgPath":"<svg/>"}),
    ] {
        assert!(
            adapter
                .decode(message(ICON_PATH_CATALOG_ID, invalid))
                .is_err()
        );
    }
    let mut registry = LocalCatalogRegistry::new();
    registry.register_catalog(paths.build()).unwrap();
    let mut runtime = DynamicRuntime::new(registry, Default::default());
    let session = SessionId::from("paths");
    let out = adapter.process_json(&mut runtime, &session, &msg);
    assert!(out.is_empty(), "{out:?}");
    let id = runtime
        .node_component_id(&session, "s", &NodeKey::from("root"))
        .unwrap();
    let current = |rt: &DynamicRuntime| {
        rt.surface_host(&session, "s")
            .unwrap()
            .get(id)
            .unwrap()
            .component::<IconContent>()
            .unwrap()
            .glyph()
    };
    assert_eq!(current(&runtime), APPROVED);
    let update = |path: Value| {
        json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"root","component":"Icon","name":{"svgPath":path}}]}}).to_string()
    };
    assert!(
        !adapter
            .process_json(&mut runtime, &session, &update(json!("M 1 1 L 2 2 Z")))
            .is_empty()
    );
    assert_eq!(current(&runtime), APPROVED);
    let second =
        schema["components"]["Icon"]["properties"]["name"]["properties"]["svgPath"]["enum"][1]
            .clone();
    assert!(
        adapter
            .process_json(&mut runtime, &session, &update(second))
            .is_empty()
    );
    assert_eq!(current(&runtime), SECOND);

    // Host metadata alone cannot authorize a different native glyph set.
    let mut mismatched = LocalCatalogRegistry::new();
    let other = IconPathCatalog::new(adapter.config(), &[SECOND]).unwrap();
    mismatched.register_catalog(other.build()).unwrap();
    let mut other_runtime = DynamicRuntime::new(mismatched, Default::default());
    let other_session = SessionId::from("other");
    let denied = adapter.process_json(&mut other_runtime, &other_session, &msg);
    assert!(!denied.is_empty());
    assert!(
        other_runtime
            .surface_instance(&other_session, "s")
            .is_none()
    );
}

#[test]
fn path_catalog_rejects_unbounded_or_non_path_host_artwork() {
    let cfg = enabled();
    for glyph in [
        glyph!("host-bad", "M 0 0 L 25 5 Z"),
        glyph!("host-bad", "M 0 0 L NaN 1 Z"),
        glyph!("host-bad", "M 0 0 L 1 2"),
        glyph!("host-bad", "M 0 0 A 1 1 0 0 0 10 10 Z"),
        glyph!(
            "host-bad",
            "M 0 0 L 1 1 Z\"/><image href=\"https://example.com/"
        ),
        glyph!("tekes-search", "M 0 0 L 2 2 L 0 2 Z"),
    ] {
        assert!(IconPathCatalog::new(&cfg, &[glyph]).is_err());
    }
    assert!(IconPathCatalog::new(&cfg, &[]).is_err());
    assert!(IconPathCatalog::new(&cfg, &[APPROVED, APPROVED]).is_err());
}
