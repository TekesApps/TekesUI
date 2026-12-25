//! Official A2UI v1.0 wire message enums (`agent_to_renderer.json` & `renderer_to_agent.json`).

mod decode;
pub use decode::{A2uiJsonError, decode_envelope_json};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::A2UI_PROTOCOL_VERSION;
use crate::error::{A2uiError, A2uiErrorCode, A2uiErrorPayload};

/// Validation strictness for unknown non-extension fields and removed legacy fields
/// (such as `createSurface.theme`). Security guards always remain strict fail-closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A2uiValidationMode {
    #[default]
    Strict,
    Relaxed,
}

/// Parsed Agent → Renderer A2UI v1.0 message (all 6 official variants).
#[derive(Clone, Debug, PartialEq)]
pub enum A2uiInboundMessage {
    CreateSurface {
        surface_id: String,
        catalog_id: Option<String>,
        send_data_model: bool,
        components: Option<Vec<Value>>,
        data_model: Option<Map<String, Value>>,
        metadata: Option<Value>,
        warnings: Vec<String>,
    },
    UpdateComponents {
        surface_id: String,
        components: Vec<Value>,
        warnings: Vec<String>,
    },
    UpdateDataModel {
        surface_id: String,
        path: String,
        value: Value,
        warnings: Vec<String>,
    },
    DeleteSurface {
        surface_id: String,
        warnings: Vec<String>,
    },
    CallRendererFunction {
        surface_id: Option<String>,
        function_call_id: String,
        call_function: Value,
        warnings: Vec<String>,
    },
    AgentFunctionResponse {
        response: A2uiFunctionResponsePayload,
        warnings: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2uiActionPayload {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_message: Option<String>,
    pub surface_id: String,
    pub source_component_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    pub timestamp: String,
    pub context: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct A2uiCallAgentFunctionPayload {
    pub surface_id: String,
    pub function_call_id: String,
    pub call_name: String,
    pub catalog_id: String,
    pub args: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum A2uiFunctionResponsePayload {
    Value {
        function_call_id: String,
        value: Value,
    },
    Error {
        function_call_id: String,
        code: String,
        message: String,
    },
}

impl A2uiFunctionResponsePayload {
    pub fn function_call_id(&self) -> &str {
        match self {
            Self::Value {
                function_call_id, ..
            }
            | Self::Error {
                function_call_id, ..
            } => function_call_id.as_str(),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Value {
                function_call_id,
                value,
            } => json!({
                "functionCallId": function_call_id,
                "value": value,
            }),
            Self::Error {
                function_call_id,
                code,
                message,
            } => json!({
                "functionCallId": function_call_id,
                "error": {
                    "code": code,
                    "message": message,
                }
            }),
        }
    }
}

/// Official Renderer → Agent A2UI v1.0 message (all 4 official variants).
#[derive(Clone, Debug, PartialEq)]
pub enum A2uiOutboundMessage {
    Action(A2uiActionPayload),
    CallAgentFunction(A2uiCallAgentFunctionPayload),
    RendererFunctionResponse(A2uiFunctionResponsePayload),
    Error(A2uiErrorPayload),
}

impl A2uiOutboundMessage {
    pub fn to_json_value(&self) -> Value {
        match self {
            Self::Action(payload) => json!({
                "version": A2UI_PROTOCOL_VERSION,
                "action": payload,
            }),
            Self::CallAgentFunction(payload) => json!({
                "version": A2UI_PROTOCOL_VERSION,
                "callAgentFunction": {
                    "surfaceId": payload.surface_id,
                    "functionCallId": payload.function_call_id,
                    "callFunction": {
                        "@call": payload.call_name,
                        "catalogId": payload.catalog_id,
                        "args": payload.args,
                    }
                }
            }),
            Self::RendererFunctionResponse(payload) => json!({
                "version": A2UI_PROTOCOL_VERSION,
                "rendererFunctionResponse": payload.to_json(),
            }),
            Self::Error(err) => err.to_outbound_json(),
        }
    }
}

fn check_allowed_fields(
    obj: &Map<String, Value>,
    allowed: &[&str],
    mode: A2uiValidationMode,
    surface_id: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<(), A2uiError> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            match mode {
                A2uiValidationMode::Strict => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{path}/{key}"),
                        format!("unexpected field '{key}' in A2UI v1.0 envelope"),
                    ));
                }
                A2uiValidationMode::Relaxed => {
                    warnings.push(format!(
                        "dropped unknown field '{path}/{key}' in Relaxed mode"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Parse and validate an inbound JSON envelope strictly against `agent_to_renderer.json`.
pub fn parse_inbound_json(
    raw: &str,
    max_bytes: usize,
    mode: A2uiValidationMode,
) -> Result<A2uiInboundMessage, A2uiError> {
    let value = decode_envelope_json(raw, max_bytes).map_err(|err| {
        A2uiError::validation(A2uiErrorCode::ValidationFailed, "", "/", err.to_string())
    })?;
    let root = value.as_object().ok_or_else(|| {
        A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            "",
            "/",
            "A2UI v1.0 message envelope must be a JSON object",
        )
    })?;

    // Explicitly reject deprecated v0.8 / v0.9 top-level envelope keys even in Relaxed mode.
    for legacy in [
        "server_to_client",
        "beginRendering",
        "surfaceUpdate",
        "dataModelUpdate",
    ] {
        if root.contains_key(legacy) {
            return Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                "",
                format!("/{legacy}"),
                format!("deprecated pre-v1.0 envelope key '{legacy}' is not supported"),
            ));
        }
    }

    let version = root.get("version").and_then(Value::as_str).ok_or_else(|| {
        A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            "",
            "/version",
            "missing required field 'version': '1.0'",
        )
    })?;
    if version != A2UI_PROTOCOL_VERSION {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            "",
            "/version",
            format!("unsupported A2UI protocol version '{version}'; expected '1.0'"),
        ));
    }

    const VARIANTS: [&str; 6] = [
        "createSurface",
        "updateComponents",
        "updateDataModel",
        "deleteSurface",
        "callRendererFunction",
        "agentFunctionResponse",
    ];
    let present: Vec<&str> = VARIANTS
        .iter()
        .copied()
        .filter(|k| root.contains_key(*k))
        .collect();
    if present.len() != 1 {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            "",
            "/",
            format!(
                "envelope must contain exactly one v1.0 message key, found {}",
                present.len()
            ),
        ));
    }
    let mut warnings = Vec::new();
    let variant = present[0];
    if root.len() != 2 {
        check_allowed_fields(root, &["version", variant], mode, "", "", &mut warnings)?;
    }

    match variant {
        "createSurface" => {
            let body = root["createSurface"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/createSurface",
                    "createSurface must be an object",
                )
            })?;
            let surface_id = body
                .get("surfaceId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/createSurface/surfaceId",
                        "createSurface requires non-empty 'surfaceId'",
                    )
                })?
                .to_owned();
            check_allowed_fields(
                body,
                &[
                    "surfaceId",
                    "catalogId",
                    "sendDataModel",
                    "components",
                    "dataModel",
                    "metadata",
                ],
                mode,
                &surface_id,
                "/createSurface",
                &mut warnings,
            )?;
            let catalog_id = match body.get("catalogId") {
                None => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/createSurface/catalogId",
                        "catalogId must be a string",
                    ));
                }
            };
            let send_data_model = match body.get("sendDataModel") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/createSurface/sendDataModel",
                        "sendDataModel must be a boolean",
                    ));
                }
            };
            let components = match body.get("components") {
                None => None,
                Some(Value::Array(items)) if !items.is_empty() => Some(items.clone()),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/createSurface/components",
                        "components must be a non-empty array",
                    ));
                }
            };
            let data_model = match body.get("dataModel") {
                None => None,
                Some(Value::Object(map)) => Some(map.clone()),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/createSurface/dataModel",
                        "dataModel must be a JSON object",
                    ));
                }
            };
            let metadata = body.get("metadata").cloned();
            Ok(A2uiInboundMessage::CreateSurface {
                surface_id,
                catalog_id,
                send_data_model,
                components,
                data_model,
                metadata,
                warnings,
            })
        }
        "updateComponents" => {
            let body = root["updateComponents"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/updateComponents",
                    "updateComponents must be an object",
                )
            })?;
            let surface_id = body
                .get("surfaceId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/updateComponents/surfaceId",
                        "updateComponents requires non-empty 'surfaceId'",
                    )
                })?
                .to_owned();
            check_allowed_fields(
                body,
                &["surfaceId", "components"],
                mode,
                &surface_id,
                "/updateComponents",
                &mut warnings,
            )?;
            let components = body
                .get("components")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/updateComponents/components",
                        "updateComponents requires non-empty 'components' array",
                    )
                })?
                .clone();
            Ok(A2uiInboundMessage::UpdateComponents {
                surface_id,
                components,
                warnings,
            })
        }
        "updateDataModel" => {
            let body = root["updateDataModel"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/updateDataModel",
                    "updateDataModel must be an object",
                )
            })?;
            let surface_id = body
                .get("surfaceId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/updateDataModel/surfaceId",
                        "updateDataModel requires non-empty 'surfaceId'",
                    )
                })?
                .to_owned();
            check_allowed_fields(
                body,
                &["surfaceId", "path", "value"],
                mode,
                &surface_id,
                "/updateDataModel",
                &mut warnings,
            )?;
            let path = match body.get("path") {
                None => "/".to_owned(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/updateDataModel/path",
                        "updateDataModel.path must be a string",
                    ));
                }
            };
            let value = body
                .get("value")
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        &surface_id,
                        "/updateDataModel/value",
                        "updateDataModel requires explicit 'value' (use null to delete)",
                    )
                })?
                .clone();
            Ok(A2uiInboundMessage::UpdateDataModel {
                surface_id,
                path,
                value,
                warnings,
            })
        }
        "deleteSurface" => {
            let body = root["deleteSurface"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/deleteSurface",
                    "deleteSurface must be an object",
                )
            })?;
            let surface_id = body
                .get("surfaceId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/deleteSurface/surfaceId",
                        "deleteSurface requires non-empty 'surfaceId'",
                    )
                })?
                .to_owned();
            check_allowed_fields(
                body,
                &["surfaceId"],
                mode,
                &surface_id,
                "/deleteSurface",
                &mut warnings,
            )?;
            Ok(A2uiInboundMessage::DeleteSurface {
                surface_id,
                warnings,
            })
        }
        "callRendererFunction" => {
            let body = root["callRendererFunction"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/callRendererFunction",
                    "callRendererFunction must be an object",
                )
            })?;
            let function_call_id = body
                .get("functionCallId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/callRendererFunction/functionCallId",
                        "callRendererFunction requires non-empty 'functionCallId'",
                    )
                })?
                .to_owned();
            let surface_id = match body.get("surfaceId") {
                None => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => {
                    return Err(A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "surfaceId must be a string",
                    ));
                }
            };
            check_allowed_fields(
                body,
                &["surfaceId", "functionCallId", "callFunction"],
                mode,
                surface_id.as_deref().unwrap_or(""),
                "/callRendererFunction",
                &mut warnings,
            )
            .map_err(|err| {
                A2uiError::function_response_error(
                    A2uiErrorCode::InvalidFunctionCall,
                    &function_call_id,
                    err.message(),
                )
            })?;
            let call_function = body
                .get("callFunction")
                .ok_or_else(|| {
                    A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "callRendererFunction requires 'callFunction'",
                    )
                })?
                .clone();
            Ok(A2uiInboundMessage::CallRendererFunction {
                surface_id,
                function_call_id,
                call_function,
                warnings,
            })
        }
        "agentFunctionResponse" => {
            let body = root["agentFunctionResponse"].as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    "",
                    "/agentFunctionResponse",
                    "agentFunctionResponse must be an object",
                )
            })?;
            let function_call_id = body
                .get("functionCallId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        "",
                        "/agentFunctionResponse/functionCallId",
                        "agentFunctionResponse requires non-empty 'functionCallId'",
                    )
                })?
                .to_owned();
            check_allowed_fields(
                body,
                &["functionCallId", "value", "error"],
                mode,
                "",
                "/agentFunctionResponse",
                &mut warnings,
            )
            .map_err(|err| {
                A2uiError::generic_call(
                    A2uiErrorCode::InvalidFunctionCall,
                    &function_call_id,
                    err.message(),
                )
            })?;
            let has_value = body.contains_key("value");
            let has_error = body.contains_key("error");
            if has_value == has_error {
                return Err(A2uiError::generic_call(
                    A2uiErrorCode::InvalidFunctionCall,
                    &function_call_id,
                    "agentFunctionResponse must contain exactly one of 'value' or 'error'",
                ));
            }
            let response = if has_value {
                A2uiFunctionResponsePayload::Value {
                    function_call_id,
                    value: body["value"].clone(),
                }
            } else {
                let err_obj = body["error"].as_object().ok_or_else(|| {
                    A2uiError::generic_call(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "agentFunctionResponse.error must be an object",
                    )
                })?;
                check_allowed_fields(
                    err_obj,
                    &["code", "message"],
                    mode,
                    "",
                    "/agentFunctionResponse/error",
                    &mut warnings,
                )
                .map_err(|err| {
                    A2uiError::generic_call(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        err.message(),
                    )
                })?;
                let code = err_obj
                    .get("code")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        A2uiError::generic_call(
                            A2uiErrorCode::InvalidFunctionCall,
                            &function_call_id,
                            "agentFunctionResponse.error requires string 'code'",
                        )
                    })?
                    .to_owned();
                let message = err_obj
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        A2uiError::generic_call(
                            A2uiErrorCode::InvalidFunctionCall,
                            &function_call_id,
                            "agentFunctionResponse.error requires string 'message'",
                        )
                    })?
                    .to_owned();
                A2uiFunctionResponsePayload::Error {
                    function_call_id,
                    code,
                    message,
                }
            };
            Ok(A2uiInboundMessage::AgentFunctionResponse { response, warnings })
        }
        _ => unreachable!(),
    }
}
