//! Protocol and negotiation boundaries of the opt-in layout subset.
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiAdapter, A2uiConfig, A2uiErrorCode, A2uiValidationMode, AgentCapabilities,
    AgentCapabilitiesV1, BASIC_CORE_V1_CATALOG_ID as V1, BASIC_CORE_V2_CATALOG_ID as V2,
    BasicCatalogHostPorts, OFFICIAL_BASIC_CATALOG_ID, basic_core_v1_catalog_definition,
    basic_core_v2_catalog_definition, build_basic_core_v1_catalog, build_basic_core_v2_catalog,
    build_renderer_capabilities, validate_catalog_definition,
};
use tekes_ui_dynamic::{
    ChildrenSpec, DynamicNodeSpec, DynamicRuntime, DynamicSurfaceMutation, DynamicValue, EvalExpr,
    LocalCatalogRegistry, NodeKey, ProtocolAdapter, ResourceQuota, SessionId,
};

fn adapter() -> A2uiAdapter {
    let mut adapter = A2uiAdapter::new(A2uiConfig::default());
    for definition in [
        basic_core_v1_catalog_definition(),
        basic_core_v2_catalog_definition(),
    ] {
        adapter
            .register_catalog_metadata(validate_catalog_definition(&definition).unwrap())
            .unwrap();
    }
    adapter
}

fn create(default: &str, components: Value) -> String {
    json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":default,"components":components}}).to_string()
}

fn root(adapter: &mut A2uiAdapter, raw: String) -> DynamicNodeSpec {
    let DynamicSurfaceMutation::CreateSurface { initial_nodes, .. } = adapter.decode(raw).unwrap()
    else {
        panic!("expected createSurface");
    };
    initial_nodes
        .into_iter()
        .find(|node| node.key.0 == "root")
        .unwrap()
}

#[test]
fn v2_requires_registration_and_inline_consent() {
    let config = A2uiConfig::default();
    let v2 = basic_core_v2_catalog_definition();
    assert_eq!(v2["$id"], V2);
    assert_eq!(v2["catalogId"], V2);
    assert_eq!(v2["protocolVersion"], "1.0");
    assert_eq!(v2["$defs"]["Weight"]["exclusiveMinimum"], 0);
    let inline = [v2];
    let agent = AgentCapabilities {
        v1_0: AgentCapabilitiesV1 {
            accepts_inline_catalogs: true,
            ..Default::default()
        },
    };
    let ids = [
        V2.to_owned(),
        V1.to_owned(),
        OFFICIAL_BASIC_CATALOG_ID.to_owned(),
    ];
    let caps = build_renderer_capabilities(&config, &ids, &inline, Some(&agent))
        .unwrap()
        .v1_0;
    assert_eq!(caps.supported_catalog_ids, [V2, V1]);
    assert_eq!(caps.inline_catalogs.unwrap(), inline);
    assert!(
        build_renderer_capabilities(&config, &ids, &inline, None)
            .unwrap()
            .v1_0
            .inline_catalogs
            .is_none()
    );
    let empty = build_renderer_capabilities(&config, &[], &inline, Some(&agent))
        .unwrap()
        .v1_0;
    assert!(empty.supported_catalog_ids.is_empty() && empty.inline_catalogs.is_none());
    let raw = create(
        V2,
        json!([{"id":"root","component":"Row","children":["future"]}]),
    );
    let mut bare = A2uiAdapter::new(config);
    assert_eq!(
        bare.decode(raw.clone()).unwrap_err().code(),
        A2uiErrorCode::CatalogNotFound
    );
    bare.register_catalog_metadata(
        validate_catalog_definition(&basic_core_v1_catalog_definition()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        bare.decode(raw).unwrap_err().code(),
        A2uiErrorCode::CatalogNotFound
    );
}

#[test]
fn only_v2_stacks_extend_justify_and_cross_axis_is_unchanged() {
    let mut adapter = adapter();
    let v1 = basic_core_v1_catalog_definition();
    let v2 = basic_core_v2_catalog_definition();
    for stack in ["Row", "Column"] {
        let props = &v1["components"][stack]["properties"];
        assert_eq!(
            props["justify"]["enum"],
            json!(["start", "center", "end", "spaceBetween"])
        );
        assert_eq!(
            props["align"],
            v2["components"][stack]["properties"]["align"]
        );
        for justify in ["spaceAround", "spaceEvenly", "stretch"] {
            let mut nodes = json!([{"id":"root","component":stack,"children":["a"],"justify":justify,"@catalogId":V2}]);
            root(&mut adapter, create(V1, nodes.clone()));
            nodes[0]["@catalogId"] = json!(V1);
            assert_eq!(
                adapter.decode(create(V2, nodes)).unwrap_err().code(),
                A2uiErrorCode::ValidationFailed
            );
        }
        for (key, val) in [
            ("align", "spaceEvenly"),
            ("alignSelf", "start"),
            ("justify", "baseline"),
        ] {
            let mut nodes = json!([{"id":"root","component":stack,"children":["a"]}]);
            nodes[0][key] = json!(val);
            assert_eq!(
                adapter.decode(create(V2, nodes)).unwrap_err().code(),
                A2uiErrorCode::ValidationFailed
            );
        }
    }
}

#[test]
fn weights_follow_projected_order_and_the_parent_catalog() {
    let mut adapter = adapter();
    let mut nodes = json!([
        {"id":"root","component":"Row","@catalogId":V2,"children":["missing","b","card","plain","a"]},
        {"id":"a","component":"Text","text":"A","weight":2.5},
        {"id":"b","component":"Text","text":"B","weight":1},
        {"id":"plain","component":"Text","text":"P"},
        {"id":"card","component":"Card","child":"later","weight":4}
    ]);
    let stack = root(&mut adapter, create(V1, nodes.clone()));
    assert_eq!(
        stack.children,
        Some(ChildrenSpec::Static(vec![
            "b".into(),
            "plain".into(),
            "a".into()
        ]))
    );
    assert_eq!(
        stack.props["__flex_weights"],
        EvalExpr::Literal(DynamicValue::Array(
            [1.0, 0.0, 2.5]
                .into_iter()
                .map(DynamicValue::Number)
                .collect()
        ))
    );
    assert!(!stack.props.contains_key("__flex_index"));
    nodes[0]["@catalogId"] = json!(V1);
    assert_eq!(
        adapter
            .decode(create(V2, nodes.clone()))
            .unwrap_err()
            .code(),
        A2uiErrorCode::ValidationFailed
    );
    nodes[0]["children"] = json!(["plain", "a"]);
    let legacy = root(&mut adapter, create(V2, nodes));
    assert_eq!(
        legacy.props["__flex_index"],
        EvalExpr::Literal(DynamicValue::Number(1.0))
    );
    assert!(!legacy.props.contains_key("__flex_weights"));
}

#[test]
fn weighted_template_is_distinct_from_static_weights() {
    let mut adapter = adapter();
    let mut nodes = json!([
        {"id":"root","component":"Column","children":{"componentId":"item","path":"/items"}}
    ]);
    let pending = root(&mut adapter, create(V2, nodes.clone()));
    assert!(!pending.props.contains_key("__template_weight"));
    nodes
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"item","component":"Text","text":"A","weight":0.5}));
    let stack = root(&mut adapter, create(V2, nodes.clone()));
    assert_eq!(
        stack.props["__template_weight"],
        EvalExpr::Literal(DynamicValue::Number(0.5))
    );
    assert!(!stack.props.contains_key("__flex_weights"));
    assert_eq!(
        adapter.decode(create(V1, nodes)).unwrap_err().code(),
        A2uiErrorCode::ValidationFailed
    );
}

#[test]
fn invalid_weights_and_wire_layout_metadata_are_rejected() {
    let mut adapter = adapter();
    for weight in [
        json!(0),
        json!(-1),
        json!("2"),
        json!({"@path":"/n"}),
        Value::Null,
    ] {
        let raw = create(
            V2,
            json!([
                {"id":"root","component":"Row","children":["a"]},
                {"id":"a","component":"Text","text":"A","weight":weight}
            ]),
        );
        assert_eq!(
            adapter.decode(raw).unwrap_err().code(),
            A2uiErrorCode::ValidationFailed
        );
    }
    for nodes in [
        json!([{"id":"root","component":"Text","text":"A","weight":1}]),
        json!([{"id":"root","component":"Card","child":"a"},{"id":"a","component":"Text","text":"A","weight":1}]),
    ] {
        assert_eq!(
            adapter.decode(create(V2, nodes)).unwrap_err().code(),
            A2uiErrorCode::ValidationFailed
        );
    }
    let mut relaxed = A2uiAdapter::new(A2uiConfig {
        validation_mode: A2uiValidationMode::Relaxed,
        ..Default::default()
    });
    for key in ["__flex_index", "__flex_weights", "__template_weight"] {
        let mut nodes = json!([{"id":"root","component":"Row","children":["a"]}]);
        nodes[0][key] = json!(1);
        for (target, id) in [(&mut adapter, V2), (&mut relaxed, V1)] {
            assert_eq!(
                target.decode(create(id, nodes.clone())).unwrap_err().code(),
                A2uiErrorCode::ValidationFailed
            );
        }
    }
}

#[test]
fn streaming_weight_removal_and_failed_downgrade_are_transactional() {
    let ports = BasicCatalogHostPorts::default();
    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(build_basic_core_v1_catalog(&ports).unwrap())
        .unwrap();
    registry
        .register_catalog(build_basic_core_v2_catalog(&ports).unwrap())
        .unwrap();
    let mut runtime = DynamicRuntime::new(registry, ResourceQuota::default());
    let mut adapter = adapter();
    let session = SessionId::from("stream");
    let raw = create(
        V2,
        json!([
            {"id":"root","component":"Column","children":["a","b"]},
            {"id":"b","component":"Text","text":"B","weight":2}
        ]),
    );
    assert!(
        adapter
            .process_json(&mut runtime, &session, &raw)
            .is_empty()
    );
    assert!(
        runtime
            .node_component_id(&session, "s", &NodeKey::from("a"))
            .is_none()
    );
    let mut update = |components: Value| {
        let msg =
            json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":components}});
        adapter.process_json(&mut runtime, &session, &msg.to_string())
    };
    let downgrade =
        json!([{"id":"root","component":"Column","@catalogId":V1,"children":["a","b"]}]);
    assert!(update(json!([{"id":"a","component":"Text","text":"A","weight":1}])).is_empty());
    let rejected = update(downgrade.clone());
    assert_eq!(rejected.len(), 1);
    assert!(rejected[0].contains("VALIDATION_FAILED"));
    // The failed override must not change the parent catalog or discard either weight.
    assert!(update(json!([{"id":"a","component":"Text","text":"A","weight":3}])).is_empty());
    assert!(update(json!([{"id":"b","component":"Text","text":"B"}])).is_empty());
    assert!(update(downgrade).is_empty());
    assert!(
        runtime
            .node_component_id(&session, "s", &NodeKey::from("a"))
            .is_some()
    );
}
