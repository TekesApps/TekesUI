//! #572. Test both entry points against the same renderer locale.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tekes_ui_a2ui::{
    BASIC_CORE_V1_CATALOG_ID, evaluate_format_string, register_basic_v1_functions,
};
use tekes_ui_dynamic::{
    DataStore, DenyAllUrlPolicy, DynamicValue, EvalScope, FunctionEvalContext, LocalCatalog,
    RuntimeError,
};

fn render(
    locale: &str,
    value: impl Into<DynamicValue>,
    pattern: &str,
) -> Result<String, RuntimeError> {
    let mut catalog = LocalCatalog::new(BASIC_CORE_V1_CATALOG_ID, "1.0");
    register_basic_v1_functions(
        &mut catalog,
        Arc::new(Mutex::new(Box::new(DenyAllUrlPolicy))),
        Arc::new(Mutex::new(vec![])),
        locale,
    )?;
    let data = DataStore::new();
    let ctx = FunctionEvalContext {
        surface: None,
        scope: &EvalScope::Root,
        user_activated: false,
        data: &data,
    };
    let args = BTreeMap::from([
        ("value".to_string(), value.into()),
        ("format".to_string(), pattern.into()),
    ]);
    let out = catalog.function("formatDate").unwrap().call(&ctx, &args)?;
    Ok(out.as_str().unwrap().to_string())
}

#[test]
fn dates_preserve_offset_fraction_literals_and_epoch_sign() {
    for (source, expected) in [
        (
            "2024-02-29T00:01:02.345678+05:45",
            "2024-02-29T00:01:02.345+05:45",
        ),
        (
            "2025-12-31T23:55:00.9-03:30",
            "2025-12-31T23:55:00.900-03:30",
        ),
        ("2000-02-29", "2000-02-29T00:00:00.000Z"),
    ] {
        assert_eq!(
            render("en-US", source, "yyyy-MM-dd'T'HH:mm:ss.SSSXXX").unwrap(),
            expected
        );
    }
    assert_eq!(
        render("en-US", -1.0, "yyyy-MM-dd HH:mm:ss.SSS XXX").unwrap(),
        "1969-12-31 23:59:59.999 Z"
    );
    assert_eq!(
        render("en-US", 123.0, "HH:mm:ss.SSS 'o''clock'").unwrap(),
        "00:00:00.123 o'clock"
    );
    assert_eq!(
        render("en-US", "2026-01-16T14:30:05Z", "h:mm a").unwrap(),
        "2:30 PM"
    );
    let data = DataStore::new();
    let ctx = FunctionEvalContext {
        surface: None,
        scope: &EvalScope::Root,
        user_activated: false,
        data: &data,
    };
    let out = evaluate_format_string(
        "${formatDate(value: 0, format: 'yyyy-MM-dd')}",
        &ctx,
        &BASIC_CORE_V1_CATALOG_ID.into(),
        "en-US",
        0,
        100,
    )
    .unwrap();
    assert_eq!(out, "1970-01-01");
}

#[cfg(target_os = "macos")]
#[test]
fn date_locale_week_rules_and_interpolation() {
    let date = "2021-01-01";
    assert_eq!(render("en-GB", date, "YYYY-'W'ww-e").unwrap(), "2020-W53-5");
    assert_eq!(render("en-US", date, "YYYY-'W'ww-e").unwrap(), "2021-W01-6");
    assert_eq!(
        render("fr-FR", date, "EEEE d MMMM").unwrap(),
        "vendredi 1 janvier"
    );
    assert_eq!(
        render("de-DE", date, "EEEE, d. MMMM").unwrap(),
        "Freitag, 1. Januar"
    );
    let data = DataStore::new();
    let ctx = FunctionEvalContext {
        surface: None,
        scope: &EvalScope::Root,
        user_activated: false,
        data: &data,
    };
    let out = evaluate_format_string(
        "${formatDate(value: '2021-01-01', format: 'yyyy年M月d日 EEEE')}",
        &ctx,
        &BASIC_CORE_V1_CATALOG_ID.into(),
        "zh-CN",
        0,
        100,
    )
    .unwrap();
    assert_eq!(out, "2021年1月1日 星期五");
}

#[test]
fn date_rejects_unsafe_or_incompatible_inputs() {
    for p in [
        "",
        "yyyy 'open",
        "yyyy-MM-ddTHH:mm",
        "hh:mm",
        "HH:mm a",
        "YYYY-MM-DD",
        "MMMMMM",
        "XXX XXX j",
        "%Y-%m-%d",
        "yyyy\0MMdd",
        &"y ".repeat(33),
        &"y".repeat(1000),
    ] {
        assert!(render("en-US", 0.0, p).is_err(), "accepted {p:?}");
    }
    for source in [
        "2025-02-29",
        "2026-01-01T12:00:00+18:01",
        "2026-01-01T12:00:00-05:60",
        "2026-01-01T12:00:00.Z",
        "2026-01-01T12:00:00.12xZ",
        "2026-01-01T12:00:60Z",
        "2026-01-01T12:00:00+01:00Z",
    ] {
        assert!(render("en-US", source, "yyyy").is_err());
    }
    for ms in [
        f64::INFINITY,
        f64::NAN,
        f64::MAX,
        -f64::MAX,
        253_402_300_800_000.0,
    ] {
        assert!(render("en-US", ms, "yyyy").is_err());
    }
}
