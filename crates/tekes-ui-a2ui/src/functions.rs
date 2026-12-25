//! All 14 Basic Catalog v1.0 functions, `DynamicBoolean` / `CheckRule` coercion rules,
//! and `${...}` interpolation engine for `formatString`.

mod plural;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use tekes_ui_dynamic::{
    CatalogFunctionAdapter, CatalogId, DataPath, DynamicValue, FunctionEvalContext,
    InvocationPolicy, LocalCatalog, RuntimeError, RuntimeErrorKind, UrlOpenerPolicy,
    ValidationOutcome,
};

use crate::regex_engine::CompiledA2uiRegex;
use crate::url_policy::{UrlBlockedDiagnostic, validate_navigation_url};

/// Coerce any [`DynamicValue`] according to A2UI v1.0 `DynamicBoolean` rules:
/// - `Bool(b)` -> `b`
/// - `Object { valid: Bool(b), .. }` (`ValidationResult`) -> `b`
/// - `String(s)` -> `"true"` (case-insensitive) => `true`, `"false"` => `false`, else `false`
/// - `Number(n)` -> `n != 0.0 && !n.is_nan()`
/// - `Null` / `Array` / other `Object` -> `false`
pub fn coerce_dynamic_boolean(value: &DynamicValue) -> bool {
    ValidationOutcome::condition_holds(value)
}

/// Apply the 3 A2UI v1.0 `CheckRule` coercion and `message` priority rules:
/// - `Bool(true)` -> `{"valid": true}`
/// - `Bool(false)` -> `{"valid": false, "message": check_message?, "severity": "error"}`
/// - If `is_function_call` and `check_message` is `Some`, `check_message` overrides.
/// - If `@path` binding (`!is_function_call`), `ValidationResult.message` wins and `check_message` is fallback.
pub fn coerce_check_result(
    value: &DynamicValue,
    is_function_call: bool,
    check_message: Option<&str>,
) -> DynamicValue {
    let result = ValidationOutcome::from_condition(value, is_function_call, check_message);
    let mut out = BTreeMap::new();
    out.insert("valid".to_owned(), DynamicValue::Bool(result.valid));
    if !result.valid {
        if let Some(m) = result.message {
            out.insert("message".to_owned(), DynamicValue::String(m));
        }
        if let Some(c) = result.code {
            out.insert("code".to_owned(), DynamicValue::String(c));
        }
        let severity = match value {
            DynamicValue::Object(map) => map.get("severity").and_then(DynamicValue::as_str),
            _ => None,
        };
        out.insert(
            "severity".to_owned(),
            DynamicValue::String(severity.unwrap_or("error").to_owned()),
        );
    }
    DynamicValue::Object(out)
}

fn validation_result(valid: bool) -> DynamicValue {
    let mut map = BTreeMap::new();
    map.insert("valid".to_owned(), DynamicValue::Bool(valid));
    DynamicValue::Object(map)
}

fn expr_err(msg: impl Into<String>) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::ExpressionFailed, msg)
}

/// Register all 14 Basic Catalog v1.0 functions onto `catalog`.
///
/// The `url_opener` policy is used by `openUrl` after static navigation URL screening.
/// `blocked_urls` receives redacted `URL_BLOCKED` diagnostics whenever `openUrl` rejects a URL.
pub fn register_basic_v1_functions(
    catalog: &mut LocalCatalog,
    url_opener: Arc<Mutex<Box<dyn UrlOpenerPolicy + Send>>>,
    blocked_urls: Arc<Mutex<Vec<UrlBlockedDiagnostic>>>,
    locale: impl Into<String>,
) -> Result<(), RuntimeError> {
    let locale = locale.into();
    catalog.register_function(RequiredFn)?;
    catalog.register_function(RegexFn)?;
    catalog.register_function(LengthFn)?;
    catalog.register_function(NumericFn)?;
    catalog.register_function(EmailFn)?;
    catalog.register_function(FormatStringFn(Arc::clone(basic_signatures())))?;
    catalog.register_function(PluralizeFn {
        locale: locale.clone(),
    })?;
    catalog.register_function(FormatNumberFn {
        locale: locale.clone(),
    })?;
    catalog.register_function(FormatDateFn {
        locale: locale.clone(),
    })?;
    catalog.register_function(FormatCurrencyFn { locale })?;
    catalog.register_function(AndFn)?;
    catalog.register_function(OrFn)?;
    catalog.register_function(NotFn)?;
    catalog.register_function(OpenUrlFn {
        url_opener,
        blocked_urls,
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. Validation functions (returnType: validationResult)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct RequiredFn;
impl CatalogFunctionAdapter for RequiredFn {
    fn name(&self) -> &str {
        "required"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let valid = match args.get("value") {
            None | Some(DynamicValue::Null) => false,
            Some(DynamicValue::String(s)) => !s.is_empty(),
            Some(DynamicValue::Array(items)) => !items.is_empty(),
            Some(_) => true,
        };
        Ok(validation_result(valid))
    }
}

#[derive(Debug)]
struct RegexFn;
impl CatalogFunctionAdapter for RegexFn {
    fn name(&self) -> &str {
        "regex"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let pattern = args
            .get("pattern")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("regex requires string 'pattern' argument"))?;
        let value = args
            .get("value")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("regex requires string 'value' argument"))?;
        let surface = ctx.surface.map_or("", |s| s.surface_id.as_str());
        let compiled = CompiledA2uiRegex::compile(pattern, surface)
            .map_err(|err| expr_err(err.message().to_owned()))?;
        let matched = compiled
            .is_match(value)
            .map_err(|err| expr_err(err.message().to_owned()))?;
        Ok(validation_result(matched))
    }
}

#[derive(Debug)]
struct LengthFn;
impl CatalogFunctionAdapter for LengthFn {
    fn name(&self) -> &str {
        "length"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let min = match args.get("min") {
            None => None,
            Some(DynamicValue::Number(n)) if n.is_finite() && *n >= 0.0 && n.fract() == 0.0 => {
                Some(*n)
            }
            Some(_) => return Err(expr_err("length 'min' must be a non-negative integer")),
        };
        let max = match args.get("max") {
            None => None,
            Some(DynamicValue::Number(n)) if n.is_finite() && *n >= 0.0 && n.fract() == 0.0 => {
                Some(*n)
            }
            Some(_) => return Err(expr_err("length 'max' must be a non-negative integer")),
        };
        if min.is_none() && max.is_none() {
            return Err(expr_err("length requires at least one of 'min' or 'max'"));
        }
        if let (Some(lo), Some(hi)) = (min, max)
            && lo > hi
        {
            return Err(expr_err("length 'min' must not exceed 'max'"));
        }
        let len = match args.get("value") {
            Some(DynamicValue::String(s)) => s.chars().count() as f64,
            Some(DynamicValue::Array(items)) => items.len() as f64,
            _ => return Ok(validation_result(false)),
        };
        let ok_min = min.is_none_or(|m| len >= m);
        let ok_max = max.is_none_or(|m| len <= m);
        Ok(validation_result(ok_min && ok_max))
    }
}

#[derive(Debug)]
struct NumericFn;
impl CatalogFunctionAdapter for NumericFn {
    fn name(&self) -> &str {
        "numeric"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let min = match args.get("min") {
            None => None,
            Some(DynamicValue::Number(n)) if n.is_finite() => Some(*n),
            Some(_) => return Err(expr_err("numeric 'min' must be a finite number")),
        };
        let max = match args.get("max") {
            None => None,
            Some(DynamicValue::Number(n)) if n.is_finite() => Some(*n),
            Some(_) => return Err(expr_err("numeric 'max' must be a finite number")),
        };
        if min.is_none() && max.is_none() {
            return Err(expr_err("numeric requires at least one of 'min' or 'max'"));
        }
        if let (Some(lo), Some(hi)) = (min, max)
            && lo > hi
        {
            return Err(expr_err("numeric 'min' must not exceed 'max'"));
        }
        let num = match args.get("value") {
            Some(DynamicValue::Number(n)) if n.is_finite() => *n,
            Some(DynamicValue::String(s)) => match s.trim().parse::<f64>() {
                Ok(n) if n.is_finite() => n,
                _ => return Ok(validation_result(false)),
            },
            _ => return Ok(validation_result(false)),
        };
        let ok_min = min.is_none_or(|m| num >= m);
        let ok_max = max.is_none_or(|m| num <= m);
        Ok(validation_result(ok_min && ok_max))
    }
}

#[derive(Debug)]
struct EmailFn;
impl CatalogFunctionAdapter for EmailFn {
    fn name(&self) -> &str {
        "email"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let Some(s) = args.get("value").and_then(DynamicValue::as_str) else {
            return Ok(validation_result(false));
        };
        Ok(validation_result(is_valid_email(s)))
    }
}

fn is_valid_email(value: &str) -> bool {
    if value.is_empty() || value.len() > 254 || value.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || local.len() > 64
        || domain.is_empty()
        || domain.contains('@')
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let tld = labels[labels.len() - 1];
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

// ---------------------------------------------------------------------------
// 2. Formatting functions (returnType: string)
// ---------------------------------------------------------------------------

/// Register just the interpolation function for a custom catalog. Nested
/// functions are looked up in that same catalog, never in a Basic fallback.
pub fn register_format_string(
    catalog: &mut LocalCatalog,
    metadata: &crate::CatalogMetadata,
) -> Result<(), RuntimeError> {
    if catalog.id().0 != metadata.catalog_id
        || catalog.version() != metadata.protocol_version
        || !metadata.functions.contains_key("formatString")
    {
        return Err(expr_err("formatString requires matching catalog metadata"));
    }
    catalog.register_function(FormatStringFn(Arc::new(metadata.functions.clone())))
}
type Signatures = BTreeMap<String, crate::FunctionSchemaMeta>;
fn basic_signatures() -> &'static Arc<Signatures> {
    static SIGNATURES: std::sync::OnceLock<Arc<Signatures>> = std::sync::OnceLock::new();
    SIGNATURES.get_or_init(|| {
        Arc::new(
            crate::validate_catalog_definition(&crate::basic_core_v1_catalog_definition())
                .expect("built-in catalog")
                .functions,
        )
    })
}

#[derive(Debug)]
struct FormatStringFn(Arc<Signatures>);

struct InlineCatalog<'a> {
    local: &'a LocalCatalog,
    signatures: &'a Signatures,
}

impl InlineCatalog<'_> {
    fn check_args(
        &self,
        name: &str,
        args: &mut BTreeMap<String, DynamicValue>,
    ) -> Result<(), RuntimeError> {
        use crate::capabilities::{dynamic_to_json, json_to_dynamic};
        let Some(schema) = self.signatures[name].args_meta.as_ref() else {
            return Ok(());
        };
        // These values have already been evaluated. Data objects cannot
        // masquerade as pending @path/@call expressions during validation.
        let mut raw = serde_json::Map::new();
        for (key, value) in args.iter_mut() {
            match schema.arg_schemas.get(key) {
                Some(crate::PropSchema::DynamicBoolean) => {
                    *value = DynamicValue::Bool(coerce_dynamic_boolean(value))
                }
                Some(
                    crate::PropSchema::DynamicString
                    | crate::PropSchema::DynamicNumber
                    | crate::PropSchema::DynamicStringList
                    | crate::PropSchema::StringOrArrayDynamic
                    | crate::PropSchema::BooleanArrayDynamic { .. },
                ) if value.as_object().is_some() => {
                    return Err(expr_err("invalid resolved interpolation argument"));
                }
                _ => {}
            }
            let mut json = dynamic_to_json(value);
            if let Some(crate::PropSchema::Integer { .. }) = schema.arg_schemas.get(key)
                && let Some(n) = value.as_f64()
                && n.fract() == 0.0
                && n >= i64::MIN as f64
                && n < -(i64::MIN as f64)
            {
                json = serde_json::Value::from(n as i64);
            }
            raw.insert(key.to_owned(), json);
        }
        crate::adapter::validate_function_args(
            name,
            schema,
            Some(&serde_json::Value::Object(raw)),
            "",
            "/args",
        )
        .map_err(|e| expr_err(e.message()))?;
        for (key, value) in &schema.defaults {
            args.entry(key.clone())
                .or_insert_with(|| json_to_dynamic(value));
        }
        Ok(())
    }
}
impl CatalogFunctionAdapter for FormatStringFn {
    fn name(&self) -> &str {
        "formatString"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        // Direct callers without a catalog can evaluate paths and system
        // expressions, but cannot infer any host function registrations.
        let empty = LocalCatalog::new("", crate::A2UI_PROTOCOL_VERSION);
        self.call_in_catalog(ctx, args, &empty, 100)
    }
    fn call_in_catalog(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
        catalog: &LocalCatalog,
        remaining_depth: usize,
    ) -> Result<DynamicValue, RuntimeError> {
        let template = args
            .get("value")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("formatString requires string 'value' argument"))?;
        let rendered = render_template(
            template,
            ctx,
            &InlineCatalog {
                local: catalog,
                signatures: &self.0,
            },
            0,
            remaining_depth,
        )?;
        Ok(DynamicValue::String(rendered))
    }
}

/// Evaluate a standalone Basic catalog template against a [`FunctionEvalContext`].
/// For a host catalog use [`register_format_string`] and normal runtime dispatch.
///
/// Supports `\${` escaping, absolute/relative JSON Pointer paths, `@index(offset: ...)`,
/// nested function calls with named arguments, and outer-catalog inheritance.
pub fn evaluate_format_string(
    template: &str,
    ctx: &FunctionEvalContext<'_>,
    enclosing_catalog: &CatalogId,
    locale: &str,
    depth: usize,
    max_depth: usize,
) -> Result<String, RuntimeError> {
    let mut basic = LocalCatalog::new(enclosing_catalog.clone(), crate::A2UI_PROTOCOL_VERSION);
    register_basic_v1_functions(
        &mut basic,
        Arc::new(Mutex::new(Box::new(tekes_ui_dynamic::DenyAllUrlPolicy))),
        Arc::new(Mutex::new(Vec::new())),
        locale,
    )?;
    render_template(
        template,
        ctx,
        &InlineCatalog {
            local: &basic,
            signatures: basic_signatures(),
        },
        depth,
        max_depth,
    )
}

fn render_template(
    template: &str,
    ctx: &FunctionEvalContext<'_>,
    catalog: &InlineCatalog<'_>,
    depth: usize,
    max_depth: usize,
) -> Result<String, RuntimeError> {
    if depth > max_depth {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded { limit: max_depth },
            format!("formatString interpolation exceeded max depth {max_depth}"),
        ));
    }
    let mut out = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 2 < chars.len() && chars[i + 1] == '$' && chars[i + 2] == '{' {
            out.push_str("${");
            i += 3;
            continue;
        }
        if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1] == '{' {
            let expr_start = i + 2;
            let expr_end = find_closing_brace(&chars, expr_start)?;
            let inner: String = chars[expr_start..expr_end].iter().collect();
            let val = eval_inline_expr(inner.trim(), ctx, catalog, depth + 1, max_depth)?;
            out.push_str(&format_dynamic_scalar(&val));
            i = expr_end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    Ok(out)
}

// Inspect named calls without evaluating bindings or invoking any host code.
// Dynamic templates are checked when the registered evaluator resolves each call.
pub(crate) fn validate_inline_calls(
    template: &str,
    depth: usize,
    max_depth: usize,
    check: &dyn Fn(&str) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    fn visit(
        raw: &str,
        depth: usize,
        limit: usize,
        check: &dyn Fn(&str) -> Result<(), RuntimeError>,
    ) -> Result<(), RuntimeError> {
        if depth > limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::RecursionLimitExceeded { limit },
                "formatString nesting limit exceeded",
            ));
        }
        if raw.starts_with(['\'', '"']) {
            return Ok(());
        }
        if let Some((name, args)) = raw.strip_suffix(')').and_then(|s| s.split_once('(')) {
            let name = name.trim();
            check(name)?;
            for arg in split_top_level(args, ',') {
                if arg.trim().is_empty() {
                    continue;
                }
                let colon =
                    find_top_level_colon(arg).ok_or_else(|| expr_err("expected named argument"))?;
                let value = arg[colon + 1..].trim();
                if name == "formatString"
                    && arg[..colon].trim() == "value"
                    && value.len() >= 2
                    && (value.starts_with('"') && value.ends_with('"')
                        || value.starts_with('\'') && value.ends_with('\''))
                {
                    validate_inline_calls(
                        &unescape_quoted(&value[1..value.len() - 1]),
                        depth + 1,
                        limit,
                        check,
                    )?;
                } else {
                    visit(value, depth + 1, limit, check)?;
                }
            }
        }
        Ok(())
    }
    let chars: Vec<_> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['\\', '$', '{']) {
            i += 3;
        } else if chars[i..].starts_with(&['$', '{']) {
            let end = find_closing_brace(&chars, i + 2)?;
            let inner: String = chars[i + 2..end].iter().collect();
            visit(inner.trim(), depth + 1, max_depth, check)?;
            i = end + 1;
        } else {
            i += 1;
        }
    }
    Ok(())
}

fn find_closing_brace(chars: &[char], start: usize) -> Result<usize, RuntimeError> {
    let mut depth = 1usize;
    let mut in_quote: Option<char> = None;
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = in_quote {
            if c == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if c == q {
                in_quote = None;
            }
        } else {
            match c {
                '\'' | '"' => in_quote = Some(c),
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    Err(expr_err("unclosed '${' interpolation in formatString"))
}

fn eval_inline_expr(
    raw: &str,
    ctx: &FunctionEvalContext<'_>,
    catalog: &InlineCatalog<'_>,
    depth: usize,
    max_depth: usize,
) -> Result<DynamicValue, RuntimeError> {
    if depth > max_depth {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded { limit: max_depth },
            format!("interpolation expression exceeded max depth {max_depth}"),
        ));
    }
    if raw.is_empty() {
        return Err(expr_err("empty interpolation expression in formatString"));
    }
    // String literal
    if (raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2)
        || (raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2)
    {
        return Ok(DynamicValue::String(unescape_quoted(
            &raw[1..raw.len() - 1],
        )));
    }
    // Boolean / null / number literal
    if raw == "true" {
        return Ok(DynamicValue::Bool(true));
    }
    if raw == "false" {
        return Ok(DynamicValue::Bool(false));
    }
    if raw == "null" {
        return Ok(DynamicValue::Null);
    }
    if let Ok(n) = raw.parse::<f64>()
        && !raw.starts_with('/')
    {
        return Ok(DynamicValue::Number(n));
    }
    // Function call: name(k: v, ...)
    if let Some(paren_open) = raw.find('(')
        && raw.ends_with(')')
    {
        let fn_name = raw[..paren_open].trim();
        let args_str = &raw[paren_open + 1..raw.len() - 1];
        // Check the callee before evaluating any arguments. A rendered
        // string is presentation only, even inside a user-activated action.
        let function = if fn_name == "@index" {
            None
        } else {
            if fn_name == "openUrl" {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::UserActivationRequired,
                    "openUrl cannot be executed inside formatString interpolation",
                ));
            }
            if !crate::is_valid_uax31(fn_name) {
                return Err(expr_err("invalid inline function name"));
            }
            let f = catalog.local.function(fn_name).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownFunction,
                    format!(
                        "function '{fn_name}' is not registered in enclosing catalog '{}'",
                        catalog.local.id()
                    ),
                )
            })?;
            let signature = catalog.signatures.get(fn_name).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownFunction,
                    "inline function has no catalog declaration",
                )
            })?;
            if signature.policy.callers == tekes_ui_dynamic::CallerScope::RemoteOnly
                || signature.policy.activation_required
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::PermissionDenied,
                    "inline function is not allowed by its catalog",
                ));
            }
            let policy = f.policy();
            if policy.callers == tekes_ui_dynamic::CallerScope::RemoteOnly
                || policy.activation_required
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::PermissionDenied,
                    "inline function requires authorization",
                ));
            }
            Some(f)
        };
        let mut parsed_args = parse_named_args(args_str, ctx, catalog, depth, max_depth)?;
        let Some(function) = function else {
            if parsed_args.keys().any(|k| k != "offset") {
                return Err(expr_err("@index accepts only offset"));
            }
            let Some(idx) = ctx.scope.item_index() else {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::ScopeViolation,
                    "@index() cannot be called in root scope",
                ));
            };
            let offset = match parsed_args.get("offset") {
                None => 0.0,
                Some(v) => v
                    .as_f64()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| expr_err("@index offset must be numeric"))?,
            };
            return Ok(DynamicValue::Number(idx as f64 + offset));
        };
        catalog.check_args(fn_name, &mut parsed_args)?;
        let inline = FunctionEvalContext {
            user_activated: false,
            ..ctx.clone()
        };
        return function.call_in_catalog(&inline, &parsed_args, catalog.local, max_depth - depth);
    }
    // Data path
    let abs = DataPath::parse(raw)?.resolve_in(ctx.scope)?;
    Ok(ctx.data.get(&abs).cloned().unwrap_or(DynamicValue::Null))
}

fn parse_named_args(
    raw: &str,
    ctx: &FunctionEvalContext<'_>,
    catalog: &InlineCatalog<'_>,
    depth: usize,
    max_depth: usize,
) -> Result<BTreeMap<String, DynamicValue>, RuntimeError> {
    let mut args = BTreeMap::new();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(args);
    }
    for part in split_top_level(trimmed, ',') {
        let piece = part.trim();
        if piece.is_empty() {
            continue;
        }
        let colon = find_top_level_colon(piece).ok_or_else(|| {
            expr_err(format!(
                "formatString function arguments must be named (got '{piece}')"
            ))
        })?;
        let key = piece[..colon].trim();
        if !crate::is_valid_uax31(key) || args.contains_key(key) {
            return Err(expr_err("invalid or duplicate interpolation argument name"));
        }
        let val_expr = piece[colon + 1..].trim();
        let val = eval_inline_expr(val_expr, ctx, catalog, depth + 1, max_depth)?;
        args.insert(key.to_owned(), val);
    }
    Ok(args)
}

fn split_top_level(s: &str, delim: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth_paren = 0usize;
    let mut depth_brace = 0usize;
    let mut in_quote: Option<char> = None;
    let mut start = 0usize;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (byte_idx, c) = chars[i];
        if let Some(q) = in_quote {
            if c == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if c == q {
                in_quote = None;
            }
        } else {
            match c {
                '\'' | '"' => in_quote = Some(c),
                '(' => depth_paren += 1,
                ')' => depth_paren = depth_paren.saturating_sub(1),
                '{' => depth_brace += 1,
                '}' => depth_brace = depth_brace.saturating_sub(1),
                ch if ch == delim && depth_paren == 0 && depth_brace == 0 => {
                    parts.push(&s[start..byte_idx]);
                    start = byte_idx + ch.len_utf8();
                }
                _ => {}
            }
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

fn find_top_level_colon(s: &str) -> Option<usize> {
    let mut in_quote: Option<char> = None;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (byte_idx, c) = chars[i];
        if let Some(q) = in_quote {
            if c == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if c == q {
                in_quote = None;
            }
        } else if c == '\'' || c == '"' {
            in_quote = Some(c);
        } else if c == ':' {
            return Some(byte_idx);
        }
        i += 1;
    }
    None
}

fn unescape_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn format_dynamic_scalar(value: &DynamicValue) -> String {
    match value {
        DynamicValue::Null => String::new(),
        DynamicValue::Bool(b) => b.to_string(),
        DynamicValue::Number(n) => {
            if n.fract() == 0.0 && n.is_finite() {
                format!("{:.0}", n)
            } else {
                format!("{n}")
            }
        }
        DynamicValue::String(s) => s.clone(),
        DynamicValue::Array(_) | DynamicValue::Object(_) => "[object]".to_owned(),
    }
}

// Rust formatting requires a precision below 2^16. Reject invalid wire
// values before converting to usize or constructing the format arguments.
fn decimal_places(args: &BTreeMap<String, DynamicValue>) -> Result<Option<usize>, RuntimeError> {
    args.get("decimals")
        .map(|v| {
            v.as_f64()
                .filter(|n| (0.0..=f64::from(u16::MAX)).contains(n) && n.fract() == 0.0)
                .map(|n| n as usize)
                .ok_or_else(|| expr_err("decimals must be an integer in 0..=65535"))
        })
        .transpose()
}

mod number;

#[derive(Debug)]
struct FormatNumberFn {
    locale: String,
}
impl CatalogFunctionAdapter for FormatNumberFn {
    fn name(&self) -> &str {
        "formatNumber"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .and_then(DynamicValue::as_f64)
            .filter(|n| n.is_finite())
            .ok_or_else(|| expr_err("formatNumber requires finite numeric 'value'"))?;
        let decimals = decimal_places(args)?;
        let grouping = args
            .get("grouping")
            .map(coerce_dynamic_boolean)
            .unwrap_or(true);
        number::format(value, decimals, grouping, &self.locale, None).map(DynamicValue::String)
    }
}

#[derive(Debug)]
struct FormatCurrencyFn {
    locale: String,
}
impl CatalogFunctionAdapter for FormatCurrencyFn {
    fn name(&self) -> &str {
        "formatCurrency"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .and_then(DynamicValue::as_f64)
            .filter(|n| n.is_finite())
            .ok_or_else(|| expr_err("formatCurrency requires finite numeric 'value'"))?;
        let currency = args
            .get("currency")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("formatCurrency requires string 'currency'"))?;
        let upper = currency.to_ascii_uppercase();
        if upper.len() != 3 || !upper.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(expr_err(format!(
                "invalid ISO 4217 currency code '{currency}'"
            )));
        }
        let grouping = args
            .get("grouping")
            .map(coerce_dynamic_boolean)
            .unwrap_or(true);
        number::format(
            value,
            decimal_places(args)?,
            grouping,
            &self.locale,
            Some(&upper),
        )
        .map(DynamicValue::String)
    }
}

mod date;
use date::FormatDateFn;

#[derive(Debug)]
struct PluralizeFn {
    locale: String,
}
impl CatalogFunctionAdapter for PluralizeFn {
    fn name(&self) -> &str {
        "pluralize"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .and_then(DynamicValue::as_f64)
            .filter(|n| n.is_finite())
            .ok_or_else(|| expr_err("pluralize requires finite numeric 'value'"))?;
        let other = args
            .get("other")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("pluralize requires string 'other'"))?;
        // Exact keys take priority even when they carry an empty string.
        let exact = match value {
            0.0 => Some("zero"),
            1.0 => Some("one"),
            2.0 => Some("two"),
            _ => None,
        };
        let form = |key: &str| args.get(key).and_then(DynamicValue::as_str);
        let chosen = exact
            .and_then(form)
            .or_else(|| form(plural::cardinal(&self.locale, value)))
            .unwrap_or(other);
        Ok(DynamicValue::String(chosen.to_owned()))
    }
}

// ---------------------------------------------------------------------------
// 3. Logical functions (returnType: boolean)
// ---------------------------------------------------------------------------

fn extract_boolean_values<'a>(
    fn_name: &str,
    args: &'a BTreeMap<String, DynamicValue>,
) -> Result<Vec<&'a DynamicValue>, RuntimeError> {
    if let Some(arr) = args.get("values").and_then(DynamicValue::as_array) {
        if arr.len() < 2 {
            return Err(expr_err(format!("{fn_name} requires at least 2 values")));
        }
        return Ok(arr.iter().collect());
    }
    if let Some(raw_len) = args.get("__len").and_then(DynamicValue::as_f64)
        && raw_len.is_finite()
        && raw_len >= 0.0
        && raw_len.fract() == 0.0
    {
        let len = raw_len as usize;
        if len < 2 {
            return Err(expr_err(format!("{fn_name} requires at least 2 values")));
        }
        if len >= args.len() {
            return Err(expr_err(format!("{fn_name} missing logical values")));
        }
        let mut out = Vec::with_capacity(len);
        for idx in 0..len {
            let val = args
                .get(&format!("__v_{idx}"))
                .ok_or_else(|| expr_err(format!("{fn_name} missing value at index {idx}")))?;
            out.push(val);
        }
        return Ok(out);
    }
    Err(expr_err(format!("{fn_name} requires array 'values'")))
}

#[derive(Debug)]
struct AndFn;
impl CatalogFunctionAdapter for AndFn {
    fn name(&self) -> &str {
        "and"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let values = extract_boolean_values("and", args)?;
        Ok(DynamicValue::Bool(
            values.into_iter().all(coerce_dynamic_boolean),
        ))
    }
}

#[derive(Debug)]
struct OrFn;
impl CatalogFunctionAdapter for OrFn {
    fn name(&self) -> &str {
        "or"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let values = extract_boolean_values("or", args)?;
        Ok(DynamicValue::Bool(
            values.into_iter().any(coerce_dynamic_boolean),
        ))
    }
}

#[derive(Debug)]
struct NotFn;
impl CatalogFunctionAdapter for NotFn {
    fn name(&self) -> &str {
        "not"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .ok_or_else(|| expr_err("not requires 'value' argument"))?;
        Ok(DynamicValue::Bool(!coerce_dynamic_boolean(value)))
    }
}

// ---------------------------------------------------------------------------
// 4. Side-effect function: openUrl (void, rendererOnly, requiresUserActivation)
// ---------------------------------------------------------------------------

struct OpenUrlFn {
    url_opener: Arc<Mutex<Box<dyn UrlOpenerPolicy + Send>>>,
    blocked_urls: Arc<Mutex<Vec<UrlBlockedDiagnostic>>>,
}

impl fmt::Debug for OpenUrlFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenUrlFn").finish_non_exhaustive()
    }
}

impl CatalogFunctionAdapter for OpenUrlFn {
    fn name(&self) -> &str {
        "openUrl"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_user_activated()
    }
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        if !ctx.user_activated {
            return Err(RuntimeError::new(
                RuntimeErrorKind::UserActivationRequired,
                "openUrl requires active user gesture",
            ));
        }
        let url = args
            .get("url")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("openUrl requires string 'url'"))?;
        if let Err(diag) = validate_navigation_url(url) {
            let reason = diag.reason;
            if let Ok(mut list) = self.blocked_urls.lock() {
                list.push(diag);
            }
            return Err(RuntimeError::new(
                RuntimeErrorKind::HostPolicyRejected,
                format!("URL_BLOCKED: {reason}"),
            ));
        }
        let mut opener = self
            .url_opener
            .lock()
            .map_err(|_| expr_err("URL opener policy lock poisoned"))?;
        opener.authorize_and_open(url, ctx.user_activated)?;
        // void return type maps to null.
        Ok(DynamicValue::Null)
    }
}
