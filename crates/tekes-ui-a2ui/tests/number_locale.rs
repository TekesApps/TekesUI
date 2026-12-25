//! Exercise the actual assembled renderer and both JSON and inline calls.
#![cfg(target_os = "macos")]
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiConfig, BASIC_CORE_V1_CATALOG_ID, BasicCatalogHostPorts, assemble_basic_core_v1,
};
use tekes_ui_controls::composition::TextContent;
use tekes_ui_dynamic::{NodeKey, SessionId};

fn render(locale: &str, ports_locale: &str, text: Value) -> Result<String, String> {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig {
            locale: locale.into(),
            ..Default::default()
        },
        Default::default(),
        BasicCatalogHostPorts {
            locale: ports_locale.into(),
            ..Default::default()
        },
    )
    .unwrap();
    let s = SessionId::from("locale");
    let frame = json!({"version":"1.0","createSurface":{"catalogId":BASIC_CORE_V1_CATALOG_ID,"surfaceId":"s",
        "components":[{"component":"Text","id":"root","text":text}]}});
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &s, &frame.to_string());
    if !out.is_empty() {
        return Err(out.join("\n"));
    }
    let id = asm
        .runtime
        .node_component_id(&s, "s", &NodeKey::from("root"))
        .unwrap();
    Ok(asm
        .runtime
        .surface_host(&s, "s")
        .unwrap()
        .get(id)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .text()
        .to_string())
}
#[test]
fn assembly_uses_the_configured_locale_for_data_and_inline_expressions() {
    let num = json!({"@call":"formatNumber","args":{"value":1234567.891,"decimals":2}});
    assert_eq!(
        render("en-US", "de-DE", num.clone()).unwrap(),
        "1.234.567,89"
    );
    assert_eq!(render("en-IN", "de-DE", num).unwrap(), "12,34,567.89");
    let inline = json!({"@call":"formatString","args":{"value":"${formatCurrency(value: 1234.5, currency: 'EUR')} | ${formatNumber(value: 1234.5, decimals: 3, grouping: false)}"}});
    assert_eq!(
        render("de-DE", "en-US", inline)
            .unwrap()
            .replace('\u{a0}', " "),
        "1.234,50 € | 1234,500"
    );
}
#[test]
fn currency_minor_units_negative_values_and_invalid_codes() {
    let money = |code: &str| json!({"@call":"formatCurrency","args":{"value":-1234.0,"currency":code,"grouping":false}});
    let yen = render("ja-JP", "en-US", money("JPY")).unwrap();
    assert!(yen.ends_with("1234") && yen.starts_with('-'), "{yen}");
    let dinar = render("en-US", "en-US", money("KWD")).unwrap();
    assert!(dinar.ends_with("1234.000"), "{dinar}");
    let bad = render("en-US", "en-US", money("ZZZ")).unwrap_err();
    assert!(bad.contains("EXPRESSION_ERROR"), "{bad}");
}
