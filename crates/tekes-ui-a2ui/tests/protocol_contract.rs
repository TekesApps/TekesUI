//! A2UI 1.0 catalog resolution through the public protocol adapter.

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiAdapter, A2uiConfig, A2uiErrorCode, BASIC_CORE_V1_CATALOG_ID as CORE,
    basic_core_v1_catalog_definition, validate_catalog_definition,
};
use tekes_ui_dynamic::{CatalogId, DynamicSurfaceMutation, EvalExpr, ProtocolAdapter};

const OTHER: &str = "https://example.org/other/catalog.json";

fn adapter() -> A2uiAdapter {
    let mut adapter = A2uiAdapter::new(A2uiConfig::default());
    for id in [CORE, OTHER] {
        let mut definition = basic_core_v1_catalog_definition();
        definition["catalogId"] = json!(id);
        definition["$id"] = json!(id);
        adapter
            .register_catalog_metadata(validate_catalog_definition(&definition).unwrap())
            .unwrap();
    }
    adapter
}

fn message(text: Value) -> Value {
    json!({"version": "1.0", "createSurface": {
        "surfaceId": "example", "catalogId": CORE,
        "components": [{"id": "root", "component": "Text", "@catalogId": OTHER, "text": text}]
    }})
}

#[test]
fn calls_use_the_surface_default_independently_of_component_and_parent_call() {
    let mut adapter = adapter();
    let nested = json!({"@call": "lookup"});
    for (text, expected) in [
        (nested.clone(), CORE),
        (
            json!({"@call": "outer", "catalogId": OTHER, "args": {"key": nested}}),
            OTHER,
        ),
    ] {
        let DynamicSurfaceMutation::CreateSurface { initial_nodes, .. } =
            adapter.decode(message(text).to_string()).unwrap()
        else {
            panic!("expected createSurface");
        };
        let root = &initial_nodes[0];
        assert_eq!(root.catalog_id, Some(CatalogId::from(OTHER)));
        let EvalExpr::FunctionCall {
            catalog_id, args, ..
        } = &root.props["text"]
        else {
            panic!("expected function call");
        };
        assert_eq!(*catalog_id, Some(CatalogId::from(expected)));
        if expected == OTHER {
            assert!(matches!(&args["key"], EvalExpr::FunctionCall {
                catalog_id: Some(id), ..
            } if id.0 == CORE));
        }
    }
}

#[test]
fn component_catalog_cannot_supply_a_missing_function_catalog() {
    let mut input = message(json!({"@call": "lookup"}));
    input["createSurface"]
        .as_object_mut()
        .unwrap()
        .remove("catalogId");
    let err = adapter().decode(input.to_string()).unwrap_err();
    assert_eq!(err.code(), A2uiErrorCode::CatalogError);
}

#[test]
fn invalid_explicit_function_catalog_never_falls_back_to_a_default() {
    let mut adapter = adapter();
    for invalid in [Value::Null, json!(false), json!({})] {
        let input = message(json!({"@call": "lookup", "catalogId": invalid}));
        let err = adapter.decode(input.to_string()).unwrap_err();
        assert_eq!(err.code(), A2uiErrorCode::ValidationFailed);
        assert_eq!(
            err.to_outbound_json()["error"]["path"],
            "/createSurface/components/0/text/catalogId"
        );
    }
}

#[test]
fn inline_catalogs_require_host_registration_and_well_typed_policies() {
    use tekes_ui_a2ui::{AgentCapabilities, build_renderer_capabilities};

    let agent: AgentCapabilities =
        serde_json::from_value(json!({"1.0":{"acceptsInlineCatalogs":true}})).unwrap();
    let caps = build_renderer_capabilities(
        &A2uiConfig::default(),
        &[OTHER.to_owned()],
        &[basic_core_v1_catalog_definition()],
        Some(&agent),
    )
    .unwrap();
    assert!(caps.v1_0.inline_catalogs.is_none());
    for (field, invalid) in [
        ("requiresUserActivation", json!("true")),
        ("allowedCallers", Value::Null),
        ("unknownPolicy", json!(true)),
    ] {
        let mut definition = basic_core_v1_catalog_definition();
        definition["functions"]["openUrl"][field] = invalid;
        assert_eq!(
            validate_catalog_definition(&definition).unwrap_err().code(),
            A2uiErrorCode::CatalogError
        );
    }
    let mut definition = basic_core_v1_catalog_definition();
    definition["functions"]["required"]["properties"]["@call"]["const"] = json!("openUrl");
    assert!(validate_catalog_definition(&definition).is_err());
}

#[test]
fn expressions_reject_invalid_identifiers_reserved_keys_and_malformed_check_rules() {
    let mut adapter = adapter();
    for (text, code) in [
        (json!({"@call":"bad-name"}), A2uiErrorCode::ValidationFailed),
        (json!({"@call":"1bad"}), A2uiErrorCode::ValidationFailed),
        (
            json!({"@call":"lookup","@unexpected":true}),
            A2uiErrorCode::InvalidReservedKey,
        ),
        (
            json!({"@call":"lookup","unknown":true}),
            A2uiErrorCode::ValidationFailed,
        ),
    ] {
        assert_eq!(
            adapter
                .decode(message(text).to_string())
                .unwrap_err()
                .code(),
            code
        );
    }
    let mut raw = message(json!("ok"));
    let root = &mut raw["createSurface"]["components"][0];
    root["@accessibility"] = json!({"live":false});
    assert_eq!(
        adapter.decode(raw.to_string()).unwrap_err().code(),
        A2uiErrorCode::ValidationFailed
    );
    for rule in [
        json!({"condition":true}),
        json!({"condition":{"@path":"/valid"},"message":42}),
        json!({"condition":{"@path":"/valid"},"other":true}),
    ] {
        raw["createSurface"]["components"][0] = json!({"id":"root","component":"TextField","label":"Name","value":"", "@checks":[rule]});
        assert_eq!(
            adapter.decode(raw.to_string()).unwrap_err().code(),
            A2uiErrorCode::ValidationFailed
        );
    }
}

#[test]
fn template_index_preserves_dynamic_and_fractional_offsets() {
    let mut adapter = adapter();
    for offset in [json!(0.5), json!({"@path":"increment"})] {
        let input = json!({"version":"1.0","createSurface":{
            "surfaceId":"items","catalogId":CORE,
            "components":[
                {"id":"root","component":"List","children":{"componentId":"item","path":"/items"}},
                {"id":"item","component":"Text","text":{"@call":"formatNumber","args":{
                    "value":{"@call":"@index","args":{"offset":offset}}
                }}}
            ]
        }});
        let DynamicSurfaceMutation::CreateSurface { initial_nodes, .. } =
            adapter.decode(input.to_string()).unwrap()
        else {
            panic!("expected createSurface")
        };
        let item = initial_nodes.iter().find(|n| n.key.0 == "item").unwrap();
        let EvalExpr::FunctionCall { args, .. } = &item.props["text"] else {
            panic!("expected formatNumber")
        };
        let EvalExpr::CollectionIndexWithOffset { offset: expr } = &args["value"] else {
            panic!("lost dynamic offset")
        };
        if offset.is_number() {
            assert!(matches!(&**expr, EvalExpr::Literal(value) if value.as_f64() == Some(0.5)));
        } else {
            assert_eq!(**expr, EvalExpr::DataRef("increment".into()));
        }
    }
}

#[test]
fn regex_meets_full_input_boundary_without_recursive_match_stack() {
    use tekes_ui_a2ui::{CompiledA2uiRegex, MAX_REGEX_INPUT_CODE_POINTS};
    let input = "a".repeat(MAX_REGEX_INPUT_CODE_POINTS);
    for pattern in ["^a+$", "^(aa)+$", "^a+?$", "^(?=a+$)a+$"] {
        let re = CompiledA2uiRegex::compile(pattern, "s").unwrap();
        assert!(re.is_match(&input).unwrap(), "{pattern}");
        assert!(!re.is_match(&format!("{input}a")).unwrap());
    }
    assert!(CompiledA2uiRegex::compile("(a|b){13}", "s").is_err());
    assert_eq!(
        CompiledA2uiRegex::compile("a+b", "s")
            .unwrap()
            .is_match(&input)
            .unwrap_err()
            .code(),
        A2uiErrorCode::ExpressionError
    );
}

#[test]
fn root_object_requirement_is_scoped_to_exported_surfaces() {
    use tekes_ui_dynamic::{DynamicRuntime, LocalCatalogRegistry, ResourceQuota, SessionId};
    let mut a = A2uiAdapter::new(A2uiConfig::default());
    let mut rt = DynamicRuntime::new(LocalCatalogRegistry::new(), ResourceQuota::default());
    let exported = SessionId::from("exported");
    let private = SessionId::from("private");
    for session in [&exported, &private] {
        let mut create =
            json!({"version":"1.0","createSurface":{"surfaceId":"same","dataModel":{"old":true}}});
        if session == &exported {
            create["createSurface"]["sendDataModel"] = json!(true);
        }
        assert!(
            a.process_json(&mut rt, session, &create.to_string())
                .is_empty()
        );
    }
    for body in [
        json!({"surfaceId":"same","value":[]}),
        json!({"surfaceId":"same","path":"/","value":"scalar"}),
        json!({"surfaceId":"same","path":"///","value":false}),
    ] {
        let update = json!({"version":"1.0","updateDataModel":body}).to_string();
        let out = a.process_json(&mut rt, &exported, &update);
        assert_eq!(out.len(), 1);
        let error: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(error["error"]["code"], "VALIDATION_FAILED");
        assert_eq!(error["error"]["surfaceId"], "same");
        assert_eq!(error["error"]["path"], "/updateDataModel/value");
        assert_eq!(
            a.renderer_data_model_json(&rt, &exported)["surfaces"]["same"],
            json!({"old":true})
        );
        assert!(a.process_json(&mut rt, &private, &update).is_empty());
    }
    assert_eq!(
        rt.surface_data(&private, "same").unwrap().root().as_bool(),
        Some(false)
    );
    assert_eq!(
        a.renderer_data_model_json(&rt, &private)["surfaces"],
        json!({})
    );
    for (body, expected) in [
        (
            json!({"surfaceId":"same","path":"/old","value":[]}),
            json!({"old":[]}),
        ),
        (
            json!({"surfaceId":"same","value":{"new":"ok"}}),
            json!({"new":"ok"}),
        ),
        (json!({"surfaceId":"same","value":null}), json!({})),
    ] {
        let update = json!({"version":"1.0","updateDataModel":body}).to_string();
        assert!(a.process_json(&mut rt, &exported, &update).is_empty());
        assert_eq!(
            a.renderer_data_model_json(&rt, &exported)["surfaces"]["same"],
            expected
        );
    }
}

#[test]
fn renderer_snapshot_omits_only_externally_replaced_non_object_roots() {
    use tekes_ui_dynamic::{
        DataOp, DynamicRuntime, DynamicValue, LocalCatalogRegistry, RecordingSink, ResourceQuota,
        SessionId,
    };
    let mut a = A2uiAdapter::new(A2uiConfig::default());
    let mut rt = DynamicRuntime::new(LocalCatalogRegistry::new(), ResourceQuota::default());
    let session = SessionId::from("host");
    for id in ["other", "changed"] {
        let create = json!({"version":"1.0","createSurface":{"surfaceId":id,"sendDataModel":true,"dataModel":{"value":"real"}}});
        assert!(
            a.process_json(&mut rt, &session, &create.to_string())
                .is_empty()
        );
    }
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "changed".into(),
            ops: vec![DataOp::Set {
                path: "/".into(),
                value: DynamicValue::String("external".into()),
            }],
        },
        &mut RecordingSink::default(),
    )
    .unwrap();
    assert_eq!(
        rt.surface_data(&session, "changed")
            .unwrap()
            .root()
            .as_str(),
        Some("external")
    );
    assert_eq!(
        a.renderer_data_model_json(&rt, &session),
        json!({"version":"1.0","surfaces":{"other":{"value":"real"}}})
    );
}

#[test]
fn bound_check_message_updates_even_without_a_validity_change() {
    use tekes_ui_controls::composition::TextFieldContent;
    use tekes_ui_dynamic::{NodeKey, SessionId};
    let mut asm = tekes_ui_a2ui::assemble_basic_core_v1(
        A2uiConfig::default(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let session = SessionId::from("check-message");
    let create = json!({"version":"1.0","createSurface":{
        "surfaceId":"s","catalogId": CORE,
        "dataModel":{"result":{"valid":false,"message":"余额不足"}},
        "components":[{"id":"root","component":"TextField","label":"金额","value":"200",
                       "@checks":[{"condition":{"@path":"/result"},"message":"无效"}]}]
    }});
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &create.to_string());
    assert!(out.is_empty(), "{out:?}");
    let id = asm
        .runtime
        .node_component_id(&session, "s", &NodeKey::from("root"))
        .unwrap();
    for (value, expected) in [
        (None, Some("余额不足")),
        (
            Some(json!({"valid":false,"message":"额度不足"})),
            Some("额度不足"),
        ),
        (Some(json!({"valid":false})), Some("无效")),
        (Some(json!({"valid":true,"message":"过期提示"})), None),
        (Some(json!(false)), Some("无效")),
        (Some(json!(true)), None),
    ] {
        if let Some(value) = value {
            let patch = json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/result","value":value}});
            let out = asm
                .adapter
                .process_json(&mut asm.runtime, &session, &patch.to_string());
            assert!(out.is_empty(), "{out:?}");
        }
        let host = asm.runtime.surface_host(&session, "s").unwrap();
        let field = host
            .get(id)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(field.field().error.as_deref(), expected);
        assert_eq!(field.text(), "200");
    }
}

#[test]
fn envelope_json_checks_bytes_first_and_compares_decoded_keys_per_object() {
    use tekes_ui_a2ui::{A2uiJsonError, decode_envelope_json};

    let valid = r#"[{"密":"\"密\":{}"},{"密":[null,true,false,-2,0.5,18446744073709551615]}]"#;
    assert_eq!(
        decode_envelope_json(valid, valid.len()).unwrap(),
        serde_json::from_str::<Value>(valid).unwrap()
    );
    let raw = r#"{
"密":"secret","\u5bc6"
 : 2}"#;
    let limit = raw.len() - 1;
    assert_eq!(
        decode_envelope_json(raw, limit),
        Err(A2uiJsonError::TooLarge {
            bytes: raw.len(),
            limit
        })
    );
    assert_eq!(
        decode_envelope_json(raw, raw.len()),
        Err(A2uiJsonError::DuplicateField {
            line: 2,
            column: 14
        })
    );
    assert_eq!(
        decode_envelope_json(r#"{"a\"b":1,"a\"b":2}"#, 100),
        Err(A2uiJsonError::DuplicateField {
            line: 1,
            column: 11
        })
    );
    assert!(matches!(
        decode_envelope_json("{} {}", 100),
        Err(A2uiJsonError::Syntax { line: 1, column: 4 })
    ));
}

#[test]
fn duplicate_envelopes_and_nested_updates_fail_before_mutation_in_both_modes() {
    use tekes_ui_a2ui::A2uiValidationMode::{Relaxed, Strict};
    use tekes_ui_dynamic::{DynamicRuntime, LocalCatalogRegistry, ResourceQuota, SessionId};

    for mode in [Strict, Relaxed] {
        let mut a = A2uiAdapter::new(A2uiConfig {
            validation_mode: mode,
            ..Default::default()
        });
        let mut rt = DynamicRuntime::new(LocalCatalogRegistry::new(), ResourceQuota::default());
        let session = SessionId::from("duplicate");
        let create = r#"{"version":"1.0","createSurface":{"surfaceId":"s","sendDataModel":true,"dataModel":{"old":true}}}"#;
        assert!(a.process_json(&mut rt, &session, create).is_empty());
        for raw in [
            r#"{"version":"1.0","version":"1.0","deleteSurface":{"surfaceId":"s"}}"#,
            r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","value":{"data":[{"private":"secret","pr\u0069vate":2}]}}}"#,
        ] {
            let out = a.process_json(&mut rt, &session, raw);
            assert_eq!(out.len(), 1);
            let error: Value = serde_json::from_str(&out[0]).unwrap();
            assert_eq!(error["error"]["code"], "VALIDATION_FAILED");
            assert_eq!(error["error"]["path"], "/");
            assert!(out[0].contains("duplicate JSON field at line 1 column"));
            assert!(!out[0].contains("private") && !out[0].contains("secret"));
            assert_eq!(
                a.renderer_data_model_json(&rt, &session)["surfaces"]["s"],
                json!({"old":true})
            );
        }

        let unknown = r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","future":1,"value":{"new":true}}}"#;
        let result = a.process_json(&mut rt, &session, unknown);
        assert_eq!(result.is_empty(), mode == Relaxed);
        assert_eq!(
            a.diagnostics().iter().any(|d| d.code == "RELAXED_IGNORED"),
            mode == Relaxed
        );
        assert_eq!(
            a.renderer_data_model_json(&rt, &session)["surfaces"]["s"],
            if mode == Relaxed {
                json!({"new":true})
            } else {
                json!({"old":true})
            }
        );
    }
}
