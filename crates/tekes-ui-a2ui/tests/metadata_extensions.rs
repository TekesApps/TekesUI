//! Public wire and normalized metadata boundaries for all five v1.0 scopes.
use std::collections::BTreeMap;

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiAdapter, A2uiConfig, A2uiErrorCode, A2uiValidationMode, BASIC_CORE_V1_CATALOG_ID as CORE,
    assemble_basic_core_v1, basic_core_v1_catalog_definition, validate_catalog_definition,
};
use tekes_ui_dynamic::{
    CatalogId, DynamicOutboundEvent, DynamicSurfaceMutation, MetadataValue, NodeKey,
    ProtocolAdapter, SessionId,
};

fn create() -> Value {
    json!({"version":"1.0","createSurface":{
        "surfaceId":"s", "catalogId":CORE,
        "components":[{"id":"root","component":"Text","text":"same"}]
    }})
}

#[test]
fn catalog_and_definition_keep_opaque_extensions_without_changing_schema_checks() {
    let mut raw = basic_core_v1_catalog_definition();
    let original = validate_catalog_definition(&raw).unwrap();
    let catalog = json!({"$ref":7,"nested":[null,9007199254740993_u64]});
    let component = json!([{"$ref":"https://example.invalid/data"},false]);
    raw["metadata"] = json!({"extensions":{"供应商":catalog}});
    raw["components"]["Text"]["metadata"] = json!({"extensions":{"供应商":component}});
    let mut parsed = validate_catalog_definition(&raw).unwrap();
    assert_eq!(parsed.extensions.remove("供应商"), Some(catalog));
    assert_eq!(
        parsed
            .components
            .get_mut("Text")
            .unwrap()
            .extensions
            .remove("供应商"),
        Some(component)
    );
    assert_eq!(parsed, original);

    // A schema property named metadata is still a schema, including its extensions property.
    for property in ["text", "metadata"] {
        let mut invalid = raw.clone();
        invalid["components"]["Text"]["properties"][property] =
            json!({"properties":{"extensions":{"$ref":"https://example.invalid/schema"}}});
        assert_eq!(
            validate_catalog_definition(&invalid).unwrap_err().code(),
            A2uiErrorCode::CatalogError
        );
    }
}

#[test]
fn component_extensions_stay_in_the_opaque_bag_and_do_not_evaluate_calls() {
    let mut adapter = A2uiAdapter::new(A2uiConfig::default());
    adapter
        .register_catalog_metadata(
            validate_catalog_definition(&basic_core_v1_catalog_definition()).unwrap(),
        )
        .unwrap();
    let mut raw = create();
    let plain = adapter.decode(raw.to_string()).unwrap();
    raw["createSurface"]["components"][0]["@metadata"] = json!({"extensions":{
        "供应商":[true,null,{"@call":"unknown","nested":[
            9007199254740993_u64,i64::MIN,u64::MAX,-3.125,"quoted \"ordinary\" data"
        ]}], "a2ui_trace":"trace"
    }});
    let mut decorated = adapter.decode(raw.to_string()).unwrap();
    let DynamicSurfaceMutation::CreateSurface { initial_nodes, .. } = &mut decorated else {
        panic!("expected create")
    };
    let bag = std::mem::take(&mut initial_nodes[0].opaque_metadata);
    assert_eq!(bag["a2ui_trace"], MetadataValue::String("trace".into()));
    assert_eq!(
        bag["供应商"],
        MetadataValue::Array(vec![
            MetadataValue::Bool(true),
            MetadataValue::Null,
            MetadataValue::Object(BTreeMap::from([
                ("@call".into(), MetadataValue::String("unknown".into())),
                (
                    "nested".into(),
                    MetadataValue::Array(vec![
                        MetadataValue::U64(9_007_199_254_740_993),
                        MetadataValue::I64(i64::MIN),
                        MetadataValue::U64(u64::MAX),
                        MetadataValue::F64(-3.125),
                        MetadataValue::String("quoted \"ordinary\" data".into())
                    ])
                ),
            ]))
        ])
    );
    assert_eq!(decorated, plain);
}

#[test]
fn surface_extensions_are_isolated_from_renderer_actions_and_actions_can_be_cleared() {
    let mut app =
        assemble_basic_core_v1(Default::default(), Default::default(), Default::default()).unwrap();
    let session = SessionId::from("metadata");
    let mut raw = create();
    let value = json!({"$ref":42, "id":9007199254740993_u64});
    raw["createSurface"]["metadata"] = json!({"extensions":{"供应商":value}});
    raw["createSurface"]["components"][0]["@metadata"] = json!({"extensions":{"node":"private"}});
    assert!(
        app.adapter
            .process_json(&mut app.runtime, &session, &raw.to_string())
            .is_empty()
    );
    let surface = app.runtime.surface_instance(&session, "s").unwrap();
    let action = |adapter: &mut A2uiAdapter| {
        let encoded = adapter
            .encode(DynamicOutboundEvent::UserAction {
                surface: surface.clone(),
                source_node: NodeKey::from("root"),
                catalog_id: CatalogId::from(CORE),
                action_name: "submit".into(),
                context: BTreeMap::new(),
            })
            .unwrap();
        let frame: Value = serde_json::from_str(&encoded).unwrap();
        frame["action"].clone()
    };
    assert!(action(&mut app.adapter).get("metadata").is_none());
    let host = json!({"id":9007199254740993_u64,"data":[false,null]});
    app.adapter
        .set_action_extensions(surface, BTreeMap::from([("来源".into(), host.clone())]))
        .unwrap();
    let error = app
        .adapter
        .set_action_extensions(surface, BTreeMap::from([("a/b~c".into(), Value::Null)]))
        .unwrap_err();
    assert_eq!(
        error.to_outbound_json()["error"]["path"],
        "/action/metadata/extensions/a~1b~0c"
    );
    assert_eq!(
        action(&mut app.adapter)["metadata"],
        json!({"extensions":{"来源":host}})
    );
    app.adapter
        .set_action_extensions(surface, BTreeMap::new())
        .unwrap();
    assert!(action(&mut app.adapter).get("metadata").is_none());
    assert_eq!(
        app.adapter
            .surface_extensions_for_session(&session, "s")
            .unwrap()["供应商"],
        value
    );
}

#[test]
fn malformed_metadata_is_rejected_with_resolvable_json_pointers() {
    for (bad, suffix) in [
        (Value::Null, ""),
        (json!({"a/b~c":true}), "/a~1b~0c"),
        (json!({"extensions":[]}), "/extensions"),
        (json!({"extensions":{"a/b~c":7}}), "/extensions/a~1b~0c"),
    ] {
        for path in ["/metadata", "/components/Text/metadata"] {
            let mut raw = basic_core_v1_catalog_definition();
            let (parent, _) = path.rsplit_once('/').unwrap();
            raw.pointer_mut(parent).unwrap()["metadata"] = bad.clone();
            let err = validate_catalog_definition(&raw).unwrap_err();
            assert_eq!(err.code(), A2uiErrorCode::ValidationFailed);
            assert_eq!(
                err.to_outbound_json()["error"]["path"],
                format!("{path}{suffix}")
            );
        }
        for mode in [A2uiValidationMode::Strict, A2uiValidationMode::Relaxed] {
            let mut app = assemble_basic_core_v1(
                A2uiConfig {
                    validation_mode: mode,
                    ..Default::default()
                },
                Default::default(),
                Default::default(),
            )
            .unwrap();
            let session = SessionId::from("metadata");
            for path in [
                "/createSurface/metadata",
                "/createSurface/components/0/@metadata",
            ] {
                let mut raw = create();
                let (parent, field) = path.rsplit_once('/').unwrap();
                raw.pointer_mut(parent).unwrap()[field] = bad.clone();
                let frames = app
                    .adapter
                    .process_json(&mut app.runtime, &session, &raw.to_string());
                assert_eq!(frames.len(), 1);
                let frame: Value = serde_json::from_str(&frames[0]).unwrap();
                assert_eq!(frame["error"]["code"], "VALIDATION_FAILED");
                assert_eq!(frame["error"]["path"], format!("{path}{suffix}"));
                assert!(
                    raw.pointer(frame["error"]["path"].as_str().unwrap())
                        .is_some()
                );
                assert!(app.runtime.surface_instance(&session, "s").is_none());
                assert!(
                    app.adapter
                        .surface_extensions_for_session(&session, "s")
                        .is_none()
                );
            }
        }
    }
}
