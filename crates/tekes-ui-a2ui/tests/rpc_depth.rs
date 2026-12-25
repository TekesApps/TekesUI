//! Verify the shared expression budget across normalization and nested host dispatch.
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use tekes_ui_a2ui::{
    A2uiAdapter, A2uiConfig, BASIC_CORE_V1_CATALOG_ID as ID, basic_core_v1_catalog_definition,
    build_basic_core_v1_catalog, evaluate_format_string, validate_catalog_definition,
};
use tekes_ui_dynamic::{
    CatalogFunctionAdapter, DynamicRuntime, DynamicValue, FunctionEvalContext, InvocationPolicy,
    LocalCatalog, LocalCatalogRegistry, ResourceQuota, RuntimeError, SessionId,
};

type Calls = Rc<RefCell<Vec<(&'static str, usize)>>>;

#[derive(Debug)]
struct HostFunction(&'static str, Calls);

impl CatalogFunctionAdapter for HostFunction {
    fn name(&self) -> &str {
        self.0
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_or_remote()
    }
    fn call(
        &self,
        _: &FunctionEvalContext<'_>,
        _: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        panic!("RPC skipped catalog dispatch");
    }
    fn call_in_catalog(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
        catalog: &LocalCatalog,
        remaining_depth: usize,
    ) -> Result<DynamicValue, RuntimeError> {
        assert!(!ctx.user_activated);
        self.1.borrow_mut().push((self.0, remaining_depth));
        let value = args.get("value").cloned().unwrap_or_default();
        if self.0 == "renderTemplate" {
            return evaluate_format_string(
                value.as_str().unwrap(),
                ctx,
                catalog.id(),
                "en-US",
                0,
                remaining_depth,
            )
            .map(DynamicValue::from);
        }
        Ok(value)
    }
}

fn setup(protocol_limit: usize, runtime_limit: usize) -> (A2uiAdapter, DynamicRuntime, Calls) {
    let mut adapter = A2uiAdapter::new(A2uiConfig {
        max_expr_depth: protocol_limit,
        ..Default::default()
    });
    let mut definition = basic_core_v1_catalog_definition();
    let mut catalog = build_basic_core_v1_catalog(&Default::default()).unwrap();
    let calls = Calls::default();
    for name in ["echo", "renderTemplate"] {
        definition["functions"][name] = json!({
            "type":"object","returnType":"any","allowedCallers":"rendererOrAgent",
            "properties":{"@call":{"const":name},"args":{"type":"object"}},"required":["@call"]
        });
        catalog
            .register_function(HostFunction(name, calls.clone()))
            .unwrap();
    }
    adapter
        .register_catalog_metadata(validate_catalog_definition(&definition).unwrap())
        .unwrap();
    let mut registry = LocalCatalogRegistry::new();
    registry.register_catalog(catalog).unwrap();
    let runtime = DynamicRuntime::new(
        registry,
        ResourceQuota {
            max_expr_depth: runtime_limit,
            ..Default::default()
        },
    );
    (adapter, runtime, calls)
}

fn rpc(adapter: &mut A2uiAdapter, runtime: &mut DynamicRuntime, expr: Value) -> Value {
    let msg = json!({"version":"1.0","callRendererFunction":{"functionCallId":"probe","callFunction":expr}});
    let out = adapter.process_json(runtime, &SessionId::from("s"), &msg.to_string());
    assert_eq!(out.len(), 1);
    let mut response: Value = serde_json::from_str(&out[0]).unwrap();
    let result = response["rendererFunctionResponse"].take();
    assert_eq!(result["functionCallId"], "probe", "{out:?}");
    result
}

#[test]
fn tighter_runtime_limit_rejects_the_whole_rpc_before_evaluating_any_sibling() {
    let (mut adapter, mut runtime, calls) = setup(100, 1);
    let outside = json!({"@call":"echo","catalogId":ID,"args":{
        "a":{"@call":"echo","catalogId":ID},
        "value":{"@call":"echo","catalogId":ID,"args":{"value":"too deep"}}
    }});
    let response = rpc(&mut adapter, &mut runtime, outside);
    assert!(calls.borrow().is_empty(), "unexpected calls: {calls:?}");
    assert_eq!(response["error"]["code"], "RECURSION_LIMIT_EXCEEDED");
    let boundary =
        json!({"@call":"echo","catalogId":ID,"args":{"value":{"@call":"echo","catalogId":ID}}});
    assert_eq!(
        rpc(&mut adapter, &mut runtime, boundary),
        json!({"functionCallId":"probe","value":null})
    );
    assert_eq!(*calls.borrow(), [("echo", 0), ("echo", 1)]);
}

fn template(levels: usize) -> String {
    // The innermost boolean costs one level, each wrapping function one more.
    format!(
        "${{{}true{}}}",
        "not(value: ".repeat(levels - 1),
        ")".repeat(levels - 1)
    )
}

#[test]
fn nested_rpc_and_interpolation_share_one_budget_in_both_limit_orders() {
    for (protocol, runtime_limit) in [(100, 100), (2, 100), (100, 2)] {
        let (mut adapter, mut runtime, calls) = setup(protocol, runtime_limit);
        let limit = protocol.min(runtime_limit);
        let render = |depth| json!({"@call":"renderTemplate","catalogId":ID,"args":{"value":template(depth)}});
        let nested = |depth| json!({"@call":"echo","catalogId":ID,"args":{"value":render(depth)}});
        let ok = rpc(&mut adapter, &mut runtime, nested(limit - 1));
        assert!(ok["value"].is_string(), "{ok}");
        assert_eq!(
            *calls.borrow(),
            [("renderTemplate", limit - 1), ("echo", limit)]
        );
        calls.borrow_mut().clear();
        let bad = rpc(&mut adapter, &mut runtime, nested(limit));
        assert_eq!(bad["error"]["code"], "RECURSION_LIMIT_EXCEEDED", "{bad}");
        assert_eq!(*calls.borrow(), [("renderTemplate", limit - 1)]);
        calls.borrow_mut().clear();
        let root = rpc(&mut adapter, &mut runtime, render(limit));
        assert!(root["value"].is_string(), "{root}");
        assert_eq!(*calls.borrow(), [("renderTemplate", limit)]);
    }
}

#[test]
fn separately_assembled_binding_keeps_its_limit_on_refresh_without_changing_other_sessions() {
    let (mut strict, mut runtime, _) = setup(2, 100);
    let (mut standard, _, _) = setup(100, 100);
    let small = SessionId::from("small");
    let large = SessionId::from("large");
    let create=json!({"version":"1.0","createSurface":{
        "surfaceId":"feed","catalogId":ID,"dataModel":{"template":template(2)},
        "components":[{"id":"root","component":"Text","text":{"@call":"formatString","args":{"value":{"@path":"/template"}}}}]
    }}).to_string();
    assert!(
        strict
            .process_json(&mut runtime, &small, &create)
            .is_empty()
    );
    assert!(
        standard
            .process_json(&mut runtime, &large, &create)
            .is_empty()
    );
    let change=json!({"version":"1.0","updateDataModel":{"surfaceId":"feed","path":"/template","value":template(3)}}).to_string();
    let out = strict.process_json(&mut runtime, &small, &change);
    assert!(
        out.len() == 1 && out[0].contains("RECURSION_LIMIT_EXCEEDED"),
        "{out:?}"
    );
    assert!(
        standard
            .process_json(&mut runtime, &large, &change)
            .is_empty()
    );
    let path = tekes_ui_dynamic::AbsolutePath::parse("/template").unwrap();
    for (session, levels) in [(&small, 2), (&large, 3)] {
        assert_eq!(
            runtime.surface_data(session, "feed").unwrap().get(&path),
            Some(&DynamicValue::from(template(levels)))
        );
    }
    assert_eq!(runtime.quota().max_expr_depth, 100);
}

#[test]
fn generic_adapter_entry_uses_the_tighter_expression_limit_on_surface_creation() {
    use tekes_ui_dynamic::{AdapterApplyError, RuntimeErrorKind};

    let session = SessionId::from("generic");
    let create = |levels| {
        json!({"version":"1.0","createSurface":{
            "surfaceId":"feed","catalogId":ID,"dataModel":{"template":template(levels)},
            "components":[{"id":"root","component":"Text","text":{
                "@call":"formatString","args":{"value":{"@path":"/template"}}
            }}]
        }})
        .to_string()
    };
    for (protocol_limit, runtime_limit) in [(2, 100), (100, 2)] {
        let (mut adapter, mut runtime, _) = setup(protocol_limit, runtime_limit);
        let err = runtime
            .apply_with_adapter(&session, &mut adapter, create(3))
            .unwrap_err();
        assert!(
            matches!(
                err,
                AdapterApplyError::Runtime(RuntimeError {
                    kind: RuntimeErrorKind::RecursionLimitExceeded { .. },
                    ..
                })
            ),
            "{err:?}"
        );
        assert!(runtime.surface_data(&session, "feed").is_none());
        runtime
            .apply_with_adapter(&session, &mut adapter, create(2))
            .unwrap();
        assert!(runtime.surface_data(&session, "feed").is_some());
        assert_eq!(runtime.quota().max_expr_depth, runtime_limit);
    }
}
