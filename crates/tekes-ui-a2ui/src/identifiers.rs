//! UAX #31 identifier validation, reserved component/extension names,
//! single-`@` directive detection, and `@@` prefix-doubling unescaping.

use serde_json::{Map, Value};
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::error::{A2uiError, A2uiErrorCode};

/// Exact UAX #31 check matching `^[\p{XID_Start}_][\p{XID_Continue}]*$`.
pub fn is_valid_uax31(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first != '_' && !is_xid_start(first) {
        return false;
    }
    chars.all(is_xid_continue)
}

/// Validate an A2UI `ComponentId` (used for definitions and references).
pub fn validate_component_id(id: &str, surface_id: &str, path: &str) -> Result<(), A2uiError> {
    if !is_valid_uax31(id) {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            format!("component id '{id}' is not a valid UAX #31 identifier"),
        ));
    }
    Ok(())
}

/// Validate a catalog component type name (UAX #31 and not reserved `"Surface"`).
pub fn validate_component_name(name: &str, surface_id: &str, path: &str) -> Result<(), A2uiError> {
    if name == "Surface" {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            "component name 'Surface' is reserved by the A2UI v1.0 protocol",
        ));
    }
    if !is_valid_uax31(name) {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            format!("component name '{name}' is not a valid UAX #31 identifier"),
        ));
    }
    Ok(())
}

/// Validate an extension key inside `metadata.extensions`.
///
/// Keys must satisfy UAX #31. Keys starting with `a2ui_` are reserved for official extensions.
pub fn validate_extension_key(key: &str, surface_id: &str, path: &str) -> Result<bool, A2uiError> {
    if !is_valid_uax31(key) {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            format!("extension key '{key}' is not a valid UAX #31 identifier"),
        ));
    }
    Ok(key.starts_with("a2ui_"))
}

/// Returns `true` when `key` matches `^@([^@]|$)` (a single leading `@` not doubled).
pub fn is_single_at_reserved_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix('@') else {
        return false;
    };
    !rest.starts_with('@')
}

/// Validate and unescape a plain literal JSON object/value according to A2UI v1.0:
/// - Any key matching `^@([^@]|$)` is rejected with `INVALID_RESERVED_KEY`.
/// - Keys starting with `@@` are unescaped by dropping one leading `@` (`@@foo` -> `@foo`).
pub fn unescape_literal_object(
    value: &Value,
    surface_id: &str,
    path: &str,
    depth: usize,
    max_depth: usize,
) -> Result<Value, A2uiError> {
    if depth > max_depth {
        return Err(A2uiError::generic_surface(
            A2uiErrorCode::RecursionLimitExceeded,
            surface_id,
            format!("literal value nesting exceeded max depth {max_depth}"),
        ));
    }
    match value {
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_single_at_reserved_key(k) {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::InvalidReservedKey,
                        surface_id,
                        format!("unrecognized reserved key '{k}' at '{path}'"),
                    ));
                }
                let unescaped_key = if let Some(rest) = k.strip_prefix("@@") {
                    format!("@{rest}")
                } else {
                    k.clone()
                };
                let child_path = format!("{path}/{k}");
                let child_val =
                    unescape_literal_object(v, surface_id, &child_path, depth + 1, max_depth)?;
                out.insert(unescaped_key, child_val);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (idx, item) in items.iter().enumerate() {
                let child_path = format!("{path}/{idx}");
                out.push(unescape_literal_object(
                    item,
                    surface_id,
                    &child_path,
                    depth + 1,
                    max_depth,
                )?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}
