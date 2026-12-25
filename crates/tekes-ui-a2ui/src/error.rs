//! Official A2UI v1.0 error codes and `renderer_to_agent.json` error envelope modeling.

use std::fmt;

use serde_json::{Map, Value, json};
use tekes_ui_dynamic::{RuntimeError, RuntimeErrorKind};

use crate::A2UI_PROTOCOL_VERSION;

/// All 14 official A2UI v1.0 error codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum A2uiErrorCode {
    ValidationFailed,
    UnallowedParent,
    UnallowedChild,
    IntegrityError,
    CatalogNotFound,
    CatalogError,
    ExpressionError,
    ExecutionError,
    InvalidFunctionCall,
    UnknownFunction,
    RecursionLimitExceeded,
    DataError,
    InvalidAction,
    InvalidReservedKey,
}

impl A2uiErrorCode {
    pub const ALL: [Self; 14] = [
        Self::ValidationFailed,
        Self::UnallowedParent,
        Self::UnallowedChild,
        Self::IntegrityError,
        Self::CatalogNotFound,
        Self::CatalogError,
        Self::ExpressionError,
        Self::ExecutionError,
        Self::InvalidFunctionCall,
        Self::UnknownFunction,
        Self::RecursionLimitExceeded,
        Self::DataError,
        Self::InvalidAction,
        Self::InvalidReservedKey,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ValidationFailed => "VALIDATION_FAILED",
            Self::UnallowedParent => "UNALLOWED_PARENT",
            Self::UnallowedChild => "UNALLOWED_CHILD",
            Self::IntegrityError => "INTEGRITY_ERROR",
            Self::CatalogNotFound => "CATALOG_NOT_FOUND",
            Self::CatalogError => "CATALOG_ERROR",
            Self::ExpressionError => "EXPRESSION_ERROR",
            Self::ExecutionError => "EXECUTION_ERROR",
            Self::InvalidFunctionCall => "INVALID_FUNCTION_CALL",
            Self::UnknownFunction => "UNKNOWN_FUNCTION",
            Self::RecursionLimitExceeded => "RECURSION_LIMIT_EXCEEDED",
            Self::DataError => "DATA_ERROR",
            Self::InvalidAction => "INVALID_ACTION",
            Self::InvalidReservedKey => "INVALID_RESERVED_KEY",
        }
    }

    pub const fn is_validation_code(self) -> bool {
        matches!(
            self,
            Self::ValidationFailed | Self::UnallowedParent | Self::UnallowedChild
        )
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "VALIDATION_FAILED" => Some(Self::ValidationFailed),
            "UNALLOWED_PARENT" => Some(Self::UnallowedParent),
            "UNALLOWED_CHILD" => Some(Self::UnallowedChild),
            "INTEGRITY_ERROR" => Some(Self::IntegrityError),
            "CATALOG_NOT_FOUND" => Some(Self::CatalogNotFound),
            "CATALOG_ERROR" => Some(Self::CatalogError),
            "EXPRESSION_ERROR" => Some(Self::ExpressionError),
            "EXECUTION_ERROR" => Some(Self::ExecutionError),
            "INVALID_FUNCTION_CALL" => Some(Self::InvalidFunctionCall),
            "UNKNOWN_FUNCTION" => Some(Self::UnknownFunction),
            "RECURSION_LIMIT_EXCEEDED" => Some(Self::RecursionLimitExceeded),
            "DATA_ERROR" => Some(Self::DataError),
            "INVALID_ACTION" => Some(Self::InvalidAction),
            "INVALID_RESERVED_KEY" => Some(Self::InvalidReservedKey),
            _ => None,
        }
    }
}

impl fmt::Display for A2uiErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Exclusive target for Generic Error (`surfaceId` XOR `functionCallId`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorTarget {
    Surface(String),
    FunctionCall(String),
}

/// Schema-faithful `error` payload matching the two-branch `oneOf` in `renderer_to_agent.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum A2uiErrorPayload {
    Validation {
        code: A2uiErrorCode,
        surface_id: String,
        path: String,
        message: String,
    },
    Generic {
        code: A2uiErrorCode,
        target: ErrorTarget,
        message: String,
    },
}

impl A2uiErrorPayload {
    pub fn code(&self) -> A2uiErrorCode {
        match self {
            Self::Validation { code, .. } | Self::Generic { code, .. } => *code,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Validation { message, .. } | Self::Generic { message, .. } => message.as_str(),
        }
    }

    pub fn to_error_object(&self) -> Value {
        let mut map = Map::new();
        match self {
            Self::Validation {
                code,
                surface_id,
                path,
                message,
            } => {
                map.insert("code".to_owned(), Value::String(code.as_str().to_owned()));
                map.insert("surfaceId".to_owned(), Value::String(surface_id.clone()));
                map.insert("path".to_owned(), Value::String(path.clone()));
                map.insert("message".to_owned(), Value::String(message.clone()));
            }
            Self::Generic {
                code,
                target,
                message,
            } => {
                map.insert("code".to_owned(), Value::String(code.as_str().to_owned()));
                map.insert("message".to_owned(), Value::String(message.clone()));
                match target {
                    ErrorTarget::Surface(surface_id) => {
                        map.insert("surfaceId".to_owned(), Value::String(surface_id.clone()));
                    }
                    ErrorTarget::FunctionCall(call_id) => {
                        map.insert("functionCallId".to_owned(), Value::String(call_id.clone()));
                    }
                }
            }
        }
        Value::Object(map)
    }

    pub fn to_outbound_json(&self) -> Value {
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "error": self.to_error_object(),
        })
    }
}

/// Structured protocol/validation/security error emitted by `tekes-ui-a2ui`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A2uiError {
    pub payload: A2uiErrorPayload,
    pub respond_as_function_response: bool,
}

impl A2uiError {
    pub fn validation(
        code: A2uiErrorCode,
        surface_id: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let effective_code = if code.is_validation_code() {
            code
        } else {
            A2uiErrorCode::ValidationFailed
        };
        let normalized_path = {
            let raw = path.into();
            if raw.is_empty() { "/".to_owned() } else { raw }
        };
        Self {
            payload: A2uiErrorPayload::Validation {
                code: effective_code,
                surface_id: surface_id.into(),
                path: normalized_path,
                message: message.into(),
            },
            respond_as_function_response: false,
        }
    }

    pub fn generic_surface(
        code: A2uiErrorCode,
        surface_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let surface_id = surface_id.into();
        if code.is_validation_code() {
            return Self::validation(code, surface_id, "/", message);
        }
        Self {
            payload: A2uiErrorPayload::Generic {
                code,
                target: ErrorTarget::Surface(surface_id),
                message: message.into(),
            },
            respond_as_function_response: false,
        }
    }

    pub fn generic_call(
        code: A2uiErrorCode,
        call_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let effective_code = if code.is_validation_code() {
            A2uiErrorCode::InvalidFunctionCall
        } else {
            code
        };
        Self {
            payload: A2uiErrorPayload::Generic {
                code: effective_code,
                target: ErrorTarget::FunctionCall(call_id.into()),
                message: message.into(),
            },
            respond_as_function_response: false,
        }
    }

    pub fn function_response_error(
        code: A2uiErrorCode,
        call_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let mut err = Self::generic_call(code, call_id, message);
        err.respond_as_function_response = true;
        err
    }

    pub fn code(&self) -> A2uiErrorCode {
        self.payload.code()
    }

    pub fn message(&self) -> &str {
        self.payload.message()
    }

    pub fn to_outbound_json(&self) -> Value {
        if self.respond_as_function_response
            && let A2uiErrorPayload::Generic {
                code,
                target: ErrorTarget::FunctionCall(call_id),
                message,
            } = &self.payload
        {
            return json!({
                "version": A2UI_PROTOCOL_VERSION,
                "rendererFunctionResponse": {
                    "functionCallId": call_id,
                    "error": {
                        "code": code.as_str(),
                        "message": message,
                    }
                }
            });
        }
        self.payload.to_outbound_json()
    }

    pub fn from_runtime_error(err: &RuntimeError, fallback_surface: &str) -> Self {
        let surface_id = err.surface_id().unwrap_or(fallback_surface).to_owned();
        let path = err.path().unwrap_or("/").to_owned();
        match err.kind {
            RuntimeErrorKind::DuplicateSurface | RuntimeErrorKind::UnknownSurface => {
                Self::generic_surface(A2uiErrorCode::IntegrityError, surface_id, &err.message)
            }
            RuntimeErrorKind::StaleGeneration => {
                Self::generic_surface(A2uiErrorCode::IntegrityError, surface_id, &err.message)
            }
            RuntimeErrorKind::CatalogNotFound => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::InvalidFunctionCall, call_id, &err.message)
                } else {
                    Self::generic_surface(A2uiErrorCode::CatalogNotFound, surface_id, &err.message)
                }
            }
            RuntimeErrorKind::UnknownComponent => Self::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                path,
                &err.message,
            ),
            RuntimeErrorKind::UnknownFunction => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::UnknownFunction, call_id, &err.message)
                } else {
                    Self::generic_surface(A2uiErrorCode::UnknownFunction, surface_id, &err.message)
                }
            }
            RuntimeErrorKind::InvalidDataPath | RuntimeErrorKind::DataMutationFailed => {
                Self::generic_surface(A2uiErrorCode::DataError, surface_id, &err.message)
            }
            RuntimeErrorKind::RecursionLimitExceeded { .. } => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::RecursionLimitExceeded, call_id, &err.message)
                } else {
                    Self::generic_surface(
                        A2uiErrorCode::RecursionLimitExceeded,
                        surface_id,
                        &err.message,
                    )
                }
            }
            RuntimeErrorKind::QuotaExceeded { .. } => {
                Self::generic_surface(A2uiErrorCode::IntegrityError, surface_id, &err.message)
            }
            RuntimeErrorKind::PermissionDenied | RuntimeErrorKind::UserActivationRequired => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::InvalidFunctionCall, call_id, &err.message)
                } else {
                    Self::generic_surface(A2uiErrorCode::ExpressionError, surface_id, &err.message)
                }
            }
            RuntimeErrorKind::ScopeViolation => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::ExecutionError, call_id, &err.message)
                } else {
                    Self::generic_surface(A2uiErrorCode::ExpressionError, surface_id, &err.message)
                }
            }
            RuntimeErrorKind::NestedInteractive
            | RuntimeErrorKind::InvalidNodeSpec
            | RuntimeErrorKind::CompositionViolation => Self::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                path,
                &err.message,
            ),
            RuntimeErrorKind::ExpressionFailed | RuntimeErrorKind::HostPolicyRejected => {
                if let Some(call_id) = err.call_id() {
                    Self::generic_call(A2uiErrorCode::ExpressionError, call_id, &err.message)
                } else {
                    Self::generic_surface(A2uiErrorCode::ExpressionError, surface_id, &err.message)
                }
            }
        }
    }
}

impl fmt::Display for A2uiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for A2uiError {}
