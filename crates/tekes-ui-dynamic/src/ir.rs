//! Normalized, protocol-agnostic IR types and adapter traits.
//!
//! Protocol-specific syntax (such as wire directives, null-as-delete encodings,
//! extension envelopes, or caller policy strings) belongs in adapter crates.

use std::collections::BTreeMap;
use std::fmt::{self, Debug};

use tekes_ui_controls::composition::ContentLiveRegion;

use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::value::{DataOp, DynamicValue, MetadataValue};

/// Host session boundary isolating surface IDs, data models, and in-flight RPCs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub String);

impl From<&str> for SessionId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Monotonic generation assigned on every surface creation to fence reused surface IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceGeneration(pub u64);

/// Globally unique identity of one live surface lifecycle instance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceInstanceKey {
    pub session_id: SessionId,
    pub surface_id: String,
    pub generation: SurfaceGeneration,
}

/// Opaque catalog identifier (not a resolvable URI).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CatalogId(pub String);

impl From<&str> for CatalogId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Display for CatalogId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Adapter-supplied stable node identifier scoped to a surface.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey(pub String);

impl From<&str> for NodeKey {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Display for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Correlation identifier for an inbound or outbound function invocation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallId(pub String);

impl From<&str> for CallId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Display for CallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Normalized caller authorization domain for a registered function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallerScope {
    /// Executable only locally within the renderer/runtime.
    #[default]
    LocalOnly,
    /// Declared for remote execution; forbidden in local UI bindings or checks.
    RemoteOnly,
    /// Authorized for both local evaluation and remote invocation requests.
    LocalOrRemote,
}

/// Normalized execution policy enforced at registration and invocation time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InvocationPolicy {
    pub callers: CallerScope,
    pub activation_required: bool,
}

impl InvocationPolicy {
    pub const fn local_only() -> Self {
        Self {
            callers: CallerScope::LocalOnly,
            activation_required: false,
        }
    }

    pub const fn local_user_activated() -> Self {
        Self {
            callers: CallerScope::LocalOnly,
            activation_required: true,
        }
    }

    pub const fn local_or_remote() -> Self {
        Self {
            callers: CallerScope::LocalOrRemote,
            activation_required: false,
        }
    }

    pub const fn remote_only() -> Self {
        Self {
            callers: CallerScope::RemoteOnly,
            activation_required: false,
        }
    }

    /// Reject policies that allow remote callers to bypass user activation.
    pub fn validate(&self, function_name: &str) -> Result<(), RuntimeError> {
        if self.activation_required && self.callers != CallerScope::LocalOnly {
            return Err(RuntimeError::new(
                RuntimeErrorKind::PermissionDenied,
                format!(
                    "function '{function_name}' requires user activation and must be LocalOnly"
                ),
            ));
        }
        Ok(())
    }
}

/// Normalized expression AST evaluated against a surface data store and [`crate::EvalScope`].
#[derive(Clone, Debug, PartialEq)]
pub enum EvalExpr {
    Literal(DynamicValue),
    DataRef(String),
    CollectionIndex {
        offset: i64,
    },
    /// Add a numeric expression evaluated in the same collection item scope.
    CollectionIndexWithOffset {
        offset: Box<EvalExpr>,
    },
    FunctionCall {
        catalog_id: Option<CatalogId>,
        name: String,
        args: BTreeMap<String, EvalExpr>,
    },
}

/// Normalized accessibility overrides attached to a dynamic node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccessibilityOverride {
    pub live: Option<ContentLiveRegion>,
    pub label: Option<EvalExpr>,
    pub description: Option<EvalExpr>,
    pub hidden: Option<EvalExpr>,
}

/// Evaluated accessibility overrides delivered to local catalog adapters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedAccessibility {
    pub live: Option<ContentLiveRegion>,
    pub label: Option<String>,
    pub description: Option<String>,
    pub hidden: bool,
}

/// Normalized children declaration for a container node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildrenSpec {
    Static(Vec<NodeKey>),
    Template {
        template_node: NodeKey,
        data_path: String,
        /// Optional field name inside each array object providing a stable identity key.
        /// When `None`, reordering or non-append edits must never reuse old-index edit state.
        stable_key_field: Option<String>,
    },
}

/// Normalized validation check rule attached to a node.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckSpec {
    pub condition: EvalExpr,
    pub message: Option<String>,
}

/// Result of evaluating a node validation check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationOutcome {
    pub valid: bool,
    pub code: Option<String>,
    pub message: Option<String>,
}

impl ValidationOutcome {
    /// Reduce a scalar condition or a structured validation result to a boolean.
    pub fn condition_holds(value: &DynamicValue) -> bool {
        match value {
            DynamicValue::Bool(b) => *b,
            DynamicValue::Object(map) => map
                .get("valid")
                .and_then(DynamicValue::as_bool)
                .unwrap_or(false),
            DynamicValue::String(s) => s.eq_ignore_ascii_case("true"),
            DynamicValue::Number(n) => *n != 0.0 && !n.is_nan(),
            DynamicValue::Null | DynamicValue::Array(_) => false,
        }
    }

    /// A computed check may override its validator's default. A bound check
    /// instead carries the current data owner's message, with a rule fallback.
    pub fn from_condition(value: &DynamicValue, computed: bool, rule: Option<&str>) -> Self {
        if Self::condition_holds(value) {
            return Self::ok();
        }
        let field = |key: &str| match value {
            DynamicValue::Object(map) => map.get(key).and_then(DynamicValue::as_str),
            _ => None,
        };
        let message = if computed {
            rule.or(field("message"))
        } else {
            field("message").or(rule)
        };
        Self::invalid(field("code").map(str::to_owned), message.map(str::to_owned))
    }

    pub fn ok() -> Self {
        Self {
            valid: true,
            code: None,
            message: None,
        }
    }

    pub fn invalid(code: Option<String>, message: Option<String>) -> Self {
        Self {
            valid: false,
            code,
            message,
        }
    }
}

/// Normalized interaction action triggered by user activation.
#[derive(Clone, Debug, PartialEq)]
pub enum ActionSpec {
    EmitEvent {
        name: String,
        payload: BTreeMap<String, EvalExpr>,
    },
    InvokeFunction {
        catalog_id: Option<CatalogId>,
        name: String,
        args: BTreeMap<String, EvalExpr>,
    },
}

/// Normalized flat node specification received from any [`ProtocolAdapter`].
#[derive(Clone, Debug, PartialEq)]
pub struct DynamicNodeSpec {
    pub key: NodeKey,
    pub catalog_id: Option<CatalogId>,
    pub component_type: String,
    pub props: BTreeMap<String, EvalExpr>,
    pub single_child: Option<NodeKey>,
    pub children: Option<ChildrenSpec>,
    /// Optional absolute or relative path used for local-first two-way input binding.
    pub two_way_binding: Option<String>,
    pub action: Option<ActionSpec>,
    pub checks: Vec<CheckSpec>,
    pub accessibility: AccessibilityOverride,
    /// Opaque extension data preserved without imposing a protocol-specific envelope schema.
    pub opaque_metadata: BTreeMap<String, MetadataValue>,
}

impl DynamicNodeSpec {
    pub fn new(key: impl Into<NodeKey>, component_type: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            catalog_id: None,
            component_type: component_type.into(),
            props: BTreeMap::new(),
            single_child: None,
            children: None,
            two_way_binding: None,
            action: None,
            checks: Vec::new(),
            accessibility: AccessibilityOverride::default(),
            opaque_metadata: BTreeMap::new(),
        }
    }
}

/// Inbound protocol-agnostic mutation directed at the runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum DynamicSurfaceMutation {
    CreateSurface {
        surface_id: String,
        default_catalog: Option<CatalogId>,
        root_key: Option<NodeKey>,
        initial_data: Option<DynamicValue>,
        initial_nodes: Vec<DynamicNodeSpec>,
    },
    UpsertNodes {
        surface_id: String,
        nodes: Vec<DynamicNodeSpec>,
    },
    ApplyDataOps {
        surface_id: String,
        ops: Vec<DataOp>,
    },
    DeleteSurface {
        surface_id: String,
    },
    InvokeLocalFunction {
        surface_id: Option<String>,
        call_id: CallId,
        catalog_id: CatalogId,
        function_name: String,
        args: BTreeMap<String, DynamicValue>,
    },
    ResolveRemoteCall {
        call_id: CallId,
        outcome: Result<DynamicValue, RuntimeError>,
    },
}

/// Outbound protocol-agnostic event produced by the runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum DynamicOutboundEvent {
    UserAction {
        surface: SurfaceInstanceKey,
        source_node: NodeKey,
        catalog_id: CatalogId,
        action_name: String,
        context: BTreeMap<String, DynamicValue>,
    },
    RemoteFunctionCall {
        surface: SurfaceInstanceKey,
        call_id: CallId,
        catalog_id: CatalogId,
        function_name: String,
        args: BTreeMap<String, DynamicValue>,
    },
    LocalFunctionResponse {
        session_id: SessionId,
        surface: Option<SurfaceInstanceKey>,
        call_id: CallId,
        outcome: Result<DynamicValue, RuntimeError>,
    },
    RuntimeError {
        session_id: SessionId,
        surface: Option<SurfaceInstanceKey>,
        error: RuntimeError,
    },
}

/// Translation boundary between an external protocol wire format and the normalized runtime.
///
/// Future protocols are **not** assumed to adapt losslessly; adapters handle
/// unmappable features via negotiation, explicit rejection, or diagnostic mapping.
pub trait ProtocolAdapter: Debug {
    type Inbound;
    type Outbound;
    type CodecError: Debug;

    /// Optional expression depth ceiling for new surfaces and standalone calls.
    /// The host's quota always applies, including when this returns `None`.
    fn max_expr_depth(&self) -> Option<usize> {
        None
    }

    fn decode(
        &mut self,
        inbound: Self::Inbound,
    ) -> Result<DynamicSurfaceMutation, Self::CodecError>;
    fn encode(
        &mut self,
        outbound: DynamicOutboundEvent,
    ) -> Result<Self::Outbound, Self::CodecError>;
}
