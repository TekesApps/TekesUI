//! Public Basic catalog and formatString must use the same CLDR cardinal rules.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tekes_ui_a2ui::{
    BASIC_CORE_V1_CATALOG_ID, evaluate_format_string, register_basic_v1_functions,
};
use tekes_ui_dynamic::{
    DataStore, DenyAllUrlPolicy, DynamicValue, EvalScope, FunctionEvalContext, LocalCatalog,
};

#[test]
fn direct_and_interpolated_plural_forms_follow_locale_and_exact_overrides() {
    let data = DataStore::new();
    let ctx = FunctionEvalContext {
        surface: None,
        scope: &EvalScope::Root,
        user_activated: false,
        data: &data,
    };
    for (locale, value, forms, expected) in [
        ("ru", 22.0, "few:'few',many:'many'", "few"),
        ("uk-UA", -21.0, "one:'one'", "one"),
        ("ar-EG", 103.0, "few:'few'", "few"),
        ("ar", 11.0, "many:'many'", "many"),
        ("ar", 3.25, "few:'few'", "other"),
        ("pl", 112.0, "few:'few',many:'many'", "many"),
        ("sl", 1.25, "few:'few'", "few"),
        ("sr-Latn", 1.21, "one:'one'", "one"),
        ("lv", 1.11, "zero:'zero',one:'one'", "zero"),
        ("fr", 1_000_000.0, "many:'many'", "many"),
        ("pt-BR", 0.5, "one:'one'", "one"),
        ("PT_latn_PT-u-nu-latn", 0.5, "one:'one'", "other"),
        ("en", -2.0, "two:'exact'", "other"),
        ("zh-Hans", 1.0, "one:'exact'", "exact"),
        ("en", 2.0, "two:'exact'", "exact"),
        ("fr", 0.0, "zero:'',one:'one'", ""),
        ("ru", 22.0, "few:''", ""),
        ("ru", 22.0, "one:'one'", "other"),
        ("und", 22.0, "few:'few'", "other"),
    ] {
        let mut catalog = LocalCatalog::new(BASIC_CORE_V1_CATALOG_ID, "1.0");
        register_basic_v1_functions(
            &mut catalog,
            Arc::new(Mutex::new(Box::new(DenyAllUrlPolicy))),
            Arc::new(Mutex::new(Vec::new())),
            locale,
        )
        .unwrap();
        let mut args = BTreeMap::from([
            ("value".to_owned(), DynamicValue::Number(value)),
            ("other".to_owned(), DynamicValue::from("other")),
        ]);
        for entry in forms.split(',') {
            let (key, text) = entry.split_once(':').unwrap();
            args.insert(key.to_owned(), DynamicValue::from(text.trim_matches('\'')));
        }
        let direct = catalog
            .function("pluralize")
            .unwrap()
            .call(&ctx, &args)
            .unwrap();
        assert_eq!(direct.as_str(), Some(expected), "{locale} {value}");
        let template = format!("${{pluralize(value:{value},{forms},other:'other')}}");
        let inline = evaluate_format_string(&template, &ctx, catalog.id(), locale, 0, 100).unwrap();
        assert_eq!(inline, expected, "{locale} {value}");
    }
}
