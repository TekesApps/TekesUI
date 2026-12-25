//! Optional, protocol-agnostic dynamic content runtime over TekesUI [`ContentHost`](tekes_ui_controls::composition::ContentHost).
//!
//! Protocol-specific wire formats and directives (such as A2UI v1.0) belong in
//! separate adapter crates rather than this core runtime.

mod catalog;
mod data_store;
mod error;
mod ir;
mod protection;
mod quota;
mod runtime;
mod value;

pub use catalog::{
    ActionSink, BuildContext, CatalogComponentAdapter, CatalogFunctionAdapter, DenyAllUrlPolicy,
    FunctionEvalContext, LocalCatalog, LocalCatalogRegistry, MediaAssetProvider,
    MediaRequestStatus, NoopMediaProvider, RecordingSink, UpdateOutcome, UrlOpenerPolicy,
};
pub use data_store::DataStore;
pub use error::{RuntimeError, RuntimeErrorContext, RuntimeErrorKind};
pub use ir::{
    AccessibilityOverride, ActionSpec, CallId, CallerScope, CatalogId, CheckSpec, ChildrenSpec,
    DynamicNodeSpec, DynamicOutboundEvent, DynamicSurfaceMutation, EvalExpr, InvocationPolicy,
    NodeKey, ProtocolAdapter, ResolvedAccessibility, SessionId, SurfaceGeneration,
    SurfaceInstanceKey, ValidationOutcome,
};
pub use protection::{DraftSyncState, PendingExternalPatch, RemoteTextOutcome};
pub use quota::ResourceQuota;
pub use runtime::{AdapterApplyError, ApplyOutcome, DynamicRuntime};
pub use value::{AbsolutePath, DataOp, DataPath, DynamicValue, EvalScope, MetadataValue};
