//! Local catalog registry and host capability ports.
//!
//! No network, filesystem, or external URL execution lives inside this crate;
//! all side effects pass through explicit host-provided trait implementations.

use std::collections::BTreeMap;
use std::fmt::Debug;

use tekes_ui_controls::ExternalValueConflict;
use tekes_ui_controls::TextEditBaseline;
use tekes_ui_controls::composition::{ComponentId, Content};

use crate::data_store::DataStore;
use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::ir::{
    CatalogId, DynamicOutboundEvent, InvocationPolicy, ResolvedAccessibility, SurfaceGeneration,
    SurfaceInstanceKey, ValidationOutcome,
};
use crate::protection::{DraftSyncState, RemoteTextOutcome};
use crate::value::{DynamicValue, EvalScope, MetadataValue};

/// Evaluated context passed to [`CatalogComponentAdapter::build`] and `update`.
#[derive(Clone, Debug)]
pub struct BuildContext<'a> {
    pub surface: &'a SurfaceInstanceKey,
    pub scope: &'a EvalScope,
    pub props: &'a BTreeMap<String, DynamicValue>,
    pub checks: &'a [ValidationOutcome],
    pub accessibility: &'a ResolvedAccessibility,
    pub opaque_metadata: &'a BTreeMap<String, MetadataValue>,
}

/// Outcome of attempting an in-place update on an existing mounted `Content`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Updated in place without changing the node's `mount_identity()`.
    Applied,
    /// Requires removing and rebuilding the node (for example, immutable shape change).
    NeedsRebuild,
    /// Deferred because the underlying editor rejected the external update (e.g. IME).
    DeferredExternalConflict(ExternalValueConflict),
}

/// Local native control adapter registered inside a [`LocalCatalog`].
pub trait CatalogComponentAdapter: Debug {
    fn component_type(&self) -> &str;

    fn allowed_parents(&self) -> Option<&[&str]> {
        None
    }

    fn allowed_children(&self) -> Option<&[&str]> {
        None
    }

    fn is_interactive(&self) -> bool {
        false
    }

    /// Return `true` for fixed-slot wrappers (e.g. `ScrollContent`, `PanelContent`)
    /// so the reconciler never calls `ContentHost::insert`/`remove`/`reorder` on them.
    fn is_fixed_slot(&self) -> bool {
        false
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError>;

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError>;

    /// Optional hook for editable text components to initialize [`DraftSyncState`].
    fn text_edit_baseline(&self, _content: &Content) -> Option<TextEditBaseline> {
        None
    }

    /// Optional hook returning `true` if this control currently holds an active IME preedit.
    fn is_composing(&self, _content: &Content) -> bool {
        false
    }

    /// Optional hook reading committed user input for two-way binding.
    /// Implementations must return `None` while composing marked text.
    fn read_committed_input(&self, _content: &Content) -> Option<DynamicValue> {
        None
    }

    /// Optional hook applying a controlled remote text patch via [`DraftSyncState`].
    fn apply_controlled_text(
        &self,
        _content: &mut Content,
        _draft: &mut DraftSyncState,
        _generation: SurfaceGeneration,
        _text: String,
    ) -> Option<RemoteTextOutcome> {
        None
    }

    /// Optional hook flushing a deferred remote patch once IME preedit settles.
    fn flush_controlled_text(
        &self,
        _content: &mut Content,
        _draft: &mut DraftSyncState,
        _generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        None
    }

    /// Optional hook flushing a deferred remote patch after IME composition was
    /// explicitly cancelled (e.g. Escape / CancelOperation) without local commit.
    fn flush_cancelled_composition(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        self.flush_controlled_text(content, draft, generation)
    }

    /// Optional hook syncing committed editor text into [`DraftSyncState`].
    fn sync_editor_to_draft(
        &self,
        _content: &Content,
        _draft: &mut DraftSyncState,
    ) -> Option<String> {
        None
    }
}

/// Evaluation context passed to a local function implementation.
#[derive(Clone, Debug)]
pub struct FunctionEvalContext<'a> {
    pub surface: Option<&'a SurfaceInstanceKey>,
    pub scope: &'a EvalScope,
    pub user_activated: bool,
    pub data: &'a DataStore,
}

/// Local function adapter registered inside a [`LocalCatalog`].
pub trait CatalogFunctionAdapter: Debug {
    fn name(&self) -> &str;
    fn policy(&self) -> InvocationPolicy;
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError>;

    /// Evaluate after authorization in the catalog that resolved this function.
    /// `remaining_depth` counts additional nested expression levels. An adapter
    /// evaluating further expressions must charge each descent and enforce the
    /// caller and activation policies of any functions it invokes.
    fn call_in_catalog(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
        _catalog: &LocalCatalog,
        _remaining_depth: usize,
    ) -> Result<DynamicValue, RuntimeError> {
        self.call(ctx, args)
    }
}

/// Versioned local catalog pairing normalized component and function adapters.
#[derive(Debug)]
pub struct LocalCatalog {
    id: CatalogId,
    version: String,
    components: BTreeMap<String, Box<dyn CatalogComponentAdapter>>,
    functions: BTreeMap<String, Box<dyn CatalogFunctionAdapter>>,
}

impl LocalCatalog {
    pub fn new(id: impl Into<CatalogId>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            components: BTreeMap::new(),
            functions: BTreeMap::new(),
        }
    }

    pub fn id(&self) -> &CatalogId {
        &self.id
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn register_component(&mut self, adapter: impl CatalogComponentAdapter + 'static) {
        self.components
            .insert(adapter.component_type().to_owned(), Box::new(adapter));
    }

    pub fn register_function(
        &mut self,
        adapter: impl CatalogFunctionAdapter + 'static,
    ) -> Result<(), RuntimeError> {
        adapter.policy().validate(adapter.name())?;
        self.functions
            .insert(adapter.name().to_owned(), Box::new(adapter));
        Ok(())
    }

    pub fn component(&self, component_type: &str) -> Option<&dyn CatalogComponentAdapter> {
        self.components.get(component_type).map(Box::as_ref)
    }

    pub fn function(&self, name: &str) -> Option<&dyn CatalogFunctionAdapter> {
        self.functions.get(name).map(Box::as_ref)
    }
}

/// Registry resolving catalogs strictly by explicit ID or surface default (no global fallback).
#[derive(Debug, Default)]
pub struct LocalCatalogRegistry {
    catalogs: BTreeMap<CatalogId, LocalCatalog>,
}

impl LocalCatalogRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_catalog(&mut self, catalog: LocalCatalog) -> Result<(), RuntimeError> {
        for (name, func) in &catalog.functions {
            func.policy().validate(name)?;
        }
        self.catalogs.insert(catalog.id().clone(), catalog);
        Ok(())
    }

    pub fn get(&self, id: &CatalogId) -> Option<&LocalCatalog> {
        self.catalogs.get(id)
    }

    /// Strict resolution order: explicit catalog ID -> surface default catalog ID -> error.
    /// Never falls back to any unrelated registered catalog.
    pub fn resolve<'a>(
        &'a self,
        explicit: Option<&CatalogId>,
        surface_default: Option<&CatalogId>,
    ) -> Result<&'a LocalCatalog, RuntimeError> {
        let id = explicit.or(surface_default).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::CatalogNotFound,
                "missing both explicit catalog ID and surface default catalog ID",
            )
        })?;
        self.catalogs.get(id).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::CatalogNotFound,
                format!("catalog '{id}' is not registered"),
            )
        })
    }
}

/// Host port receiving outbound runtime events (actions, RPC calls, responses, errors).
pub trait ActionSink: Debug {
    fn emit(&mut self, event: DynamicOutboundEvent);
}

/// In-memory sink useful for tests and offline embedding hosts.
#[derive(Clone, Debug, Default)]
pub struct RecordingSink {
    pub events: Vec<DynamicOutboundEvent>,
}

impl ActionSink for RecordingSink {
    fn emit(&mut self, event: DynamicOutboundEvent) {
        self.events.push(event);
    }
}

/// Host authorization policy governing external URL navigation requests.
pub trait UrlOpenerPolicy: Debug {
    fn authorize_and_open(&mut self, url: &str, user_activated: bool) -> Result<(), RuntimeError>;
}

/// Default fail-closed URL policy that rejects every navigation attempt.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyAllUrlPolicy;

impl UrlOpenerPolicy for DenyAllUrlPolicy {
    fn authorize_and_open(&mut self, _url: &str, user_activated: bool) -> Result<(), RuntimeError> {
        let kind = if user_activated {
            RuntimeErrorKind::HostPolicyRejected
        } else {
            RuntimeErrorKind::UserActivationRequired
        };
        Err(RuntimeError::new(
            kind,
            "external URL opening is denied by default host policy",
        ))
    }
}

/// Status of an asynchronous host-provided media asset lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaRequestStatus {
    Pending,
    Unavailable,
    Rejected { reason: String },
}

/// Host port supplying decoded media assets without letting UI controls perform I/O.
pub trait MediaAssetProvider: Debug {
    fn request_media(&mut self, surface: &SurfaceInstanceKey, url: &str) -> MediaRequestStatus;
}

/// Default no-I/O media provider returning `Unavailable`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopMediaProvider;

impl MediaAssetProvider for NoopMediaProvider {
    fn request_media(&mut self, _surface: &SurfaceInstanceKey, _url: &str) -> MediaRequestStatus {
        MediaRequestStatus::Unavailable
    }
}
