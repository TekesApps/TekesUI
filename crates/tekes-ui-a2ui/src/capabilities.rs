//! Capabilities negotiation, catalog definition validation, and `a2uiRendererDataModel`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tekes_ui_dynamic::{
    CallerScope, DynamicRuntime, DynamicValue, InvocationPolicy, MetadataValue, SessionId,
    SurfaceGeneration,
};

use crate::error::{A2uiError, A2uiErrorCode};
use crate::identifiers::{is_valid_uax31, validate_component_name, validate_extension_key};
use crate::{
    A2UI_PROTOCOL_VERSION, A2uiConfig, BASIC_CORE_V1_CATALOG_ID, BASIC_CORE_V2_CATALOG_ID,
    OFFICIAL_BASIC_CATALOG_ID,
};

/// Official 21 reusable definitions exported by `common_types.json#/$defs/...`.
const ALLOWED_COMMON_DEFS: [&str; 21] = [
    "ComponentId",
    "CallId",
    "AccessibilityAttributes",
    "Extensions",
    "ComponentCommon",
    "Child",
    "ChildList",
    "DataBinding",
    "DynamicValue",
    "DynamicString",
    "DynamicNumber",
    "DynamicBoolean",
    "DynamicStringList",
    "FunctionCommon",
    "IndexSystemFunction",
    "FunctionCall",
    "CheckRule",
    "Checkable",
    "Action",
    "Surface",
    "FunctionResponse",
];

/// All 59 standard camelCase icon names from official A2UI v1.0 Basic Catalog.
pub const OFFICIAL_BASIC_ICON_NAMES: [&str; 59] = [
    "accountCircle",
    "add",
    "arrowBack",
    "arrowForward",
    "attachFile",
    "calendarToday",
    "call",
    "camera",
    "check",
    "close",
    "delete",
    "download",
    "edit",
    "event",
    "error",
    "fastForward",
    "favorite",
    "favoriteOff",
    "folder",
    "help",
    "home",
    "info",
    "locationOn",
    "lock",
    "lockOpen",
    "mail",
    "menu",
    "moreVert",
    "moreHoriz",
    "notificationsOff",
    "notifications",
    "pause",
    "payment",
    "person",
    "phone",
    "photo",
    "play",
    "print",
    "refresh",
    "rewind",
    "search",
    "send",
    "settings",
    "share",
    "shoppingCart",
    "skipNext",
    "skipPrevious",
    "star",
    "starHalf",
    "starOff",
    "stop",
    "upload",
    "visibility",
    "visibilityOff",
    "volumeDown",
    "volumeMute",
    "volumeOff",
    "volumeUp",
    "warning",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RendererCapabilities {
    #[serde(rename = "1.0")]
    pub v1_0: RendererCapabilitiesV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RendererCapabilitiesV1 {
    pub supported_catalog_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_catalogs: Option<Vec<Value>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    #[serde(rename = "1.0")]
    pub v1_0: AgentCapabilitiesV1,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentCapabilitiesV1 {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_catalog_ids: Vec<String>,
    #[serde(default)]
    pub accepts_inline_catalogs: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RendererDataModel {
    pub version: String,
    pub surfaces: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionReturnType {
    String,
    Number,
    Boolean,
    Array,
    Object,
    ValidationResult,
    Any,
    Void,
}

impl FunctionReturnType {
    fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "string" => Some(Self::String),
            "number" => Some(Self::Number),
            "boolean" => Some(Self::Boolean),
            "array" => Some(Self::Array),
            "object" => Some(Self::Object),
            "validationResult" => Some(Self::ValidationResult),
            "any" => Some(Self::Any),
            "void" => Some(Self::Void),
            _ => None,
        }
    }
}

/// Property schema extracted from a catalog `ComponentDefinition`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropSchema {
    DynamicString,
    DynamicNumber,
    DynamicBoolean,
    DynamicStringList,
    DynamicValue,
    StringLiteral,
    StringEnum(Vec<String>),
    Number,
    Integer { min: Option<i64> },
    Boolean,
    Child,
    ChildList,
    Action,
    IconName(BTreeSet<String>),
    TabsList,
    ChoiceOptions,
    BooleanArrayDynamic { min_items: Option<usize> },
    StringOrArrayDynamic,
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgSchemaMeta {
    pub required_args: BTreeSet<String>,
    pub any_of_required: Vec<BTreeSet<String>>,
    pub arg_schemas: BTreeMap<String, PropSchema>,
    pub defaults: BTreeMap<String, Value>,
    pub reject_unknown_args: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentSchemaMeta {
    pub name: String,
    pub allowed_parents: Option<BTreeSet<String>>,
    pub allowed_children: Option<BTreeSet<String>>,
    pub required_props: BTreeSet<String>,
    pub prop_schemas: BTreeMap<String, PropSchema>,
    pub supports_checks: bool,
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionSchemaMeta {
    pub name: String,
    pub return_type: FunctionReturnType,
    pub policy: InvocationPolicy,
    pub args_meta: Option<ArgSchemaMeta>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogMetadata {
    pub catalog_id: String,
    pub protocol_version: String,
    pub components: BTreeMap<String, ComponentSchemaMeta>,
    pub functions: BTreeMap<String, FunctionSchemaMeta>,
    pub extensions: BTreeMap<String, Value>,
}

/// Validate a catalog definition document against `catalog_definition.json` rules:
/// - `catalogId` required; `protocolVersion` must equal `"1.0"` (omitted defaults to `"0.9"` and is rejected).
/// - No component named `"Surface"`; component names and extension keys satisfy UAX #31.
/// - No top-level `anyOf`/`oneOf` on component definitions.
/// - `requiresUserActivation: true` MUST pair with `allowedCallers: "rendererOnly"`.
/// - External `$ref` only allowed to `common_types.json#/$defs/<allowed>`; zero network fetches.
pub fn validate_catalog_definition(raw: &Value) -> Result<CatalogMetadata, A2uiError> {
    let obj = raw.as_object().ok_or_else(|| {
        A2uiError::generic_surface(
            A2uiErrorCode::CatalogError,
            "",
            "catalog definition must be a JSON object",
        )
    })?;
    let catalog_id = obj
        .get("catalogId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                "catalog definition missing non-empty 'catalogId'",
            )
        })?
        .to_owned();

    // Per official schema, omitted protocolVersion defaults to "0.9", which v1.0 rejects.
    let protocol_version = obj
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("0.9")
        .to_owned();
    if protocol_version != A2UI_PROTOCOL_VERSION {
        return Err(A2uiError::generic_surface(
            A2uiErrorCode::CatalogError,
            "",
            format!(
                "catalog '{catalog_id}' protocolVersion '{protocol_version}' is incompatible with '1.0'"
            ),
        ));
    }

    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "$schema"
                | "$id"
                | "protocolVersion"
                | "$defs"
                | "title"
                | "description"
                | "catalogId"
                | "metadata"
                | "instructions"
                | "components"
                | "functions"
        ) {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                format!("unknown catalog definition field '{key}' in '{catalog_id}'"),
            ));
        }
    }

    for key in ["$schema", "$id", "title", "description", "instructions"] {
        if obj.get(key).is_some_and(|v| !v.is_string()) {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                format!("catalog '{catalog_id}' requires string '{key}'"),
            ));
        }
    }
    if let Some(defs) = obj.get("$defs")
        && (!defs
            .get("anyComponent")
            .is_some_and(|v| v.is_object() || v.is_boolean())
            || !defs
                .get("anyFunction")
                .is_some_and(|v| v.is_object() || v.is_boolean()))
    {
        return Err(A2uiError::generic_surface(
            A2uiErrorCode::CatalogError,
            "",
            "catalog $defs requires anyComponent and anyFunction schemas",
        ));
    }
    validate_refs_recursive(raw, &catalog_id, "")?;

    let extensions = parse_metadata_extensions(obj.get("metadata"), "", "/metadata")?;

    let mut components = BTreeMap::new();
    if let Some(comp_val) = obj.get("components") {
        let comp_map = comp_val.as_object().ok_or_else(|| {
            A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                "catalog 'components' must be an object",
            )
        })?;
        for (name, def_val) in comp_map {
            let path = format!("/components/{name}");
            validate_component_name(name, "", &path)?;
            let def_obj = def_val.as_object().ok_or_else(|| {
                A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("component '{name}' definition must be an object"),
                )
            })?;
            if def_obj.contains_key("anyOf") || def_obj.contains_key("oneOf") {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("component '{name}' must not declare top-level anyOf/oneOf"),
                ));
            }
            let allowed_parents =
                parse_unique_string_list(def_obj.get("allowedParents"), name, "allowedParents")?;
            let allowed_children =
                parse_unique_string_list(def_obj.get("allowedChildren"), name, "allowedChildren")?;
            let comp_ext = parse_metadata_extensions(
                def_obj.get("metadata"),
                "",
                &format!("{path}/metadata"),
            )?;

            let mut required_props = BTreeSet::new();
            let mut prop_schemas = BTreeMap::new();
            let mut supports_checks = false;
            extract_component_schema(
                def_obj,
                &mut required_props,
                &mut prop_schemas,
                &mut supports_checks,
            );
            required_props.remove("component");
            prop_schemas.remove("component");

            components.insert(
                name.clone(),
                ComponentSchemaMeta {
                    name: name.clone(),
                    allowed_parents,
                    allowed_children,
                    required_props,
                    prop_schemas,
                    supports_checks,
                    extensions: comp_ext,
                },
            );
        }
    }

    let mut functions = BTreeMap::new();
    if let Some(fn_val) = obj.get("functions") {
        let fn_map = fn_val.as_object().ok_or_else(|| {
            A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                "catalog 'functions' must be an object",
            )
        })?;
        for (name, def_val) in fn_map {
            if !is_valid_uax31(name) {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("invalid catalog function name '{name}'"),
                ));
            }
            let def_obj = def_val.as_object().ok_or_else(|| {
                A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("function '{name}' definition must be an object"),
                )
            })?;
            let fields = def_obj.get("properties").and_then(Value::as_object);
            if def_obj.get("type").and_then(Value::as_str) != Some("object")
                || !fields.is_some_and(|fields| {
                    fields
                        .get("@call")
                        .and_then(|v| v.get("const"))
                        .and_then(Value::as_str)
                        == Some(name.as_str())
                        && fields
                            .keys()
                            .all(|k| matches!(k.as_str(), "@call" | "args"))
                        && fields.get("args").is_none_or(Value::is_object)
                })
                || !def_obj
                    .get("required")
                    .and_then(Value::as_array)
                    .is_some_and(|required| {
                        required.iter().all(Value::is_string)
                            && required.iter().any(|v| v == "@call")
                    })
                || def_obj
                    .get("allowedCallers")
                    .is_some_and(|v| !v.is_string())
                || def_obj
                    .get("requiresUserActivation")
                    .is_some_and(|v| !v.is_boolean())
                || def_obj.get("deprecated").is_some_and(|v| !v.is_boolean())
                || def_obj
                    .get("x-deprecated-reason")
                    .is_some_and(|v| !v.is_string())
                || def_obj.get("description").is_some_and(|v| !v.is_string())
                || def_obj.keys().any(|k| {
                    !matches!(
                        k.as_str(),
                        "type"
                            | "properties"
                            | "required"
                            | "description"
                            | "returnType"
                            | "allowedCallers"
                            | "requiresUserActivation"
                            | "deprecated"
                            | "x-deprecated-reason"
                    )
                })
            {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("invalid function definition for '{name}'"),
                ));
            }
            let rt_str = def_obj
                .get("returnType")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    A2uiError::generic_surface(
                        A2uiErrorCode::CatalogError,
                        "",
                        format!("function '{name}' missing 'returnType'"),
                    )
                })?;
            let return_type = FunctionReturnType::from_wire(rt_str).ok_or_else(|| {
                A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    format!("function '{name}' has invalid returnType '{rt_str}'"),
                )
            })?;
            let callers = match def_obj
                .get("allowedCallers")
                .and_then(Value::as_str)
                .unwrap_or("rendererOnly")
            {
                "rendererOnly" => CallerScope::LocalOnly,
                "agentOnly" => CallerScope::RemoteOnly,
                "rendererOrAgent" => CallerScope::LocalOrRemote,
                other => {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::CatalogError,
                        "",
                        format!("function '{name}' has invalid allowedCallers '{other}'"),
                    ));
                }
            };
            let activation_required = def_obj
                .get("requiresUserActivation")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let policy = InvocationPolicy {
                callers,
                activation_required,
            };
            policy.validate(name).map_err(|err| {
                A2uiError::generic_surface(A2uiErrorCode::CatalogError, "", err.message)
            })?;
            let args_meta = def_obj
                .get("properties")
                .and_then(Value::as_object)
                .and_then(|p| p.get("args"))
                .and_then(Value::as_object)
                .map(extract_args_schema);

            functions.insert(
                name.clone(),
                FunctionSchemaMeta {
                    name: name.clone(),
                    return_type,
                    policy,
                    args_meta,
                },
            );
        }
    }

    Ok(CatalogMetadata {
        catalog_id,
        protocol_version,
        components,
        functions,
        extensions,
    })
}

fn extract_component_schema(
    obj: &Map<String, Value>,
    required: &mut BTreeSet<String>,
    props: &mut BTreeMap<String, PropSchema>,
    supports_checks: &mut bool,
) {
    if obj.get("$ref").and_then(Value::as_str) == Some("common_types.json#/$defs/Checkable") {
        *supports_checks = true;
    }
    if let Some(req_arr) = obj.get("required").and_then(Value::as_array) {
        for r in req_arr {
            if let Some(s) = r.as_str() {
                required.insert(s.to_owned());
            }
        }
    }
    if let Some(p_map) = obj.get("properties").and_then(Value::as_object) {
        for (k, v) in p_map {
            if k == "component" {
                continue;
            }
            if let Some(v_obj) = v.as_object() {
                props.insert(k.clone(), parse_prop_schema(k, v_obj));
            }
        }
    }
    if let Some(all_of) = obj.get("allOf").and_then(Value::as_array) {
        for sub in all_of {
            if let Some(sub_obj) = sub.as_object() {
                extract_component_schema(sub_obj, required, props, supports_checks);
            }
        }
    }
}

fn extract_args_schema(args_obj: &Map<String, Value>) -> ArgSchemaMeta {
    let mut required_args = BTreeSet::new();
    if let Some(arr) = args_obj.get("required").and_then(Value::as_array) {
        for r in arr {
            if let Some(s) = r.as_str() {
                required_args.insert(s.to_owned());
            }
        }
    }
    let mut any_of_required = Vec::new();
    if let Some(arr) = args_obj.get("anyOf").and_then(Value::as_array) {
        for item in arr {
            if let Some(req) = item
                .as_object()
                .and_then(|m| m.get("required"))
                .and_then(Value::as_array)
            {
                let set: BTreeSet<String> = req
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect();
                if !set.is_empty() {
                    any_of_required.push(set);
                }
            }
        }
    }
    let mut arg_schemas = BTreeMap::new();
    let mut defaults = BTreeMap::new();
    if let Some(p_map) = args_obj.get("properties").and_then(Value::as_object) {
        for (k, v) in p_map {
            if let Some(v_obj) = v.as_object() {
                arg_schemas.insert(k.clone(), parse_prop_schema(k, v_obj));
                if let Some(value) = v_obj.get("default") {
                    defaults.insert(k.clone(), value.clone());
                }
            }
        }
    }
    let reject_unknown_args = args_obj
        .get("unevaluatedProperties")
        .and_then(Value::as_bool)
        == Some(false)
        || args_obj
            .get("additionalProperties")
            .and_then(Value::as_bool)
            == Some(false);
    ArgSchemaMeta {
        required_args,
        any_of_required,
        arg_schemas,
        defaults,
        reject_unknown_args,
    }
}

fn parse_prop_schema(prop_name: &str, obj: &Map<String, Value>) -> PropSchema {
    if let Some(r) = obj.get("$ref").and_then(Value::as_str) {
        return match r {
            "common_types.json#/$defs/DynamicString" => PropSchema::DynamicString,
            "common_types.json#/$defs/DynamicNumber" => PropSchema::DynamicNumber,
            "common_types.json#/$defs/DynamicBoolean" => PropSchema::DynamicBoolean,
            "common_types.json#/$defs/DynamicStringList" => PropSchema::DynamicStringList,
            "common_types.json#/$defs/DynamicValue" => PropSchema::DynamicValue,
            "common_types.json#/$defs/Child" => PropSchema::Child,
            "common_types.json#/$defs/ChildList" => PropSchema::ChildList,
            "common_types.json#/$defs/Action" => PropSchema::Action,
            "#/$defs/Weight" => PropSchema::Number,
            _ => PropSchema::Any,
        };
    }
    if prop_name == "tabs" && obj.get("type").and_then(Value::as_str) == Some("array") {
        return PropSchema::TabsList;
    }
    if prop_name == "options" && obj.get("type").and_then(Value::as_str) == Some("array") {
        return PropSchema::ChoiceOptions;
    }
    if prop_name == "name"
        && let Some(one_of) = obj.get("oneOf").and_then(Value::as_array)
        && let Some(names) = one_of.iter().find_map(|item| {
            item.as_object()
                .and_then(|m| m.get("enum"))
                .and_then(Value::as_array)
        })
    {
        let set: BTreeSet<String> = names
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        return PropSchema::IconName(set);
    }
    if let Some(enum_arr) = obj.get("enum").and_then(Value::as_array) {
        let vals: Vec<String> = enum_arr
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        if !vals.is_empty() {
            return PropSchema::StringEnum(vals);
        }
    }
    if let Some(one_of) = obj.get("oneOf").and_then(Value::as_array) {
        let has_str = one_of
            .iter()
            .any(|v| v.get("type").and_then(Value::as_str) == Some("string"));
        let has_arr = one_of
            .iter()
            .any(|v| v.get("type").and_then(Value::as_str) == Some("array"));
        if has_str && has_arr {
            return PropSchema::StringOrArrayDynamic;
        }
        if has_str {
            return PropSchema::DynamicString;
        }
    }
    match obj.get("type").and_then(Value::as_str) {
        Some("string") => PropSchema::StringLiteral,
        Some("number") => PropSchema::Number,
        Some("integer") => PropSchema::Integer {
            min: obj.get("minimum").and_then(Value::as_i64),
        },
        Some("boolean") => PropSchema::Boolean,
        Some("array") => PropSchema::BooleanArrayDynamic {
            min_items: obj
                .get("minItems")
                .and_then(Value::as_u64)
                .map(|v| v as usize),
        },
        _ => PropSchema::Any,
    }
}

pub(crate) fn pointer_child(path: &str, key: &str) -> String {
    format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"))
}

fn validate_refs_recursive(value: &Value, catalog_id: &str, path: &str) -> Result<(), A2uiError> {
    match value {
        Value::Object(map) => {
            if let Some(ref_val) = map.get("$ref") {
                let ref_str = ref_val.as_str().ok_or_else(|| {
                    A2uiError::generic_surface(
                        A2uiErrorCode::CatalogError,
                        "",
                        format!("non-string $ref at '{path}' in catalog '{catalog_id}'"),
                    )
                })?;
                let allowed = if ref_str.starts_with('#') {
                    true
                } else if let Some(def_name) = ref_str.strip_prefix("common_types.json#/$defs/") {
                    ALLOWED_COMMON_DEFS.contains(&def_name)
                } else {
                    false
                };
                if !allowed {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::CatalogError,
                        "",
                        format!(
                            "disallowed external $ref '{ref_str}' at '{path}' in catalog '{catalog_id}'"
                        ),
                    ));
                }
            }
            // Only catalog and component-definition metadata allow opaque extension
            // data. Schema properties named "metadata" still require reference checks.
            let metadata = path == "/metadata"
                || path
                    .strip_prefix("/components/")
                    .and_then(|p| p.strip_suffix("/metadata"))
                    .is_some_and(|name| !name.contains('/'));
            for (k, v) in map {
                if metadata && k == "extensions" {
                    continue;
                }
                validate_refs_recursive(v, catalog_id, &pointer_child(path, k))?;
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                validate_refs_recursive(item, catalog_id, &format!("{path}/{idx}"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_unique_string_list(
    raw: Option<&Value>,
    component_name: &str,
    field: &str,
) -> Result<Option<BTreeSet<String>>, A2uiError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let arr = val.as_array().ok_or_else(|| {
        A2uiError::generic_surface(
            A2uiErrorCode::CatalogError,
            "",
            format!("component '{component_name}' field '{field}' must be an array"),
        )
    })?;
    let mut set = BTreeSet::new();
    for item in arr {
        let s = item.as_str().ok_or_else(|| {
            A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                format!("component '{component_name}' field '{field}' entries must be strings"),
            )
        })?;
        if !set.insert(s.to_owned()) {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                format!("duplicate entry '{s}' in '{component_name}.{field}'"),
            ));
        }
    }
    Ok(Some(set))
}

pub(crate) fn parse_metadata_extensions(
    metadata: Option<&Value>,
    surface_id: &str,
    path: &str,
) -> Result<BTreeMap<String, Value>, A2uiError> {
    let Some(meta_val) = metadata else {
        return Ok(BTreeMap::new());
    };
    let meta_obj = meta_val.as_object().ok_or_else(|| {
        A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            "metadata must be a JSON object",
        )
    })?;
    for key in meta_obj.keys() {
        if key != "extensions" {
            return Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                pointer_child(path, key),
                format!("unexpected metadata field '{key}'; only 'extensions' is allowed"),
            ));
        }
    }
    let Some(ext_val) = meta_obj.get("extensions") else {
        return Ok(BTreeMap::new());
    };
    let ext_obj = ext_val.as_object().ok_or_else(|| {
        A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            format!("{path}/extensions"),
            "metadata.extensions must be a JSON object",
        )
    })?;
    let mut out = BTreeMap::new();
    let extensions_path = format!("{path}/extensions");
    for (k, v) in ext_obj {
        validate_extension_key(k, surface_id, &pointer_child(&extensions_path, k))?;
        out.insert(k.clone(), v.clone());
    }
    Ok(out)
}

/// Build `a2uiRendererCapabilities` honestly:
/// - Empty `registered_catalog_ids` produces an empty `supported_catalog_ids: []` (never fabricated).
/// - Always excludes/rejects `OFFICIAL_BASIC_CATALOG_ID` in this partial-capability adapter.
/// - Only includes `inlineCatalogs` when `agent_caps` explicitly declares `acceptsInlineCatalogs: true`.
pub fn build_renderer_capabilities(
    _config: &A2uiConfig,
    registered_catalog_ids: &[String],
    inline_catalogs: &[Value],
    agent_caps: Option<&AgentCapabilities>,
) -> Result<RendererCapabilities, A2uiError> {
    let mut supported = Vec::new();
    for id in registered_catalog_ids {
        if id == OFFICIAL_BASIC_CATALOG_ID {
            continue;
        }
        supported.push(id.clone());
    }
    let accepts_inline = agent_caps.is_some_and(|c| c.v1_0.accepts_inline_catalogs);
    let inline = if accepts_inline && !inline_catalogs.is_empty() {
        let mut advertised = Vec::new();
        for cat in inline_catalogs {
            let meta = validate_catalog_definition(cat)?;
            if meta.catalog_id == OFFICIAL_BASIC_CATALOG_ID {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::CatalogError,
                    "",
                    "refusing to advertise official Basic Catalog ID in partial subset mode",
                ));
            }
            // Inline schemas describe only capabilities the host has registered.
            if supported.contains(&meta.catalog_id) {
                advertised.push(cat.clone());
            }
        }
        (!advertised.is_empty()).then_some(advertised)
    } else {
        None
    };
    Ok(RendererCapabilities {
        v1_0: RendererCapabilitiesV1 {
            supported_catalog_ids: supported,
            inline_catalogs: inline,
        },
    })
}

/// Authentic, schema-faithful subset definition for TekesUI's P1 `basic-core-v1` catalog.
///
/// Retains official v1.0 property schemas, `required`, `allOf` (`Checkable`), enum variant
/// boundaries (excluding `obscured`, `chips`, `avatar`, `fill`/`none`/`scaleDown`,
/// `spaceAround`/`spaceEvenly`/`stretch`, `svgPath`, `Video`, `AudioPlayer`, and `DateTimeInput`),
/// `$defs.{anyComponent, anyFunction, Weight}`, and full 14-function `args` constraints.
pub fn basic_core_v1_catalog_definition() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": BASIC_CORE_V1_CATALOG_ID,
        "protocolVersion": A2UI_PROTOCOL_VERSION,
        "catalogId": BASIC_CORE_V1_CATALOG_ID,
        "title": "TekesUI Basic Core v1 Subset",
        "description": "Independent versioned P1 subset of A2UI v1.0 Basic Catalog. Excludes obscured TextField, DateTimeInput, Video, AudioPlayer, chips ChoicePicker, avatar Image variant, fill/none/scaleDown ImageFit, multi-weight/spaceAround/spaceEvenly/stretch flex, and Icon svgPath.",
        "components": {
            "Text": {
                "type": "object",
                "properties": {
                    "component": { "const": "Text" },
                    "text": { "$ref": "common_types.json#/$defs/DynamicString" },
                    "variant": { "type": "string", "enum": ["h1", "h2", "h3", "caption", "body"], "default": "body" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "text"]
            },
            "Image": {
                "type": "object",
                "properties": {
                    "component": { "const": "Image" },
                    "url": { "$ref": "common_types.json#/$defs/DynamicString", "x-a2ui-url-context": "media" },
                    "description": { "$ref": "common_types.json#/$defs/DynamicString" },
                    "fit": { "type": "string", "enum": ["contain", "cover"], "default": "contain" },
                    "variant": { "type": "string", "enum": ["icon", "smallFeature", "mediumFeature", "largeFeature", "header"], "default": "mediumFeature" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "url"]
            },
            "Icon": {
                "type": "object",
                "properties": {
                    "component": { "const": "Icon" },
                    "name": {
                        "oneOf": [
                            { "type": "string", "enum": OFFICIAL_BASIC_ICON_NAMES.as_slice() },
                            { "$ref": "common_types.json#/$defs/DataBinding" }
                        ]
                    },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "name"]
            },
            "Row": {
                "type": "object",
                "properties": {
                    "component": { "const": "Row" },
                    "children": { "$ref": "common_types.json#/$defs/ChildList" },
                    "justify": { "type": "string", "enum": ["start", "center", "end", "spaceBetween"], "default": "start" },
                    "align": { "type": "string", "enum": ["start", "center", "end", "stretch"], "default": "stretch" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "children"]
            },
            "Column": {
                "type": "object",
                "properties": {
                    "component": { "const": "Column" },
                    "children": { "$ref": "common_types.json#/$defs/ChildList" },
                    "justify": { "type": "string", "enum": ["start", "center", "end", "spaceBetween"], "default": "start" },
                    "align": { "type": "string", "enum": ["start", "center", "end", "stretch"], "default": "stretch" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "children"]
            },
            "List": {
                "type": "object",
                "properties": {
                    "component": { "const": "List" },
                    "children": { "$ref": "common_types.json#/$defs/ChildList" },
                    "direction": { "type": "string", "enum": ["vertical", "horizontal"], "default": "vertical" },
                    "align": { "type": "string", "enum": ["start", "center", "end", "stretch"], "default": "stretch" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "children"]
            },
            "Card": {
                "type": "object",
                "properties": {
                    "component": { "const": "Card" },
                    "child": { "$ref": "common_types.json#/$defs/Child" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "child"]
            },
            "Tabs": {
                "type": "object",
                "properties": {
                    "component": { "const": "Tabs" },
                    "tabs": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "$ref": "common_types.json#/$defs/DynamicString" },
                                "child": { "$ref": "common_types.json#/$defs/Child" }
                            },
                            "required": ["title", "child"],
                            "additionalProperties": false
                        }
                    },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "tabs"]
            },
            "Modal": {
                "type": "object",
                "properties": {
                    "component": { "const": "Modal" },
                    "trigger": { "$ref": "common_types.json#/$defs/Child" },
                    "content": { "$ref": "common_types.json#/$defs/Child" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component", "trigger", "content"]
            },
            "Divider": {
                "type": "object",
                "properties": {
                    "component": { "const": "Divider" },
                    "axis": { "type": "string", "enum": ["horizontal", "vertical"], "default": "horizontal" },
                    "weight": { "$ref": "#/$defs/Weight" }
                },
                "required": ["component"]
            },
            "Button": {
                "type": "object",
                "allOf": [
                    { "$ref": "common_types.json#/$defs/Checkable" },
                    {
                        "type": "object",
                        "properties": {
                            "component": { "const": "Button" },
                            "child": { "$ref": "common_types.json#/$defs/Child" },
                            "variant": { "type": "string", "enum": ["default", "primary", "borderless"], "default": "default" },
                            "action": { "$ref": "common_types.json#/$defs/Action" },
                            "weight": { "$ref": "#/$defs/Weight" }
                        },
                        "required": ["component", "child", "action"]
                    }
                ]
            },
            "TextField": {
                "type": "object",
                "allOf": [
                    { "$ref": "common_types.json#/$defs/Checkable" },
                    {
                        "type": "object",
                        "properties": {
                            "component": { "const": "TextField" },
                            "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "value": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "placeholder": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "variant": { "type": "string", "enum": ["shortText", "longText", "number"], "default": "shortText" },
                            "weight": { "$ref": "#/$defs/Weight" }
                        },
                        "required": ["component", "label", "value"]
                    }
                ]
            },
            "CheckBox": {
                "type": "object",
                "allOf": [
                    { "$ref": "common_types.json#/$defs/Checkable" },
                    {
                        "type": "object",
                        "properties": {
                            "component": { "const": "CheckBox" },
                            "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "value": { "$ref": "common_types.json#/$defs/DynamicBoolean" },
                            "weight": { "$ref": "#/$defs/Weight" }
                        },
                        "required": ["component", "label", "value"]
                    }
                ]
            },
            "ChoicePicker": {
                "type": "object",
                "allOf": [
                    { "$ref": "common_types.json#/$defs/Checkable" },
                    {
                        "type": "object",
                        "properties": {
                            "component": { "const": "ChoicePicker" },
                            "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "variant": { "type": "string", "enum": ["multipleSelection", "mutuallyExclusive"], "default": "mutuallyExclusive" },
                            "options": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                                        "value": { "type": "string" }
                                    },
                                    "required": ["label", "value"],
                                    "additionalProperties": false
                                }
                            },
                            "value": { "$ref": "common_types.json#/$defs/DynamicStringList" },
                            "displayStyle": { "type": "string", "enum": ["checkbox"], "default": "checkbox" },
                            "filterable": { "type": "boolean", "default": false },
                            "weight": { "$ref": "#/$defs/Weight" }
                        },
                        "required": ["component", "options", "value"]
                    }
                ]
            },
            "Slider": {
                "type": "object",
                "allOf": [
                    { "$ref": "common_types.json#/$defs/Checkable" },
                    {
                        "type": "object",
                        "properties": {
                            "component": { "const": "Slider" },
                            "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "min": { "type": "number", "default": 0 },
                            "max": { "type": "number" },
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "steps": { "type": "integer", "minimum": 1 },
                            "weight": { "$ref": "#/$defs/Weight" }
                        },
                        "required": ["component", "value", "max"]
                    }
                ]
            }
        },
        "functions": {
            "required": {
                "type": "object",
                "returnType": "validationResult",
                "properties": {
                    "@call": { "const": "required" },
                    "args": {
                        "type": "object",
                        "properties": { "value": {} },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "regex": {
                "type": "object",
                "returnType": "validationResult",
                "properties": {
                    "@call": { "const": "regex" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "pattern": { "type": "string" }
                        },
                        "required": ["value", "pattern"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "length": {
                "type": "object",
                "returnType": "validationResult",
                "properties": {
                    "@call": { "const": "length" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": {
                                "oneOf": [
                                    { "type": "string" },
                                    { "type": "array" },
                                    { "$ref": "common_types.json#/$defs/DataBinding" },
                                    { "$ref": "common_types.json#/$defs/FunctionCall" }
                                ]
                            },
                            "min": { "type": "integer", "minimum": 0 },
                            "max": { "type": "integer", "minimum": 0 }
                        },
                        "required": ["value"],
                        "anyOf": [{ "required": ["min"] }, { "required": ["max"] }],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "numeric": {
                "type": "object",
                "returnType": "validationResult",
                "properties": {
                    "@call": { "const": "numeric" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "min": { "type": "number" },
                            "max": { "type": "number" }
                        },
                        "required": ["value"],
                        "anyOf": [{ "required": ["min"] }, { "required": ["max"] }],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "email": {
                "type": "object",
                "returnType": "validationResult",
                "properties": {
                    "@call": { "const": "email" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicString" }
                        },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "formatString": {
                "type": "object",
                "returnType": "string",
                "properties": {
                    "@call": { "const": "formatString" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicString" }
                        },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "formatNumber": {
                "type": "object",
                "returnType": "string",
                "properties": {
                    "@call": { "const": "formatNumber" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "decimals": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "grouping": { "$ref": "common_types.json#/$defs/DynamicBoolean" }
                        },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "formatCurrency": {
                "type": "object",
                "returnType": "string",
                "properties": {
                    "@call": { "const": "formatCurrency" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "currency": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "decimals": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "grouping": { "$ref": "common_types.json#/$defs/DynamicBoolean" }
                        },
                        "required": ["currency", "value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "formatDate": {
                "type": "object",
                "returnType": "string",
                "properties": {
                    "@call": { "const": "formatDate" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicValue" },
                            "format": { "$ref": "common_types.json#/$defs/DynamicString" }
                        },
                        "required": ["format", "value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "pluralize": {
                "type": "object",
                "returnType": "string",
                "properties": {
                    "@call": { "const": "pluralize" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "zero": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "one": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "two": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "few": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "many": { "$ref": "common_types.json#/$defs/DynamicString" },
                            "other": { "$ref": "common_types.json#/$defs/DynamicString" }
                        },
                        "required": ["value", "other"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "openUrl": {
                "type": "object",
                "returnType": "void",
                "allowedCallers": "rendererOnly",
                "requiresUserActivation": true,
                "properties": {
                    "@call": { "const": "openUrl" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "url": {
                                "oneOf": [
                                    { "type": "string", "format": "uri" },
                                    { "$ref": "common_types.json#/$defs/DataBinding" },
                                    { "$ref": "common_types.json#/$defs/FunctionCall" }
                                ]
                            }
                        },
                        "required": ["url"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "and": {
                "type": "object",
                "returnType": "boolean",
                "properties": {
                    "@call": { "const": "and" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "values": {
                                "type": "array",
                                "items": { "$ref": "common_types.json#/$defs/DynamicBoolean" },
                                "minItems": 2
                            }
                        },
                        "required": ["values"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "or": {
                "type": "object",
                "returnType": "boolean",
                "properties": {
                    "@call": { "const": "or" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "values": {
                                "type": "array",
                                "items": { "$ref": "common_types.json#/$defs/DynamicBoolean" },
                                "minItems": 2
                            }
                        },
                        "required": ["values"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "not": {
                "type": "object",
                "returnType": "boolean",
                "properties": {
                    "@call": { "const": "not" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicBoolean" }
                        },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            }
        },
        "$defs": {
            "anyComponent": {
                "oneOf": [
                    { "$ref": "#/components/Text" },
                    { "$ref": "#/components/Image" },
                    { "$ref": "#/components/Icon" },
                    { "$ref": "#/components/Row" },
                    { "$ref": "#/components/Column" },
                    { "$ref": "#/components/List" },
                    { "$ref": "#/components/Card" },
                    { "$ref": "#/components/Tabs" },
                    { "$ref": "#/components/Modal" },
                    { "$ref": "#/components/Divider" },
                    { "$ref": "#/components/Button" },
                    { "$ref": "#/components/TextField" },
                    { "$ref": "#/components/CheckBox" },
                    { "$ref": "#/components/ChoicePicker" },
                    { "$ref": "#/components/Slider" }
                ],
                "discriminator": { "propertyName": "component" }
            },
            "anyFunction": {
                "oneOf": [
                    { "$ref": "#/functions/required" },
                    { "$ref": "#/functions/regex" },
                    { "$ref": "#/functions/length" },
                    { "$ref": "#/functions/numeric" },
                    { "$ref": "#/functions/email" },
                    { "$ref": "#/functions/formatString" },
                    { "$ref": "#/functions/formatNumber" },
                    { "$ref": "#/functions/formatCurrency" },
                    { "$ref": "#/functions/formatDate" },
                    { "$ref": "#/functions/pluralize" },
                    { "$ref": "#/functions/openUrl" },
                    { "$ref": "#/functions/and" },
                    { "$ref": "#/functions/or" },
                    { "$ref": "#/functions/not" }
                ]
            },
            "Weight": {
                "type": "number",
                "description": "Relative flex weight inside Row or Column."
            }
        }
    })
}

/// Opt-in Basic Core v2 inherits v1 except for Row and Column main-axis layout.
pub fn basic_core_v2_catalog_definition() -> Value {
    let mut catalog = basic_core_v1_catalog_definition();
    catalog["$id"] = json!(BASIC_CORE_V2_CATALOG_ID);
    catalog["catalogId"] = json!(BASIC_CORE_V2_CATALOG_ID);
    catalog["title"] = json!("TekesUI Basic Core v2");
    catalog["description"] = json!(
        "TekesUI catalog for A2UI 1.0 with multiple positive child weights and extended Row/Column justification. Official Basic Text.variant values are caption and body. The h1, h2 and h3 variants are TekesUI extensions retained for compatibility with Basic Core v1."
    );
    catalog["$defs"]["Weight"]["exclusiveMinimum"] = json!(0);
    for stack in ["Row", "Column"] {
        catalog["components"][stack]["properties"]["justify"]["enum"] = json!([
            "start",
            "center",
            "end",
            "spaceBetween",
            "spaceAround",
            "spaceEvenly",
            "stretch"
        ]);
    }
    catalog
}

/// New catalog ID for additional image fits, avatars, wrapping chips and date/time input.
/// Only change the newly allocated schema. Older advertised IDs are immutable.
pub fn basic_core_v3_catalog_definition() -> Value {
    let mut catalog = basic_core_v2_catalog_definition();
    catalog["$id"] = json!(crate::BASIC_CORE_V3_CATALOG_ID);
    catalog["catalogId"] = json!(crate::BASIC_CORE_V3_CATALOG_ID);
    catalog["title"] = json!("TekesUI Basic Core v3");
    catalog["description"] = json!(
        "A2UI 1.0 subset with v2 layout, wrapping choice chips, date/time input and avatar images. Text h1, h2 and h3 are TekesUI extensions."
    );
    catalog["instructions"] = json!(
        "In a v3 Row or Column, a child can override its cross-axis alignment with @metadata.extensions.org_tekes_cross_axis_align. Use a literal start, center, end or stretch. Omit it to inherit the parent alignment."
    );
    let image = &mut catalog["components"]["Image"]["properties"];
    image["fit"]["enum"] = json!(["contain", "cover", "fill", "none", "scaleDown"]);
    image["fit"]["default"] = json!("fill");
    image["variant"]["enum"] = json!([
        "icon",
        "avatar",
        "smallFeature",
        "mediumFeature",
        "largeFeature",
        "header"
    ]);
    let choice = &mut catalog["components"]["ChoicePicker"]["allOf"][1]["properties"];
    choice["displayStyle"]["enum"] = json!(["checkbox", "chips"]);
    catalog["components"]["DateTimeInput"] = crate::native_catalog::date_time_schema();
    catalog["$defs"]["anyComponent"]["oneOf"]
        .as_array_mut()
        .expect("Basic Core discriminator")
        .push(json!({"$ref":"#/components/DateTimeInput"}));
    catalog
}

/// Export `a2uiRendererDataModel` strictly for surfaces in `session_id` whose recorded
/// `SurfaceGeneration` matches the live runtime instance and `sendDataModel == true`.
pub fn renderer_data_model_for_session(
    runtime: &DynamicRuntime,
    session_id: &SessionId,
    send_data_model_surfaces: &BTreeMap<String, SurfaceGeneration>,
) -> RendererDataModel {
    let mut surfaces = BTreeMap::new();
    for (surface_id, expected_gen) in send_data_model_surfaces {
        let Some(instance) = runtime.surface_instance(session_id, surface_id) else {
            continue;
        };
        if instance.generation != *expected_gen {
            continue;
        }
        // Host-side writes can bypass wire validation. Omit non-object roots
        // instead of inventing a property that the surface never contained.
        if let Some(data) = runtime.surface_data(session_id, surface_id)
            && matches!(data.root(), DynamicValue::Object(_))
        {
            surfaces.insert(surface_id.clone(), dynamic_to_json(data.root()));
        }
    }
    RendererDataModel {
        version: A2UI_PROTOCOL_VERSION.to_owned(),
        surfaces,
    }
}

pub(crate) fn dynamic_to_json(value: &DynamicValue) -> Value {
    match value {
        DynamicValue::Null => Value::Null,
        DynamicValue::Bool(b) => Value::Bool(*b),
        DynamicValue::Number(n) => serde_json::Number::from_f64(*n)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        DynamicValue::String(s) => Value::String(s.clone()),
        DynamicValue::Array(items) => Value::Array(items.iter().map(dynamic_to_json).collect()),
        DynamicValue::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), dynamic_to_json(v));
            }
            Value::Object(out)
        }
    }
}

/// JSON has no signedness marker for positive integers. Store them as u64.
pub(crate) fn json_to_metadata(value: Value) -> MetadataValue {
    match value {
        Value::Null => MetadataValue::Null,
        Value::Bool(b) => MetadataValue::Bool(b),
        Value::Number(n) => {
            if let Some(v) = n.as_u64() {
                MetadataValue::U64(v)
            } else if let Some(v) = n.as_i64() {
                MetadataValue::I64(v)
            } else {
                MetadataValue::F64(n.as_f64().expect("finite JSON number"))
            }
        }
        Value::String(s) => MetadataValue::String(s),
        Value::Array(items) => {
            MetadataValue::Array(items.into_iter().map(json_to_metadata).collect())
        }
        Value::Object(map) => MetadataValue::Object(
            map.into_iter()
                .map(|(key, value)| (key, json_to_metadata(value)))
                .collect(),
        ),
    }
}

pub(crate) fn json_to_dynamic(value: &Value) -> DynamicValue {
    match value {
        Value::Null => DynamicValue::Null,
        Value::Bool(b) => DynamicValue::Bool(*b),
        Value::Number(n) => DynamicValue::Number(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => DynamicValue::String(s.clone()),
        Value::Array(items) => DynamicValue::Array(items.iter().map(json_to_dynamic).collect()),
        Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k.clone(), json_to_dynamic(v));
            }
            DynamicValue::Object(out)
        }
    }
}
