//! Protocol-agnostic dynamic surface runtime and incremental `ContentHost` reconciler.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tekes_ui_controls::composition::{
    ComponentId, Content, ContentActionKind, ContentActionRecord, ContentEvent, ContentHost,
    ContentResponse, ContentWheelEvent, StackContent,
};
use tekes_ui_controls::{ButtonTextRenderer, ControlKey, TextEditCommand};
use tekes_ui_scene::{Rect, Scene};
use tekes_ui_tokens::Palette;

use crate::catalog::{
    ActionSink, BuildContext, FunctionEvalContext, LocalCatalogRegistry, RecordingSink,
    UpdateOutcome,
};
use crate::data_store::DataStore;
use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::ir::{
    ActionSpec, CallId, CallerScope, CatalogId, ChildrenSpec, DynamicNodeSpec,
    DynamicOutboundEvent, DynamicSurfaceMutation, EvalExpr, NodeKey, ProtocolAdapter,
    ResolvedAccessibility, SessionId, SurfaceGeneration, SurfaceInstanceKey, ValidationOutcome,
};
use crate::protection::{DraftSyncState, RemoteTextOutcome};
use crate::quota::ResourceQuota;
use crate::value::{AbsolutePath, DataOp, DataPath, DynamicValue, EvalScope, MetadataValue};

/// Outcome of applying a normalized mutation to [`DynamicRuntime`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    NoOp,
    StaleDropped,
}

/// Error returned by [`DynamicRuntime::apply_with_adapter`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterApplyError<E> {
    Decode(E),
    Encode(E),
    Runtime(RuntimeError),
}

impl<E: fmt::Debug> fmt::Display for AdapterApplyError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode(err) => write!(f, "adapter decode failed: {err:?}"),
            Self::Encode(err) => write!(f, "adapter encode failed: {err:?}"),
            Self::Runtime(err) => write!(f, "{err}"),
        }
    }
}

impl<E: fmt::Debug> std::error::Error for AdapterApplyError<E> {}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum InstancePath {
    Static(NodeKey),
    KeyedRow {
        parent: Box<InstancePath>,
        stable_key: String,
        node_key: NodeKey,
    },
    KeylessRow {
        parent: Box<InstancePath>,
        epoch: u64,
        index: usize,
        node_key: NodeKey,
    },
    TemplateDescendant {
        row: Box<InstancePath>,
        node_key: NodeKey,
    },
}

impl InstancePath {
    fn enclosing_template_row(&self) -> Option<&InstancePath> {
        match self {
            Self::Static(_) => None,
            Self::KeyedRow { .. } | Self::KeylessRow { .. } => Some(self),
            Self::TemplateDescendant { row, .. } => Some(row.as_ref()),
        }
    }

    fn child_static_path(&self, child_key: &NodeKey) -> Self {
        match self.enclosing_template_row() {
            Some(row) => Self::TemplateDescendant {
                row: Box::new(row.clone()),
                node_key: child_key.clone(),
            },
            None => Self::Static(child_key.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ExprSlot {
    Prop(String),
    Check(usize),
    AccessibilityLabel,
    AccessibilityDescription,
    AccessibilityHidden,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct RpcSiteKey {
    instance_path: InstancePath,
    slot: ExprSlot,
    call_ordinal: usize,
}

/// Deterministic, totally ordered representation of [`DynamicValue`] for RPC signatures.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CanonicalValue {
    Null,
    Bool(bool),
    Number(u64),
    String(String),
    Array(Vec<CanonicalValue>),
    Object(Vec<(String, CanonicalValue)>),
}

impl CanonicalValue {
    fn from_dynamic(value: &DynamicValue) -> Self {
        match value {
            DynamicValue::Null => Self::Null,
            DynamicValue::Bool(b) => Self::Bool(*b),
            DynamicValue::Number(n) => {
                let normalized = if *n == 0.0 {
                    0.0_f64.to_bits()
                } else if n.is_nan() {
                    f64::NAN.to_bits()
                } else {
                    n.to_bits()
                };
                Self::Number(normalized)
            }
            DynamicValue::String(s) => Self::String(s.clone()),
            DynamicValue::Array(items) => {
                Self::Array(items.iter().map(Self::from_dynamic).collect())
            }
            DynamicValue::Object(map) => Self::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Self::from_dynamic(v)))
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CanonicalRpcSignature {
    catalog_id: CatalogId,
    function_name: String,
    args: Vec<(String, CanonicalValue)>,
}

impl CanonicalRpcSignature {
    fn new(
        catalog_id: &CatalogId,
        function_name: &str,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Self {
        let mut canonical_args: Vec<(String, CanonicalValue)> = args
            .iter()
            .map(|(k, v)| (k.clone(), CanonicalValue::from_dynamic(v)))
            .collect();
        canonical_args.sort_by(|a, b| match a.0.cmp(&b.0) {
            Ordering::Equal => a.1.cmp(&b.1),
            other => other,
        });
        Self {
            catalog_id: catalog_id.clone(),
            function_name: function_name.to_owned(),
            args: canonical_args,
        }
    }
}

#[derive(Clone, Debug)]
enum ReactiveRpcStatus {
    InFlight { call_id: CallId },
    Resolved(Result<DynamicValue, RuntimeError>),
}

#[derive(Clone, Debug)]
struct ReactiveRpcEntry {
    signature: CanonicalRpcSignature,
    #[allow(dead_code)]
    dependencies: BTreeSet<AbsolutePath>,
    status: ReactiveRpcStatus,
}

#[derive(Clone, Debug, PartialEq)]
struct SavedRenderInput {
    scope: EvalScope,
    props: BTreeMap<String, DynamicValue>,
    checks: Vec<ValidationOutcome>,
    accessibility: ResolvedAccessibility,
    opaque_metadata: BTreeMap<String, MetadataValue>,
}

#[derive(Clone, Debug)]
struct TemplateState {
    epoch: u64,
    row_epochs: Vec<u64>,
    data_path: AbsolutePath,
    stable_key_field: Option<String>,
    last_items: Vec<DynamicValue>,
}

impl TemplateState {
    // Writes below a row (including local edits) cannot shift its index. A row
    // replacement or deletion invalidates the suffix, even with duplicate values.
    fn retained_prefix(
        &self,
        path: &AbsolutePath,
        items: &[DynamicValue],
        changes: &[AbsolutePath],
    ) -> usize {
        if self.stable_key_field.is_some() || self.data_path != *path {
            return 0;
        }
        let mut keep = self.last_items.len().min(items.len());
        let base = path.segments().len();
        for change in changes.iter().filter(|p| p.affects(path)) {
            let segments = change.segments();
            if segments.len() <= base {
                if items.len() <= self.last_items.len() || !items.starts_with(&self.last_items) {
                    return 0;
                }
            } else if segments.len() == base + 1 {
                keep = keep.min(segments[base].parse().unwrap_or(0));
            }
        }
        keep
    }
}

#[derive(Clone, Debug)]
struct MountedNode {
    component_id: ComponentId,
    node_key: NodeKey,
    catalog_id: CatalogId,
    component_type: String,
    is_fixed_slot: bool,
    children_ids: Vec<ComponentId>,
    binding_path: Option<AbsolutePath>,
    action: Option<ActionSpec>,
    template_state: Option<TemplateState>,
    last_render: SavedRenderInput,
    last_synced_value: Option<DynamicValue>,
}

#[derive(Clone, Debug)]
struct InFlightRpc {
    surface: SurfaceInstanceKey,
    site: Option<RpcSiteKey>,
}

#[derive(Debug)]
struct SurfaceState {
    quota: ResourceQuota,
    instance: SurfaceInstanceKey,
    default_catalog: Option<CatalogId>,
    root_key: NodeKey,
    data: DataStore,
    specs: BTreeMap<NodeKey, DynamicNodeSpec>,
    wrapper_id: ComponentId,
    host: ContentHost,
    root_instance: Option<InstancePath>,
    mounted: BTreeMap<InstancePath, MountedNode>,
    by_component_id: BTreeMap<ComponentId, InstancePath>,
    drafts: BTreeMap<ComponentId, DraftSyncState>,
    next_rpc_seq: u64,
    subscriptions: BTreeSet<AbsolutePath>,
    in_flight_rpcs: BTreeMap<CallId, InFlightRpc>,
    reactive_rpcs: BTreeMap<RpcSiteKey, ReactiveRpcEntry>,
}

#[derive(Debug, Default)]
struct SessionState {
    surfaces: BTreeMap<String, SurfaceState>,
}

#[derive(Debug)]
struct PlannedNode {
    refresh_adapter: bool,
    instance_path: InstancePath,
    node_key: NodeKey,
    catalog_id: CatalogId,
    component_type: String,
    scope: EvalScope,
    props: BTreeMap<String, DynamicValue>,
    checks: Vec<ValidationOutcome>,
    accessibility: ResolvedAccessibility,
    opaque_metadata: BTreeMap<String, MetadataValue>,
    binding_path: Option<AbsolutePath>,
    action: Option<ActionSpec>,
    children: Vec<PlannedNode>,
    template_state: Option<TemplateState>,
    is_fixed_slot: bool,
}

impl PlannedNode {
    fn render_input(&self) -> SavedRenderInput {
        SavedRenderInput {
            scope: self.scope.clone(),
            props: self.props.clone(),
            checks: self.checks.clone(),
            accessibility: self.accessibility.clone(),
            opaque_metadata: self.opaque_metadata.clone(),
        }
    }
}

struct PlanContext<'a> {
    registry: &'a LocalCatalogRegistry,
    quota: &'a ResourceQuota,
    instance: &'a SurfaceInstanceKey,
    default_catalog: Option<&'a CatalogId>,
    specs: &'a BTreeMap<NodeKey, DynamicNodeSpec>,
    data: &'a DataStore,
    changed_paths: &'a [AbsolutePath],
    old_mounted: &'a BTreeMap<InstancePath, MountedNode>,
    old_reactive_rpcs: &'a BTreeMap<RpcSiteKey, ReactiveRpcEntry>,
    imperative_in_flight_count: usize,
    staged_next_rpc_seq: u64,
    node_count: usize,
    seen_paths: BTreeSet<InstancePath>,
    active_ancestors: BTreeSet<NodeKey>,
    subscriptions: BTreeSet<AbsolutePath>,
    staged_reactive_rpcs: BTreeMap<RpcSiteKey, ReactiveRpcEntry>,
    retained_reactive_call_ids: BTreeSet<CallId>,
    new_reactive_rpcs: Vec<(RpcSiteKey, CallId, DynamicOutboundEvent)>,
    new_imperative_rpcs: Vec<(CallId, DynamicOutboundEvent)>,
}

impl<'a> PlanContext<'a> {
    fn alloc_rpc_id(&mut self) -> Result<CallId, RuntimeError> {
        let seq = self.staged_next_rpc_seq;
        self.staged_next_rpc_seq = self.staged_next_rpc_seq.checked_add(1).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::QuotaExceeded {
                    resource: "rpc_call_id",
                    limit: usize::MAX,
                    actual: usize::MAX,
                },
                "surface RPC sequence counter exhausted",
            )
            .with_surface(&self.instance.surface_id)
        })?;
        Ok(CallId(format!(
            "{}:{}:{seq}",
            self.instance.surface_id, self.instance.generation.0
        )))
    }

    fn current_in_flight_total(&self) -> usize {
        self.imperative_in_flight_count
            .saturating_add(self.retained_reactive_call_ids.len())
            .saturating_add(self.new_reactive_rpcs.len())
            .saturating_add(self.new_imperative_rpcs.len())
    }
}

struct PlannedRpcCommit {
    next_rpc_seq: u64,
    subscriptions: BTreeSet<AbsolutePath>,
    staged_reactive_rpcs: BTreeMap<RpcSiteKey, ReactiveRpcEntry>,
    retained_reactive_call_ids: BTreeSet<CallId>,
    new_reactive_rpcs: Vec<(RpcSiteKey, CallId, DynamicOutboundEvent)>,
}

impl PlannedRpcCommit {
    fn from_ctx(ctx: PlanContext<'_>) -> Self {
        Self {
            next_rpc_seq: ctx.staged_next_rpc_seq,
            subscriptions: ctx.subscriptions,
            staged_reactive_rpcs: ctx.staged_reactive_rpcs,
            retained_reactive_call_ids: ctx.retained_reactive_call_ids,
            new_reactive_rpcs: ctx.new_reactive_rpcs,
        }
    }

    fn commit(self, state: &mut SurfaceState) -> Vec<DynamicOutboundEvent> {
        state.in_flight_rpcs.retain(|call_id, entry| {
            entry.site.is_none() || self.retained_reactive_call_ids.contains(call_id)
        });
        let mut events = Vec::with_capacity(self.new_reactive_rpcs.len());
        for (site_key, call_id, event) in self.new_reactive_rpcs {
            state.in_flight_rpcs.insert(
                call_id,
                InFlightRpc {
                    surface: state.instance.clone(),
                    site: Some(site_key),
                },
            );
            events.push(event);
        }
        state.subscriptions = self.subscriptions;
        state.reactive_rpcs = self.staged_reactive_rpcs;
        state.next_rpc_seq = self.next_rpc_seq;
        events
    }
}

struct StagedSubtree {
    content: Content,
    mounted: BTreeMap<InstancePath, MountedNode>,
    by_component_id: BTreeMap<ComponentId, InstancePath>,
    drafts: BTreeMap<ComponentId, DraftSyncState>,
}

struct InPlaceUndo {
    component_id: ComponentId,
    catalog_id: CatalogId,
    component_type: String,
    prev_render: SavedRenderInput,
}

struct RetainedUpdate {
    instance_path: InstancePath,
    component_id: ComponentId,
    catalog_id: CatalogId,
    component_type: String,
    children_ids: Vec<ComponentId>,
    binding_path: Option<AbsolutePath>,
    action: Option<ActionSpec>,
    template_state: Option<TemplateState>,
    new_render: SavedRenderInput,
}

enum ChildPlanOp {
    Keep {
        ops: KeepNodeOps,
    },
    Replace {
        old_id: ComponentId,
        old_path: InstancePath,
        staged: StagedSubtree,
    },
    Insert {
        staged: StagedSubtree,
    },
}

struct KeepNodeOps {
    update: RetainedUpdate,
    old_order: Vec<ComponentId>,
    desired_ids: Vec<ComponentId>,
    mutate_children: bool,
    child_ops: Vec<ChildPlanOp>,
    obsolete_children: Vec<(ComponentId, InstancePath)>,
}

enum NodePrepareOutcome {
    Keep(Box<KeepNodeOps>),
    NeedsRebuild,
}

enum RootPreparePlan {
    Keep(Box<KeepNodeOps>),
    Replace {
        old_root: Option<(ComponentId, InstancePath)>,
        staged: Box<StagedSubtree>,
    },
}

enum HostUndoOp {
    RemoveInserted {
        id: ComponentId,
    },
    ReinsertRemoved {
        parent: ComponentId,
        content: Box<Content>,
    },
}

/// Optional, protocol-agnostic dynamic content runtime hosting surfaces over [`ContentHost`].
#[derive(Debug)]
pub struct DynamicRuntime {
    registry: LocalCatalogRegistry,
    quota: ResourceQuota,
    sessions: BTreeMap<SessionId, SessionState>,
    next_generation: u64,
    next_component_id: u64,
}

impl DynamicRuntime {
    pub fn new(registry: LocalCatalogRegistry, quota: ResourceQuota) -> Self {
        Self {
            registry,
            quota,
            sessions: BTreeMap::new(),
            next_generation: 1,
            next_component_id: 1,
        }
    }

    pub fn quota(&self) -> ResourceQuota {
        self.quota
    }

    pub fn registry(&self) -> &LocalCatalogRegistry {
        &self.registry
    }

    pub fn surface_instance(
        &self,
        session_id: &SessionId,
        surface_id: &str,
    ) -> Option<&SurfaceInstanceKey> {
        self.sessions
            .get(session_id)
            .and_then(|s| s.surfaces.get(surface_id))
            .map(|st| &st.instance)
    }

    pub fn surface_data(&self, session_id: &SessionId, surface_id: &str) -> Option<&DataStore> {
        self.sessions
            .get(session_id)
            .and_then(|s| s.surfaces.get(surface_id))
            .map(|st| &st.data)
    }

    pub fn surface_host(&self, session_id: &SessionId, surface_id: &str) -> Option<&ContentHost> {
        self.sessions
            .get(session_id)
            .and_then(|s| s.surfaces.get(surface_id))
            .map(|st| &st.host)
    }

    pub fn surface_host_mut(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
    ) -> Option<&mut ContentHost> {
        self.sessions
            .get_mut(session_id)
            .and_then(|s| s.surfaces.get_mut(surface_id))
            .map(|st| &mut st.host)
    }

    /// Look up the live `ComponentId` for a static (non-template) node key.
    pub fn node_component_id(
        &self,
        session_id: &SessionId,
        surface_id: &str,
        key: &NodeKey,
    ) -> Option<ComponentId> {
        let state = self.sessions.get(session_id)?.surfaces.get(surface_id)?;
        state
            .mounted
            .get(&InstancePath::Static(key.clone()))
            .map(|m| m.component_id)
    }

    pub fn draft_state(
        &self,
        session_id: &SessionId,
        surface_id: &str,
        component_id: ComponentId,
    ) -> Option<&DraftSyncState> {
        self.sessions
            .get(session_id)?
            .surfaces
            .get(surface_id)?
            .drafts
            .get(&component_id)
    }

    pub fn in_flight_rpc_count(&self, session_id: &SessionId, surface_id: &str) -> usize {
        self.sessions
            .get(session_id)
            .and_then(|s| s.surfaces.get(surface_id))
            .map_or(0, |st| st.in_flight_rpcs.len())
    }

    /// Decode an inbound wire message via `adapter`, execute it, and encode emitted events.
    pub fn apply_with_adapter<A: ProtocolAdapter>(
        &mut self,
        session_id: &SessionId,
        adapter: &mut A,
        inbound: A::Inbound,
    ) -> Result<Vec<A::Outbound>, AdapterApplyError<A::CodecError>> {
        let mutation = adapter.decode(inbound).map_err(AdapterApplyError::Decode)?;
        let mut sink = RecordingSink::default();
        let limit = adapter
            .max_expr_depth()
            .unwrap_or(self.quota.max_expr_depth);
        self.apply_mutation_with_expr_limit(session_id, mutation, limit, &mut sink)
            .map_err(AdapterApplyError::Runtime)?;
        let mut encoded = Vec::with_capacity(sink.events.len());
        for event in sink.events {
            encoded.push(adapter.encode(event).map_err(AdapterApplyError::Encode)?);
        }
        Ok(encoded)
    }

    /// Apply one normalized mutation atomically within `session_id`.
    ///
    /// Manually decoded mutations carry no adapter limit. For new surfaces and
    /// standalone calls this entry point uses the host quota alone. To preserve
    /// an adapter ceiling, use [`Self::apply_with_adapter`] or pass it explicitly
    /// to [`Self::apply_mutation_with_expr_limit`].
    pub fn apply_mutation(
        &mut self,
        session_id: &SessionId,
        mutation: DynamicSurfaceMutation,
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        self.apply_mutation_with_expr_limit(session_id, mutation, self.quota.max_expr_depth, sink)
    }

    /// Cap a new surface's lifetime expression budget or a standalone host call's
    /// remaining depth. Existing surfaces keep the limit chosen at creation for
    /// later data, input and receipt processing. The runtime ceiling always applies.
    pub fn apply_mutation_with_expr_limit(
        &mut self,
        session_id: &SessionId,
        mutation: DynamicSurfaceMutation,
        max_expr_depth: usize,
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        let max_expr_depth = max_expr_depth.min(self.quota.max_expr_depth);
        match mutation {
            DynamicSurfaceMutation::CreateSurface {
                surface_id,
                default_catalog,
                root_key,
                initial_data,
                initial_nodes,
            } => self.create_surface(
                session_id,
                surface_id,
                default_catalog,
                root_key,
                initial_data,
                initial_nodes,
                max_expr_depth,
                sink,
            ),
            DynamicSurfaceMutation::UpsertNodes { surface_id, nodes } => {
                self.upsert_nodes(session_id, &surface_id, nodes, sink)
            }
            DynamicSurfaceMutation::ApplyDataOps { surface_id, ops } => {
                self.apply_data_ops(session_id, &surface_id, &ops, sink)
            }
            DynamicSurfaceMutation::DeleteSurface { surface_id } => {
                Ok(self.delete_surface(session_id, &surface_id))
            }
            DynamicSurfaceMutation::InvokeLocalFunction {
                surface_id,
                call_id,
                catalog_id,
                function_name,
                args,
            } => {
                self.invoke_local_function(
                    session_id,
                    surface_id.as_deref(),
                    call_id,
                    catalog_id,
                    function_name,
                    args,
                    max_expr_depth,
                    sink,
                );
                Ok(ApplyOutcome::Applied)
            }
            DynamicSurfaceMutation::ResolveRemoteCall { call_id, outcome } => {
                self.resolve_remote_call(session_id, &call_id, outcome, sink)
            }
        }
    }

    /// Snapshot mounted interactive nodes currently in an active IME composition.
    ///
    /// Only inspects nodes with a draft journal or two-way binding via immutable
    /// [`ContentHost::get`], avoiding full-tree traversal of static layout nodes.
    /// Call before borrowing `surface_host_mut(...)` so [`Self::sync_after_host_event`]
    /// can safely distinguish aborted compositions from committed edits.
    pub fn capture_composing_snapshot(
        &self,
        session_id: &SessionId,
        surface_id: &str,
    ) -> BTreeSet<ComponentId> {
        let mut was_composing = BTreeSet::new();
        let Some(state) = self
            .sessions
            .get(session_id)
            .and_then(|s| s.surfaces.get(surface_id))
        else {
            return was_composing;
        };
        for mounted in state.mounted.values() {
            if mounted.binding_path.is_none() && !state.drafts.contains_key(&mounted.component_id) {
                continue;
            }
            let Ok(catalog) = self
                .registry
                .resolve(Some(&mounted.catalog_id), state.default_catalog.as_ref())
            else {
                continue;
            };
            let Some(adapter) = catalog.component(&mounted.component_type) else {
                continue;
            };
            if let Some(node) = state.host.get(mounted.component_id)
                && adapter.is_composing(node)
            {
                was_composing.insert(mounted.component_id);
            }
        }
        was_composing
    }

    /// Synchronize local edits, IME draft flushes, reactive re-evaluation, and drained actions
    /// after a host borrowed [`ContentHost`] directly (for example via `AppHost`).
    ///
    /// Takes a strictly read-only fast path when no action was drained, no deferred patch
    /// needs flushing, no aborted composition needs baseline resync, and no bound control
    /// changed value — avoiding any `ContentHost::get_mut` call or AX/geometry invalidation.
    pub fn sync_after_host_event(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        was_composing: &BTreeSet<ComponentId>,
        flush_cancelled_composition: bool,
        extra_actions: Vec<ContentActionRecord>,
        sink: &mut dyn ActionSink,
    ) -> Result<(), RuntimeError> {
        let state = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.surfaces.get_mut(surface_id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownSurface,
                    format!("unknown surface '{surface_id}'"),
                )
                .with_surface(surface_id)
            })?;

        let mut drained = state.host.drain_action_records();
        drained.extend(extra_actions);

        Self::sync_post_event_inner(
            &self.registry,
            state,
            was_composing,
            flush_cancelled_composition,
            drained,
            &mut self.next_component_id,
            sink,
        )?;
        Ok(())
    }

    fn sync_post_event_inner(
        registry: &LocalCatalogRegistry,
        state: &mut SurfaceState,
        was_composing: &BTreeSet<ComponentId>,
        is_cancel_composition_event: bool,
        drained: Vec<ContentActionRecord>,
        next_id: &mut u64,
        sink: &mut dyn ActionSink,
    ) -> Result<(), RuntimeError> {
        // Strict read-only fast path: inspect only bound/draft nodes immutably.
        // Avoids cloning state/drafts and never calls state.host.get_mut on no-op visits,
        // preserving ContentHost geometry lease, input lease, and AX publication stamp.
        let mut candidates: Vec<(InstancePath, ComponentId)> = Vec::new();
        let mut any_needs_flush = false;
        let mut any_needs_cancel_resync = false;
        let mut any_local_edit = false;
        let mut missing_error: Option<RuntimeError> = None;

        for (inst_path, mounted) in &state.mounted {
            let cid = mounted.component_id;
            let draft = state.drafts.get(&cid);
            if mounted.binding_path.is_none() && draft.is_none() {
                continue;
            }
            let catalog =
                match registry.resolve(Some(&mounted.catalog_id), state.default_catalog.as_ref()) {
                    Ok(c) => c,
                    Err(e) => {
                        missing_error = Some(
                            e.with_surface(&state.instance.surface_id)
                                .with_node(&mounted.node_key.0),
                        );
                        break;
                    }
                };
            let Some(adapter) = catalog.component(&mounted.component_type) else {
                missing_error = Some(
                    RuntimeError::new(
                        RuntimeErrorKind::UnknownComponent,
                        format!(
                            "component '{}' is not registered in catalog '{}'",
                            mounted.component_type, mounted.catalog_id
                        ),
                    )
                    .with_surface(&state.instance.surface_id)
                    .with_node(&mounted.node_key.0),
                );
                break;
            };
            let Some(node) = state.host.get(cid) else {
                continue;
            };
            if adapter.is_composing(node) {
                continue;
            }
            candidates.push((inst_path.clone(), cid));
            if let Some(d) = draft {
                if d.pending_external().is_some() {
                    any_needs_flush = true;
                } else if was_composing.contains(&cid) && is_cancel_composition_event {
                    any_needs_cancel_resync = true;
                }
                if mounted.binding_path.is_some()
                    && let Some(DynamicValue::String(s)) = adapter.read_committed_input(node)
                    && s != d.journal().current().payload
                {
                    any_local_edit = true;
                }
            } else if mounted.binding_path.is_some()
                && let Some(val) = adapter.read_committed_input(node)
                && Some(&val) != mounted.last_synced_value.as_ref()
            {
                any_local_edit = true;
            }
        }

        if let Some(err) = missing_error {
            sink.emit(DynamicOutboundEvent::RuntimeError {
                session_id: state.instance.session_id.clone(),
                surface: Some(state.instance.clone()),
                error: err.clone(),
            });
            return Err(err);
        }

        if drained.is_empty() && !any_needs_flush && !any_needs_cancel_resync && !any_local_edit {
            return Ok(());
        }

        let mut staged_data = state.data.clone();
        let mut staged_drafts = state.drafts.clone();
        let mut changed_paths = Vec::new();
        let mut local_edited_cids = BTreeSet::new();
        let mut updated_synced_values: Vec<(InstancePath, ComponentId, DynamicValue)> = Vec::new();

        for (inst_path, cid) in candidates {
            let Some(mounted) = state.mounted.get(&inst_path) else {
                continue;
            };
            let catalog = registry
                .resolve(Some(&mounted.catalog_id), state.default_catalog.as_ref())
                .map_err(|e| {
                    e.with_surface(&state.instance.surface_id)
                        .with_node(&mounted.node_key.0)
                })?;
            let adapter = catalog.component(&mounted.component_type).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownComponent,
                    format!(
                        "component '{}' is not registered in catalog '{}'",
                        mounted.component_type, mounted.catalog_id
                    ),
                )
                .with_surface(&state.instance.surface_id)
                .with_node(&mounted.node_key.0)
            })?;

            let mut flush_outcome = None;
            let has_pending_patch = staged_drafts
                .get(&cid)
                .is_some_and(|d| d.pending_external().is_some());
            let is_still_composing = state.host.get(cid).is_none_or(|n| adapter.is_composing(n));

            if !is_still_composing {
                if has_pending_patch {
                    // Only call host.get_mut when there is actually a deferred remote patch to flush.
                    if let Some(node) = state.host.get_mut(cid)
                        && let Some(draft) = staged_drafts.get_mut(&cid)
                    {
                        if was_composing.contains(&cid) && is_cancel_composition_event {
                            flush_outcome = adapter.flush_cancelled_composition(
                                node,
                                draft,
                                state.instance.generation,
                            );
                        } else {
                            flush_outcome = adapter.flush_controlled_text(
                                node,
                                draft,
                                state.instance.generation,
                            );
                        }
                    }
                } else if was_composing.contains(&cid)
                    && is_cancel_composition_event
                    && let Some(node) = state.host.get(cid)
                    && let Some(draft) = staged_drafts.get_mut(&cid)
                    && let Some(baseline) = adapter.text_edit_baseline(node)
                    && let Some(DynamicValue::String(text)) = adapter.read_committed_input(node)
                {
                    // Immutable baseline resync avoids mutating ContentHost tree generation.
                    draft.resync_baseline_if_unchanged(&text, baseline);
                }
            }

            if let Some(binding_path) = &mounted.binding_path
                && !is_still_composing
                && let Some(node) = state.host.get(cid)
            {
                let (synced, is_draft) = if let Some(draft) = staged_drafts.get_mut(&cid) {
                    let from_draft = adapter
                        .sync_editor_to_draft(node, draft)
                        .map(DynamicValue::String);
                    let val = if from_draft.is_none()
                        && flush_outcome == Some(RemoteTextOutcome::PreservedLocalDraft)
                    {
                        adapter.read_committed_input(node)
                    } else {
                        from_draft
                    };
                    (val, true)
                } else {
                    (adapter.read_committed_input(node), false)
                };
                if let Some(value) = synced {
                    let actually_changed = if is_draft {
                        staged_data.get(binding_path) != Some(&value)
                    } else {
                        // Non-draft bound controls only write back when the user actually
                        // changed the control value away from its last synced snapshot.
                        Some(&value) != mounted.last_synced_value.as_ref()
                            && staged_data.get(binding_path) != Some(&value)
                    };
                    if actually_changed {
                        match staged_data.set_local_input(binding_path, value.clone(), &state.quota)
                        {
                            Ok(paths) => {
                                if !is_draft {
                                    updated_synced_values.push((inst_path.clone(), cid, value));
                                }
                                local_edited_cids.insert(cid);
                                changed_paths.extend(paths);
                            }
                            Err(err) => {
                                let err = err
                                    .with_surface(&state.instance.surface_id)
                                    .with_node(&mounted.node_key.0);
                                sink.emit(DynamicOutboundEvent::RuntimeError {
                                    session_id: state.instance.session_id.clone(),
                                    surface: Some(state.instance.clone()),
                                    error: err.clone(),
                                });
                                return Err(err);
                            }
                        }
                    } else if !is_draft && Some(&value) != mounted.last_synced_value.as_ref() {
                        updated_synced_values.push((inst_path.clone(), cid, value));
                    }
                }
            }
        }

        let mut new_reactive_events = Vec::new();
        if !changed_paths.is_empty() {
            if state.specs.contains_key(&state.root_key) {
                let (plan, rpc_commit) = match plan_surface(
                    registry,
                    state,
                    &state.specs,
                    &staged_data,
                    &changed_paths,
                    &state.reactive_rpcs,
                ) {
                    Ok(res) => res,
                    Err(err) => {
                        sink.emit(DynamicOutboundEvent::RuntimeError {
                            session_id: state.instance.session_id.clone(),
                            surface: Some(state.instance.clone()),
                            error: err.clone(),
                        });
                        return Err(err);
                    }
                };
                if let Err(err) = reconcile_root_atomic(
                    registry,
                    state,
                    &staged_data,
                    &plan,
                    next_id,
                    &mut staged_drafts,
                    &local_edited_cids,
                ) {
                    sink.emit(DynamicOutboundEvent::RuntimeError {
                        session_id: state.instance.session_id.clone(),
                        surface: Some(state.instance.clone()),
                        error: err.clone(),
                    });
                    return Err(err);
                }
                state.data = staged_data;
                state.drafts = staged_drafts;
                for (inst_path, cid, value) in updated_synced_values {
                    if let Some(m) = state.mounted.get_mut(&inst_path)
                        && m.component_id == cid
                    {
                        m.last_synced_value = Some(value);
                    }
                }
                new_reactive_events = rpc_commit.commit(state);
            } else {
                state.data = staged_data;
                state.drafts = staged_drafts;
                for (inst_path, cid, value) in updated_synced_values {
                    if let Some(m) = state.mounted.get_mut(&inst_path)
                        && m.component_id == cid
                    {
                        m.last_synced_value = Some(value);
                    }
                }
            }
        } else {
            // Persist refreshed baselines / cleared pending patches even when data did not change.
            state.drafts = staged_drafts;
            for (inst_path, cid, value) in updated_synced_values {
                if let Some(m) = state.mounted.get_mut(&inst_path)
                    && m.component_id == cid
                {
                    m.last_synced_value = Some(value);
                }
            }
        }

        let action_events = match prepare_drained_actions(registry, state, &drained) {
            Ok(events) => events,
            Err(err) => {
                for rpc in new_reactive_events {
                    sink.emit(rpc);
                }
                sink.emit(DynamicOutboundEvent::RuntimeError {
                    session_id: state.instance.session_id.clone(),
                    surface: Some(state.instance.clone()),
                    error: err.clone(),
                });
                return Err(err);
            }
        };

        for rpc in new_reactive_events {
            sink.emit(rpc);
        }
        for event in action_events {
            sink.emit(event);
        }
        Ok(())
    }

    pub fn dispatch_event(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        event: &ContentEvent,
        sink: &mut dyn ActionSink,
    ) -> Result<ContentResponse, RuntimeError> {
        let is_cancel_composition_event = matches!(
            event,
            ContentEvent::Key {
                key: ControlKey::Escape,
                down: true,
            } | ContentEvent::TextCommand(TextEditCommand::CancelOperation)
        ) || matches!(
            event,
            ContentEvent::Preedit {
                text,
                replacement: None,
                ..
            } if text.is_empty()
        );

        let state = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.surfaces.get_mut(surface_id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownSurface,
                    format!("unknown surface '{surface_id}'"),
                )
                .with_surface(surface_id)
            })?;

        let mounted_snapshot: Vec<MountedNode> = state.mounted.values().cloned().collect();
        let mut was_composing = BTreeSet::new();
        for mounted in &mounted_snapshot {
            let catalog = match self
                .registry
                .resolve(Some(&mounted.catalog_id), state.default_catalog.as_ref())
            {
                Ok(c) => c,
                Err(err) => {
                    let err = err
                        .with_surface(&state.instance.surface_id)
                        .with_node(&mounted.node_key.0);
                    sink.emit(DynamicOutboundEvent::RuntimeError {
                        session_id: state.instance.session_id.clone(),
                        surface: Some(state.instance.clone()),
                        error: err.clone(),
                    });
                    return Err(err);
                }
            };
            let Some(adapter) = catalog.component(&mounted.component_type) else {
                let err = RuntimeError::new(
                    RuntimeErrorKind::UnknownComponent,
                    format!(
                        "component '{}' is not registered in catalog '{}'",
                        mounted.component_type, mounted.catalog_id
                    ),
                )
                .with_surface(&state.instance.surface_id)
                .with_node(&mounted.node_key.0);
                sink.emit(DynamicOutboundEvent::RuntimeError {
                    session_id: state.instance.session_id.clone(),
                    surface: Some(state.instance.clone()),
                    error: err.clone(),
                });
                return Err(err);
            };
            if let Some(node) = state.host.get(mounted.component_id)
                && adapter.is_composing(node)
            {
                was_composing.insert(mounted.component_id);
            }
        }

        let response = state.host.event(event);
        let drained = state.host.drain_action_records();

        Self::sync_post_event_inner(
            &self.registry,
            state,
            &was_composing,
            is_cancel_composition_event,
            drained,
            &mut self.next_component_id,
            sink,
        )?;
        Ok(response)
    }

    pub fn dispatch_wheel_event(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        wheel: &ContentWheelEvent,
        _sink: &mut dyn ActionSink,
    ) -> Result<ContentResponse, RuntimeError> {
        let state = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.surfaces.get_mut(surface_id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownSurface,
                    format!("unknown surface '{surface_id}'"),
                )
                .with_surface(surface_id)
            })?;
        Ok(state.host.wheel_event(wheel))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_surface(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), RuntimeError> {
        let state = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.surfaces.get_mut(surface_id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownSurface,
                    format!("unknown surface '{surface_id}'"),
                )
                .with_surface(surface_id)
            })?;
        state
            .host
            .render(scene, text, frame, clip, palette)
            .map_err(|err| {
                RuntimeError::new(
                    RuntimeErrorKind::CompositionViolation,
                    format!("ContentHost render failed: {err}"),
                )
                .with_surface(surface_id)
            })
    }

    fn alloc_generation(&mut self) -> Result<SurfaceGeneration, RuntimeError> {
        let value = self.next_generation;
        self.next_generation = self.next_generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::QuotaExceeded {
                    resource: "surface_generation",
                    limit: usize::MAX,
                    actual: usize::MAX,
                },
                "surface generation counter exhausted",
            )
        })?;
        Ok(SurfaceGeneration(value))
    }

    fn alloc_component_id(&mut self) -> Result<ComponentId, RuntimeError> {
        let value = self.next_component_id;
        self.next_component_id = self.next_component_id.checked_add(1).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::QuotaExceeded {
                    resource: "component_id",
                    limit: usize::MAX,
                    actual: usize::MAX,
                },
                "component ID counter exhausted",
            )
        })?;
        Ok(ComponentId(value))
    }

    #[allow(clippy::too_many_arguments)]
    fn create_surface(
        &mut self,
        session_id: &SessionId,
        surface_id: String,
        default_catalog: Option<CatalogId>,
        root_key: Option<NodeKey>,
        initial_data: Option<DynamicValue>,
        initial_nodes: Vec<DynamicNodeSpec>,
        max_expr_depth: usize,
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        let session = self.sessions.get(session_id);
        if session.is_some_and(|s| s.surfaces.contains_key(&surface_id)) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::DuplicateSurface,
                format!("surface '{surface_id}' is already active in session '{session_id}'"),
            )
            .with_surface(surface_id));
        }
        let active = session.map_or(0, |s| s.surfaces.len());
        if active >= self.quota.max_surfaces_per_session {
            return Err(RuntimeError::new(
                RuntimeErrorKind::QuotaExceeded {
                    resource: "surfaces_per_session",
                    limit: self.quota.max_surfaces_per_session,
                    actual: active.saturating_add(1),
                },
                format!("session '{session_id}' exceeded max surfaces"),
            )
            .with_surface(surface_id));
        }
        if let Some(cat_id) = &default_catalog
            && self.registry.get(cat_id).is_none()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::CatalogNotFound,
                format!("default catalog '{cat_id}' is not registered"),
            )
            .with_surface(surface_id));
        }
        let data = match initial_data {
            Some(value) => DataStore::from_root(value, &self.quota)?,
            None => DataStore::new(),
        };
        if initial_nodes.len() > self.quota.max_nodes_per_surface {
            return Err(RuntimeError::new(
                RuntimeErrorKind::QuotaExceeded {
                    resource: "nodes_per_surface",
                    limit: self.quota.max_nodes_per_surface,
                    actual: initial_nodes.len(),
                },
                "initial node list exceeds max_nodes_per_surface",
            )
            .with_surface(surface_id));
        }
        let mut specs = BTreeMap::new();
        for node in initial_nodes {
            specs.insert(node.key.clone(), node);
        }
        let root_key = root_key.unwrap_or_else(|| NodeKey::from("root"));
        let generation = self.alloc_generation()?;
        let wrapper_id = self.alloc_component_id()?;
        let instance = SurfaceInstanceKey {
            session_id: session_id.clone(),
            surface_id: surface_id.clone(),
            generation,
        };
        let quota = ResourceQuota {
            max_expr_depth,
            ..self.quota
        };
        let empty_mounted = BTreeMap::new();
        let empty_reactive = BTreeMap::new();
        let (planned_root, rpc_commit) = if specs.contains_key(&root_key) {
            let mut plan_ctx = PlanContext {
                registry: &self.registry,
                quota: &quota,
                instance: &instance,
                default_catalog: default_catalog.as_ref(),
                specs: &specs,
                data: &data,
                changed_paths: &[],
                old_mounted: &empty_mounted,
                old_reactive_rpcs: &empty_reactive,
                imperative_in_flight_count: 0,
                staged_next_rpc_seq: 1,
                node_count: 0,
                seen_paths: BTreeSet::new(),
                active_ancestors: BTreeSet::new(),
                subscriptions: BTreeSet::new(),
                staged_reactive_rpcs: BTreeMap::new(),
                retained_reactive_call_ids: BTreeSet::new(),
                new_reactive_rpcs: Vec::new(),
                new_imperative_rpcs: Vec::new(),
            };
            let plan = plan_node(
                &mut plan_ctx,
                &root_key,
                InstancePath::Static(root_key.clone()),
                EvalScope::Root,
                None,
                false,
                0,
            )?;
            (Some(plan), Some(PlannedRpcCommit::from_ctx(plan_ctx)))
        } else {
            (None, None)
        };

        let wrapper = Content::new(wrapper_id, StackContent::vertical(0.0, Vec::new()));
        let host = ContentHost::with_actions(wrapper).map_err(|err| {
            RuntimeError::new(
                RuntimeErrorKind::CompositionViolation,
                format!("failed to create ContentHost: {err}"),
            )
            .with_surface(&surface_id)
        })?;

        let mut next_id = self.next_component_id;
        let mut state = SurfaceState {
            quota,
            instance,
            default_catalog,
            root_key,
            data,
            specs,
            wrapper_id,
            host,
            root_instance: None,
            mounted: BTreeMap::new(),
            by_component_id: BTreeMap::new(),
            drafts: BTreeMap::new(),
            next_rpc_seq: 1,
            subscriptions: BTreeSet::new(),
            in_flight_rpcs: BTreeMap::new(),
            reactive_rpcs: BTreeMap::new(),
        };
        if let Some(plan) = planned_root {
            let staged = build_content_tree_staged(
                &self.registry,
                &state.instance,
                state.default_catalog.as_ref(),
                &state.data,
                &plan,
                &mut next_id,
            )?;
            state
                .host
                .insert(state.wrapper_id, staged.content)
                .map_err(|err| {
                    RuntimeError::new(
                        RuntimeErrorKind::CompositionViolation,
                        format!("failed to mount root node: {err}"),
                    )
                    .with_surface(&surface_id)
                })?;
            state.mounted = staged.mounted;
            state.by_component_id = staged.by_component_id;
            state.drafts = staged.drafts;
            state.root_instance = Some(plan.instance_path);
        }
        let emitted_rpcs = rpc_commit.map_or_else(Vec::new, |commit| commit.commit(&mut state));
        self.next_component_id = next_id;
        self.sessions
            .entry(session_id.clone())
            .or_default()
            .surfaces
            .insert(surface_id, state);
        for rpc in emitted_rpcs {
            sink.emit(rpc);
        }
        Ok(ApplyOutcome::Applied)
    }

    fn upsert_nodes(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        nodes: Vec<DynamicNodeSpec>,
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        let mut emitted_rpcs = Vec::new();
        {
            let mut next_id = self.next_component_id;
            let state = self
                .sessions
                .get_mut(session_id)
                .and_then(|s| s.surfaces.get_mut(surface_id))
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::UnknownSurface,
                        format!("unknown surface '{surface_id}'"),
                    )
                    .with_surface(surface_id)
                })?;
            let mut staged_specs = state.specs.clone();
            for node in nodes {
                staged_specs.insert(node.key.clone(), node);
            }
            if staged_specs.len() > self.quota.max_nodes_per_surface {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::QuotaExceeded {
                        resource: "nodes_per_surface",
                        limit: self.quota.max_nodes_per_surface,
                        actual: staged_specs.len(),
                    },
                    "surface node map exceeds max_nodes_per_surface",
                )
                .with_surface(surface_id));
            }
            if staged_specs.contains_key(&state.root_key) {
                let (plan, rpc_commit) = plan_surface(
                    &self.registry,
                    state,
                    &staged_specs,
                    &state.data,
                    &[],
                    &state.reactive_rpcs,
                )?;
                let mut staged_drafts = state.drafts.clone();
                let staged_data = state.data.clone();
                let skip = BTreeSet::new();
                reconcile_root_atomic(
                    &self.registry,
                    state,
                    &staged_data,
                    &plan,
                    &mut next_id,
                    &mut staged_drafts,
                    &skip,
                )?;
                state.specs = staged_specs;
                state.drafts = staged_drafts;
                emitted_rpcs = rpc_commit.commit(state);
            } else {
                state.specs = staged_specs;
            }
            self.next_component_id = next_id;
        }
        for rpc in emitted_rpcs {
            sink.emit(rpc);
        }
        Ok(ApplyOutcome::Applied)
    }

    fn apply_data_ops(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        ops: &[DataOp],
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        let mut emitted_rpcs = Vec::new();
        {
            let mut next_id = self.next_component_id;
            let state = self
                .sessions
                .get_mut(session_id)
                .and_then(|s| s.surfaces.get_mut(surface_id))
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::UnknownSurface,
                        format!("unknown surface '{surface_id}'"),
                    )
                    .with_surface(surface_id)
                })?;

            let mut staged_data = state.data.clone();
            let changed_paths = staged_data.apply_ops(ops, &self.quota)?;

            // A deletion can also shift a later array index whose pointer is
            // disjoint from the deleted element. Compare the subscribed value
            // in that case instead of silently retaining stale content.
            let notify = state.subscriptions.iter().any(|path| {
                changed_paths.iter().any(|change| change.affects(path))
                    || state.data.get(path) != staged_data.get(path)
            });
            if notify && state.specs.contains_key(&state.root_key) {
                let (plan, rpc_commit) = plan_surface(
                    &self.registry,
                    state,
                    &state.specs,
                    &staged_data,
                    &changed_paths,
                    &state.reactive_rpcs,
                )?;
                let mut staged_drafts = state.drafts.clone();
                let skip = BTreeSet::new();
                reconcile_root_atomic(
                    &self.registry,
                    state,
                    &staged_data,
                    &plan,
                    &mut next_id,
                    &mut staged_drafts,
                    &skip,
                )?;
                state.data = staged_data;
                state.drafts = staged_drafts;
                emitted_rpcs = rpc_commit.commit(state);
            } else {
                state.data = staged_data;
            }
            self.next_component_id = next_id;
        }
        for rpc in emitted_rpcs {
            sink.emit(rpc);
        }
        Ok(ApplyOutcome::Applied)
    }

    fn delete_surface(&mut self, session_id: &SessionId, surface_id: &str) -> ApplyOutcome {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return ApplyOutcome::NoOp;
        };
        if session.surfaces.remove(surface_id).is_some() {
            ApplyOutcome::Applied
        } else {
            ApplyOutcome::NoOp
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_local_function(
        &self,
        session_id: &SessionId,
        surface_id: Option<&str>,
        call_id: CallId,
        catalog_id: CatalogId,
        function_name: String,
        args: BTreeMap<String, DynamicValue>,
        max_expr_depth: usize,
        sink: &mut dyn ActionSink,
    ) {
        let (surface_key, empty_data, data_ref) = match surface_id {
            Some(sid) => match self
                .sessions
                .get(session_id)
                .and_then(|s| s.surfaces.get(sid))
            {
                Some(state) => (Some(state.instance.clone()), None, Some(&state.data)),
                None => {
                    sink.emit(DynamicOutboundEvent::LocalFunctionResponse {
                        session_id: session_id.clone(),
                        surface: None,
                        call_id: call_id.clone(),
                        outcome: Err(RuntimeError::new(
                            RuntimeErrorKind::UnknownSurface,
                            format!("surface '{sid}' is not active"),
                        )
                        .with_surface(sid)
                        .with_call_id(call_id.0)),
                    });
                    return;
                }
            },
            None => (None, Some(DataStore::new()), None),
        };
        let data = data_ref.unwrap_or_else(|| empty_data.as_ref().expect("empty root context"));
        let outcome = (|| {
            let catalog = self.registry.resolve(Some(&catalog_id), None)?;
            let func = catalog.function(&function_name).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::UnknownFunction,
                    format!("function '{function_name}' is not registered in '{catalog_id}'"),
                )
                .with_call_id(call_id.0.clone())
            })?;
            let policy = func.policy();
            if policy.activation_required {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::UserActivationRequired,
                    format!("function '{function_name}' requires active user gesture"),
                )
                .with_call_id(call_id.0.clone()));
            }
            if policy.callers == CallerScope::LocalOnly {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::PermissionDenied,
                    format!(
                        "function '{function_name}' is LocalOnly and cannot be invoked remotely"
                    ),
                )
                .with_call_id(call_id.0.clone()));
            }
            let ctx = FunctionEvalContext {
                surface: surface_key.as_ref(),
                scope: &EvalScope::Root,
                user_activated: false,
                data,
            };
            func.call_in_catalog(&ctx, &args, catalog, max_expr_depth)
        })();
        sink.emit(DynamicOutboundEvent::LocalFunctionResponse {
            session_id: session_id.clone(),
            surface: surface_key,
            call_id,
            outcome,
        });
    }

    fn resolve_remote_call(
        &mut self,
        session_id: &SessionId,
        call_id: &CallId,
        outcome: Result<DynamicValue, RuntimeError>,
        sink: &mut dyn ActionSink,
    ) -> Result<ApplyOutcome, RuntimeError> {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return Ok(ApplyOutcome::StaleDropped);
        };
        let found = session.surfaces.iter().find_map(|(sid, st)| {
            st.in_flight_rpcs
                .get(call_id)
                .map(|entry| (sid.clone(), entry.clone()))
        });
        let Some((surface_id, entry)) = found else {
            return Ok(ApplyOutcome::StaleDropped);
        };
        let mut next_id = self.next_component_id;
        let state = session
            .surfaces
            .get_mut(&surface_id)
            .expect("surface just found");
        if entry.surface != state.instance {
            state.in_flight_rpcs.remove(call_id);
            return Ok(ApplyOutcome::StaleDropped);
        }

        let Some(site_key) = entry.site else {
            // Imperative action RPC: consume receipt and report errors without touching reactive cache.
            state.in_flight_rpcs.remove(call_id);
            if let Err(err) = outcome {
                sink.emit(DynamicOutboundEvent::RuntimeError {
                    session_id: session_id.clone(),
                    surface: Some(state.instance.clone()),
                    error: err.with_call_id(call_id.0.clone()),
                });
            }
            return Ok(ApplyOutcome::Applied);
        };

        let is_active_site_call =
            state
                .reactive_rpcs
                .get(&site_key)
                .is_some_and(|reactive| match &reactive.status {
                    ReactiveRpcStatus::InFlight { call_id: active_id } => active_id == call_id,
                    ReactiveRpcStatus::Resolved(_) => false,
                });
        if !is_active_site_call {
            state.in_flight_rpcs.remove(call_id);
            return Ok(ApplyOutcome::StaleDropped);
        }

        let mut staged_reactive_override = state.reactive_rpcs.clone();
        if let Some(reactive_entry) = staged_reactive_override.get_mut(&site_key) {
            reactive_entry.status = ReactiveRpcStatus::Resolved(outcome.clone());
        }

        let mut emitted_rpcs = Vec::new();
        if state.specs.contains_key(&state.root_key) {
            let (plan, rpc_commit) = plan_surface(
                &self.registry,
                state,
                &state.specs,
                &state.data,
                &[],
                &staged_reactive_override,
            )?;
            let mut staged_drafts = state.drafts.clone();
            let staged_data = state.data.clone();
            let skip = BTreeSet::new();
            reconcile_root_atomic(
                &self.registry,
                state,
                &staged_data,
                &plan,
                &mut next_id,
                &mut staged_drafts,
                &skip,
            )?;
            state.in_flight_rpcs.remove(call_id);
            state.drafts = staged_drafts;
            emitted_rpcs = rpc_commit.commit(state);
        } else {
            state.in_flight_rpcs.remove(call_id);
            state.reactive_rpcs = staged_reactive_override;
        }
        self.next_component_id = next_id;

        if let Err(err) = outcome {
            sink.emit(DynamicOutboundEvent::RuntimeError {
                session_id: session_id.clone(),
                surface: Some(state.instance.clone()),
                error: err.with_call_id(call_id.0.clone()),
            });
        }
        for rpc in emitted_rpcs {
            sink.emit(rpc);
        }
        Ok(ApplyOutcome::Applied)
    }
}

fn plan_surface(
    registry: &LocalCatalogRegistry,
    state: &SurfaceState,
    specs: &BTreeMap<NodeKey, DynamicNodeSpec>,
    data: &DataStore,
    changed_paths: &[AbsolutePath],
    reactive_rpcs: &BTreeMap<RpcSiteKey, ReactiveRpcEntry>,
) -> Result<(PlannedNode, PlannedRpcCommit), RuntimeError> {
    let imperative_in_flight_count = state
        .in_flight_rpcs
        .values()
        .filter(|entry| entry.site.is_none())
        .count();
    let mut plan_ctx = PlanContext {
        registry,
        quota: &state.quota,
        instance: &state.instance,
        default_catalog: state.default_catalog.as_ref(),
        specs,
        data,
        changed_paths,
        old_mounted: &state.mounted,
        old_reactive_rpcs: reactive_rpcs,
        imperative_in_flight_count,
        staged_next_rpc_seq: state.next_rpc_seq,
        node_count: 0,
        seen_paths: BTreeSet::new(),
        active_ancestors: BTreeSet::new(),
        subscriptions: BTreeSet::new(),
        staged_reactive_rpcs: BTreeMap::new(),
        retained_reactive_call_ids: BTreeSet::new(),
        new_reactive_rpcs: Vec::new(),
        new_imperative_rpcs: Vec::new(),
    };
    let plan = plan_node(
        &mut plan_ctx,
        &state.root_key,
        InstancePath::Static(state.root_key.clone()),
        EvalScope::Root,
        None,
        false,
        0,
    )?;
    Ok((plan, PlannedRpcCommit::from_ctx(plan_ctx)))
}

fn plan_node(
    ctx: &mut PlanContext<'_>,
    key: &NodeKey,
    instance_path: InstancePath,
    scope: EvalScope,
    parent_type: Option<&str>,
    interactive_ancestor: bool,
    depth: usize,
) -> Result<PlannedNode, RuntimeError> {
    if depth > ctx.quota.max_tree_depth {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded {
                limit: ctx.quota.max_tree_depth,
            },
            format!("component tree depth exceeded {}", ctx.quota.max_tree_depth),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }
    if !ctx.active_ancestors.insert(key.clone()) {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!("cyclic node reference '{key}' in surface tree"),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }
    let result = plan_node_inner(
        ctx,
        key,
        instance_path,
        scope,
        parent_type,
        interactive_ancestor,
        depth,
    );
    ctx.active_ancestors.remove(key);
    result
}

fn plan_node_inner(
    ctx: &mut PlanContext<'_>,
    key: &NodeKey,
    instance_path: InstancePath,
    scope: EvalScope,
    parent_type: Option<&str>,
    interactive_ancestor: bool,
    depth: usize,
) -> Result<PlannedNode, RuntimeError> {
    if !ctx.seen_paths.insert(instance_path.clone()) {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!("duplicate or cyclic node instance '{key}' in surface tree"),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }
    ctx.node_count = ctx.node_count.saturating_add(1);
    if ctx.node_count > ctx.quota.max_nodes_per_surface {
        return Err(RuntimeError::new(
            RuntimeErrorKind::QuotaExceeded {
                resource: "nodes_per_surface",
                limit: ctx.quota.max_nodes_per_surface,
                actual: ctx.node_count,
            },
            "expanded node count exceeds max_nodes_per_surface",
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }

    let spec = ctx.specs.get(key).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!("missing node spec '{key}'"),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0)
    })?;

    let catalog = ctx
        .registry
        .resolve(spec.catalog_id.as_ref(), ctx.default_catalog)
        .map_err(|e| e.with_surface(&ctx.instance.surface_id).with_node(&key.0))?;
    let catalog_id = catalog.id().clone();
    let adapter = catalog.component(&spec.component_type).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::UnknownComponent,
            format!(
                "component '{}' is not registered in catalog '{catalog_id}'",
                spec.component_type
            ),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0)
    })?;

    if let Some(allowed_parents) = adapter.allowed_parents()
        && let Some(parent) = parent_type
        && !allowed_parents.contains(&parent)
    {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!(
                "component '{}' is not allowed under parent '{parent}'",
                spec.component_type
            ),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }

    let is_interactive = adapter.is_interactive();
    if interactive_ancestor && is_interactive {
        return Err(RuntimeError::new(
            RuntimeErrorKind::NestedInteractive,
            format!(
                "interactive component '{}' cannot be nested inside another interactive owner",
                spec.component_type
            ),
        )
        .with_surface(&ctx.instance.surface_id)
        .with_node(&key.0));
    }

    let next_interactive_ancestor = interactive_ancestor || is_interactive;
    let allowed_children = adapter.allowed_children();
    let is_fixed_slot = adapter.is_fixed_slot();
    let component_type = spec.component_type.clone();

    let mut props = BTreeMap::new();
    for (prop_name, expr) in &spec.props {
        let slot = ExprSlot::Prop(prop_name.clone());
        let mut ordinal = 0usize;
        let mut deps = BTreeSet::new();
        let value = eval_expr(
            ctx,
            expr,
            &scope,
            &catalog_id,
            false,
            0,
            Some((&instance_path, &slot, &mut ordinal)),
            &mut deps,
        )?;
        props.insert(prop_name.clone(), value);
    }

    let mut checks = Vec::with_capacity(spec.checks.len());
    for (check_idx, check) in spec.checks.iter().enumerate() {
        let slot = ExprSlot::Check(check_idx);
        let mut ordinal = 0usize;
        let mut deps = BTreeSet::new();
        let val = eval_expr(
            ctx,
            &check.condition,
            &scope,
            &catalog_id,
            false,
            0,
            Some((&instance_path, &slot, &mut ordinal)),
            &mut deps,
        )?;
        checks.push(ValidationOutcome::from_condition(
            &val,
            matches!(check.condition, EvalExpr::FunctionCall { .. }),
            check.message.as_deref(),
        ));
    }

    let label = match &spec.accessibility.label {
        Some(expr) => {
            let slot = ExprSlot::AccessibilityLabel;
            let mut ordinal = 0usize;
            let mut deps = BTreeSet::new();
            eval_expr(
                ctx,
                expr,
                &scope,
                &catalog_id,
                false,
                0,
                Some((&instance_path, &slot, &mut ordinal)),
                &mut deps,
            )?
            .as_str()
            .map(ToOwned::to_owned)
        }
        None => None,
    };
    let description = match &spec.accessibility.description {
        Some(expr) => {
            let slot = ExprSlot::AccessibilityDescription;
            let mut ordinal = 0usize;
            let mut deps = BTreeSet::new();
            eval_expr(
                ctx,
                expr,
                &scope,
                &catalog_id,
                false,
                0,
                Some((&instance_path, &slot, &mut ordinal)),
                &mut deps,
            )?
            .as_str()
            .map(ToOwned::to_owned)
        }
        None => None,
    };
    let hidden = match &spec.accessibility.hidden {
        Some(expr) => {
            let slot = ExprSlot::AccessibilityHidden;
            let mut ordinal = 0usize;
            let mut deps = BTreeSet::new();
            eval_expr(
                ctx,
                expr,
                &scope,
                &catalog_id,
                false,
                0,
                Some((&instance_path, &slot, &mut ordinal)),
                &mut deps,
            )?
            .as_bool()
            .unwrap_or(false)
        }
        None => false,
    };

    let binding_path = match &spec.two_way_binding {
        Some(raw) => Some(DataPath::parse(raw)?.resolve_in(&scope)?),
        None => None,
    };

    ctx.subscriptions.extend(binding_path.iter().cloned());
    let mut children = Vec::new();
    let mut template_state = None;

    if let Some(child_key) = &spec.single_child {
        if spec.children.is_some() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "node cannot specify both single_child and children",
            )
            .with_surface(&ctx.instance.surface_id)
            .with_node(&key.0));
        }
        let child_spec = ctx.specs.get(child_key).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                format!("missing child node '{child_key}'"),
            )
            .with_surface(&ctx.instance.surface_id)
            .with_node(&key.0)
        })?;
        if let Some(allowed) = allowed_children
            && !allowed.contains(&child_spec.component_type.as_str())
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                format!(
                    "child '{}' is not allowed inside '{component_type}'",
                    child_spec.component_type
                ),
            )
            .with_surface(&ctx.instance.surface_id)
            .with_node(&key.0));
        }
        children.push(plan_node(
            ctx,
            child_key,
            instance_path.child_static_path(child_key),
            scope.clone(),
            Some(&component_type),
            next_interactive_ancestor,
            depth.saturating_add(1),
        )?);
    } else if let Some(children_spec) = &spec.children {
        match children_spec {
            ChildrenSpec::Static(list) => {
                for child_key in list {
                    let child_spec = ctx.specs.get(child_key).ok_or_else(|| {
                        RuntimeError::new(
                            RuntimeErrorKind::InvalidNodeSpec,
                            format!("missing child node '{child_key}'"),
                        )
                        .with_surface(&ctx.instance.surface_id)
                        .with_node(&key.0)
                    })?;
                    if let Some(allowed) = allowed_children
                        && !allowed.contains(&child_spec.component_type.as_str())
                    {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidNodeSpec,
                            format!(
                                "child '{}' is not allowed inside '{component_type}'",
                                child_spec.component_type
                            ),
                        )
                        .with_surface(&ctx.instance.surface_id)
                        .with_node(&key.0));
                    }
                    children.push(plan_node(
                        ctx,
                        child_key,
                        instance_path.child_static_path(child_key),
                        scope.clone(),
                        Some(&component_type),
                        next_interactive_ancestor,
                        depth.saturating_add(1),
                    )?);
                }
            }
            ChildrenSpec::Template {
                template_node,
                data_path,
                stable_key_field,
            } => {
                let abs_path = DataPath::parse(data_path)?.resolve_in(&scope)?;
                ctx.subscriptions.insert(abs_path.clone());
                let items = ctx
                    .data
                    .get(&abs_path)
                    .and_then(DynamicValue::as_array)
                    .unwrap_or(&[]);
                if items.len() > ctx.quota.max_template_items {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::QuotaExceeded {
                            resource: "template_items",
                            limit: ctx.quota.max_template_items,
                            actual: items.len(),
                        },
                        format!(
                            "template expansion ({}) exceeds limit {}",
                            items.len(),
                            ctx.quota.max_template_items
                        ),
                    )
                    .with_surface(&ctx.instance.surface_id)
                    .with_node(&key.0));
                }

                let old_tpl = ctx
                    .old_mounted
                    .get(&instance_path)
                    .and_then(|m| m.template_state.as_ref());
                let mut epoch = old_tpl.map_or(0, |t| t.epoch);
                let mut row_epochs = Vec::new();
                if stable_key_field.is_none() {
                    if let Some(prev) = old_tpl {
                        let keep = prev.retained_prefix(&abs_path, items, ctx.changed_paths);
                        row_epochs.extend_from_slice(&prev.row_epochs[..keep]);
                        if keep < prev.last_items.len() {
                            epoch = epoch.saturating_add(1);
                        }
                    }
                    row_epochs.resize(items.len(), epoch);
                }

                let mut seen_keys = BTreeSet::new();
                for (index, item) in items.iter().enumerate() {
                    let row_path = if let Some(key_field) = stable_key_field {
                        let stable_key = item
                            .as_object()
                            .and_then(|m| m.get(key_field))
                            .and_then(DynamicValue::as_str)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                RuntimeError::new(
                                    RuntimeErrorKind::InvalidNodeSpec,
                                    format!(
                                        "template item {index} missing non-empty stable key '{key_field}'"
                                    ),
                                )
                                .with_surface(&ctx.instance.surface_id)
                                .with_node(&key.0)
                            })?
                            .to_owned();
                        if !seen_keys.insert(stable_key.clone()) {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::InvalidNodeSpec,
                                format!("duplicate stable template key '{stable_key}'"),
                            )
                            .with_surface(&ctx.instance.surface_id)
                            .with_node(&key.0));
                        }
                        InstancePath::KeyedRow {
                            parent: Box::new(instance_path.clone()),
                            stable_key,
                            node_key: template_node.clone(),
                        }
                    } else {
                        InstancePath::KeylessRow {
                            parent: Box::new(instance_path.clone()),
                            epoch: row_epochs[index],
                            index,
                            node_key: template_node.clone(),
                        }
                    };
                    let row_scope = EvalScope::Collection {
                        base_path: abs_path.join_segment(index.to_string()),
                        item_index: index,
                    };
                    children.push(plan_node(
                        ctx,
                        template_node,
                        row_path,
                        row_scope,
                        Some(&component_type),
                        next_interactive_ancestor,
                        depth.saturating_add(1),
                    )?);
                }
                template_state = Some(TemplateState {
                    epoch,
                    row_epochs,
                    data_path: abs_path,
                    stable_key_field: stable_key_field.clone(),
                    last_items: items.to_vec(),
                });
            }
        }
    }

    Ok(PlannedNode {
        // Explicit node updates can refresh a host resource with unchanged props.
        refresh_adapter: ctx.changed_paths.is_empty(),
        instance_path,
        node_key: key.clone(),
        catalog_id,
        component_type,
        scope,
        props,
        checks,
        accessibility: ResolvedAccessibility {
            live: spec.accessibility.live,
            label,
            description,
            hidden,
        },
        opaque_metadata: spec.opaque_metadata.clone(),
        binding_path,
        action: spec.action.clone(),
        children,
        template_state,
        is_fixed_slot,
    })
}

#[allow(clippy::too_many_arguments)]
fn eval_expr(
    ctx: &mut PlanContext<'_>,
    expr: &EvalExpr,
    scope: &EvalScope,
    enclosing_catalog: &CatalogId,
    user_activated: bool,
    depth: usize,
    mut slot_ctx: Option<(&InstancePath, &ExprSlot, &mut usize)>,
    deps: &mut BTreeSet<AbsolutePath>,
) -> Result<DynamicValue, RuntimeError> {
    if depth > ctx.quota.max_expr_depth {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded {
                limit: ctx.quota.max_expr_depth,
            },
            format!("expression depth exceeded {}", ctx.quota.max_expr_depth),
        )
        .with_surface(&ctx.instance.surface_id));
    }
    match expr {
        EvalExpr::Literal(val) => Ok(val.clone()),
        EvalExpr::DataRef(raw) => {
            let abs = DataPath::parse(raw)?.resolve_in(scope)?;
            ctx.subscriptions.insert(abs.clone());
            deps.insert(abs.clone());
            Ok(ctx.data.get(&abs).cloned().unwrap_or(DynamicValue::Null))
        }
        EvalExpr::CollectionIndex { .. } | EvalExpr::CollectionIndexWithOffset { .. } => {
            let Some(idx) = scope.item_index() else {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::ScopeViolation,
                    "collection index cannot be evaluated in root scope",
                )
                .with_surface(&ctx.instance.surface_id));
            };
            if let EvalScope::Collection { base_path, .. } = scope {
                deps.insert(base_path.clone());
            }
            if let EvalExpr::CollectionIndexWithOffset { offset } = expr {
                let before = ctx.staged_reactive_rpcs.len();
                let value = eval_expr(
                    ctx,
                    offset,
                    scope,
                    enclosing_catalog,
                    user_activated,
                    depth.saturating_add(1),
                    slot_ctx,
                    deps,
                )?;
                // A pending reactive call yields null until its receipt is applied.
                if value.is_null() && ctx.staged_reactive_rpcs.len() > before {
                    return Ok(DynamicValue::Null);
                }
                let offset = value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::ExpressionFailed,
                        "collection index offset must be a finite number",
                    )
                    .with_surface(&ctx.instance.surface_id)
                })?;
                return Ok(DynamicValue::Number(idx as f64 + offset));
            }
            let EvalExpr::CollectionIndex { offset } = expr else {
                unreachable!()
            };
            Ok(DynamicValue::Number(
                (idx as i64).saturating_add(*offset) as f64
            ))
        }
        EvalExpr::FunctionCall {
            catalog_id,
            name,
            args,
        } => {
            let catalog = ctx
                .registry
                .resolve(
                    catalog_id.as_ref().or(Some(enclosing_catalog)),
                    ctx.default_catalog,
                )
                .map_err(|e| e.with_surface(&ctx.instance.surface_id))?;
            let resolved_cat = catalog.id().clone();
            let mut evaluated_args = BTreeMap::new();
            let mut call_deps = BTreeSet::new();
            for (k, v) in args {
                let nested_slot = slot_ctx
                    .as_mut()
                    .map(|(ip, slot, ord)| (*ip, *slot, &mut **ord));
                let val = eval_expr(
                    ctx,
                    v,
                    scope,
                    &resolved_cat,
                    user_activated,
                    depth.saturating_add(1),
                    nested_slot,
                    &mut call_deps,
                )?;
                evaluated_args.insert(k.clone(), val);
            }
            deps.extend(call_deps.iter().cloned());

            if let Some(func) = catalog.function(name) {
                let policy = func.policy();
                if policy.callers == CallerScope::RemoteOnly {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::PermissionDenied,
                        format!(
                            "RemoteOnly function '{name}' cannot execute in local UI evaluation"
                        ),
                    )
                    .with_surface(&ctx.instance.surface_id));
                }
                if policy.activation_required && !user_activated {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::UserActivationRequired,
                        format!("function '{name}' requires user activation"),
                    )
                    .with_surface(&ctx.instance.surface_id));
                }
                // Local functions may read the entire model, beyond their explicit arguments.
                ctx.subscriptions.insert(AbsolutePath::root());
                let fn_ctx = FunctionEvalContext {
                    surface: Some(ctx.instance),
                    scope,
                    user_activated,
                    data: ctx.data,
                };
                func.call_in_catalog(
                    &fn_ctx,
                    &evaluated_args,
                    catalog,
                    ctx.quota.max_expr_depth - depth,
                )
            } else if !user_activated && let Some((instance_path, slot, ordinal)) = slot_ctx {
                let call_ordinal = *ordinal;
                *ordinal = ordinal.saturating_add(1);
                let site_key = RpcSiteKey {
                    instance_path: instance_path.clone(),
                    slot: slot.clone(),
                    call_ordinal,
                };
                let signature = CanonicalRpcSignature::new(&resolved_cat, name, &evaluated_args);
                if let Some(existing) = ctx.old_reactive_rpcs.get(&site_key)
                    && existing.signature == signature
                {
                    match &existing.status {
                        ReactiveRpcStatus::Resolved(Ok(val)) => {
                            let val = val.clone();
                            ctx.staged_reactive_rpcs.insert(
                                site_key,
                                ReactiveRpcEntry {
                                    signature,
                                    dependencies: call_deps,
                                    status: existing.status.clone(),
                                },
                            );
                            return Ok(val);
                        }
                        ReactiveRpcStatus::Resolved(Err(_)) => {
                            ctx.staged_reactive_rpcs.insert(
                                site_key,
                                ReactiveRpcEntry {
                                    signature,
                                    dependencies: call_deps,
                                    status: existing.status.clone(),
                                },
                            );
                            return Ok(DynamicValue::Null);
                        }
                        ReactiveRpcStatus::InFlight { call_id } => {
                            ctx.retained_reactive_call_ids.insert(call_id.clone());
                            if ctx.current_in_flight_total()
                                > ctx.quota.max_in_flight_rpcs_per_surface
                            {
                                return Err(RuntimeError::new(
                                    RuntimeErrorKind::QuotaExceeded {
                                        resource: "in_flight_rpcs_per_surface",
                                        limit: ctx.quota.max_in_flight_rpcs_per_surface,
                                        actual: ctx.current_in_flight_total(),
                                    },
                                    "surface exceeded max_in_flight_rpcs_per_surface",
                                )
                                .with_surface(&ctx.instance.surface_id));
                            }
                            ctx.staged_reactive_rpcs.insert(
                                site_key,
                                ReactiveRpcEntry {
                                    signature,
                                    dependencies: call_deps,
                                    status: existing.status.clone(),
                                },
                            );
                            return Ok(DynamicValue::Null);
                        }
                    }
                }

                let total_in_flight = ctx.current_in_flight_total();
                if total_in_flight >= ctx.quota.max_in_flight_rpcs_per_surface {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::QuotaExceeded {
                            resource: "in_flight_rpcs_per_surface",
                            limit: ctx.quota.max_in_flight_rpcs_per_surface,
                            actual: total_in_flight.saturating_add(1),
                        },
                        "surface exceeded max_in_flight_rpcs_per_surface",
                    )
                    .with_surface(&ctx.instance.surface_id));
                }
                let call_id = ctx.alloc_rpc_id()?;
                ctx.staged_reactive_rpcs.insert(
                    site_key.clone(),
                    ReactiveRpcEntry {
                        signature,
                        dependencies: call_deps,
                        status: ReactiveRpcStatus::InFlight {
                            call_id: call_id.clone(),
                        },
                    },
                );
                ctx.new_reactive_rpcs.push((
                    site_key,
                    call_id.clone(),
                    DynamicOutboundEvent::RemoteFunctionCall {
                        surface: ctx.instance.clone(),
                        call_id,
                        catalog_id: resolved_cat,
                        function_name: name.clone(),
                        args: evaluated_args,
                    },
                ));
                Ok(DynamicValue::Null)
            } else {
                // Imperative action invocation: always issue a fresh monotonic CallId.
                let total_in_flight = ctx.current_in_flight_total();
                if total_in_flight >= ctx.quota.max_in_flight_rpcs_per_surface {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::QuotaExceeded {
                            resource: "in_flight_rpcs_per_surface",
                            limit: ctx.quota.max_in_flight_rpcs_per_surface,
                            actual: total_in_flight.saturating_add(1),
                        },
                        "surface exceeded max_in_flight_rpcs_per_surface",
                    )
                    .with_surface(&ctx.instance.surface_id));
                }
                let call_id = ctx.alloc_rpc_id()?;
                ctx.new_imperative_rpcs.push((
                    call_id.clone(),
                    DynamicOutboundEvent::RemoteFunctionCall {
                        surface: ctx.instance.clone(),
                        call_id,
                        catalog_id: resolved_cat,
                        function_name: name.clone(),
                        args: evaluated_args,
                    },
                ));
                Ok(DynamicValue::Null)
            }
        }
    }
}

fn build_content_tree_staged(
    registry: &LocalCatalogRegistry,
    surface: &SurfaceInstanceKey,
    default_catalog: Option<&CatalogId>,
    data: &DataStore,
    plan: &PlannedNode,
    next_id: &mut u64,
) -> Result<StagedSubtree, RuntimeError> {
    let mut mounted = BTreeMap::new();
    let mut by_component_id = BTreeMap::new();
    let mut drafts = BTreeMap::new();
    let content = build_node_staged(
        registry,
        surface,
        default_catalog,
        data,
        plan,
        next_id,
        &mut mounted,
        &mut by_component_id,
        &mut drafts,
    )?;
    Ok(StagedSubtree {
        content,
        mounted,
        by_component_id,
        drafts,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_node_staged(
    registry: &LocalCatalogRegistry,
    surface: &SurfaceInstanceKey,
    default_catalog: Option<&CatalogId>,
    data: &DataStore,
    plan: &PlannedNode,
    next_id: &mut u64,
    mounted_out: &mut BTreeMap<InstancePath, MountedNode>,
    by_cid_out: &mut BTreeMap<ComponentId, InstancePath>,
    drafts_out: &mut BTreeMap<ComponentId, DraftSyncState>,
) -> Result<Content, RuntimeError> {
    let mut built_children = Vec::with_capacity(plan.children.len());
    let mut child_ids = Vec::with_capacity(plan.children.len());
    for child in &plan.children {
        let content = build_node_staged(
            registry,
            surface,
            default_catalog,
            data,
            child,
            next_id,
            mounted_out,
            by_cid_out,
            drafts_out,
        )?;
        child_ids.push(content.id());
        built_children.push(content);
    }

    let id = ComponentId(*next_id);
    *next_id = next_id.checked_add(1).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::QuotaExceeded {
                resource: "component_id",
                limit: usize::MAX,
                actual: usize::MAX,
            },
            "component ID counter exhausted",
        )
        .with_surface(&surface.surface_id)
    })?;

    let catalog = registry.resolve(Some(&plan.catalog_id), default_catalog)?;
    let adapter = catalog.component(&plan.component_type).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::UnknownComponent,
            format!("component '{}' missing during build", plan.component_type),
        )
        .with_surface(&surface.surface_id)
        .with_node(&plan.node_key.0)
    })?;
    let build_ctx = BuildContext {
        surface,
        scope: &plan.scope,
        props: &plan.props,
        checks: &plan.checks,
        accessibility: &plan.accessibility,
        opaque_metadata: &plan.opaque_metadata,
    };
    let mut content = adapter.build(&build_ctx, id, built_children)?;
    content.set_live_region(plan.accessibility.live);
    let has_draft = if let Some(baseline) = adapter.text_edit_baseline(&content) {
        let initial_text = plan
            .binding_path
            .as_ref()
            .and_then(|p| data.get(p))
            .and_then(DynamicValue::as_str)
            .unwrap_or_default();
        let identity = format!(
            "dyn:{}:{}:{}:{}",
            surface.session_id, surface.surface_id, surface.generation.0, id.0
        );
        let draft = DraftSyncState::new(identity, initial_text, baseline).map_err(|err| {
            RuntimeError::new(
                RuntimeErrorKind::CompositionViolation,
                format!("failed to initialize draft journal: {err}"),
            )
            .with_surface(&surface.surface_id)
            .with_node(&plan.node_key.0)
        })?;
        drafts_out.insert(id, draft);
        true
    } else {
        false
    };
    let last_synced_value = if plan.binding_path.is_some() && !has_draft {
        adapter.read_committed_input(&content)
    } else {
        None
    };

    let mounted = MountedNode {
        component_id: id,
        node_key: plan.node_key.clone(),
        catalog_id: plan.catalog_id.clone(),
        component_type: plan.component_type.clone(),
        is_fixed_slot: plan.is_fixed_slot,
        children_ids: child_ids,
        binding_path: plan.binding_path.clone(),
        action: plan.action.clone(),
        template_state: plan.template_state.clone(),
        last_render: plan.render_input(),
        last_synced_value,
    };
    mounted_out.insert(plan.instance_path.clone(), mounted);
    by_cid_out.insert(id, plan.instance_path.clone());
    Ok(content)
}

fn reconcile_root_atomic(
    registry: &LocalCatalogRegistry,
    state: &mut SurfaceState,
    staged_data: &DataStore,
    plan: &PlannedNode,
    next_id: &mut u64,
    staged_drafts: &mut BTreeMap<ComponentId, DraftSyncState>,
    skip_controlled_text: &BTreeSet<ComponentId>,
) -> Result<(), RuntimeError> {
    let focused_before = state.host.focused();
    let mut in_place_undos = Vec::new();
    let mut staged_next_id = *next_id;

    // Phase 1: run adapter.update() on surviving nodes (recording undo) and pre-build all
    // new or replacement subtrees off-host. Zero structural ContentHost mutations happen here.
    let prepare_res = prepare_root(
        registry,
        state,
        staged_data,
        plan,
        &mut staged_next_id,
        &mut in_place_undos,
    );
    let root_plan = match prepare_res {
        Ok(root_plan) => root_plan,
        Err(err) => {
            rollback_in_place_updates(registry, state, in_place_undos);
            return Err(err);
        }
    };

    // Phase 2: apply structural mutations (insert -> remove -> reorder) with full undo log.
    let mut host_undos = Vec::new();
    let mut pre_commit_orders = Vec::new();
    let mut seen_order_parents = BTreeSet::new();
    collect_mutated_parent_orders(
        state.wrapper_id,
        &root_plan,
        &mut seen_order_parents,
        &mut pre_commit_orders,
    );

    let mut pending_inserts = Vec::new();
    let mut pending_removes = Vec::new();
    let mut pending_reorders = Vec::new();
    let mut old_subtrees_to_unmount = Vec::new();
    let mut new_subtrees_to_mount = Vec::new();
    let mut retained_updates = Vec::new();

    match root_plan {
        RootPreparePlan::Replace { old_root, staged } => {
            if let Some((old_id, old_path)) = old_root {
                pending_removes.push((state.wrapper_id, old_id));
                old_subtrees_to_unmount.push(old_path);
            }
            let new_root_path = plan.instance_path.clone();
            let (content, mounted, by_cid, drafts) = (
                staged.content,
                staged.mounted,
                staged.by_component_id,
                staged.drafts,
            );
            pending_inserts.push((state.wrapper_id, content));
            new_subtrees_to_mount.push((mounted, by_cid, drafts));
            let phase2 = commit_host_ops(
                state,
                pending_inserts,
                pending_removes,
                pending_reorders,
                &mut host_undos,
            );
            if let Err(err) = phase2 {
                rollback_host_ops(&mut state.host, host_undos, &pre_commit_orders);
                rollback_in_place_updates(registry, state, in_place_undos);
                return Err(err.with_surface(&state.instance.surface_id));
            }
            for old_path in old_subtrees_to_unmount {
                remove_mounted_subtree(state, &old_path, staged_drafts);
            }
            for (mounted, by_cid, drafts) in new_subtrees_to_mount {
                state.mounted.extend(mounted);
                state.by_component_id.extend(by_cid);
                staged_drafts.extend(drafts);
            }
            state.root_instance = Some(new_root_path);
        }
        RootPreparePlan::Keep(root_ops) => {
            flatten_keep_ops(
                *root_ops,
                &mut pending_inserts,
                &mut pending_removes,
                &mut pending_reorders,
                &mut old_subtrees_to_unmount,
                &mut new_subtrees_to_mount,
                &mut retained_updates,
            );
            let phase2 = commit_host_ops(
                state,
                pending_inserts,
                pending_removes,
                pending_reorders,
                &mut host_undos,
            );
            if let Err(err) = phase2 {
                rollback_host_ops(&mut state.host, host_undos, &pre_commit_orders);
                rollback_in_place_updates(registry, state, in_place_undos);
                return Err(err.with_surface(&state.instance.surface_id));
            }
            // Remove obsolete/replaced metadata BEFORE inserting staged metadata so
            // cross-parent moves of the same InstancePath never delete the new entry.
            for old_path in old_subtrees_to_unmount {
                remove_mounted_subtree(state, &old_path, staged_drafts);
            }
            for (mounted, by_cid, drafts) in new_subtrees_to_mount {
                state.mounted.extend(mounted);
                state.by_component_id.extend(by_cid);
                staged_drafts.extend(drafts);
            }
            for upd in retained_updates {
                if let Some(binding_path) = &upd.binding_path
                    && !skip_controlled_text.contains(&upd.component_id)
                    && staged_drafts.contains_key(&upd.component_id)
                    && state
                        .mounted
                        .get(&upd.instance_path)
                        .and_then(|node| node.binding_path.as_ref())
                        .and_then(|path| state.data.get(path))
                        != staged_data.get(binding_path)
                    && let Some(bound_text) =
                        staged_data.get(binding_path).and_then(DynamicValue::as_str)
                    && let Ok(cat) =
                        registry.resolve(Some(&upd.catalog_id), state.default_catalog.as_ref())
                    && let Some(adapter) = cat.component(&upd.component_type)
                    && let Some(node_content) = state.host.get_mut(upd.component_id)
                    && let Some(draft) = staged_drafts.get_mut(&upd.component_id)
                {
                    let _ = adapter.apply_controlled_text(
                        node_content,
                        draft,
                        state.instance.generation,
                        bound_text.to_owned(),
                    );
                }
                let refreshed_synced_value = if upd.binding_path.is_some()
                    && !staged_drafts.contains_key(&upd.component_id)
                {
                    registry
                        .resolve(Some(&upd.catalog_id), state.default_catalog.as_ref())
                        .ok()
                        .and_then(|cat| cat.component(&upd.component_type))
                        .and_then(|adapter| {
                            state
                                .host
                                .get(upd.component_id)
                                .and_then(|n| adapter.read_committed_input(n))
                        })
                } else {
                    None
                };
                if let Some(mounted) = state.mounted.get_mut(&upd.instance_path) {
                    // Publish only after all fallible updates and structural operations succeed.
                    let live = upd.new_render.accessibility.live;
                    if mounted.last_render.accessibility.live != live
                        && let Some(node) = state.host.get_mut(upd.component_id)
                    {
                        node.set_live_region(live);
                    }
                    mounted.children_ids = upd.children_ids;
                    mounted.binding_path = upd.binding_path;
                    mounted.action = upd.action;
                    mounted.template_state = upd.template_state;
                    mounted.last_render = upd.new_render;
                    mounted.last_synced_value = refreshed_synced_value;
                }
            }
            state.root_instance = Some(plan.instance_path.clone());
        }
    }

    *next_id = staged_next_id;
    restore_focus_if_lost(state, focused_before);
    Ok(())
}

fn prepare_root(
    registry: &LocalCatalogRegistry,
    state: &mut SurfaceState,
    staged_data: &DataStore,
    plan: &PlannedNode,
    next_id: &mut u64,
    in_place_undos: &mut Vec<InPlaceUndo>,
) -> Result<RootPreparePlan, RuntimeError> {
    let old_root = state.root_instance.clone();
    if old_root.as_ref() == Some(&plan.instance_path)
        && let Some(existing) = state.mounted.get(&plan.instance_path).cloned()
        && existing.catalog_id == plan.catalog_id
        && existing.component_type == plan.component_type
    {
        match prepare_existing_node(
            registry,
            state,
            staged_data,
            &existing,
            plan,
            next_id,
            in_place_undos,
        )? {
            NodePrepareOutcome::Keep(ops) => return Ok(RootPreparePlan::Keep(ops)),
            NodePrepareOutcome::NeedsRebuild => {
                let staged = build_content_tree_staged(
                    registry,
                    &state.instance,
                    state.default_catalog.as_ref(),
                    staged_data,
                    plan,
                    next_id,
                )?;
                return Ok(RootPreparePlan::Replace {
                    old_root: Some((existing.component_id, plan.instance_path.clone())),
                    staged: Box::new(staged),
                });
            }
        }
    }
    let old_entry =
        old_root.and_then(|path| state.mounted.get(&path).map(|m| (m.component_id, path)));
    let staged = build_content_tree_staged(
        registry,
        &state.instance,
        state.default_catalog.as_ref(),
        staged_data,
        plan,
        next_id,
    )?;
    Ok(RootPreparePlan::Replace {
        old_root: old_entry,
        staged: Box::new(staged),
    })
}

fn prepare_existing_node(
    registry: &LocalCatalogRegistry,
    state: &mut SurfaceState,
    staged_data: &DataStore,
    existing: &MountedNode,
    plan: &PlannedNode,
    next_id: &mut u64,
    in_place_undos: &mut Vec<InPlaceUndo>,
) -> Result<NodePrepareOutcome, RuntimeError> {
    let catalog = registry.resolve(Some(&plan.catalog_id), state.default_catalog.as_ref())?;
    let adapter = catalog.component(&plan.component_type).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::UnknownComponent,
            format!("component '{}' missing during update", plan.component_type),
        )
        .with_surface(&state.instance.surface_id)
        .with_node(&plan.node_key.0)
    })?;
    let build_ctx = BuildContext {
        surface: &state.instance,
        scope: &plan.scope,
        props: &plan.props,
        checks: &plan.checks,
        accessibility: &plan.accessibility,
        opaque_metadata: &plan.opaque_metadata,
    };

    let new_render = plan.render_input();
    // Live priority belongs to Content. A live-only edit must not invoke an
    // adapter that would otherwise rebuild the editor and discard its focus.
    let live_only = existing.last_render.accessibility.live != new_render.accessibility.live && {
        let mut previous = existing.last_render.clone();
        previous.accessibility.live = new_render.accessibility.live;
        previous == new_render
    };
    if !live_only && (plan.refresh_adapter || existing.last_render != new_render) {
        let Some(node_content) = state.host.get_mut(existing.component_id) else {
            return Ok(NodePrepareOutcome::NeedsRebuild);
        };
        if adapter.update(&build_ctx, node_content)? == UpdateOutcome::NeedsRebuild {
            return Ok(NodePrepareOutcome::NeedsRebuild);
        }
        in_place_undos.push(InPlaceUndo {
            component_id: existing.component_id,
            catalog_id: existing.catalog_id.clone(),
            component_type: existing.component_type.clone(),
            prev_render: existing.last_render.clone(),
        });
    }

    if existing.is_fixed_slot {
        // Fixed-slot containers cannot accept insert/remove/reorder. If slot arity,
        // child identity, child type, or any descendant requires rebuild, escalate
        // NeedsRebuild so the enclosing mutable container swaps it atomically.
        if plan.children.len() != existing.children_ids.len() {
            return Ok(NodePrepareOutcome::NeedsRebuild);
        }
        let mut child_ops = Vec::with_capacity(plan.children.len());
        for (child_plan, old_child_id) in plan.children.iter().zip(existing.children_ids.iter()) {
            let old_path = state.by_component_id.get(old_child_id);
            if old_path != Some(&child_plan.instance_path) {
                return Ok(NodePrepareOutcome::NeedsRebuild);
            }
            let Some(child_existing) = state.mounted.get(&child_plan.instance_path).cloned() else {
                return Ok(NodePrepareOutcome::NeedsRebuild);
            };
            if child_existing.catalog_id != child_plan.catalog_id
                || child_existing.component_type != child_plan.component_type
            {
                return Ok(NodePrepareOutcome::NeedsRebuild);
            }
            match prepare_existing_node(
                registry,
                state,
                staged_data,
                &child_existing,
                child_plan,
                next_id,
                in_place_undos,
            )? {
                NodePrepareOutcome::Keep(ops) => {
                    child_ops.push(ChildPlanOp::Keep { ops: *ops });
                }
                NodePrepareOutcome::NeedsRebuild => {
                    return Ok(NodePrepareOutcome::NeedsRebuild);
                }
            }
        }
        return Ok(NodePrepareOutcome::Keep(Box::new(KeepNodeOps {
            update: RetainedUpdate {
                instance_path: plan.instance_path.clone(),
                component_id: existing.component_id,
                catalog_id: plan.catalog_id.clone(),
                component_type: plan.component_type.clone(),
                children_ids: existing.children_ids.clone(),
                binding_path: plan.binding_path.clone(),
                action: plan.action.clone(),
                template_state: plan.template_state.clone(),
                new_render,
            },
            old_order: existing.children_ids.clone(),
            desired_ids: existing.children_ids.clone(),
            mutate_children: false,
            child_ops,
            obsolete_children: Vec::new(),
        })));
    }

    let direct_child_set: BTreeSet<ComponentId> = existing.children_ids.iter().copied().collect();
    let mut handled_old_ids = BTreeSet::new();
    let mut desired_ids = Vec::with_capacity(plan.children.len());
    let mut child_ops = Vec::with_capacity(plan.children.len());
    let mut any_structural_change = false;

    for child_plan in &plan.children {
        let direct_existing = state
            .mounted
            .get(&child_plan.instance_path)
            .filter(|m| direct_child_set.contains(&m.component_id))
            .cloned();

        if let Some(child_existing) = direct_existing {
            if child_existing.catalog_id == child_plan.catalog_id
                && child_existing.component_type == child_plan.component_type
            {
                match prepare_existing_node(
                    registry,
                    state,
                    staged_data,
                    &child_existing,
                    child_plan,
                    next_id,
                    in_place_undos,
                )? {
                    NodePrepareOutcome::Keep(ops) => {
                        handled_old_ids.insert(child_existing.component_id);
                        desired_ids.push(child_existing.component_id);
                        child_ops.push(ChildPlanOp::Keep { ops: *ops });
                    }
                    NodePrepareOutcome::NeedsRebuild => {
                        let staged = build_content_tree_staged(
                            registry,
                            &state.instance,
                            state.default_catalog.as_ref(),
                            staged_data,
                            child_plan,
                            next_id,
                        )?;
                        let new_id = staged.content.id();
                        handled_old_ids.insert(child_existing.component_id);
                        desired_ids.push(new_id);
                        any_structural_change = true;
                        child_ops.push(ChildPlanOp::Replace {
                            old_id: child_existing.component_id,
                            old_path: child_plan.instance_path.clone(),
                            staged,
                        });
                    }
                }
            } else {
                let staged = build_content_tree_staged(
                    registry,
                    &state.instance,
                    state.default_catalog.as_ref(),
                    staged_data,
                    child_plan,
                    next_id,
                )?;
                let new_id = staged.content.id();
                handled_old_ids.insert(child_existing.component_id);
                desired_ids.push(new_id);
                any_structural_change = true;
                child_ops.push(ChildPlanOp::Replace {
                    old_id: child_existing.component_id,
                    old_path: child_plan.instance_path.clone(),
                    staged,
                });
            }
        } else {
            let staged = build_content_tree_staged(
                registry,
                &state.instance,
                state.default_catalog.as_ref(),
                staged_data,
                child_plan,
                next_id,
            )?;
            let new_id = staged.content.id();
            desired_ids.push(new_id);
            any_structural_change = true;
            child_ops.push(ChildPlanOp::Insert { staged });
        }
    }

    let mut obsolete_children = Vec::new();
    for old_child_id in &existing.children_ids {
        if !handled_old_ids.contains(old_child_id)
            && let Some(old_path) = state.by_component_id.get(old_child_id).cloned()
        {
            any_structural_change = true;
            obsolete_children.push((*old_child_id, old_path));
        }
    }
    if desired_ids != existing.children_ids {
        any_structural_change = true;
    }

    Ok(NodePrepareOutcome::Keep(Box::new(KeepNodeOps {
        update: RetainedUpdate {
            instance_path: plan.instance_path.clone(),
            component_id: existing.component_id,
            catalog_id: plan.catalog_id.clone(),
            component_type: plan.component_type.clone(),
            children_ids: desired_ids.clone(),
            binding_path: plan.binding_path.clone(),
            action: plan.action.clone(),
            template_state: plan.template_state.clone(),
            new_render,
        },
        old_order: existing.children_ids.clone(),
        desired_ids,
        mutate_children: any_structural_change,
        child_ops,
        obsolete_children,
    })))
}

fn collect_mutated_parent_orders(
    wrapper_id: ComponentId,
    root_plan: &RootPreparePlan,
    seen: &mut BTreeSet<ComponentId>,
    out: &mut Vec<(ComponentId, Vec<ComponentId>)>,
) {
    match root_plan {
        RootPreparePlan::Replace { old_root, .. } => {
            if seen.insert(wrapper_id) {
                let order = old_root.as_ref().map_or_else(Vec::new, |(id, _)| vec![*id]);
                out.push((wrapper_id, order));
            }
        }
        RootPreparePlan::Keep(ops) => {
            collect_keep_parent_orders(ops, seen, out);
        }
    }
}

fn collect_keep_parent_orders(
    ops: &KeepNodeOps,
    seen: &mut BTreeSet<ComponentId>,
    out: &mut Vec<(ComponentId, Vec<ComponentId>)>,
) {
    if ops.mutate_children && seen.insert(ops.update.component_id) {
        out.push((ops.update.component_id, ops.old_order.clone()));
    }
    for child in &ops.child_ops {
        if let ChildPlanOp::Keep { ops: child_ops } = child {
            collect_keep_parent_orders(child_ops, seen, out);
        }
    }
}

#[allow(clippy::type_complexity)]
fn flatten_keep_ops(
    ops: KeepNodeOps,
    inserts: &mut Vec<(ComponentId, Content)>,
    removes: &mut Vec<(ComponentId, ComponentId)>,
    reorders: &mut Vec<(ComponentId, Vec<ComponentId>)>,
    old_unmounts: &mut Vec<InstancePath>,
    new_mounts: &mut Vec<(
        BTreeMap<InstancePath, MountedNode>,
        BTreeMap<ComponentId, InstancePath>,
        BTreeMap<ComponentId, DraftSyncState>,
    )>,
    retained: &mut Vec<RetainedUpdate>,
) {
    let parent_id = ops.update.component_id;
    let mutate_children = ops.mutate_children;
    let desired_ids = ops.desired_ids;
    for (old_id, old_path) in ops.obsolete_children {
        removes.push((parent_id, old_id));
        old_unmounts.push(old_path);
    }
    for child in ops.child_ops {
        match child {
            ChildPlanOp::Keep { ops: child_ops } => {
                flatten_keep_ops(
                    child_ops,
                    inserts,
                    removes,
                    reorders,
                    old_unmounts,
                    new_mounts,
                    retained,
                );
            }
            ChildPlanOp::Replace {
                old_id,
                old_path,
                staged,
            } => {
                inserts.push((parent_id, staged.content));
                removes.push((parent_id, old_id));
                old_unmounts.push(old_path);
                new_mounts.push((staged.mounted, staged.by_component_id, staged.drafts));
            }
            ChildPlanOp::Insert { staged } => {
                inserts.push((parent_id, staged.content));
                new_mounts.push((staged.mounted, staged.by_component_id, staged.drafts));
            }
        }
    }
    if mutate_children {
        reorders.push((parent_id, desired_ids));
    }
    retained.push(ops.update);
}

fn commit_host_ops(
    state: &mut SurfaceState,
    inserts: Vec<(ComponentId, Content)>,
    removes: Vec<(ComponentId, ComponentId)>,
    reorders: Vec<(ComponentId, Vec<ComponentId>)>,
    undo_log: &mut Vec<HostUndoOp>,
) -> Result<(), RuntimeError> {
    if !removes.is_empty()
        && state.host.is_composing()
        && let Some(focused) = state.host.focused()
    {
        let mut pending: Vec<_> = removes.iter().map(|(_, id)| *id).collect();
        while let Some(id) = pending.pop() {
            if id == focused {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::CompositionViolation,
                    "cannot replace an active IME editor during composition",
                ));
            }
            if let Some(node) = state
                .by_component_id
                .get(&id)
                .and_then(|p| state.mounted.get(p))
            {
                pending.extend_from_slice(&node.children_ids);
            }
        }
    }
    let host = &mut state.host;
    // 1. Insert all newly built nodes before removing old ones so any insert failure
    //    leaves the original tree completely intact.
    for (parent, content) in inserts {
        let inserted_id = content.id();
        host.insert(parent, content).map_err(|err| {
            RuntimeError::new(
                RuntimeErrorKind::CompositionViolation,
                format!("failed to insert node into host: {err}"),
            )
        })?;
        undo_log.push(HostUndoOp::RemoveInserted { id: inserted_id });
    }
    // 2. Remove obsolete and replaced nodes, retaining their exact owned Content for rollback.
    for (parent, old_id) in removes {
        let removed = host.remove(old_id).map_err(|err| {
            RuntimeError::new(
                RuntimeErrorKind::CompositionViolation,
                format!("failed to remove node from host: {err}"),
            )
        })?;
        undo_log.push(HostUndoOp::ReinsertRemoved {
            parent,
            content: Box::new(removed),
        });
    }
    // 3. Reorder mutated containers to match the planned order.
    for (parent, desired_ids) in reorders {
        host.reorder(parent, &desired_ids).map_err(|err| {
            RuntimeError::new(
                RuntimeErrorKind::CompositionViolation,
                format!("failed to reorder container children: {err}"),
            )
        })?;
    }
    Ok(())
}

fn rollback_host_ops(
    host: &mut ContentHost,
    mut undo_log: Vec<HostUndoOp>,
    pre_commit_orders: &[(ComponentId, Vec<ComponentId>)],
) {
    while let Some(op) = undo_log.pop() {
        match op {
            HostUndoOp::RemoveInserted { id } => {
                let _ = host.remove(id);
            }
            HostUndoOp::ReinsertRemoved { parent, content } => {
                let _ = host.insert(parent, *content);
            }
        }
    }
    for (parent, old_order) in pre_commit_orders {
        let _ = host.reorder(*parent, old_order);
    }
}

fn rollback_in_place_updates(
    registry: &LocalCatalogRegistry,
    state: &mut SurfaceState,
    mut undos: Vec<InPlaceUndo>,
) {
    while let Some(undo) = undos.pop() {
        let Ok(cat) = registry.resolve(Some(&undo.catalog_id), state.default_catalog.as_ref())
        else {
            continue;
        };
        let Some(adapter) = cat.component(&undo.component_type) else {
            continue;
        };
        let Some(node_content) = state.host.get_mut(undo.component_id) else {
            continue;
        };
        let prev_ctx = BuildContext {
            surface: &state.instance,
            scope: &undo.prev_render.scope,
            props: &undo.prev_render.props,
            checks: &undo.prev_render.checks,
            accessibility: &undo.prev_render.accessibility,
            opaque_metadata: &undo.prev_render.opaque_metadata,
        };
        let _ = adapter.update(&prev_ctx, node_content);
    }
}

fn remove_mounted_subtree(
    state: &mut SurfaceState,
    path: &InstancePath,
    drafts: &mut BTreeMap<ComponentId, DraftSyncState>,
) {
    let Some(removed) = state.mounted.remove(path) else {
        return;
    };
    state.by_component_id.remove(&removed.component_id);
    drafts.remove(&removed.component_id);
    state.drafts.remove(&removed.component_id);
    for child_id in removed.children_ids {
        if let Some(child_path) = state.by_component_id.get(&child_id).cloned() {
            remove_mounted_subtree(state, &child_path, drafts);
        }
    }
}

fn restore_focus_if_lost(state: &mut SurfaceState, previous: Option<ComponentId>) {
    if previous.is_some() && state.host.focused().is_none() {
        let _ = state.host.enter_focus(false);
    }
}

fn prepare_drained_actions(
    registry: &LocalCatalogRegistry,
    state: &mut SurfaceState,
    drained: &[ContentActionRecord],
) -> Result<Vec<DynamicOutboundEvent>, RuntimeError> {
    let mut staged_next_rpc_seq = state.next_rpc_seq;
    let mut staged_events = Vec::new();
    let mut staged_imperative_rpcs = Vec::new();
    let empty_reactive = BTreeMap::new();

    for record in drained {
        if !matches!(
            record.action.kind,
            ContentActionKind::Activate | ContentActionKind::Submit
        ) {
            continue;
        }
        let Some(path) = state.by_component_id.get(&record.action.target).cloned() else {
            continue;
        };
        let Some(mounted) = state.mounted.get(&path).cloned() else {
            continue;
        };
        let Some(action) = mounted.action else {
            continue;
        };
        if let Some(failed) = mounted.last_render.checks.iter().find(|c| !c.valid) {
            let msg = failed
                .message
                .clone()
                .unwrap_or_else(|| "node validation check failed".to_owned());
            return Err(RuntimeError::new(RuntimeErrorKind::ExpressionFailed, msg)
                .with_surface(&state.instance.surface_id)
                .with_node(&mounted.node_key.0));
        }
        match action {
            ActionSpec::EmitEvent { name, payload } => {
                let mut plan_ctx = PlanContext {
                    registry,
                    quota: &state.quota,
                    instance: &state.instance,
                    default_catalog: state.default_catalog.as_ref(),
                    specs: &state.specs,
                    data: &state.data,
                    changed_paths: &[],
                    old_mounted: &state.mounted,
                    old_reactive_rpcs: &empty_reactive,
                    imperative_in_flight_count: state
                        .in_flight_rpcs
                        .len()
                        .saturating_add(staged_imperative_rpcs.len()),
                    staged_next_rpc_seq,
                    node_count: 0,
                    seen_paths: BTreeSet::new(),
                    active_ancestors: BTreeSet::new(),
                    subscriptions: BTreeSet::new(),
                    staged_reactive_rpcs: BTreeMap::new(),
                    retained_reactive_call_ids: BTreeSet::new(),
                    new_reactive_rpcs: Vec::new(),
                    new_imperative_rpcs: Vec::new(),
                };
                let mut resolved_ctx = BTreeMap::new();
                for (k, expr) in &payload {
                    let mut deps = BTreeSet::new();
                    let val = eval_expr(
                        &mut plan_ctx,
                        expr,
                        &mounted.last_render.scope,
                        &mounted.catalog_id,
                        true,
                        0,
                        None,
                        &mut deps,
                    )?;
                    resolved_ctx.insert(k.clone(), val);
                }
                staged_next_rpc_seq = plan_ctx.staged_next_rpc_seq;
                for (call_id, event) in plan_ctx.new_imperative_rpcs {
                    staged_events.push(event.clone());
                    staged_imperative_rpcs.push((call_id, event));
                }
                staged_events.push(DynamicOutboundEvent::UserAction {
                    surface: state.instance.clone(),
                    source_node: mounted.node_key,
                    catalog_id: mounted.catalog_id,
                    action_name: name,
                    context: resolved_ctx,
                });
            }
            ActionSpec::InvokeFunction {
                catalog_id,
                name,
                args,
            } => {
                let mut plan_ctx = PlanContext {
                    registry,
                    quota: &state.quota,
                    instance: &state.instance,
                    default_catalog: state.default_catalog.as_ref(),
                    specs: &state.specs,
                    data: &state.data,
                    changed_paths: &[],
                    old_mounted: &state.mounted,
                    old_reactive_rpcs: &empty_reactive,
                    imperative_in_flight_count: state
                        .in_flight_rpcs
                        .len()
                        .saturating_add(staged_imperative_rpcs.len()),
                    staged_next_rpc_seq,
                    node_count: 0,
                    seen_paths: BTreeSet::new(),
                    active_ancestors: BTreeSet::new(),
                    subscriptions: BTreeSet::new(),
                    staged_reactive_rpcs: BTreeMap::new(),
                    retained_reactive_call_ids: BTreeSet::new(),
                    new_reactive_rpcs: Vec::new(),
                    new_imperative_rpcs: Vec::new(),
                };
                let call = EvalExpr::FunctionCall {
                    catalog_id,
                    name,
                    args,
                };
                let mut deps = BTreeSet::new();
                eval_expr(
                    &mut plan_ctx,
                    &call,
                    &mounted.last_render.scope,
                    &mounted.catalog_id,
                    true,
                    0,
                    None,
                    &mut deps,
                )?;
                staged_next_rpc_seq = plan_ctx.staged_next_rpc_seq;
                for (call_id, event) in plan_ctx.new_imperative_rpcs {
                    staged_events.push(event.clone());
                    staged_imperative_rpcs.push((call_id, event));
                }
            }
        }
    }

    state.next_rpc_seq = staged_next_rpc_seq;
    for (call_id, _event) in staged_imperative_rpcs {
        state.in_flight_rpcs.insert(
            call_id,
            InFlightRpc {
                surface: state.instance.clone(),
                site: None,
            },
        );
    }
    Ok(staged_events)
}
