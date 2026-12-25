//! Structured, protocol-agnostic errors emitted by `tekes-ui-dynamic`.

use std::fmt;

/// Category of a runtime validation, isolation, quota, or execution failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeErrorKind {
    DuplicateSurface,
    UnknownSurface,
    StaleGeneration,
    CatalogNotFound,
    UnknownComponent,
    UnknownFunction,
    InvalidDataPath,
    DataMutationFailed,
    QuotaExceeded {
        resource: &'static str,
        limit: usize,
        actual: usize,
    },
    RecursionLimitExceeded {
        limit: usize,
    },
    PermissionDenied,
    UserActivationRequired,
    ScopeViolation,
    NestedInteractive,
    InvalidNodeSpec,
    CompositionViolation,
    ExpressionFailed,
    HostPolicyRejected,
}

/// Optional contextual identifiers attached to a [`RuntimeError`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeErrorContext {
    pub surface_id: Option<String>,
    pub node_key: Option<String>,
    pub path: Option<String>,
    pub call_id: Option<String>,
}

/// A contextual runtime error kept compact on the stack by boxing optional metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub kind: RuntimeErrorKind,
    pub message: String,
    pub context: Box<RuntimeErrorContext>,
}

impl RuntimeError {
    pub fn new(kind: RuntimeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            context: Box::default(),
        }
    }

    pub fn with_surface(mut self, surface_id: impl Into<String>) -> Self {
        self.context.surface_id = Some(surface_id.into());
        self
    }

    pub fn with_node(mut self, node_key: impl Into<String>) -> Self {
        self.context.node_key = Some(node_key.into());
        self
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.context.path = Some(path.into());
        self
    }

    pub fn with_call_id(mut self, call_id: impl Into<String>) -> Self {
        self.context.call_id = Some(call_id.into());
        self
    }

    pub fn surface_id(&self) -> Option<&str> {
        self.context.surface_id.as_deref()
    }

    pub fn node_key(&self) -> Option<&str> {
        self.context.node_key.as_deref()
    }

    pub fn path(&self) -> Option<&str> {
        self.context.path.as_deref()
    }

    pub fn call_id(&self) -> Option<&str> {
        self.context.call_id.as_deref()
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)?;
        if let Some(surface) = &self.context.surface_id {
            write!(f, " (surface={surface})")?;
        }
        if let Some(node) = &self.context.node_key {
            write!(f, " (node={node})")?;
        }
        if let Some(path) = &self.context.path {
            write!(f, " (path={path})")?;
        }
        if let Some(call_id) = &self.context.call_id {
            write!(f, " (call={call_id})")?;
        }
        Ok(())
    }
}

impl std::error::Error for RuntimeError {}
