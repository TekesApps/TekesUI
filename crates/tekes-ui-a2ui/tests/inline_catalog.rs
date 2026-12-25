//! Inline expressions execute only the functions of the enclosing local catalog.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tekes_ui_a2ui::*;
use tekes_ui_controls::composition::TextContent;
use tekes_ui_dynamic::*;

#[derive(Debug)]
struct Currency(&'static str, InvocationPolicy);
impl CatalogFunctionAdapter for Currency {
    fn name(&self) -> &str {
        "formatCurrency"
    }
    fn policy(&self) -> InvocationPolicy {
        self.1
    }
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        _: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        assert!(!ctx.user_activated);
        assert_eq!(
            self.1,
            InvocationPolicy::local_only(),
            "restricted function executed"
        );
        Ok(DynamicValue::String(self.0.to_owned()))
    }
}
const OPS: &str = "https://example.com/ops/v1/catalog.json";
fn render(template: &str, policy: InvocationPolicy, bound: bool) -> Result<String, Value> {
    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(build_basic_core_v1_catalog(&Default::default()).unwrap())
        .unwrap();
    let mut local = LocalCatalog::new(OPS, "1.0");
    let basic = validate_catalog_definition(&basic_core_v1_catalog_definition()).unwrap();
    let mut ops = basic.clone();
    ops.catalog_id = OPS.into();
    ops.components.clear();
    ops.functions
        .retain(|name, _| matches!(name.as_str(), "formatString" | "formatCurrency"));
    ops.functions.get_mut("formatCurrency").unwrap().policy = policy;
    register_format_string(&mut local, &ops).unwrap();
    local.register_function(Currency("custom", policy)).unwrap();
    registry.register_catalog(local).unwrap();
    let mut rt = DynamicRuntime::new(registry, Default::default());
    let mut adapter = A2uiAdapter::new(Default::default());
    adapter.register_catalog_metadata(basic).unwrap();
    adapter.register_catalog_metadata(ops).unwrap();
    let session = SessionId::from("inline");
    let tpl = if bound {
        json!({"@path":"/template"})
    } else {
        json!(template)
    };
    let msg = json!({"version":"1.0","createSurface":{
    "surfaceId":"s","catalogId":BASIC_CORE_V1_CATALOG_ID,
    "dataModel":{"template":template},"components":[
      {"component":"Text","id":"root","text":{"@call":"formatString","catalogId":OPS,"args":{"value":tpl}}}
    ]}});
    let out = adapter.process_json(&mut rt, &session, &msg.to_string());
    if let Some(error) = out.first() {
        assert!(rt.surface_instance(&session, "s").is_none());
        return Err(serde_json::from_str::<Value>(error).unwrap()["error"].clone());
    }
    let id = rt
        .node_component_id(&session, "s", &NodeKey::from("root"))
        .unwrap();
    Ok(rt
        .surface_host(&session, "s")
        .unwrap()
        .get(id)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .text()
        .into())
}
#[test]
fn inline_calls_respect_overrides_and_cannot_fall_back_to_basic() {
    for bound in [false, true] {
        for template in [
            "${formatCurrency(value: 1, currency: 'EUR')}",
            r#"${formatString(value: "${formatCurrency(value: 1, currency: 'EUR')}")}"#,
        ] {
            assert_eq!(
                render(template, InvocationPolicy::local_only(), bound).unwrap(),
                "custom"
            );
        }
        let e = render(
            "${formatNumber(value: 1)}",
            InvocationPolicy::local_only(),
            bound,
        )
        .unwrap_err();
        assert_eq!(e["code"], "UNKNOWN_FUNCTION", "{e}");
    }
}
#[test]
fn late_bound_templates_cannot_invoke_restricted_local_functions() {
    for policy in [
        InvocationPolicy::remote_only(),
        InvocationPolicy::local_user_activated(),
    ] {
        for bound in [false, true] {
            let e = render(
                "${formatCurrency(value: 1, currency: 'EUR')}",
                policy,
                bound,
            )
            .unwrap_err();
            assert_eq!(e["code"], "EXPRESSION_ERROR", "{e}");
        }
    }
}
#[test]
fn dynamic_template_obeys_configured_depth() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig {
            max_expr_depth: 2,
            ..Default::default()
        },
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let session = SessionId::from("depth");
    let msg = json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":BASIC_CORE_V1_CATALOG_ID,
    "dataModel":{"template":"${not(value: not(value: not(value: true)))}"},"components":[
      {"component":"Text","id":"root","text":{"@call":"formatString","args":{"value":{"@path":"/template"}}}}
    ]}});
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &msg.to_string());
    assert!(
        out.len() == 1 && out[0].contains("RECURSION_LIMIT_EXCEEDED"),
        "{out:?}"
    );
    assert!(asm.runtime.surface_instance(&session, "s").is_none());
}

#[test]
fn inline_calls_validate_bound_values_and_declared_arguments_before_dispatch() {
    for template in [
        "${formatCurrency()}",
        "${formatCurrency(value: 'bad', currency: 'EUR')}",
        "${formatCurrency(value: 1, currency: 'EUR', extra: 7)}",
    ] {
        for bound in [true, false] {
            let e = render(template, InvocationPolicy::local_only(), bound).unwrap_err();
            assert_eq!(e["code"], "EXPRESSION_ERROR", "{e}");
        }
    }
}
